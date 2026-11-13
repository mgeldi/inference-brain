#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! Which catalog `ib` reads when no `--config` names one, run as the real binary: the
//! `INFERENCE_BRAIN_CONFIG` variable, the catalog `app.toml` pins, the catalog a running daemon
//! names for a command that only reads, and how each says it was the one. Every run has a cleared
//! environment, a working directory that holds no catalog, a control socket of the test's own and
//! an `XDG_CONFIG_HOME` below the temporary directory, so nothing reads the person's real places.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

mod common;

use common::tempdir::TempDir;

/// What one run printed.
struct Outcome {
    stdout: String,
    stderr: String,
    success: bool,
}

/// A synthetic catalog the repository ships for its tests.
fn catalog() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/catalog.toml")
}

/// A run of `ib` in an empty directory: the socket and the config home are the test's own, and
/// `extra` adds the environment a case is about.
struct Run<'a> {
    dir: &'a TempDir,
    extra: Vec<(&'static str, PathBuf)>,
}

impl<'a> Run<'a> {
    fn new(dir: &'a TempDir) -> Self {
        Self {
            dir,
            extra: Vec::new(),
        }
    }

    fn with(mut self, name: &'static str, value: &Path) -> Self {
        self.extra.push((name, value.to_path_buf()));
        self
    }

    /// The socket a case without a daemon uses: nobody listens on it.
    fn socket(&self) -> PathBuf {
        self.extra
            .iter()
            .find(|(name, _)| *name == "INFERENCE_BRAIN_SOCKET")
            .map_or_else(|| self.dir.join("none.sock"), |(_, path)| path.clone())
    }

    fn ib(&self, args: &[&str]) -> Outcome {
        let work = self.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_CONFIG_HOME", self.dir.join("xdg"))
            .env("INFERENCE_BRAIN_SOCKET", self.socket())
            .args(args)
            .current_dir(&work);
        for (name, value) in &self.extra {
            command.env(name, value);
        }
        let output = command.output().unwrap();
        Outcome {
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
            success: output.status.success(),
        }
    }
}

/// An `app.toml` below the config home the runs use, with `text`.
fn app_toml(dir: &TempDir, text: &str) -> PathBuf {
    let file = dir.join("xdg/inference-brain/app.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

/// `config = "<catalog>"` as a line of an `app.toml`.
fn pins(catalog: &Path) -> String {
    format!("config = {:?}\n", catalog.display().to_string())
}

fn first_model(outcome: &Outcome) -> &str {
    outcome.stdout.split('\t').next().unwrap_or_default()
}

#[test]
fn the_variable_names_the_catalog_in_a_directory_that_has_none() {
    let dir = TempDir::new("catalog-lookup");

    let quiet = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &catalog())
        .ib(&["models"]);
    let verbose = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &catalog())
        .ib(&["--verbose", "models"]);

    assert!(quiet.success, "{}", quiet.stderr);
    assert_eq!(first_model(&quiet), "llama-test");
    assert_eq!(quiet.stderr, "", "a command says nothing unless asked");
    assert_eq!(first_model(&verbose), "llama-test");
    assert_eq!(
        verbose.stderr,
        format!(
            "note: catalog {} (from INFERENCE_BRAIN_CONFIG)\n",
            catalog().display()
        )
    );
}

#[test]
fn the_catalog_app_toml_pins_serves_every_command_that_reads_one() {
    let dir = TempDir::new("catalog-lookup");
    let app = app_toml(&dir, &pins(&catalog()));

    for command in ["models", "print-env", "health"] {
        let outcome = Run::new(&dir).ib(&["--verbose", command]);

        assert!(outcome.success, "{command}: {}", outcome.stderr);
        assert_eq!(
            outcome.stderr,
            format!(
                "note: catalog {} (from app.toml {})\n",
                catalog().display(),
                app.display()
            ),
            "{command}"
        );
    }
    let env = Run::new(&dir).ib(&["print-env"]);
    assert!(
        env.stdout
            .lines()
            .any(|line| line == format!("CONFIG={}", catalog().display())),
        "{}",
        env.stdout
    );
}

#[test]
fn the_option_beats_the_variable_and_the_variable_beats_the_pin() {
    let dir = TempDir::new("catalog-lookup");
    app_toml(&dir, &pins(Path::new("/nowhere/pinned.toml")));
    let other = dir.join("variable.toml");
    std::fs::copy(catalog(), &other).unwrap();

    let by_option = Run::new(&dir).with("INFERENCE_BRAIN_CONFIG", &other).ib(&[
        "--config",
        catalog().to_str().unwrap(),
        "--verbose",
        "print-env",
    ]);
    let by_variable = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &other)
        .ib(&["--verbose", "print-env"]);

    assert!(by_option.success, "{}", by_option.stderr);
    assert!(
        by_option
            .stdout
            .contains(&format!("CONFIG={}\n", catalog().display()))
    );
    assert!(
        by_option.stderr.contains("(from --config)"),
        "{}",
        by_option.stderr
    );
    assert!(by_variable.success, "{}", by_variable.stderr);
    assert!(
        by_variable
            .stdout
            .contains(&format!("CONFIG={}\n", other.display()))
    );
    assert!(
        by_variable.stderr.contains("(from INFERENCE_BRAIN_CONFIG)"),
        "{}",
        by_variable.stderr
    );
}

#[test]
fn a_pin_that_cannot_be_used_is_passed_over_and_said_so() {
    let dir = TempDir::new("catalog-lookup");
    let gone = dir.join("gone.toml");
    let app = app_toml(&dir, &pins(&gone));

    let outcome = Run::new(&dir).ib(&["--verbose", "models"]);

    assert!(!outcome.success);
    assert!(
        outcome.stderr.contains(&format!(
            "note: app.toml {} pins {}, which is not there\n",
            app.display(),
            gone.display()
        )),
        "{}",
        outcome.stderr
    );
    assert!(outcome.stderr.contains("(from the working directory)"));
}

/// A daemon that answers `GET /status` with a catalog path for as long as the test process lives,
/// and counts the connections it was asked on.
fn fake_daemon(dir: &TempDir, catalog_path: &Path) -> (PathBuf, Arc<AtomicUsize>) {
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let body = format!(
        r#"{{"configuration":{{"catalog_path":{:?}}}}}"#,
        catalog_path.display().to_string()
    );
    // ends with the test process, or when the listener's socket is removed with the directory
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut request = String::new();
            let _ = stream.read_to_string(&mut request); // best effort: a client that went away
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ); // best effort: as above
        }
    });
    (socket, asked)
}

#[test]
fn a_command_that_reads_takes_the_catalog_of_the_running_daemon() {
    let dir = TempDir::new("catalog-lookup");
    let (socket, asked) = fake_daemon(&dir, &catalog());

    let outcome = Run::new(&dir)
        .with("INFERENCE_BRAIN_SOCKET", &socket)
        .ib(&["--verbose", "models"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "one question: which catalog"
    );
    assert_eq!(first_model(&outcome), "llama-test");
    assert_eq!(
        outcome.stderr,
        format!(
            "note: catalog {} (from the running daemon on {})\n",
            catalog().display(),
            socket.display()
        )
    );
}

#[test]
fn a_command_that_starts_something_never_takes_its_catalog_from_the_daemon() {
    let dir = TempDir::new("catalog-lookup");
    let (socket, asked) = fake_daemon(&dir, &catalog());

    for command in [vec!["launch", "llama-test"], vec!["daemon"]] {
        let outcome = Run::new(&dir)
            .with("INFERENCE_BRAIN_SOCKET", &socket)
            .ib(&command);

        assert!(!outcome.success, "{command:?}");
        assert!(
            outcome.stderr.contains("no catalog found"),
            "{command:?}: {}",
            outcome.stderr
        );
    }
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "neither command asked the daemon which catalog to read"
    );
}

#[test]
fn doctor_says_which_lookup_found_the_catalog_and_stays_quiet_for_the_option() {
    let dir = TempDir::new("catalog-lookup");

    let by_variable = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &catalog())
        .ib(&["doctor"]);
    let by_option = Run::new(&dir).ib(&["--config", catalog().to_str().unwrap(), "doctor"]);

    let note = |outcome: &Outcome| {
        outcome
            .stderr
            .lines()
            .filter(|line| line.starts_with("note: catalog "))
            .count()
    };
    assert_eq!(note(&by_variable), 1, "{}", by_variable.stderr);
    assert_eq!(note(&by_option), 0, "{}", by_option.stderr);
}

#[test]
fn nothing_anywhere_fails_and_says_how_to_name_a_catalog() {
    let dir = TempDir::new("catalog-lookup");

    let outcome = Run::new(&dir).ib(&["models"]);

    assert!(!outcome.success);
    assert!(
        outcome.stderr.contains("no catalog found")
            && outcome.stderr.contains("INFERENCE_BRAIN_CONFIG")
            && outcome.stderr.contains("--config"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn verbose_after_the_command_belongs_to_the_command() {
    let dir = TempDir::new("catalog-lookup");

    // `dry-run` hands what follows the model to the server; a command that takes no argument
    // refuses one (WIN-204), so `models --verbose` is no longer the case to read this on.
    let outcome = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &catalog())
        .ib(&["dry-run", "llama-test", "--verbose"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr, "",
        "only a leading --verbose is the option of `ib`"
    );
    assert!(
        outcome.stdout.contains("--verbose"),
        "the word went to the server: {}",
        outcome.stdout
    );
}

#[test]
fn an_argument_a_command_does_not_take_is_refused() {
    let dir = TempDir::new("catalog-lookup");

    let outcome = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &catalog())
        .ib(&["models", "--verbose"]);

    assert!(!outcome.success, "WIN-204: refused, not ignored");
    assert!(
        outcome
            .stderr
            .contains("ib models takes no argument, and `--verbose` was given; usage: ib models"),
        "{}",
        outcome.stderr
    );
}

/// A v1 catalog, the kind `ib migrate` rewrites: one model, no `schema` key.
const V1_CATALOG: &str = "[settings]\ndefault_model = \"first\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/llama-server\"\n\n[presets.balanced]\nargs = []\n\n[[models]]\nkey = \"first\"\nfile = \"first.gguf\"\nalias = \"first\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n";

/// The files in `dir` whose name ends in `suffix`.
fn files_ending(dir: &Path, suffix: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(suffix))
        .collect();
    found.sort();
    found
}

/// The setup of the review's reproduction: a folder with a catalog of its own and, elsewhere, the
/// catalog the desktop pinned in its `app.toml`, both v1 catalogs. Returns the folder's catalog and
/// the pinned one.
fn folder_with_a_catalog_and_a_pin(dir: &TempDir) -> (PathBuf, PathBuf) {
    let own = dir.join("work/inference-brain.models.toml");
    let pinned = dir.join("desktop/inference-brain.models.toml");
    for file in [&own, &pinned] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, V1_CATALOG).unwrap();
    }
    app_toml(dir, &pins(&pinned));
    (own, pinned)
}

#[test]
fn migrate_in_place_rewrites_the_catalog_of_the_folder_and_never_the_pinned_one() {
    let dir = TempDir::new("catalog-lookup");
    let (own, pinned) = folder_with_a_catalog_and_a_pin(&dir);

    let outcome = Run::new(&dir).ib(&["migrate", "--in-place"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert!(
        std::fs::read_to_string(&own)
            .unwrap()
            .starts_with("schema = 2\n"),
        "the catalog of the folder is the one rewritten"
    );
    assert_eq!(
        std::fs::read_to_string(&pinned).unwrap(),
        V1_CATALOG,
        "the catalog the desktop pinned is untouched"
    );
    assert_eq!(
        files_ending(pinned.parent().unwrap(), ".v1.bak"),
        [] as [&str; 0]
    );
    assert_eq!(files_ending(own.parent().unwrap(), ".v1.bak").len(), 1);
    assert_eq!(
        outcome.stderr,
        format!(
            "note: catalog {} (from the working directory)\n",
            own.display()
        ),
        "a write names the catalog before it happens"
    );
}

#[test]
fn a_write_that_resolved_from_the_pin_says_so_before_it_writes() {
    let dir = TempDir::new("catalog-lookup");
    let pinned = dir.join("desktop/inference-brain.models.toml");
    std::fs::create_dir_all(pinned.parent().unwrap()).unwrap();
    std::fs::write(&pinned, V1_CATALOG).unwrap();
    let app = app_toml(&dir, &pins(&pinned));

    let outcome = Run::new(&dir).ib(&["migrate", "--in-place"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert!(
        std::fs::read_to_string(&pinned)
            .unwrap()
            .starts_with("schema = 2\n")
    );
    assert!(
        outcome.stderr.starts_with(&format!(
            "note: catalog {} (from app.toml {})\n",
            pinned.display(),
            app.display()
        )),
        "the line comes first and names the pin: {}",
        outcome.stderr
    );
}

#[test]
fn a_write_that_resolved_from_the_variable_says_so_and_a_typed_path_needs_no_line() {
    let dir = TempDir::new("catalog-lookup");
    let chosen = dir.join("chosen.toml");
    std::fs::write(&chosen, V1_CATALOG).unwrap();
    let typed = dir.join("typed.toml");
    std::fs::write(&typed, V1_CATALOG).unwrap();

    let by_variable = Run::new(&dir)
        .with("INFERENCE_BRAIN_CONFIG", &chosen)
        .ib(&["migrate", "--in-place"]);
    let by_option =
        Run::new(&dir).ib(&["--config", typed.to_str().unwrap(), "migrate", "--in-place"]);

    assert!(by_variable.success && by_option.success);
    assert_eq!(
        by_variable.stderr,
        format!(
            "note: catalog {} (from INFERENCE_BRAIN_CONFIG)\n",
            chosen.display()
        )
    );
    assert_eq!(by_option.stderr, "", "the person typed the path");
}

#[test]
fn a_command_that_reads_prefers_the_catalog_of_the_folder_to_the_pin() {
    let dir = TempDir::new("catalog-lookup");
    let (own, _pinned) = folder_with_a_catalog_and_a_pin(&dir);
    std::fs::copy(catalog(), &own).unwrap();

    let outcome = Run::new(&dir).ib(&["--verbose", "print-env"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert!(
        outcome
            .stdout
            .contains(&format!("CONFIG={}\n", own.display())),
        "{}",
        outcome.stdout
    );
    assert_eq!(
        outcome.stderr,
        format!(
            "note: catalog {} (from the working directory)\n",
            own.display()
        )
    );
}
