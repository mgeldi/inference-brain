//! The skip log: what `skip` tells the gate about a test the host could not run.
use super::*;
use std::process::Command;

#[test]
fn a_skip_appends_one_line_per_call_with_the_test_and_the_reason() {
    let temp = TempDir::new("skip-log");
    let log = temp.join("skips.log");

    record_skip(
        Some(&log),
        Some("gpu::tests::probe"),
        "this host has a GPU driver",
    );
    record_skip(
        Some(&log),
        Some("fs::tests::fifo"),
        "`mkfifo` cannot be run",
    );

    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "gpu::tests::probe: this host has a GPU driver\nfs::tests::fifo: `mkfifo` cannot be run\n"
    );
}

#[test]
fn a_skip_keeps_one_line_for_a_reason_with_a_newline_and_names_an_unnamed_thread() {
    let temp = TempDir::new("skip-log-shape");
    let log = temp.join("skips.log");

    record_skip(Some(&log), None, "first\nsecond");

    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "<unnamed test>: first second\n"
    );
}

#[test]
fn a_skip_without_a_log_or_with_an_unwritable_one_is_still_a_skip() {
    let temp = TempDir::new("skip-log-none");

    record_skip(None, Some("a::b"), "nothing to write to");
    // A directory cannot be opened for appending: the record is dropped, the test goes on.
    record_skip(Some(temp.path()), Some("a::b"), "not a file");

    assert_eq!(entry_names(temp.path()), Vec::<String>::new());
}

/// The test the next one starts in a subprocess; on its own it does nothing.
#[test]
fn skip_fixture() {
    if std::env::var_os("CHECK_SKIP_FIXTURE").is_none() {
        return;
    }
    skip("the fixture host lacks a capability");
}

#[test]
fn skip_records_into_the_file_named_by_check_skip_log() {
    let temp = TempDir::new("skip-env");
    let log = temp.join("skips.log");

    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "testkit::skip_tests::skip_fixture",
            "--nocapture",
        ])
        .env("CHECK_SKIP_FIXTURE", "1")
        .env("CHECK_SKIP_LOG", &log)
        .output()
        .unwrap();

    assert!(status.status.success(), "{status:?}");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "testkit::skip_tests::skip_fixture: the fixture host lacks a capability\n"
    );
}
