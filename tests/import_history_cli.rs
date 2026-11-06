#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! `ib import-history`, run as the real binary on a synthetic catalog and history: the report, the
//! file it creates, and what it refuses. Every case runs in a temporary directory with a cleared
//! environment that names its own log directory and control socket; no model, daemon or keyring
//! is touched.

use std::fs;
use std::os::unix::fs::PermissionsExt;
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

/// A schema 1 catalog with two llama.cpp rows; the runtime and the weights are not there.
fn catalog(root: &Path) -> PathBuf {
    let mut text = format!(
        "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 18081\n\
         model_dir = \"{root}/models\"\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"{root}/runtime/server\"\n\n\
         [presets.balanced]\nargs = []\n\n",
        root = root.display()
    );
    for (key, context) in [("alpha", "4096"), ("beta", "8192")] {
        text.push_str(&format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\n\
             context = {context}\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"llama-cpp\"\n\
             backend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = [\"-c\", \"{context}\"]\n\n"
        ));
    }
    let path = root.join("catalog.toml");
    fs::write(&path, text).unwrap();
    path
}

fn profile(model: &str, id: char, label: &str, sessions: u64) -> String {
    format!(
        r#"{{"model":"{model}","profile_id":"{id}","label":"{label}","prompt_tokens":{p},"decode_tokens":{d},
        "prompt_seconds":{ps},"decode_seconds":{ds},"sessions":{sessions},"last_used_ms":{last},"peak_vram_mib":700,
        "electricity":{{"gpu":{{"energy_j":0.5,"output_tokens":10,"requests":1,"approximate_requests":0}},
        "system":{{"energy_j":0.75,"output_tokens":8,"requests":1,"approximate_requests":0}},
        "reported_output_tokens":12,"observed_requests":2}}}}"#,
        id = id.to_string().repeat(32),
        p = 100 * sessions,
        d = 50 * sessions,
        ps = 2 * sessions,
        ds = 4 * sessions,
        last = 1_000 + sessions,
    )
}

/// Two ids for alpha's launch, one for beta's, one of beta under another label, and a model the
/// catalog does not have.
fn history(root: &Path) -> PathBuf {
    let alpha = "llama-cpp · ctx 4096";
    let beta = "llama-cpp · ctx 8192";
    let profiles = [
        profile("alpha", '1', alpha, 1),
        profile("alpha", '2', alpha, 2),
        profile("beta", '3', beta, 3),
        profile("beta", '4', "engine · other", 4),
        profile("retired", '5', "engine · old", 5),
    ];
    let path = root.join("old-history.json");
    fs::write(
        &path,
        format!(
            r#"{{"schema_version":1,"saved_at_ms":1700000000000,"profiles":[{}]}}"#,
            profiles.join(",")
        ),
    )
    .unwrap();
    path
}

fn ib(root: &Path, args: &[&str]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("INFERENCE_BRAIN_LOG_DIR", root.join("state/logs"))
        .env("INFERENCE_BRAIN_SOCKET", root.join("run/control.sock"))
        .arg("--config")
        .arg(root.join("catalog.toml"))
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    Outcome {
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
        success: output.status.success(),
    }
}

fn destination(root: &Path) -> PathBuf {
    root.join("state/logs/telemetry/model-speeds.json")
}

#[test]
fn a_dry_run_prints_the_report_and_writes_nothing() {
    let temp = TempDir::new("import-cli-dry");
    catalog(temp.path());
    let source = history(temp.path());

    let run = ib(
        temp.path(),
        &["import-history", "--dry-run", source.to_str().unwrap()],
    );

    assert!(run.success, "{}", run.stderr);
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(lines[0], "rows merged: 2 (3 profiles folded)");
    assert_eq!(lines[1], "profiles kept under their own id: 2");
    assert_eq!(lines[2], "profiles: 5 -> 4");
    assert_eq!(lines[3], "sessions: 15 -> 15");
    assert!(
        lines.last().unwrap().starts_with("dry run: "),
        "{}",
        run.stdout
    );
    assert!(!temp.join("state").exists(), "nothing was made");
}

#[test]
fn the_import_creates_a_private_history_and_a_second_one_is_refused() {
    let temp = TempDir::new("import-cli-run");
    catalog(temp.path());
    let source = history(temp.path());
    let path = destination(temp.path());

    let run = ib(temp.path(), &["import-history", source.to_str().unwrap()]);

    assert!(run.success, "{}", run.stderr);
    assert!(
        run.stdout.contains(&format!("written: {}", path.display())),
        "{}",
        run.stdout
    );
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    let document: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(document["schema_version"], 1);
    assert_eq!(document["saved_at_ms"], 1_700_000_000_000_u64);
    assert_eq!(document["profiles"].as_array().unwrap().len(), 4);

    let again = ib(temp.path(), &["import-history", source.to_str().unwrap()]);
    assert!(!again.success);
    assert!(again.stdout.is_empty(), "{}", again.stdout);
    assert_eq!(
        again.stderr.trim_end(),
        format!(
            "error: {} already exists; it is never overwritten",
            path.display()
        )
    );
    let dry = ib(
        temp.path(),
        &["import-history", "--dry-run", source.to_str().unwrap()],
    );
    assert!(!dry.success, "a dry run makes the same checks");
}

#[test]
fn a_bad_command_line_or_source_is_refused_before_anything_is_written() {
    let temp = TempDir::new("import-cli-bad");
    catalog(temp.path());
    let source = history(temp.path());
    for (args, error) in [
        (
            vec!["import-history"],
            "import-history needs the schema 1 history file to read".to_owned(),
        ),
        (
            vec!["import-history", "--force", "x.json"],
            "unknown option to import-history: --force".to_owned(),
        ),
        (
            vec!["import-history", "missing.json"],
            "missing.json does not exist".to_owned(),
        ),
    ] {
        let run = ib(temp.path(), &args);
        assert!(!run.success, "{args:?}");
        assert_eq!(run.stderr.trim_end(), format!("error: {error}"), "{args:?}");
    }
    fs::write(
        &source,
        br#"{"schema_version":2,"saved_at_ms":1,"profiles":[]}"#,
    )
    .unwrap();
    let run = ib(temp.path(), &["import-history", source.to_str().unwrap()]);
    assert_eq!(
        run.stderr.trim_end(),
        "error: only a schema 1 speed history can be imported; this one is schema 2"
    );
    assert!(!temp.join("state").exists());
}
