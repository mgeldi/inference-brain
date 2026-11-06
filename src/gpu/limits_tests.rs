//! The pieces the function-limit refactor pulled out of the helper runner: the shared time
//! budget, the verdict on an exited helper, the admission queue (`take_pending`) and the helper
//! run as a whole.
use super::*;
use crate::platform::process::Signal;
use crate::testkit::{PATIENCE, wait_until};
use std::os::unix::process::{CommandExt, ExitStatusExt};

fn exited(code: i32) -> std::process::ExitStatus {
    std::process::ExitStatus::from_raw(code << 8)
}

#[test]
fn helper_budget_stages_a_spent_budget_is_a_timeout_that_names_the_original_timeout() {
    let budget = Budget::new(Duration::from_millis(0));
    std::thread::sleep(Duration::from_millis(2));

    let error = budget.check().unwrap_err();
    assert!(
        matches!(error, GpuError::TimedOut { timeout } if timeout == Duration::ZERO),
        "{error}"
    );
    assert!(matches!(budget.pause(), Err(GpuError::TimedOut { .. })));
}

#[test]
fn helper_budget_stages_a_pause_with_time_left_naps_five_milliseconds_and_keeps_the_budget_open() {
    let budget = Budget::new(Duration::from_secs(30));
    let started = Instant::now();

    budget.pause().unwrap();

    assert!(started.elapsed() >= Duration::from_millis(5));
    budget.check().unwrap();
}

#[test]
fn helper_verdict_stages_success_is_the_output_and_failure_is_stderr() {
    assert_eq!(
        helper_result(exited(0), b"11000\n".to_vec(), b"ignored").unwrap(),
        "11000\n"
    );
    let error = helper_result(exited(9), b"partial".to_vec(), b"  driver gone \n").unwrap_err();
    assert!(
        matches!(&error, GpuError::Failed(text) if text == "driver gone"),
        "{error}"
    );
    let error = helper_result(exited(0), vec![0xff, 0xfe], b"").unwrap_err();
    assert!(matches!(error, GpuError::Utf8(_)), "{error}");
}

#[test]
fn helper_verdict_stages_a_helper_that_prints_and_exits_is_collected_within_its_budget() {
    let pending = Mutex::new(None);
    let mut command = Command::new("/bin/echo");
    command.arg("23456");

    let output = run_helper_with_timeout(command, Duration::from_secs(5), &pending).unwrap();

    assert_eq!(output.trim(), "23456");
    assert!(pending.lock_recover().is_none(), "nothing was abandoned");
}

#[test]
fn helper_verdict_stages_a_helper_that_fails_reports_its_stderr() {
    let pending = Mutex::new(None);
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "echo no device >&2; exit 3"]);

    let error = run_helper_with_timeout(command, Duration::from_secs(5), &pending).unwrap_err();

    assert!(
        matches!(&error, GpuError::Failed(text) if text == "no device"),
        "{error}"
    );
}

/// A live `sleep` that leads its own group, adopted as the runner adopts the helper.
fn sleeper() -> OwnedProcess {
    let mut command = Command::new("/bin/sleep");
    command
        .arg("30")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    OwnedProcess::adopt(command.spawn().unwrap())
}

#[test]
fn a_slow_helper_is_killed_and_kept_for_the_next_call_to_reap() {
    let pending = Mutex::new(None);
    let mut command = Command::new("/bin/sleep");
    command.arg("30");

    let error = run_helper_with_timeout(command, Duration::from_millis(600), &pending).unwrap_err();

    // The runner killed the helper's group and looked for its exit.
    assert!(matches!(error, GpuError::TimedOut { .. }), "{error}");
    // What stays in `pending` is a leader that outlived the look. Such a leader, killed but not
    // yet collected, is held by the next call until it is reaped, and only then does the call run.
    let parked = sleeper();
    let pid = parked.id();
    parked.signal(Signal::Kill).unwrap();
    *pending.lock_recover() = Some(parked);
    let mut next = Command::new("/bin/echo");
    next.arg("again");
    let output = run_helper_with_timeout(next, Duration::from_secs(5), &pending).unwrap();
    assert_eq!(output.trim(), "again");
    assert!(pending.lock_recover().is_none());
    wait_until("the parked helper to be collected", PATIENCE, || {
        !crate::platform::process::alive(pid)
    });
}

#[test]
fn a_parked_helper_that_is_still_running_holds_the_next_call_to_its_budget() {
    let pending = Mutex::new(Some(sleeper()));

    let error = take_pending(&pending, Budget::new(Duration::from_millis(50))).unwrap_err();

    assert!(matches!(error, GpuError::TimedOut { .. }), "{error}");
    assert!(
        pending.lock_recover().is_some(),
        "a helper that still runs stays parked"
    );
    // Once it is gone the slot is cleared, and the lock is the caller's.
    let pid = {
        let parked = pending.lock_recover();
        let process = parked.as_ref().unwrap();
        process.signal(Signal::Kill).unwrap();
        process.id()
    };
    drop(take_pending(&pending, Budget::new(Duration::from_secs(5))).unwrap());
    assert!(pending.lock_recover().is_none());
    wait_until("the parked helper to be collected", PATIENCE, || {
        !crate::platform::process::alive(pid)
    });
}

#[test]
fn a_helper_that_fails_after_it_exited_is_not_parked() {
    let pending = Mutex::new(None);
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "echo no device >&2; exit 3"]);

    let error = run_helper_with_timeout(command, Duration::from_secs(5), &pending).unwrap_err();

    assert!(matches!(error, GpuError::Failed(_)), "{error}");
    assert!(pending.lock_recover().is_none(), "it was collected");
}
