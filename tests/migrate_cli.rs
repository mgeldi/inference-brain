#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! `ib migrate`, run as the real binary on synthetic catalogs: the migrated file, the report, what
//! is refused, and that nothing is written when something is. Every case runs in a temporary
//! directory with a cleared environment.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

use common::tempdir::TempDir;

/// What one run left behind.
struct Outcome {
    stdout: String,
    stderr: String,
    success: bool,
}

/// `ib [--config catalog] args...` with a cleared environment.
fn ib(catalog: &Path, args: &[&str]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("--config")
        .arg(catalog)
        .args(args)
        .current_dir(catalog.parent().unwrap())
        .output()
        .unwrap();
    Outcome {
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
        success: output.status.success(),
    }
}

/// A v1 catalog: comments, odd spacing, `${model_dir}` in the arguments, and a spelling of the
/// profile that the reader does not know on two of the rows.
fn catalog_text() -> String {
    let head = "# the catalog\n[settings]\ndefault_model = \"first\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"   # relative\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/llama-server\"\n\n[presets.balanced]\nargs = []\n\n";
    let mut text = head.to_owned();
    for (key, profile) in [
        ("first", "runtime_mode_profile = \"legacy-profile\"\n"),
        (
            "second",
            "runtime_mode_profile = 'legacy-profile'   # kept\n",
        ),
        ("third", "runtime_mode_profile = \"qwen\"\n"),
        ("fourth", ""),
    ] {
        text.push_str(&format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\n{profile}args = [\n  \"--draft\", \"${{model_dir}}/draft.gguf\",\n]\n\n"
        ));
    }
    text
}

const RENAME: &str = "runtime_mode_profile:legacy-profile=qwen40b";

struct Workspace {
    dir: TempDir,
    catalog: PathBuf,
}

impl Workspace {
    fn new(text: &str) -> Self {
        let dir = TempDir::new("migrate-cli");
        let catalog = dir.write("catalog.toml", text);
        Self { dir, catalog }
    }

    fn out(&self) -> PathBuf {
        self.dir.join("migrated/catalog.toml")
    }

    fn migrate(&self, args: &[&str]) -> Outcome {
        ib(&self.catalog, &[&["migrate"], args].concat())
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }
}

fn error_line(outcome: &Outcome) -> &str {
    assert!(!outcome.success, "{}", outcome.stdout);
    assert!(outcome.stdout.is_empty(), "{}", outcome.stdout);
    outcome.stderr.trim_end()
}

#[test]
fn migrate_prepends_schema_and_keeps_every_other_byte() {
    let original = catalog_text().replace("legacy-profile", "qwen40b");
    let work = Workspace::new(&original);
    let out = work.out();

    let outcome = work.migrate(&["--out", out.to_str().unwrap()]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(Workspace::read(&out), format!("schema = 2\n\n{original}"));
    assert_eq!(
        Workspace::read(&work.catalog),
        original,
        "the input is not touched"
    );
    assert_eq!(
        outcome.stdout,
        format!(
            "migrated {} to schema 2: {}\nrows: 4\nrenames: none\nuntouched rows: 4\n",
            work.catalog.display(),
            out.display()
        )
    );
}

#[test]
fn a_rename_applies_only_to_matching_values_and_is_reported() {
    let original = catalog_text();
    let work = Workspace::new(&original);
    let out = work.out();

    let outcome = work.migrate(&["--out", out.to_str().unwrap(), "--rename", RENAME]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(
        Workspace::read(&out),
        format!(
            "schema = 2\n\n{}",
            original.replace("legacy-profile", "qwen40b")
        )
    );
    assert!(
        outcome
            .stdout
            .contains("renamed runtime_mode_profile legacy-profile -> qwen40b in 2 rows\n"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("untouched rows: 2\n"),
        "{}",
        outcome.stdout
    );
    // The migrated catalog loads, and the renamed rows have the profile they were renamed to.
    let listed = ib(&out, &["models"]);
    assert!(listed.success, "{}", listed.stderr);
    assert_eq!(listed.stdout.lines().count(), 4);
}

#[test]
fn a_catalog_with_a_spelling_nothing_renames_is_refused_and_nothing_is_written() {
    let work = Workspace::new(&catalog_text());
    let out = work.out();

    let outcome = work.migrate(&["--out", out.to_str().unwrap()]);

    let line = error_line(&outcome);
    assert!(
        line.starts_with("error: the catalog would not load once renamed: "),
        "{line}"
    );
    assert!(line.contains("legacy-profile"), "{line}");
    assert!(!out.exists());
    assert!(!out.parent().unwrap().exists(), "not even the directory");
}

/// The harness catalog, migrated, builds the same launch command for every row. Its overlay is
/// absolute and named by the environment, which does not move with the file; the catalog's own
/// relative paths are the ones the next tests say a move changes.
#[test]
fn a_migrated_catalog_builds_every_final_argv_identically() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixtures = root.join("tests/fixtures/harness");
    let work = Workspace::new(&fs::read_to_string(fixtures.join("catalog.toml")).unwrap());
    let overlay = fixtures.join("overlay.toml");
    let out = work.out();
    let migrated = work.migrate(&["--out", out.to_str().unwrap()]);
    assert!(migrated.success, "{}", migrated.stderr);
    let rows = toml::from_str::<toml::Table>(&Workspace::read(&work.catalog)).unwrap()["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(rows.len() > 10, "the fixture has a row of every shape");

    let dry_run = |catalog: &Path, key: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("INFERENCE_BRAIN_LOCAL_CONFIG", &overlay)
            .env("XDG_CONFIG_HOME", work.dir.join("no-user-config"))
            .arg("--config")
            .arg(catalog)
            .args(["dry-run", key])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{key}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    for key in &rows {
        assert_eq!(dry_run(&out, key), dry_run(&work.catalog, key), "{key}");
    }
}

#[test]
fn migrate_refuses_to_write_over_its_input_without_in_place() {
    let original = catalog_text().replace("legacy-profile", "qwen40b");
    let work = Workspace::new(&original);
    let link = work.dir.join("link.toml");
    std::os::unix::fs::symlink(&work.catalog, &link).unwrap();
    let dotted = format!("{}/./catalog.toml", work.dir.path().display());

    for out in [
        work.catalog.display().to_string(),
        link.display().to_string(),
        dotted,
    ] {
        let outcome = work.migrate(&["--out", &out]);

        let line = error_line(&outcome);
        assert!(
            line.contains("is the catalog itself; add --in-place"),
            "{line}"
        );
        assert_eq!(Workspace::read(&work.catalog), original, "{out}");
    }
    assert!(!work.dir.join("catalog.toml.v1.bak").exists());
}

#[test]
fn in_place_writes_a_backup_first() {
    let original = catalog_text();
    let work = Workspace::new(&original);

    let outcome = work.migrate(&["--in-place", "--rename", RENAME]);

    assert!(outcome.success, "{}", outcome.stderr);
    let backup = work.dir.join("catalog.toml.v1.bak");
    assert_eq!(
        Workspace::read(&backup),
        original,
        "the backup is the v1 file, byte for byte"
    );
    assert_eq!(
        Workspace::read(&work.catalog),
        format!(
            "schema = 2\n\n{}",
            original.replace("legacy-profile", "qwen40b")
        )
    );
    assert!(
        outcome
            .stdout
            .contains(&format!("backup: {}\n", backup.display()))
    );
    // Naming the catalog as --out says the same.
    let again = Workspace::new(&original);
    let out = again.catalog.display().to_string();
    assert!(
        again
            .migrate(&["--in-place", "--out", &out, "--rename", RENAME])
            .success
    );
    assert!(again.dir.join("catalog.toml.v1.bak").exists());
}

#[test]
fn in_place_does_nothing_when_the_backup_is_there() {
    let original = catalog_text().replace("legacy-profile", "qwen40b");
    let work = Workspace::new(&original);
    work.dir.write("catalog.toml.v1.bak", "an older backup");

    let outcome = work.migrate(&["--in-place"]);

    let line = error_line(&outcome);
    assert!(
        line.contains("catalog.toml.v1.bak exists and is not a copy of this catalog; move it away"),
        "{line}"
    );
    assert_eq!(Workspace::read(&work.catalog), original);
    assert_eq!(
        Workspace::read(&work.dir.join("catalog.toml.v1.bak")),
        "an older backup"
    );
}

/// A run whose rewrite failed leaves the backup it made; the retry keeps it when it is a copy of
/// the catalog as it still is.
#[test]
fn in_place_after_a_failed_rewrite_reuses_the_identical_backup() {
    let original = catalog_text().replace("legacy-profile", "qwen40b");
    let work = Workspace::new(&original);
    let backup = work.dir.write("catalog.toml.v1.bak", &original);

    let outcome = work.migrate(&["--in-place"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert!(
        outcome.stdout.contains(&format!(
            "backup: {} (kept from an earlier run)\n",
            backup.display()
        )),
        "{}",
        outcome.stdout
    );
    assert_eq!(Workspace::read(&backup), original);
    assert!(Workspace::read(&work.catalog).starts_with("schema = 2\n\n"));
}

#[test]
fn a_v2_input_is_refused_as_already_migrated() {
    let work = Workspace::new(&format!(
        "schema = 2\n\n{}",
        catalog_text().replace("legacy-profile", "qwen40b")
    ));
    let out = work.out();

    let outcome = work.migrate(&["--out", out.to_str().unwrap()]);

    let line = error_line(&outcome);
    assert_eq!(
        line,
        "error: the catalog already has a `schema` key: only a v1 catalog, which has none, is migrated"
    );
    assert!(!out.exists());
}

#[test]
fn an_unknown_rename_key_is_refused() {
    let work = Workspace::new(&catalog_text());
    let out = work.out();

    let outcome = work.migrate(&["--out", out.to_str().unwrap(), "--rename", "name:a=b"]);

    assert_eq!(
        error_line(&outcome),
        "error: unknown rename key `name`; the keys are runtime_mode_profile"
    );
    assert!(!out.exists());
}

#[test]
fn an_existing_output_is_never_overwritten() {
    let work = Workspace::new(&catalog_text().replace("legacy-profile", "qwen40b"));
    let existing = work.dir.write("migrated/catalog.toml", "something else");

    let outcome = work.migrate(&["--out", existing.to_str().unwrap()]);

    let line = error_line(&outcome);
    assert!(
        line.ends_with("catalog.toml already exists; it is never overwritten"),
        "{line}"
    );
    assert_eq!(Workspace::read(&existing), "something else");
}

#[test]
fn the_overlay_is_copied_beside_the_output_and_its_source_is_never_touched() {
    let work = Workspace::new(&catalog_text().replace("legacy-profile", "qwen40b"));
    let overlay_text = "[settings]\nmodel_dir = \"/srv/models\"\n";
    let overlay = work.dir.write("machine.toml", overlay_text);
    let before = fs::metadata(&overlay).unwrap().modified().unwrap();
    let out = work.out();

    let outcome = work.migrate(&[
        "--out",
        out.to_str().unwrap(),
        "--overlay",
        overlay.to_str().unwrap(),
    ]);

    assert!(outcome.success, "{}", outcome.stderr);
    let copy = out.parent().unwrap().join("inference-brain.local.toml");
    assert_eq!(Workspace::read(&copy), overlay_text);
    assert_eq!(Workspace::read(&overlay), overlay_text);
    assert_eq!(fs::metadata(&overlay).unwrap().modified().unwrap(), before);
    assert!(
        outcome
            .stdout
            .contains(&format!("overlay copied: {}\n", copy.display()))
    );

    // A copy that would replace a file is refused before the catalog is written.
    let second = work.dir.join("second/catalog.toml");
    work.dir
        .write("second/inference-brain.local.toml", "older overlay");
    let outcome = work.migrate(&[
        "--out",
        second.to_str().unwrap(),
        "--overlay",
        overlay.to_str().unwrap(),
    ]);
    assert!(error_line(&outcome).contains("inference-brain.local.toml already exists"));
    assert!(
        !second.exists(),
        "the catalog is not written when the overlay copy is refused"
    );
    let missing = work.migrate(&[
        "--out",
        work.dir.join("third/catalog.toml").to_str().unwrap(),
        "--overlay",
        "/nonexistent/overlay.toml",
    ]);
    assert!(error_line(&missing).starts_with("error: read overlay /nonexistent/overlay.toml: "));
}

#[test]
fn the_files_line_endings_and_byte_order_mark_survive_and_a_mixed_file_is_refused() {
    let lf = catalog_text().replace("legacy-profile", "qwen40b");
    let crlf = lf.replace('\n', "\r\n");
    for (name, original, prefix) in [
        ("CRLF", crlf.clone(), "schema = 2\r\n\r\n"),
        (
            "BOM and CRLF",
            format!("\u{feff}{crlf}"),
            "\u{feff}schema = 2\r\n\r\n",
        ),
        ("BOM", format!("\u{feff}{lf}"), "\u{feff}schema = 2\n\n"),
    ] {
        let work = Workspace::new(&original);
        let out = work.out();

        let outcome = work.migrate(&["--out", out.to_str().unwrap()]);

        assert!(outcome.success, "{name}: {}", outcome.stderr);
        let body = original.strip_prefix('\u{feff}').unwrap_or(&original);
        assert_eq!(Workspace::read(&out), format!("{prefix}{body}"), "{name}");
    }

    let mixed = lf.replacen("# the catalog\n", "# the catalog\r\n", 1);
    let work = Workspace::new(&mixed);
    let out = work.out();
    let outcome = work.migrate(&["--out", out.to_str().unwrap()]);
    let line = error_line(&outcome);
    assert!(
        line.starts_with("error: the catalog would not come back byte for byte"),
        "{line}"
    );
    assert!(!out.exists());
    assert_eq!(Workspace::read(&work.catalog), mixed);
}

#[test]
fn the_arguments_are_checked_before_anything_is_read_or_written() {
    let work = Workspace::new(&catalog_text());
    let out = work.out().display().to_string();
    for (args, expected) in [
        (
            vec![],
            "error: migrate needs --out PATH, or --in-place to rewrite the catalog where it is",
        ),
        (
            vec!["--in-place", "--out", out.as_str()],
            "error: --in-place rewrites the catalog itself: drop --out, or name the catalog as --out",
        ),
        (
            vec!["--out", out.as_str(), "extra"],
            "error: unexpected argument to migrate: extra",
        ),
        (vec!["--out"], "error: option --out needs a value"),
        (
            vec!["--out", out.as_str(), "--rename", "runtime_mode_profile"],
            "error: expected --rename KEY:OLD=NEW, got `runtime_mode_profile`",
        ),
    ] {
        let outcome = work.migrate(&args);

        assert_eq!(error_line(&outcome), expected, "{args:?}");
    }
    assert!(!work.out().exists());
}

#[test]
fn no_old_spelling_exists_in_the_code() {
    // The privacy gate and the repository boundary read every file git would version, this test's
    // and the migration's included: a name that must not be in the code is not.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gate = Command::new("bash")
        .arg(root.join("scripts/privacy-gate.sh"))
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        gate.status.success(),
        "{}{}",
        String::from_utf8_lossy(&gate.stdout),
        String::from_utf8_lossy(&gate.stderr)
    );
    let boundary = Command::new("python3")
        .args(["-B", "-m", "unittest", "tests.test_repository_boundary"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        boundary.status.success(),
        "{}",
        String::from_utf8_lossy(&boundary.stderr)
    );
}
