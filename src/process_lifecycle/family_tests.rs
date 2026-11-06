//! A model's stop reaches the workers it started in process groups of their own. The fixtures are
//! real `sleep` processes: a leader of a group, and a worker that is its child and leads a group
//! of its own (`leader_with_escapee`), so a signal to the leader's group never reaches it.

use super::*;
use crate::platform::process::signal_pid;
use crate::testkit::{is_running, leader_with_escapee};
use std::time::Instant;

const GROUP: Teardown = Teardown {
    scope: Scope::Group,
    output: Output::Silent,
};

/// The worker of a fixture, ended when the test is over whatever it did.
struct Worker(u32);

impl Drop for Worker {
    fn drop(&mut self) {
        // best effort: the worker is gone already when the stop did its work
        let _ = signal_pid(Pid::from(self.0), Scope::Process, Signal::Kill);
    }
}

/// Only the child itself, and nothing on the console.
const PROCESS: Teardown = Teardown {
    scope: Scope::Process,
    output: Output::Silent,
};

const IGNORE_TERM: &str = "trap '' TERM;";

#[test]
fn the_worker_in_a_group_of_its_own_is_gone_when_the_stop_returns() {
    let (leader, worker) = leader_with_escapee("", "");
    let worker = Worker(worker);

    let ended = terminate_child(leader, GROUP);

    assert!(matches!(ended, Termination::Exited(_)), "{ended:?}");
    assert!(
        !is_running(worker.0),
        "a worker of the model outlived its stop"
    );
}

#[test]
fn a_worker_that_ignores_sigterm_is_killed_when_the_grace_is_over() {
    let (leader, worker) = leader_with_escapee("", IGNORE_TERM);
    let worker = Worker(worker);
    let started = Instant::now();

    let ended = terminate_child(leader, GROUP);

    assert!(matches!(ended, Termination::Exited(_)), "{ended:?}");
    assert!(
        !is_running(worker.0),
        "a worker that ignores SIGTERM outlived its stop"
    );
    assert!(
        started.elapsed() >= TERM_GRACE,
        "the worker was given its grace"
    );
}

#[test]
fn a_leader_and_a_worker_that_both_ignore_sigterm_end_with_the_kill() {
    let (leader, worker) = leader_with_escapee(IGNORE_TERM, IGNORE_TERM);
    let worker = Worker(worker);

    let ended = terminate_child(leader, GROUP);

    assert!(matches!(ended, Termination::Exited(_)), "{ended:?}");
    assert!(!is_running(worker.0));
}

#[test]
fn a_stop_of_the_process_alone_leaves_a_worker_of_another_group_alone() {
    let (leader, worker) = leader_with_escapee("", "");
    let worker = Worker(worker);

    let ended = terminate_child(leader, PROCESS);

    assert!(matches!(ended, Termination::Exited(_)), "{ended:?}");
    assert!(
        is_running(worker.0),
        "the scope of a stop is the family it names"
    );
}

#[test]
fn an_abandoned_model_takes_its_worker_with_it() {
    let (leader, worker) = leader_with_escapee("", IGNORE_TERM);
    let worker = Worker(worker);

    let reaper = abandon_process(
        Family::new(leader),
        GROUP,
        Duration::from_millis(300),
        Duration::from_secs(5),
    );

    assert!(reaper.is_none(), "the leader was collected");
    assert!(!is_running(worker.0), "an abandoned model's worker lives");
}

#[test]
fn workers_noted_before_the_leader_exits_are_ended_after_it_is_gone() {
    let (mut leader, worker) = leader_with_escapee("", IGNORE_TERM);
    let worker = Worker(worker);
    let leader_pid = Pid::from(leader.id());
    // What a native shutdown does: the leader is gone before any teardown begins.
    let workers = Workers::note(leader_pid, Scope::Group);
    crate::platform::process::kill_and_reap(&mut leader);
    assert!(is_running(worker.0), "the group's kill does not reach it");

    workers.end(Instant::now());

    assert!(!is_running(worker.0), "a worker outlived the stop");
}

#[test]
fn nothing_is_noted_of_a_model_that_is_not_torn_down_as_a_group() {
    let (mut leader, worker) = leader_with_escapee("", "");
    let worker = Worker(worker);
    let workers = Workers::note(Pid::from(leader.id()), Scope::Process);
    crate::platform::process::kill_and_reap(&mut leader);

    workers.end(Instant::now());

    assert!(
        is_running(worker.0),
        "a stop of the process alone ends only it"
    );
}
