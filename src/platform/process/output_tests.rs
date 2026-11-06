//! `OwnedProcess::wait_with_output_within`: a helper run to its end as an owned child, with
//! input, output and error collected. The deadline cases are in `bounded_output_tests`.
use super::*;
use crate::testkit::{PATIENCE, wait_for, wait_until};
use std::process::Stdio;

fn helper(script: &str) -> OwnedProcess {
    let mut command = Command::new("sh");
    command
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_owned(&mut command).unwrap()
}

/// Waits until the exit of `process` has been collected: a call that failed kills its group and
/// looks for the leader's exit for a moment, and a SIGKILLed leader may take longer than that on a
/// busy machine.
pub(super) fn wait_until_collected(process: &mut OwnedProcess) {
    wait_until("the helper to be collected", PATIENCE, || {
        matches!(process.try_wait(), Ok(Some(_)))
    });
}

#[test]
fn the_input_reaches_the_child_and_both_streams_and_the_exit_come_back() {
    let mut process = helper("cat; echo oops >&2; exit 3");

    let output = process
        .wait_with_output_within(b"secret", PATIENCE)
        .unwrap();

    assert_eq!(output.stdout, b"secret");
    assert_eq!(output.stderr, b"oops\n");
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn a_stream_that_is_not_piped_reads_as_empty() {
    let mut command = Command::new("sh");
    command
        .args(["-c", "echo hidden"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut process = spawn_owned(&mut command).unwrap();

    let output = process.wait_with_output_within(&[], PATIENCE).unwrap();

    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert!(output.status.success());
}

#[test]
fn a_helper_larger_than_a_pipe_does_not_stall_either_stream() {
    let mut process = helper("head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2");

    let output = process.wait_with_output_within(&[], PATIENCE).unwrap();

    assert_eq!(
        (output.stdout.len(), output.stderr.len()),
        (300_000, 300_000)
    );
}

#[test]
fn a_helper_that_exits_without_reading_its_input_fails_the_call_and_is_collected() {
    let mut process = helper("exit 0");
    // More than a pipe holds: the write cannot finish before the child's end is closed.
    let input = vec![0u8; 1 << 20];

    let error = process
        .wait_with_output_within(&input, PATIENCE)
        .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    wait_until_collected(&mut process);
}

#[test]
fn a_stream_exactly_at_the_cap_passes() {
    let mut process = helper("head -c 1048576 /dev/zero; head -c 1048576 /dev/zero >&2");

    let output = process.wait_with_output_within(&[], PATIENCE).unwrap();

    assert_eq!(
        (output.stdout.len(), output.stderr.len()),
        (MAX_HELPER_OUTPUT, MAX_HELPER_OUTPUT)
    );
}

#[test]
fn a_stream_over_the_cap_fails_the_call_and_the_helper_is_collected() {
    // One byte over on either stream, and a flood that ends the helper on a broken pipe.
    for script in [
        "head -c 1048577 /dev/zero",
        "head -c 1048577 /dev/zero >&2",
        "head -c 2000000 /dev/zero",
    ] {
        let mut flood = helper(script);

        let error = flood.wait_with_output_within(&[], PATIENCE).unwrap_err();

        assert!(output_too_large(&error), "{script}: {error}");
        wait_until_collected(&mut flood);
    }
}

#[test]
fn an_overflow_ends_the_call_while_the_helper_keeps_running() {
    // The helper floods and then sleeps far past the deadline: only the reader's verdict can end
    // the call before the deadline, and it must be the verdict and not a timeout.
    let mut process = helper("head -c 2000000 /dev/zero; sleep 120");
    let group = process.id();

    let error = process.wait_with_output_within(&[], PATIENCE).unwrap_err();

    assert!(output_too_large(&error), "{error}");
    wait_until("the flooding helper's group to be gone", PATIENCE, || {
        !group_alive(group)
    });
}

#[test]
fn a_reader_that_fails_ends_the_wait_with_its_error() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the pipe broke"))
        }
    }
    let mut stream = Collected::of(Some(Broken)).unwrap();

    let error = wait_for("the reader's failure", PATIENCE, || stream.poll().err());

    assert_eq!(error.to_string(), "the pipe broke");
    assert!(!output_too_large(&error));
}

#[test]
fn an_adopted_group_leader_is_run_like_an_owned_one() {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("sh");
    command
        .args(["-c", "echo adopted; exit 4"])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut process = OwnedProcess::adopt(command.spawn().unwrap());

    let output = process.wait_with_output_within(&[], PATIENCE).unwrap();

    assert_eq!(output.stdout, b"adopted\n");
    assert_eq!(output.status.code(), Some(4));
}
