//! A stop that arrives while something else is under way: a Quit or a Force stop during
//! `start_daemon`'s spawn, and a Force stop while a poll is blocked in its read.
//!
//! The spawn is held by a release the test controls (the fake daemon binds its socket when the
//! test says so), and the poll by a gate the fake holds it at; no test waits out a guessed time.

use super::core::DesktopCore;
use super::core_tests::{DEADLINE, spawned, spawned_at};
use super::daemon_fixture_tests::{Answers, FakeDaemon, Gate, Harness, quick_paces};
use super::error::DesktopError;
use super::events::{ConnectionState, Notice};
use crate::platform::process::{Scope, Signal, signal_pid};
use crate::testkit::{PATIENCE, is_running, wait_until};
use crate::units::Pid;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// A core whose daemon has gone, and the `start_daemon` that has spawned the next one and waits
/// for its socket to answer, until the test lets the daemon bind.
struct HeldStart {
    core: Arc<DesktopCore>,
    harness: Harness,
    start: JoinHandle<Result<(), DesktopError>>,
    bind: mpsc::Sender<()>,
    fake: JoinHandle<(JoinHandle<()>, mpsc::Sender<()>)>,
}

impl HeldStart {
    /// The daemon spawns, and `start_daemon` is in the wait for its socket: the cell of the core
    /// holds no daemon, and the daemon that is about to answer is in no one's hands but the
    /// start's.
    fn begin() -> Self {
        let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
        let core = Arc::new(core);
        let old = harness.daemon_pid();
        drop(keeper);
        signal_pid(Pid::from(old), Scope::Process, Signal::Kill).expect("kill the daemon");
        let watching = Arc::clone(&sink);
        wait_until("the exit is seen", PATIENCE, move || {
            watching.connections().contains(&ConnectionState::Gone)
        });
        std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");
        let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
        let answers = Answers {
            shutdown_marker: Some(harness.shutdown_marker()),
            ..Answers::up()
        };
        let (bind, released) = mpsc::channel::<()>();
        let fake = std::thread::spawn(move || {
            let spawned = marker.clone();
            wait_until("the new daemon is spawned", PATIENCE, move || {
                spawned.exists()
            });
            // the answer does not matter: the test sends to bind, or drops the sender
            let _ = released.recv_timeout(PATIENCE);
            FakeDaemon::serving_when(marker, socket, answers)
        });
        let starter = Arc::clone(&core);
        let start = std::thread::spawn(move || starter.start_daemon());
        let spawned = harness.spawn_marker();
        wait_until("the start has spawned its daemon", PATIENCE, move || {
            spawned.exists()
        });
        Self {
            core,
            harness,
            start,
            bind,
            fake,
        }
    }

    /// Lets the daemon bind, waits for the start to return, and says what it returned, with the
    /// pid of the daemon it started.
    fn finish(self) -> (Result<(), DesktopError>, u32, Harness, Arc<DesktopCore>) {
        self.bind.send(()).expect("the fake is waiting to bind");
        let started = self.start.join().expect("the start thread");
        let (keeper, done) = self.fake.join().expect("the fake daemon thread");
        let pid = self.harness.daemon_pid();
        // the fake has served its purpose: ending it ends the keeper thread
        drop(done);
        keeper.join().expect("the keeper ends");
        (started, pid, self.harness, self.core)
    }
}

#[test]
fn a_quit_that_ends_while_a_daemon_is_starting_stops_that_daemon_too() {
    let held = HeldStart::begin();
    held.core
        .quit(DEADLINE)
        .expect("the quit finds nothing running and ends");
    let (started, pid, harness, core) = held.finish();
    assert!(
        !core.owns_daemon(),
        "a quit that has ended leaves no daemon in the core's hands"
    );
    assert!(
        !is_running(pid),
        "the daemon the late start spawned is stopped, not left to outlive the shell"
    );
    assert!(
        harness.shutdown_marker().exists(),
        "a Quit asks the daemon to shut down before it kills it"
    );
    assert!(
        started.is_ok(),
        "the start's answer is the outcome of the stop it carried out: {started:?}"
    );
}

#[test]
fn a_force_stop_that_ends_while_a_daemon_is_starting_kills_that_daemon_without_asking() {
    let held = HeldStart::begin();
    held.core.force_quit();
    let (started, pid, harness, core) = held.finish();
    assert!(!core.owns_daemon(), "nothing is left in the core's hands");
    assert!(
        !is_running(pid),
        "a daemon that ignores TERM would outlive the shell if the late start stored it"
    );
    assert!(
        !harness.shutdown_marker().exists(),
        "a force stop does not send the shutdown request it is cutting short"
    );
    assert!(started.is_ok(), "{started:?}");
}

/// Opens a gate when it goes out of scope, so a failed assertion does not leave the fake daemon
/// holding a poll until the patience of the test is spent.
struct OpensOnDrop(Gate);

impl Drop for OpensOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

#[test]
fn a_force_stop_kills_the_daemon_while_a_poll_is_still_blocked_in_its_read() {
    let gate = Gate::closed();
    let answers = Answers {
        dashboard_gate: Some(gate.clone()),
        ..Answers::up()
    };
    let (core, sink, harness, _keeper) = spawned(true, answers);
    let _opens = OpensOnDrop(gate.clone());
    let core = Arc::new(core);
    let pid = harness.daemon_pid();
    wait_until("a poll is blocked at the daemon", PATIENCE, || {
        gate.entered() >= 1
    });
    let forcing = Arc::clone(&core);
    let force = std::thread::spawn(move || forcing.force_quit());
    wait_until("the daemon is killed", PATIENCE, || !is_running(pid));
    assert!(
        !sink
            .notices()
            .iter()
            .any(|notice| matches!(notice, Notice::PollFailed { .. })),
        "the poll is still blocked in its read: the kill did not wait for the poller to end"
    );
    force
        .join()
        .expect("the force stop ends once the poll's read does");
}
