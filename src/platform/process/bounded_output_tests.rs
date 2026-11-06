//! `OwnedProcess::wait_with_output_within` past its deadline: a helper that does not answer in
//! time is killed with its whole group and collected, and the call says so. The helpers that do
//! answer are in `output_tests`.
use super::output_tests::wait_until_collected;
use super::*;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::process::Stdio;

/// How long the deadline tests give a helper that must miss it. Nothing waits this long: the
/// helper is killed at the deadline.
const MISSED: Duration = Duration::from_millis(300);

fn helper(script: &str) -> OwnedProcess {
    let mut command = Command::new("sh");
    command
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_owned(&mut command).unwrap()
}

#[test]
fn a_helper_that_outlasts_its_deadline_is_killed_with_its_group_and_collected() {
    // The helper and a worker of its group, both asleep.
    let mut process = helper("sleep 120 & wait");
    let group = process.id();

    let error = process.wait_with_output_within(&[], MISSED).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    wait_until_collected(&mut process);
    wait_until("the killed helper's group to be gone", PATIENCE, || {
        !group_alive(group)
    });
}

#[test]
fn a_straggler_that_keeps_the_output_open_after_the_helper_exited_still_misses_the_deadline() {
    let temp = TempDir::new("bounded-output");
    let stop = temp.join("stop");
    // The leader exits at once, but a worker of its group holds the output pipes open until the
    // test says stop. The exited leader is not signalled again (its group id is free for reuse),
    // so the worker is left to end by itself.
    let mut process = helper(&format!(
        "while [ ! -e '{}' ]; do sleep 0.05; done & exit 0",
        stop.display()
    ));
    let group = process.id();

    let error = process.wait_with_output_within(&[], MISSED).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(group_alive(group), "the straggler was gone before the end");
    std::fs::write(&stop, "").unwrap();
    wait_until("the straggler to end", PATIENCE, || !group_alive(group));
}

#[test]
fn input_that_nobody_reads_does_not_outlast_the_deadline() {
    // More than a pipe holds, to a helper that never reads it: the write blocks for good.
    let mut process = helper("sleep 120");
    let input = vec![0u8; 1 << 20];

    let error = process.wait_with_output_within(&input, MISSED).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    wait_until_collected(&mut process);
}

#[test]
fn a_leader_that_is_not_collected_is_killed_and_reaped_in_the_background() {
    // Still running, as a leader that outlived the look after its SIGKILL is.
    let process = helper("sleep 120");
    let pid = process.id();

    process.reap_in_background();

    wait_until("the leader to be killed and collected", PATIENCE, || {
        !alive(pid)
    });
}

#[test]
fn a_failed_run_of_a_helper_nobody_keeps_ends_with_the_helper_collected() {
    let process = helper("sleep 120");
    let pid = process.id();

    let error = process.output_within(&[], MISSED).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    wait_until("the killed helper to be collected", PATIENCE, || {
        !alive(pid)
    });
}
