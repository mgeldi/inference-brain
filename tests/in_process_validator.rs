//! The product service checks a catalog in process; what it reports is what the `ib doctor`
//! binary prints for the same file. The unit test beside the validator pins the wiring; this one
//! runs the real binary, so it also covers how `ib doctor` prints.
//!
//! Both halves read the user's configuration directory, so each test runs in a re-executed copy
//! of this binary with a fresh home and a configuration directory of its own: the developer's own
//! user catalog never decides whether these pass. The copy also names its socket and log
//! directory (the in-process doctor resolves them, and a test process is refused the person's
//! own), while the `ib` it starts reads the same values from the environment it inherits. (A test
//! cannot set its own environment in edition 2024; `Command` hands the child one.)
#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
use inference_brain::product::{CatalogValidator, InProcessValidator};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

mod common;

use common::tempdir::TempDir;

/// A catalog whose default model has weights and a runnable backend, and whose optional model
/// has no weights; the backend's program is `program`, so a user catalog that replaces it shows
/// in the doctor's report.
fn write_catalog_with(dir: &TempDir, program: &Path) -> PathBuf {
    fs::write(dir.join("primary.gguf"), b"weights").unwrap();
    fs::write(dir.join("safe.gguf"), b"weights").unwrap();
    let mut text = format!(
        r#"
[settings]
default_model = "primary"
fallback_model = "safe"
default_preset = "balanced"
default_port = 18081
model_dir = {dir:?}

[backends.llama-cpp]
kind = "llama-cpp"
program = {program:?}
"#,
        dir = dir.path().display(),
        program = program.display()
    );
    for key in ["primary", "safe", "optional"] {
        text.push_str(&format!(
            r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#
        ));
    }
    dir.write("catalog.toml", text)
}

/// The catalog of the comparison tests: a backend the `ib` the test starts can see.
fn write_catalog(dir: &TempDir) -> PathBuf {
    write_catalog_with(dir, Path::new("/bin/true"))
}

/// Set in the re-executed copy that does the work; without it the isolated tests do nothing.
const ISOLATED: &str = "INFERENCE_BRAIN_ISOLATED_CONFIG_FIXTURE";

/// The environment a re-executed copy takes: a fresh home, a configuration directory of its own,
/// and the daemon places the in-process doctor resolves, named so a test process gets none of
/// the person's own.
fn child_environment(scratch: &TempDir, config_home: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .env(ISOLATED, "1")
        .env("HOME", scratch.join("home"))
        .env("XDG_CONFIG_HOME", config_home)
        .env("INFERENCE_BRAIN_SOCKET", scratch.join("control.sock"))
        .env("INFERENCE_BRAIN_LOG_DIR", scratch.join("logs"))
        .env_remove("APPDATA");
    command
}

/// Runs the ignored test `name` of this binary in a child with a configuration directory that
/// does not exist, so neither the library in that process nor the `ib` it starts finds a user
/// catalog.
fn run_isolated(name: &str) {
    let scratch = TempDir::new("in-process-isolation");
    let output = child_environment(&scratch, &scratch.join("absent-config-home"))
        .args(["--ignored", "--exact", name, "--nocapture"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Runs the ignored test `name` of this binary in a child with no daemon place named: the
/// in-process doctor there must refuse the person's own, and the parent reads the refusal from
/// the child's failure.
fn run_refused(name: &str, what: &str) {
    let scratch = TempDir::new("in-process-refusal");
    let output = child_environment(&scratch, &scratch.join("absent-config-home"))
        .args(["--ignored", "--exact", name, "--nocapture"])
        .env_remove("INFERENCE_BRAIN_SOCKET")
        .env_remove("INFERENCE_BRAIN_LOG_DIR")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "the refusal of the person's own {what} did not stop the child:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("a test reached the person's real {what}")),
        "{stderr}"
    );
}

/// `ib --config catalog doctor args...`: trimmed stdout on success, trimmed stderr on failure.
fn ib_doctor(catalog: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .arg("--config")
        .arg(catalog)
        .arg("doctor")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if output.status.success() {
        Ok(text(&output.stdout))
    } else {
        Err(text(&output.stderr))
    }
}

#[test]
fn in_process_validator_reports_what_ib_doctor_prints() {
    run_isolated("isolated_in_process_validator_reports_what_ib_doctor_prints");
}

#[test]
fn in_process_validator_rejects_a_broken_catalog_like_ib_doctor() {
    run_isolated("isolated_in_process_validator_rejects_a_broken_catalog_like_ib_doctor");
}

#[test]
fn in_process_validator_is_refused_the_persons_own_socket() {
    run_refused(
        "isolated_in_process_validator_is_refused_the_persons_own_socket",
        "control socket",
    );
}

#[test]
fn in_process_validator_reads_no_user_catalog_of_the_person() {
    run_user_catalog_isolation();
}
/// The re-executed copy of the user-catalog isolation: its configuration directory names a user
/// catalog that replaces the backend's program. The `ib` the test starts reads it (a program is
/// a program), and the in-process validator must not: it is a test process, and a test process
/// resolves the user catalog from a directory that does not exist, never from the process's own
/// configuration directory.
fn run_user_catalog_isolation() {
    let scratch = TempDir::new("in-process-user-catalog");
    let config_home = scratch.join("config-home");
    let user_catalog = config_home.join("inference-brain").join("catalog.toml");
    fs::create_dir_all(user_catalog.parent().unwrap()).unwrap();
    let user_engine = scratch.join("user-engine");
    fs::write(&user_engine, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&user_engine, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        &user_catalog,
        format!(
            "[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = {:?}\n",
            user_engine.display()
        ),
    )
    .unwrap();

    let name = "isolated_in_process_validator_reads_no_user_catalog_of_the_person";
    let output = child_environment(&scratch, &config_home)
        .args(["--ignored", "--exact", name, "--nocapture"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "runs inside run_isolated, with a home and a configuration directory of its own"]
fn isolated_in_process_validator_reports_what_ib_doctor_prints() {
    if std::env::var_os(ISOLATED).is_none() {
        return;
    }
    let dir = TempDir::new("in-process-doctor");
    let catalog = write_catalog(&dir);
    // The daemon of this process: the child names its places in the environment, so the
    // resolution is of the test's own, and it matches what the `ib` it starts resolves.
    let validator = InProcessValidator::for_this_process();

    assert_eq!(
        validator
            .preflight(&catalog, None, false)
            .map_err(|e| e.to_string()),
        ib_doctor(&catalog, &["--inventory"])
    );
    assert_eq!(
        validator
            .preflight(&catalog, Some("primary"), false)
            .map_err(|e| e.to_string()),
        ib_doctor(&catalog, &["--inventory", "primary"])
    );
    assert_eq!(
        validator
            .preflight(&catalog, Some("primary"), true)
            .map_err(|e| e.to_string()),
        ib_doctor(&catalog, &["--strict", "primary"])
    );
    let strict = validator
        .preflight(&catalog, None, true)
        .map_err(|e| e.to_string());
    assert_eq!(strict, ib_doctor(&catalog, &["--strict"]));
    assert!(
        strict
            .as_ref()
            .is_err_and(|error| error.starts_with("error: doctor validation failed: optional:")),
        "the model without weights fails the strict check: {strict:?}"
    );
    assert!(validator.validate(&catalog).is_ok());
}

#[test]
#[ignore = "runs inside run_isolated, with a home and a configuration directory of its own"]
fn isolated_in_process_validator_rejects_a_broken_catalog_like_ib_doctor() {
    if std::env::var_os(ISOLATED).is_none() {
        return;
    }
    let dir = TempDir::new("in-process-doctor-broken");
    let broken = dir.write("broken.toml", "[settings\n");

    let reported = ib_doctor(&broken, &["--inventory"]).unwrap_err();
    assert!(reported.starts_with("error: parse "));
    assert_eq!(
        InProcessValidator::for_this_process()
            .validate(&broken)
            .unwrap_err()
            .to_string(),
        reported
    );
}

#[test]
#[ignore = "runs inside run_refused, with no daemon place named"]
fn isolated_in_process_validator_is_refused_the_persons_own_socket() {
    if std::env::var_os(ISOLATED).is_none() {
        return;
    }
    // The validator resolves the daemon of this process at its construction — the default
    // socket is the live daemon's own — and a test process with no value of its own is
    // refused it, so this line never returns.
    let _ = InProcessValidator::for_this_process();
}

#[test]
#[ignore = "runs inside run_user_catalog_isolation, with a user catalog the in-process load must not see"]
fn isolated_in_process_validator_reads_no_user_catalog_of_the_person() {
    if std::env::var_os(ISOLATED).is_none() {
        return;
    }
    let dir = TempDir::new("in-process-user-catalog-catalog");
    let shared_engine = dir.join("shared-engine");
    fs::write(&shared_engine, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&shared_engine, fs::Permissions::from_mode(0o755)).unwrap();
    let catalog = write_catalog_with(&dir, &shared_engine);

    let reported = InProcessValidator::for_this_process()
        .preflight(&catalog, None, false)
        .map_err(|e| e.to_string());
    assert!(
        reported
            .as_ref()
            .is_ok_and(|text| text.contains(&format!("program={}", shared_engine.display()))),
        "the in-process report must keep the shared backend the test named: {reported:?}"
    );
    assert!(
        reported
            .as_ref()
            .is_ok_and(|text| !text.contains("user-engine")),
        "the in-process report must not see the person's own user catalog: {reported:?}"
    );
    // The `ib` the test starts is a program, not a test: it reads the user catalog and reports
    // the program it replaces.
    let printed = ib_doctor(&catalog, &["--inventory"]).unwrap();
    assert!(
        printed.contains("user-engine"),
        "the doctor binary sees the user catalog: {printed}"
    );
}
