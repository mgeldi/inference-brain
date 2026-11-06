//! The request log of an earlier run is reused on every target: a restart, a lease resume and a
//! switch back prepare the same file again, and it comes back empty. A link at the log is never
//! followed and a file with another link is never opened, so the model artifact (or anything
//! else) cannot be truncated through it. The Unix-only tests in `request_log` pin the descriptor
//! checks; these run wherever the preparation does, the Windows library tests included.

use super::request_log::prepare_ninfer_request_log;
use crate::testkit::TempDir;
use std::fs;
use std::path::PathBuf;

/// A state directory and a model artifact on disk, and the path the log goes to.
fn workspace(temp: &TempDir) -> (PathBuf, PathBuf, PathBuf) {
    let artifact = temp.write("model.ninfer", b"model artifact");
    let log_dir = temp.join("state");
    let log = log_dir.join("telemetry").join("ninfer-current.jsonl");
    (log_dir, artifact, log)
}

#[test]
fn a_second_preparation_reuses_the_log_and_empties_it() {
    let temp = TempDir::new("request-log-reuse");
    let (log_dir, artifact, log) = workspace(&temp);

    let first = prepare_ninfer_request_log(&log_dir, &artifact).unwrap();
    assert_eq!(first.path(), log);
    drop(first);
    fs::write(&log, b"{\"records\":\"of the first run\"}\n").unwrap();

    let second = prepare_ninfer_request_log(&log_dir, &artifact).unwrap();

    assert_eq!(second.path(), log);
    assert_eq!(fs::metadata(&log).unwrap().len(), 0, "the log is fresh");
    assert_eq!(fs::read(&artifact).unwrap(), b"model artifact");
    second.revalidate_at_spawn().unwrap();
}

#[test]
fn a_log_with_another_link_is_refused_and_the_other_name_keeps_its_bytes() {
    let temp = TempDir::new("request-log-reuse");
    let (log_dir, artifact, log) = workspace(&temp);
    drop(prepare_ninfer_request_log(&log_dir, &artifact).unwrap());
    let other = temp.join("other-name");
    fs::write(&log, b"state to keep").unwrap();
    fs::hard_link(&log, &other).unwrap();

    let refused = prepare_ninfer_request_log(&log_dir, &artifact);

    assert!(refused.is_err());
    assert_eq!(fs::read(&other).unwrap(), b"state to keep");
}

#[test]
fn a_log_that_is_a_link_to_the_artifact_is_refused_and_the_artifact_is_not_truncated() {
    let temp = TempDir::new("request-log-reuse");
    let (log_dir, artifact, log) = workspace(&temp);
    drop(prepare_ninfer_request_log(&log_dir, &artifact).unwrap());
    fs::remove_file(&log).unwrap();
    // A hard link to the model: the artifact has two names now, so the log cannot be opened.
    fs::hard_link(&artifact, &log).unwrap();

    let refused = prepare_ninfer_request_log(&log_dir, &artifact);

    assert!(refused.is_err());
    assert_eq!(fs::read(&artifact).unwrap(), b"model artifact");
}

/// Making a symbolic link takes a privilege on Windows; without it there is nothing to refuse.
#[cfg(windows)]
#[test]
fn a_symbolic_link_at_the_log_is_refused_and_its_target_keeps_its_bytes() {
    let temp = TempDir::new("request-log-reuse");
    let (log_dir, artifact, log) = workspace(&temp);
    drop(prepare_ninfer_request_log(&log_dir, &artifact).unwrap());
    fs::remove_file(&log).unwrap();
    let victim = temp.write("victim.jsonl", b"state to keep");
    if std::os::windows::fs::symlink_file(&victim, &log).is_err() {
        eprintln!("no privilege to create a symbolic link; nothing to refuse");
        return;
    }

    let refused = prepare_ninfer_request_log(&log_dir, &artifact);

    assert!(refused.is_err());
    assert_eq!(fs::read(&victim).unwrap(), b"state to keep");
}
