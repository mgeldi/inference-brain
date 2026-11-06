//! `OwnedProcess::wait_with_output_within` on Windows: both streams and the exit come back, a
//! helper that never answers is killed at the deadline, and a stream over the cap fails the call.
//! The helper is this test binary run again (as the Job tests of `windows.rs` do), so the tests
//! need no shell and no installed tool.
use super::*;
use crate::testkit::{PATIENCE, wait_until};
use std::process::Stdio;

/// What the re-entered test binary is to do.
const MODE: &str = "INFERENCE_BRAIN_RUNNER_FIXTURE";

/// The helper's side. Outside a helper run it does nothing and passes.
#[test]
fn runner_fixture() {
    let Some(mode) = std::env::var_os(MODE) else {
        return;
    };
    match mode.to_str() {
        Some("answer") => {
            println!("fixture-out");
            eprintln!("fixture-err");
            std::process::exit(3);
        }
        Some("flood") => {
            let flood = vec![b'x'; MAX_HELPER_OUTPUT + 1];
            // The reader gives up at the cap and closes the pipe: a failed write is expected.
            let _ = std::io::stdout().write_all(&flood);
            let _ = std::io::stdout().flush();
        }
        _ => {}
    }
    // Outlives any deadline of these tests, until the Job is killed.
    loop {
        std::thread::park();
    }
}

fn helper(mode: &str) -> OwnedProcess {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "platform::process::windows_output_tests::runner_fixture",
            "--nocapture",
        ])
        .env(MODE, mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_owned(&mut command).unwrap()
}

fn wait_until_collected(process: &mut OwnedProcess) {
    wait_until("the helper to be collected", PATIENCE, || {
        matches!(process.try_wait(), Ok(Some(_)))
    });
}

#[test]
fn both_streams_and_the_exit_of_a_helper_come_back() {
    let mut process = helper("answer");

    let output = process.wait_with_output_within(&[], PATIENCE).unwrap();

    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stdout).contains("fixture-out"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("fixture-err"));
}

#[test]
fn a_helper_that_never_answers_is_killed_at_the_deadline_and_collected() {
    let mut process = helper("silent");

    let error = process
        .wait_with_output_within(&[], Duration::from_millis(500))
        .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    wait_until_collected(&mut process);
}

#[test]
fn a_stream_over_the_cap_fails_the_call_while_the_helper_keeps_running() {
    let mut process = helper("flood");

    let error = process.wait_with_output_within(&[], PATIENCE).unwrap_err();

    assert!(output_too_large(&error), "{error}");
    wait_until_collected(&mut process);
}
