//! Installing a Python engine from its lock (`python_env`): the interpreter is asked which Python
//! it is before anything is made, the tools' output is kept in the job's log, and a failure is
//! read back from that log into the cause the error and the job's `error_code` carry. A bash
//! script stands in for the interpreter, so nothing here touches the network or runs pip.

use super::{ArchiveError, InstallFault, PythonStep, install};
use crate::product::ProductError;
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::recipes::python_lock;
use crate::product::types::{InstallPlan, InstallSource, JobStatus, ProductPlatform};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::{Path, PathBuf};

/// A stand-in interpreter that says it is Python `version`; `-m venv DIR` makes `DIR/bin/python` a
/// copy of it; `pip_body` is what `-m pip` does; any other `-c` succeeds. The calls are appended to
/// `calls.log` beside it.
fn fake_python(tmp: &TempDir, version: &str, pip_body: &str) -> PathBuf {
    let script = format!(
        r#"#!/usr/bin/env bash
echo "$*" >> {log}
[ "$1" = "-I" ] && shift
if [ "$1" = "-m" ] && [ "$2" = "venv" ]; then
  mkdir -p "$3/bin" && cp "$0" "$3/bin/python"
elif [ "$1" = "-m" ] && [ "$2" = "pip" ]; then
  {pip_body}
elif [ "$1" = "-c" ] && [[ "$2" == *version_info* ]]; then
  echo {version}
fi
"#,
        log = tmp.join("calls.log").display()
    );
    let python = tmp.join("host-python");
    write_fake_server(&python, &script);
    python
}

fn plan(python: &Path) -> InstallPlan {
    InstallPlan {
        id: "vllm".into(),
        backend: "vllm".into(),
        label: "vLLM 0.34.0 (isolated Python environment)".into(),
        version: "0.34.0".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::PythonEnvironment {
            python: python.to_owned(),
            packages: vec!["vllm==0.34.0".into()],
            executable: PathBuf::from("bin/python"),
            lock: python_lock::for_engine("vllm").unwrap().reference(),
        },
        validation_args: vec!["-c".into(), "import vllm".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

fn job(tmp: &TempDir) -> (JobStore, JobHandle) {
    let store = JobStore::default();
    let job = store.create("install", tmp.join("logs/jobs/install.log"));
    (store, job)
}

fn calls(tmp: &TempDir) -> Vec<String> {
    std::fs::read_to_string(tmp.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn log_of(tmp: &TempDir) -> String {
    std::fs::read_to_string(tmp.join("logs/jobs/install.log")).unwrap_or_default()
}

#[test]
fn a_python_the_engine_has_no_wheels_for_is_refused_before_anything_is_made() {
    let tmp = TempDir::new("python-env-version");
    let python = fake_python(&tmp, "3.15", "exit 0");
    let (_store, job) = job(&tmp);

    let error = install(&plan(&python), &tmp.join("stage"), &job).unwrap_err();

    assert_eq!(
        error.to_string(),
        "Python 3.15 cannot run this engine; it needs Python 3.11 to 3.14"
    );
    assert_eq!(error.fault_code(), Some("python_unsupported"));
    assert_eq!(
        calls(&tmp).len(),
        1,
        "only the version was asked: {:?}",
        calls(&tmp)
    );
    assert!(!tmp.join("stage/bin").exists(), "no environment was made");
}

#[test]
fn what_the_tools_write_lands_in_the_job_log_after_the_installers_own_lines() {
    let tmp = TempDir::new("python-env-log");
    let python = fake_python(&tmp, "3.12", "echo collecting torch; echo a warning >&2");
    let (_store, job) = job(&tmp);

    install(&plan(&python), &tmp.join("stage"), &job).unwrap();

    let log = log_of(&tmp);
    let lines: Vec<&str> = log.lines().collect();
    assert!(
        lines[0].starts_with("== vLLM 0.34.0 (isolated Python environment) from vllm-0.34.0-"),
        "{log}"
    );
    assert!(log.contains("== interpreter: Python 3.12"), "{log}");
    assert!(log.contains("== installing "), "{log}");
    assert!(log.contains("collecting torch"), "{log}");
    assert!(log.contains("a warning"), "stderr is kept too: {log}");
    assert!(log.contains("== checking the engine"), "{log}");
}

#[test]
fn a_second_install_starts_its_log_afresh() {
    let tmp = TempDir::new("python-env-log-fresh");
    let python = fake_python(&tmp, "3.12", "echo first-run-text");
    let (_store, job) = job(&tmp);
    install(&plan(&python), &tmp.join("stage-1"), &job).unwrap();
    assert!(log_of(&tmp).contains("first-run-text"));

    let python = fake_python(&tmp, "3.12", "echo second-run-text");
    install(&plan(&python), &tmp.join("stage-2"), &job).unwrap();

    let log = log_of(&tmp);
    assert!(
        log.contains("second-run-text") && !log.contains("first-run-text"),
        "{log}"
    );
}

/// What pip prints when it fails, the exit status it ends with, and the cause the install names.
const FAILURES: &[(&str, &str, &str, InstallFault)] = &[
    (
        "ERROR: Could not find a version that satisfies the requirement torch==2.13.0 (from versions: none)\nERROR: No matching distribution found for torch==2.13.0",
        "package_not_found",
        "Installing the packages failed: this version was not found in the package index",
        InstallFault::PackageNotFound,
    ),
    (
        "WARNING: Retrying (Retry(total=4)) after connection broken by NewConnectionError\nERROR: No matching distribution found for torch==2.13.0",
        "download_interrupted",
        "Installing the packages failed: the download was interrupted",
        InstallFault::DownloadInterrupted,
    ),
    (
        "ERROR: Could not install packages due to an OSError: [Errno 28] No space left on device",
        "disk_full",
        "Installing the packages failed: there is not enough disk space",
        InstallFault::DiskFull,
    ),
    (
        "ERROR: THESE PACKAGES DO NOT MATCH THE HASHES FROM THE REQUIREMENTS FILE.",
        "checksum_mismatch",
        "Installing the packages failed: a downloaded file did not match its checksum, so it was not used",
        InstallFault::ChecksumMismatch,
    ),
];

#[test]
fn the_cause_of_a_failed_package_install_is_read_from_the_log() {
    for (output, code, words, fault) in FAILURES {
        let tmp = TempDir::new("python-env-fault");
        let python = fake_python(&tmp, "3.12", &format!("echo '{output}' >&2; exit 1"));
        let (_store, job) = job(&tmp);

        let error = install(&plan(&python), &tmp.join("stage"), &job).unwrap_err();

        assert_eq!(error.to_string(), *words);
        assert_eq!(error.fault_code(), Some(*code));
        assert!(
            matches!(
                error,
                ArchiveError::PythonStep { step: PythonStep::Packages, fault: found } if found == *fault
            ),
            "{error:?}"
        );
        assert!(!words.contains('/') && !words.contains("status"), "{words}");
        assert!(
            log_of(&tmp).contains(output.lines().next().unwrap()),
            "the log keeps pip's text"
        );
        assert!(log_of(&tmp).contains("== failed: "));
    }
}

#[test]
fn a_failed_install_hands_the_window_the_code_in_the_jobs_result() {
    let tmp = TempDir::new("python-env-result");
    let python = fake_python(&tmp, "3.12", "echo 'No space left on device' >&2; exit 1");
    let (store, job) = job(&tmp);
    let error = install(&plan(&python), &tmp.join("stage"), &job).unwrap_err();

    job.fail(&ProductError::from(error));

    let snapshot = store.snapshots().remove(0);
    assert_eq!(snapshot.status, JobStatus::Failed);
    assert_eq!(
        snapshot.result,
        Some(serde_json::json!({"error_code": "disk_full"}))
    );
    assert_eq!(
        snapshot.error.as_deref(),
        Some("Installing the packages failed: there is not enough disk space")
    );
    assert_eq!(snapshot.log_path, tmp.join("logs/jobs/install.log"));
}

#[test]
fn a_plan_whose_lock_this_release_does_not_have_is_refused_before_a_process_starts() {
    let tmp = TempDir::new("python-env-lock");
    let python = fake_python(&tmp, "3.12", "exit 0");
    let (_store, job) = job(&tmp);
    for (id, sha256) in [
        ("vllm-0.1.0-linux-x86_64".to_owned(), "0".repeat(64)),
        (
            python_lock::for_engine("vllm").unwrap().id(),
            "0".repeat(64),
        ),
    ] {
        let mut plan = plan(&python);
        plan.source = InstallSource::PythonEnvironment {
            python: python.clone(),
            packages: vec!["vllm==0.34.0".into()],
            executable: PathBuf::from("bin/python"),
            lock: crate::product::types::PythonLockRef {
                id: id.clone(),
                sha256,
            },
        };

        let error = install(&plan, &tmp.join("stage"), &job).unwrap_err();

        assert!(
            matches!(error, ArchiveError::LockUnknown { .. }),
            "{id}: {error}"
        );
    }
    assert!(calls(&tmp).is_empty(), "nothing ran: {:?}", calls(&tmp));
}

#[test]
fn an_import_check_that_fails_is_the_engine_failing_its_check_not_the_installer() {
    let tmp = TempDir::new("python-env-check");
    let python = tmp.join("host-python");
    write_fake_server(
        &python,
        r#"#!/usr/bin/env bash
[ "$1" = "-I" ] && shift
if [ "$1" = "-m" ] && [ "$2" = "venv" ]; then
  mkdir -p "$3/bin" && cp "$0" "$3/bin/python"
elif [ "$1" = "-c" ] && [[ "$2" == *version_info* ]]; then
  echo 3.13
elif [ "$1" = "-c" ]; then
  echo "ImportError: libcudart.so.13: cannot open shared object file" >&2; exit 1
fi
"#,
    );
    let (_store, job) = job(&tmp);

    let error = install(&plan(&python), &tmp.join("stage"), &job).unwrap_err();

    assert_eq!(
        error.to_string(),
        "Checking the installed engine failed: the engine did not pass its start-up check"
    );
    assert_eq!(error.fault_code(), Some("check_failed"));
    assert!(log_of(&tmp).contains("libcudart.so.13"), "{}", log_of(&tmp));
}

#[test]
fn a_python_the_engine_cannot_run_hands_the_window_what_it_found_and_what_it_needs() {
    let tmp = TempDir::new("python-env-version-result");
    let python = fake_python(&tmp, "3.15", "exit 0");
    let (store, job) = job(&tmp);
    let error = install(&plan(&python), &tmp.join("stage"), &job).unwrap_err();

    job.fail(&ProductError::from(error));

    assert_eq!(
        store.snapshots().remove(0).result,
        Some(serde_json::json!({
            "error_code": "python_unsupported",
            "found": "3.15",
            "wanted": "3.11 to 3.14"
        }))
    );
}

/// A pip that writes a console script the way pip's script maker does: the first line names the
/// interpreter it ran under (the staged one), as `#!<path>`, or, for a path of more than 127 bytes,
/// as the `/bin/sh` form with the path bare (it has no space).
const PIP_WRITES_A_SCRIPT: &str = r##"p="$0"; d="$(dirname "$p")"
if [ "${#p}" -gt 120 ]; then
  printf "#!/bin/sh\n'''exec' %s \"\$0\" \"\$@\"\n' '''\n# -*- coding: utf-8 -*-\necho from-the-script\n" "$p" > "$d/vllm"
else
  printf '#!%s\n# -*- coding: utf-8 -*-\necho from-the-script\n' "$p" > "$d/vllm"
fi
chmod +x "$d/vllm""##;

fn vllm_plan(python: &Path) -> InstallPlan {
    let mut plan = plan(python);
    plan.source = InstallSource::PythonEnvironment {
        python: python.to_owned(),
        packages: vec!["vllm==0.34.0".into()],
        executable: PathBuf::from("bin/vllm"),
        lock: python_lock::for_engine("vllm").unwrap().reference(),
    };
    plan
}

/// Installs with a pip that writes `bin/vllm` for the staged interpreter, moves the environment to
/// `runtimes/...` and starts the script there. The staging folder is `staging/<folder>` below the
/// test's directory.
fn a_script_starts_after_the_move(label: &str, folder: &str) {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new(label);
    let python = fake_python(&tmp, "3.12", PIP_WRITES_A_SCRIPT);
    let (_store, job) = job(&tmp);
    let stage = tmp.join("staging").join(folder);

    install(&vllm_plan(&python), &stage, &job).unwrap();

    let script = std::fs::read_to_string(stage.join("bin/vllm")).unwrap();
    assert!(script.starts_with("#!/bin/sh\n'''exec' "), "{script}");
    assert!(
        !script.contains("staging") && !script.contains("a-long-folder"),
        "no path of the stage is left: {script}"
    );
    assert_eq!(script.lines().count(), 5, "{script}");
    assert!(
        script.ends_with("# -*- coding: utf-8 -*-\necho from-the-script\n"),
        "{script}"
    );
    let mode = std::fs::metadata(stage.join("bin/vllm"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111, "the script is still executable");
    assert!(
        log_of(&tmp).contains("== 1 scripts start the python beside them"),
        "{}",
        log_of(&tmp)
    );

    // The move: the staging folder is gone, the environment is where it is kept.
    let kept = tmp.join("runtimes/vllm/0.34.0");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::rename(&stage, &kept).unwrap();
    let mut command = std::process::Command::new(kept.join("bin/vllm"));
    command
        .args(["serve", "--help"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let output = crate::platform::process::spawn_owned(&mut command)
        .unwrap()
        .output_within(&[], crate::testkit::PATIENCE)
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The `python` beside the script ran it, with the script as its first argument.
    let last = calls(&tmp).pop().unwrap();
    assert_eq!(
        last,
        format!("{} serve --help", kept.join("bin/vllm").display())
    );
}

#[test]
fn a_console_script_still_starts_after_the_environment_is_moved_into_place() {
    a_script_starts_after_the_move("python-env-relocate", "vllm-0.34.0-job");
}

#[test]
fn a_script_pip_wrote_in_its_long_path_form_still_starts_after_the_move() {
    // A staging folder under a long data root: pip's `/bin/sh` form, with the interpreter bare.
    let folder = format!("{}vllm-0.34.0-job", "a-long-folder/".repeat(10));
    a_script_starts_after_the_move("python-env-relocate-long", &folder);
}

#[test]
fn an_environment_without_the_program_the_plan_names_is_refused() {
    let tmp = TempDir::new("python-env-no-program");
    let python = fake_python(&tmp, "3.12", "exit 0");
    let (_store, job) = job(&tmp);

    let error = install(&vllm_plan(&python), &tmp.join("stage"), &job).unwrap_err();

    assert!(
        matches!(error, ArchiveError::MissingExecutable { .. }),
        "pip did not write bin/vllm: {error}"
    );
}

#[test]
fn the_job_log_and_its_folder_are_private_to_their_owner() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("python-env-log-private");
    let python = fake_python(&tmp, "3.12", "echo pip says something");
    let (_store, job) = job(&tmp);

    install(&plan(&python), &tmp.join("stage"), &job).unwrap();

    let mode = |path: &str| {
        std::fs::metadata(tmp.join(path))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("logs/jobs/install.log"), 0o600, "the log");
    assert_eq!(mode("logs/jobs"), 0o700, "its folder");
}

#[test]
fn the_tools_unpack_into_a_folder_of_the_stage_not_the_systems_temp_and_it_is_gone_after() {
    let tmp = TempDir::new("python-env-temp");
    let pip = format!(
        r#"echo "$TMPDIR" > {seen}; touch "$TMPDIR/unpacked.whl""#,
        seen = tmp.join("pip.tmpdir").display()
    );
    let python = fake_python(&tmp, "3.12", &pip);
    let (_store, job) = job(&tmp);
    let stage = tmp.join("stage");

    install(&plan(&python), &stage, &job).unwrap();

    let seen = std::fs::read_to_string(tmp.join("pip.tmpdir")).unwrap();
    assert_eq!(Path::new(seen.trim()), stage.join(".tmp"));
    assert!(
        !stage.join(".tmp").exists(),
        "a finished environment does not carry the folder along"
    );
}

#[test]
fn a_failed_install_leaves_the_temp_folder_inside_the_stage_for_the_stages_cleanup() {
    let tmp = TempDir::new("python-env-temp-failed");
    let python = fake_python(&tmp, "3.12", r#"touch "$TMPDIR/unpacked.whl"; exit 1"#);
    let (_store, job) = job(&tmp);
    let stage = tmp.join("stage");

    install(&plan(&python), &stage, &job).unwrap_err();

    assert!(stage.join(".tmp/unpacked.whl").is_file());
}
