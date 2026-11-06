//! Unix tests of the signal, liveness and exit-observation wrappers of the process façade. Every
//! signal goes to a process the test started itself; the ids that must never be signalled (0, 1
//! and anything beyond `pid_t`) are judged on the pure target, so a regression cannot send them a
//! real signal.
use super::tests::sleeper;
use super::unix::{group_id, kill_target, signal_target};
use super::*;
use crate::testkit::{PATIENCE, is_running, leader_with_worker, wait_for, wait_until};
use std::os::unix::process::{CommandExt, ExitStatusExt};

#[test]
fn a_process_id_that_is_not_a_child_is_never_a_signal_target() {
    // `u32::MAX` wrapped to -1, and `kill(-(-1), ..)` is `kill(1, ..)`: init, not the id given.
    // 0 is our own group and 1 is init (as a group, every process). Checked on the pure targets
    // so a regression can never send a real signal.
    for not_a_child in [u32::MAX, i32::MAX.unsigned_abs() + 1, 0, 1] {
        let pid = Pid::from(not_a_child);
        for scope in [Scope::Process, Scope::Group] {
            assert_eq!(kill_target(pid, scope), None, "{not_a_child} {scope:?}");
        }
        for error in [signal_target(pid).unwrap_err(), group_id(pid).unwrap_err()] {
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{not_a_child}");
        }
    }
}

#[test]
fn a_signal_target_is_the_process_or_its_negated_group() {
    assert_eq!(kill_target(Pid::from(4242), Scope::Process), Some(4242));
    assert_eq!(kill_target(Pid::from(4242), Scope::Group), Some(-4242));
    assert_eq!(signal_target(Pid::from(4242)).unwrap(), 4242);
    assert_eq!(group_id(Pid::from(4242)).unwrap(), 4242);
    // The smallest id that may be signalled.
    assert_eq!(kill_target(Pid::from(2), Scope::Group), Some(-2));
}

#[test]
fn signal_pid_ends_a_child() {
    let mut child = sleeper().spawn().unwrap();

    signal_pid(Pid::from(child.id()), Scope::Process, Signal::Terminate).unwrap();

    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
}

#[test]
fn signal_pid_finds_a_process_that_is_not_there_gone_and_that_is_not_an_error() {
    // Above any `pid_max`, so never a live process: the kernel answers ESRCH, which is `Ok`. A
    // reaped child's id would do too, but it could have been recycled by now.
    let nobody = Pid::from(i32::MAX.unsigned_abs());

    signal_pid(nobody, Scope::Process, Signal::Kill).unwrap();
    signal_pid(nobody, Scope::Group, Signal::Kill).unwrap();
}

#[test]
fn signal_pid_with_group_scope_reaches_every_member_of_the_group() {
    let (mut leader, worker) = leader_with_worker();

    signal_pid(Pid::from(leader.id()), Scope::Group, Signal::Kill).unwrap();

    wait_for("the leader to die", PATIENCE, || leader.try_wait().unwrap());
    wait_until("the worker to die with its group", PATIENCE, || {
        !is_running(worker)
    });
}

#[test]
fn alive_follows_a_child_from_running_to_reaped() {
    let mut child = sleeper().spawn().unwrap();
    let pid = Pid::from(child.id());
    assert!(alive(pid));

    kill_and_reap(&mut child);

    assert!(!alive(pid));
}

#[test]
fn group_alive_is_false_for_a_dead_group() {
    let mut leader = sleeper().process_group(0).spawn().unwrap();
    let group = Pid::from(leader.id());
    assert!(group_alive(group));

    kill_and_reap(&mut leader);

    assert!(!group_alive(group));
}

#[test]
fn a_group_outlives_its_reaped_leader_while_a_member_remains() {
    let (mut leader, worker) = leader_with_worker();
    let group = Pid::from(leader.id());

    kill_and_reap(&mut leader);

    // The leader process is gone, its group is not: the worker still belongs to it.
    assert!(!alive(group));
    assert!(group_alive(group));
    signal_pid(Pid::from(worker), Scope::Process, Signal::Kill).unwrap();
    wait_until("the group to end with its last member", PATIENCE, || {
        !group_alive(group)
    });
}

#[test]
fn an_id_that_cannot_name_a_child_is_not_alive_and_is_not_probed() {
    // 0 would ask about our own group (always there), group 1 about everyone, and an id beyond
    // `pid_t` would wrap. None is asked: they have no target, and so no `kill` runs.
    for refused in [0, i32::MAX.unsigned_abs() + 1, u32::MAX] {
        assert!(!alive(Pid::from(refused)), "{refused}");
    }
    for refused in [0, 1, i32::MAX.unsigned_abs() + 1, u32::MAX] {
        assert!(!group_alive(Pid::from(refused)), "{refused}");
    }
}

#[test]
fn pid_1_is_asked_like_any_process() {
    // Init always exists. In a container our own daemon or a lease holder may be pid 1, so a
    // record naming it must not read as gone.
    assert!(alive(Pid::from(1)));
}

#[test]
fn this_process_and_its_group_are_alive() {
    assert!(alive(Pid::from(std::process::id())));
    assert!(group_alive(own_group()));
}

#[test]
fn exit_state_sees_an_exit_without_collecting_it() {
    let mut child = sleeper().spawn().unwrap();
    assert_eq!(exit_state(&child).unwrap(), ExitState::Running);

    child.kill().unwrap();

    wait_until("the exit to be visible", PATIENCE, || {
        exit_state(&child).unwrap() == ExitState::Exited
    });
    // Seen, not collected: the exit status is still there to be waited for.
    assert_eq!(exit_state(&child).unwrap(), ExitState::Exited);
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
}

#[test]
fn exit_state_is_collected_when_the_exit_was_already_collected() {
    let mut child = Command::new("true").spawn().unwrap();
    child.wait().unwrap();

    let state = exit_state(&child).unwrap();

    assert_eq!(state, ExitState::Collected);
}

#[test]
fn only_echild_is_a_wait_that_came_too_late() {
    assert!(was_collected_elsewhere(&collected_elsewhere_error()));
    assert!(!was_collected_elsewhere(&std::io::Error::other(
        "the wait failed"
    )));
    assert!(!was_collected_elsewhere(
        &std::io::Error::from_raw_os_error(libc::EINTR)
    ));
}

#[test]
fn leads_own_group_is_true_for_a_group_leader_and_false_for_a_plain_child() {
    let mut leader = sleeper().process_group(0).spawn().unwrap();
    let mut plain = sleeper().spawn().unwrap();
    assert!(leads_own_group(Pid::from(leader.id())));
    assert!(!leads_own_group(Pid::from(plain.id())));

    kill_and_reap(&mut leader);
    kill_and_reap(&mut plain);

    // A process that is gone leads nothing, and an id that names no process cannot be asked.
    assert!(!leads_own_group(Pid::from(leader.id())));
    assert!(!leads_own_group(Pid::from(u32::MAX)));
}

/// The signal number that turns `raise_default_fixture` into the process that raises it.
const RAISE_FIXTURE: &str = "INFERENCE_BRAIN_RAISE_DEFAULT_SIGNAL";

/// Not a test of its own: the process `raise_default` is tried on, because a signal that ends the
/// process cannot be raised in the test binary itself. Run by itself, with the signal in the
/// environment, it raises that signal; run with the rest of the binary, it does nothing.
#[test]
fn raise_default_fixture() {
    let Some(signal) = std::env::var(RAISE_FIXTURE)
        .ok()
        .and_then(|signal| signal.parse::<i32>().ok())
    else {
        return;
    };
    raise_default(signal);
    // Reached only when the signal's default action is to ignore it.
    std::process::exit(42);
}

/// Run `raise_default_fixture` as a process of its own.
fn raise_in_a_fixture(signal: i32) -> ExitStatus {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "platform::process::signal_tests::raise_default_fixture",
            "--test-threads=1",
        ])
        .env(RAISE_FIXTURE, signal.to_string())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    output.status
}

#[test]
fn raise_default_ends_the_process_with_that_signal() {
    let status = raise_in_a_fixture(libc::SIGTERM);

    assert_eq!(status.signal(), Some(libc::SIGTERM), "{status:?}");
}

#[test]
fn raise_default_returns_when_the_default_action_ignores_the_signal() {
    // `SIGCHLD` is ignored by default: the fixture gets past the call and exits on its own.
    let status = raise_in_a_fixture(libc::SIGCHLD);

    assert_eq!(status.code(), Some(42), "{status:?}");
}
