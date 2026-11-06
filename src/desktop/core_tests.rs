//! The desktop core's life: take the lock, attach to a daemon that answers or spawn the idle one
//! it owns, open the product service attached, and get out — `quit` with a deadline, `force_quit`
//! without one.

use super::core::{DesktopCore, DesktopOptions};
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_with, quick_paces, status_switching,
};
use super::error::DesktopError;
use super::events::{ConnectionState, DesktopEvent, Notice, WindowState};
use super::poller::Paces;
use super::start::Spawned;
use crate::app::config::AppConfig;
use crate::app::daemon_child::DaemonChild;
use crate::product::{ControlAction, JobStatus, ProductAction};
use crate::testkit::{PATIENCE, is_running, wait_until};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

/// A quit deadline well under the 150 seconds an owner is given, so a test proves the deadline is
/// honoured rather than sat through.
pub(super) const DEADLINE: Duration = Duration::from_millis(400);
/// The bound of a test of `force_quit`: the daemon in it ignores `TERM`, ignores the shutdown
/// request and would live for its full thirty seconds, so a call back inside half a second did
/// not wait for an exit that is not coming.
const SWIFT: Duration = Duration::from_millis(500);

/// The thread that keeps the socket of a spawned daemon answering, for as long as a test runs.
pub(super) struct Keeper {
    thread: Option<JoinHandle<()>>,
    done: Option<mpsc::Sender<()>>,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        drop(self.done.take()); // best effort: ending the keeper is how the socket stops
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the keeper thread ends");
        }
    }
}

/// Starts a core against a bash fake daemon it spawned, and returns the core, its sink, the run's
/// files and the keeper of the socket. `stubborn` ignores `TERM` and stays up when asked; a
/// cooperative one leaves when the fake socket writes the marker it watches.
pub(super) fn spawned(
    stubborn: bool,
    answers: Answers,
) -> (DesktopCore, Arc<RecordingSink>, Harness, Keeper) {
    spawned_at(stubborn, answers, Paces::DOCUMENTED)
}

/// [`spawned`] with the paces of the test: a poller that sees a dead daemon within milliseconds.
pub(super) fn spawned_at(
    stubborn: bool,
    answers: Answers,
    paces: Paces,
) -> (DesktopCore, Arc<RecordingSink>, Harness, Keeper) {
    spawned_in(Harness::new("spawned-core"), stubborn, answers, paces)
}

/// [`spawned_at`] in a run the test has prepared.
pub(super) fn spawned_in(
    harness: Harness,
    stubborn: bool,
    answers: Answers,
    paces: Paces,
) -> (DesktopCore, Arc<RecordingSink>, Harness, Keeper) {
    let mut answers = answers;
    // the marker is how a test sees that the shutdown request arrived; a stubborn daemon ignores it
    answers.shutdown_marker = Some(harness.shutdown_marker());
    let options = harness.spawning(harness.spawned_daemon(stubborn));
    let sink = RecordingSink::shared();
    let marker = harness.spawn_marker();
    let socket = harness.socket.clone();
    let (bound_tx, bound_rx) = mpsc::channel();
    let binder = std::thread::spawn(move || {
        let serving = FakeDaemon::serving_when(marker, socket, answers);
        let _ = bound_tx.send(serving);
    });
    let core = harness
        .start_at(options, paces, &sink)
        .expect("the core starts on the daemon it spawned");
    let (keeper, done) = bound_rx
        .recv_timeout(PATIENCE)
        .expect("the socket of the spawned daemon answers");
    binder
        .join()
        .expect("the binding thread ends after the bind");
    (
        core,
        sink,
        harness,
        Keeper {
            thread: Some(keeper),
            done: Some(done),
        },
    )
}

/// A core that attached to the fake daemon this test serves.
pub(super) fn attach(
    harness: &Harness,
    answers: Answers,
) -> (DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let fake = FakeDaemon::serving(harness, answers);
    let sink = RecordingSink::shared();
    let core = harness
        .start(harness.options(), &sink)
        .expect("the core starts against a daemon that answers");
    (core, fake, sink)
}

#[test]
fn start_attaches_to_a_daemon_that_answers_and_spawns_nothing() {
    let harness = Harness::new("attach");
    let answers = Answers {
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, fake, sink) = attach(&harness, answers);
    assert!(
        !core.owns_daemon(),
        "a daemon that answers is attached, not owned"
    );
    // negative assertion: bounded observation window (the control binary marks a run at once)
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !harness.daemon_spawned(),
        "the core spawned a daemon beside one that answered"
    );
    fake.wait_for_polls(1);
    assert_eq!(
        sink.connections().last(),
        Some(&ConnectionState::Connected),
        "the poller's first answer is a connected event"
    );
    assert!(
        !sink.products().is_empty(),
        "the attach of the product service reaches the shell as a product event"
    );
    core.set_window_state(WindowState {
        visible: false,
        focused: false,
    });
    assert_eq!(
        sink.windows().last(),
        Some(&WindowState {
            visible: false,
            focused: false
        }),
        "what the shell did to the window is published back"
    );
    assert_eq!(core.connection(), ConnectionState::Connected);
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn start_spawns_an_idle_daemon_it_owns() {
    let (core, sink, harness, _keeper) = spawned(true, Answers::up());
    assert!(core.owns_daemon(), "the core owns the daemon it started");
    assert!(harness.daemon_spawned(), "the control binary ran");
    let pid = harness.daemon_pid();
    assert!(pid > 1 && is_running(pid), "the daemon is a live child");
    let watching = Arc::clone(&sink);
    wait_until(
        "the first poll of the daemon the core spawned",
        PATIENCE,
        move || !watching.views().is_empty(),
    );
    core.force_quit();
    assert!(!is_running(pid), "the core leaves no daemon behind");
}

#[test]
fn a_second_start_while_the_lock_is_held_fails_with_a_message() {
    let harness = Harness::new("lock");
    let lock = harness.state_dir.join("app.lock");
    let _held = crate::app::lock::acquire(&lock).expect("the lock is free to take");
    let sink = RecordingSink::shared();
    let error = harness
        .start(harness.options(), &sink)
        .expect_err("a held lock is not a second owner");
    assert!(
        matches!(error, DesktopError::AlreadyRunning { .. }),
        "the held lock answers with its own variant: {error}"
    );
    let words = error.to_string();
    assert!(
        words.contains("Inference Brain") && words.contains(&lock.display().to_string()),
        "the message names the app and the lock: {words}"
    );
    assert!(!harness.daemon_spawned(), "a refused core spawns no daemon");
    assert!(sink.events().is_empty(), "a refused core publishes nothing");
}

#[test]
fn quit_asks_for_shutdown_and_waits_for_exit() {
    let harness = Harness::new("quit-attached");
    let answers = Answers {
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, fake, sink) = attach(&harness, answers);
    fake.wait_for_polls(1);
    let polled = fake.polls();
    core.quit(Duration::from_secs(5)).expect("quit");
    assert!(
        fake.saw("POST /shutdown"),
        "quitting an attached daemon asks it to shut down"
    );
    assert!(
        !harness.socket.exists(),
        "quit waits for the daemon's exit, and the socket is gone"
    );
    assert_eq!(
        sink.connections().last(),
        Some(&ConnectionState::Gone),
        "the shell is told the daemon is gone, not left on lost"
    );
    // negative assertion: bounded observation window (the poller stopped with the core)
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fake.polls(), polled, "quit leaves no poller running");
}

#[test]
fn quit_kills_a_daemon_that_ignores_shutdown_at_the_deadline() {
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let pid = harness.daemon_pid();
    assert!(is_running(pid));
    core.quit(DEADLINE).expect("quit returns by its deadline");
    assert!(
        !is_running(pid),
        "a daemon that ignores the shutdown is killed at the deadline"
    );
}

#[test]
fn force_quit_does_not_wait() {
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let pid = harness.daemon_pid();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        core.force_quit();
        let _ = tx.send(());
    });
    rx.recv_timeout(SWIFT)
        .expect("force_quit returns while the daemon it owns is still alive");
    assert!(!is_running(pid), "force_quit killed the daemon it owns");
}

#[test]
fn quit_while_a_switch_is_in_flight_still_exits() {
    let switching = status_switching();
    let answers = Answers {
        status: switching.clone(),
        dashboards: vec![dashboard_with(&switching, "full")],
        // a daemon that is switching takes its time to answer the shutdown, and then ignores it
        shutdown_slowly: true,
        ..Answers::up()
    };
    let (core, sink, harness, _keeper) = spawned(true, answers);
    let pid = harness.daemon_pid();
    let watching = Arc::clone(&sink);
    wait_until("a poll that answers the switch", PATIENCE, move || {
        watching.views().iter().any(|view| {
            view.component("status")
                .is_some_and(|status| status["transition"]["phase"] == "switching")
        })
    });
    let views = sink.views();
    let view = views
        .iter()
        .find(|view| {
            view.component("status")
                .is_some_and(|status| status["transition"]["phase"] == "switching")
        })
        .expect("a poll answered while the switch ran");
    let status = view.component("status").expect("the status component");
    assert_eq!(
        status["transition"]["state"].as_str(),
        Some("running"),
        "the view the shell renders carries the switch in flight"
    );
    core.quit(DEADLINE).expect("quit returns by its deadline");
    assert!(
        !is_running(pid),
        "a switch in flight does not keep the daemon alive past the deadline"
    );
}

#[test]
fn a_core_moves_between_the_threads_of_its_shell() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<DesktopCore>();
    assert_send_sync::<DesktopOptions>();
    assert_send_sync::<Arc<DesktopCore>>();
}

#[test]
fn an_owned_daemon_that_left_its_last_words_is_told_gone_with_the_reason() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
    let pid = harness.daemon_pid();
    let watching = Arc::clone(&sink);
    wait_until("the first view", PATIENCE, move || {
        !watching.views().is_empty()
    });
    // what the daemon writes as it dies; the clock of a file system is coarse, so the time is set
    let words = harness.dir.write(
        "logs/daemon-last-words.txt",
        "error: the model server closed its port\n",
    );
    std::fs::OpenOptions::new()
        .write(true)
        .open(&words)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    drop(keeper);
    crate::platform::process::signal_pid(
        crate::units::Pid::from(pid),
        crate::platform::process::Scope::Process,
        crate::platform::process::Signal::Kill,
    )
    .expect("kill the daemon");
    let watching = Arc::clone(&sink);
    wait_until("the exit is seen", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Gone)
    });

    let reasons: Vec<Option<String>> = sink
        .notices()
        .into_iter()
        .filter_map(|notice| match notice {
            Notice::DaemonGone { reason } => Some(reason),
            _ => None,
        })
        .collect();
    assert_eq!(
        reasons,
        vec![Some("the model server closed its port".to_owned())]
    );
    core.force_quit();
}

#[test]
fn an_owned_daemon_that_exits_settles_on_gone_and_stays_there() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
    let pid = harness.daemon_pid();
    let watching = Arc::clone(&sink);
    wait_until("the first view", PATIENCE, move || {
        !watching.views().is_empty()
    });
    // the daemon dies: its socket goes with it, and the process is reaped by its owner
    drop(keeper);
    crate::platform::process::signal_pid(
        crate::units::Pid::from(pid),
        crate::platform::process::Scope::Process,
        crate::platform::process::Signal::Kill,
    )
    .expect("kill the daemon");
    let watching = Arc::clone(&sink);
    wait_until("the exit is seen", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Gone)
    });
    let polled = sink.events().len();
    // negative assertion: bounded observation window (dozens of polls at the pace of the test)
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        sink.connection_events(),
        vec![ConnectionState::Connected, ConnectionState::Gone],
        "one Gone, no Lost/Gone flapping, and not one event per poll"
    );
    assert_eq!(
        sink.notices()
            .iter()
            .filter(|notice| matches!(notice, Notice::DaemonGone { .. }))
            .count(),
        1,
        "the daemon's end is one notice"
    );
    assert!(
        sink.events().len() <= polled + 1,
        "a dead daemon publishes nothing more once it is gone"
    );
    assert_eq!(core.connection(), ConnectionState::Gone);
    core.force_quit();
}

#[test]
fn a_save_catalog_through_the_core_lands_in_the_catalog_the_daemon_runs() {
    // a daemon the core started runs the catalog it was started with: app.toml's `config`
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let id = core
        .dispatch(ProductAction::SaveSettings {
            settings: serde_json::json!({"default_port": 8082}),
        })
        .expect("the action is queued");
    wait_until("the job to settle", PATIENCE, || {
        core.product_snapshot()
            .jobs
            .iter()
            .any(|job| job.id == id && job.status == JobStatus::Succeeded)
    });
    let written = std::fs::read_to_string(harness.catalog_path()).expect("the daemon's catalog");
    assert!(
        written.contains("8082"),
        "the edit is in the file app.toml names: {written}"
    );
    assert!(
        !harness
            .data_root
            .join("inference-brain.models.toml")
            .exists(),
        "no second catalog is made in the user's data directory"
    );
    assert_eq!(
        core.product_snapshot().paths.catalog,
        harness.catalog_path(),
        "the product service describes the catalog the daemon runs"
    );
    core.force_quit();
}

#[test]
fn product_events_keep_flowing_while_the_daemon_is_down() {
    let harness = Harness::new("product-down");
    let (core, fake, sink) = {
        let fake = FakeDaemon::serving(&harness, Answers::up());
        let sink = RecordingSink::shared();
        let core = harness
            .start_at(harness.options(), quick_paces(), &sink)
            .expect("the core starts against a daemon that answers");
        (core, fake, sink)
    };
    fake.wait_for_polls(2);
    fake.go_offline();
    let watching = Arc::clone(&sink);
    wait_until("the connection is lost", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Lost)
    });
    let seen = sink.products().len();
    let id = core.dispatch(ProductAction::Refresh).expect("a job");
    let watching = Arc::clone(&sink);
    wait_until(
        "a product event for a job that ran with no daemon",
        PATIENCE,
        move || {
            watching.products().iter().skip(seen).any(|snapshot| {
                snapshot.jobs.iter().any(|job| {
                    job.id == id
                        && job.status != JobStatus::Queued
                        && job.status != JobStatus::Running
                })
            })
        },
    );
    assert!(
        sink.events()
            .iter()
            .any(|event| matches!(event, DesktopEvent::Product(_))),
        "product events are events"
    );
    core.force_quit();
}

/// The `app.lock` of the run can be taken again. A child that a parallel test forks can inherit
/// the descriptor until its exec, so the lock is looked at for a moment, not once.
fn assert_lock_released(harness: &Harness) {
    let path = harness.state_dir.join("app.lock");
    wait_until(
        "the lock of the refused start to be free",
        PATIENCE,
        move || crate::app::lock::acquire(&path).is_ok(),
    );
}

/// Starts a quit with a long deadline on a thread of its own, and returns once the daemon has been
/// asked to go: the wait that a Force stop has to cut short is the one under way.
fn quitting(
    core: &Arc<DesktopCore>,
    harness: &Harness,
    deadline: Duration,
) -> JoinHandle<Result<(), DesktopError>> {
    let quitter = Arc::clone(core);
    let thread = std::thread::spawn(move || quitter.quit(deadline));
    let marker = harness.shutdown_marker();
    wait_until("the shutdown request to arrive", PATIENCE, move || {
        marker.exists()
    });
    thread
}

#[test]
fn force_stop_cuts_a_running_quit_short() {
    let (core, sink, harness, _keeper) = spawned(true, Answers::up());
    let core = Arc::new(core);
    let pid = harness.daemon_pid();
    let quit = quitting(&core, &harness, Duration::from_secs(150));
    // negative assertion: bounded observation window (a quit that waits on a stuck daemon is
    // still waiting; its deadline is 150 seconds away)
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        is_running(pid),
        "the quit is waiting on a daemon that will not go"
    );
    assert!(!quit.is_finished(), "the quit has not given up");
    // the Force stop returns by itself: a quit that waited for its 150 seconds would hold it up
    let (done_tx, done_rx) = mpsc::channel();
    let forcing = Arc::clone(&core);
    std::thread::spawn(move || {
        forcing.force_quit();
        let _ = done_tx.send(()); // best effort: the test may have given up
    });
    done_rx
        .recv_timeout(PATIENCE)
        .expect("the force stop returns while the quit still has minutes to wait");
    assert!(!is_running(pid), "the force stop killed the daemon it owns");
    let outcome = quit.join().expect("the quit thread ends");
    assert!(
        outcome.is_ok(),
        "the quit ended with the daemon gone: {outcome:?}"
    );
    assert_eq!(sink.connections().last(), Some(&ConnectionState::Gone));
}

#[test]
fn a_second_quit_is_told_one_is_under_way() {
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let core = Arc::new(core);
    let quit = quitting(&core, &harness, Duration::from_secs(150));
    let error = core
        .quit(DEADLINE)
        .expect_err("two quits are not two stops");
    assert!(matches!(error, DesktopError::AlreadyStopping), "{error}");
    core.force_quit();
    quit.join()
        .expect("the quit thread ends")
        .expect("the first quit ended with the daemon gone");
}

#[test]
fn a_force_stop_with_no_quit_asks_for_nothing_and_kills_what_it_owns() {
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let pid = harness.daemon_pid();
    core.force_quit();
    assert!(!is_running(pid));
    assert!(
        !harness.shutdown_marker().exists(),
        "a force stop does not send the shutdown request it is cutting short"
    );
}

#[test]
fn a_quit_stops_a_daemon_that_answers_after_the_one_we_owned_exited() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
    let pid = harness.daemon_pid();
    drop(keeper);
    crate::platform::process::signal_pid(
        crate::units::Pid::from(pid),
        crate::platform::process::Scope::Process,
        crate::platform::process::Signal::Kill,
    )
    .expect("kill the daemon");
    let watching = Arc::clone(&sink);
    wait_until("the exit is seen", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Gone)
    });
    assert!(!core.owns_daemon(), "an exited child is nobody's");
    // another program starts a daemon on the socket
    let successor = FakeDaemon::serving(
        &harness,
        Answers {
            shutdown_closes: true,
            ..Answers::up()
        },
    );
    core.quit(Duration::from_secs(5)).expect("quit");
    assert!(
        successor.saw("POST /shutdown"),
        "a Quit does not leave a daemon that answers running"
    );
}

#[test]
fn start_daemon_brings_a_gone_daemon_back() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
    let old = harness.daemon_pid();
    drop(keeper);
    crate::platform::process::signal_pid(
        crate::units::Pid::from(old),
        crate::platform::process::Scope::Process,
        crate::platform::process::Signal::Kill,
    )
    .expect("kill the daemon");
    let watching = Arc::clone(&sink);
    wait_until("the exit is seen", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Gone)
    });
    // the next daemon announces itself the way the first one did
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));
    core.start_daemon().expect("the daemon starts again");
    let (second, done) = binder.join().expect("the second fake is bound");
    let new = harness.daemon_pid();
    assert_ne!(new, old, "a new daemon, not the old one");
    assert!(
        is_running(new) && core.owns_daemon(),
        "and the core owns it"
    );
    let watching = Arc::clone(&sink);
    wait_until("the connection comes back", PATIENCE, move || {
        watching.connections().last() == Some(&ConnectionState::Connected)
    });
    assert!(
        core.start_daemon().is_ok(),
        "a daemon that runs is left alone"
    );
    assert_eq!(harness.daemon_pid(), new);
    core.force_quit();
    assert!(!is_running(new));
    drop(done);
    second.join().expect("the second keeper ends");
}

#[test]
fn start_daemon_is_refused_by_a_window_that_only_attaches() {
    let harness = Harness::new("attach-only-start");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        attach_only: true,
        ..harness.options()
    };
    let core = harness.start(options, &sink).expect("attach");
    let error = core
        .start_daemon()
        .expect_err("attach-only never starts one");
    assert!(
        matches!(error, DesktopError::NoDaemonStart { .. }),
        "{error}"
    );
    drop(fake);
    assert!(!harness.daemon_spawned());
}

#[test]
fn start_daemon_is_refused_once_a_quit_has_begun() {
    let (core, _sink, harness, _keeper) = spawned(true, Answers::up());
    let core = Arc::new(core);
    let quit = quitting(&core, &harness, Duration::from_secs(150));
    let error = core
        .start_daemon()
        .expect_err("a daemon is not started while one is stopped");
    assert!(
        matches!(error, DesktopError::NoDaemonStart { .. }),
        "{error}"
    );
    core.force_quit();
    quit.join().expect("quit thread").expect("quit");
}

#[test]
fn the_window_cannot_start_a_second_owner_or_touch_the_token_through_dispatch() {
    let harness = Harness::new("dispatch-refusals");
    let answers = Answers {
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, answers);
    let jobs = core.product_snapshot().jobs.len();
    let refused = [
        ProductAction::Control {
            command: ControlAction::StartSupervisor,
        },
        ProductAction::Control {
            command: ControlAction::AttachSupervisor {
                allow_lifecycle: false,
            },
        },
        ProductAction::Control {
            command: ControlAction::Request {
                method: "POST".into(),
                path: "/shutdown".into(),
                body: serde_json::Value::Null,
            },
        },
        ProductAction::StoreCredential {
            name: "gateway-token".into(),
            value: "a token the window chose".into(),
        },
        ProductAction::RemoveCredential {
            name: "gateway-token".into(),
        },
    ];
    for action in refused {
        let error = core.dispatch(action).expect_err("a shut door");
        assert!(matches!(error, DesktopError::Refused { .. }), "{error}");
    }
    assert_eq!(
        core.product_snapshot().jobs.len(),
        jobs,
        "a refused action queues nothing"
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn an_attach_only_start_with_no_daemon_is_nothing_to_attach_and_spawns_nothing() {
    let harness = Harness::new("nothing-to-attach");
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        attach_only: true,
        ..harness.options()
    };
    let error = harness
        .start(options, &sink)
        .expect_err("nothing answers on the socket");
    assert!(
        matches!(error, DesktopError::NothingToAttach { .. }),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .contains(&harness.socket.display().to_string())
    );
    assert!(!harness.daemon_spawned());
    assert_lock_released(&harness);
}

#[test]
fn a_session_start_with_the_toggle_off_is_a_plain_refusal() {
    let harness = Harness::new("autostart-off");
    let config = std::fs::read_to_string(&harness.app_config).expect("app.toml");
    std::fs::write(
        &harness.app_config,
        config.replace("autostart = true", "autostart = false"),
    )
    .expect("turn the toggle off");
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        autostart_launch: true,
        ..harness.options()
    };
    let error = harness
        .start(options, &sink)
        .expect_err("the toggle is off");
    assert!(matches!(error, DesktopError::AutostartDisabled), "{error}");
    assert!(!harness.daemon_spawned());
}

#[test]
fn a_start_that_fails_before_the_spawn_spawns_nothing_and_frees_the_lock() {
    let harness = Harness::new("start-fails-early");
    // the catalog the daemon would load does not parse: the product service cannot open on it
    std::fs::write(harness.catalog_path(), b"this is [not toml").expect("a broken catalog");
    let sink = RecordingSink::shared();
    let error = harness
        .start(harness.spawning(harness.spawned_daemon(true)), &sink)
        .expect_err("the service cannot open");
    assert!(matches!(error, DesktopError::Product { .. }), "{error}");
    assert!(
        !harness.daemon_spawned(),
        "nothing is started before everything that can fail without a process has run"
    );
    assert_lock_released(&harness);
    assert!(sink.events().is_empty(), "a refused core publishes nothing");
}

#[test]
fn a_daemon_a_failed_start_opened_is_stopped_before_the_lock_goes() {
    let harness = Harness::new("start-fails-late");
    let app = AppConfig::load(&harness.app_config).expect("app.toml");
    let control = harness.spawned_daemon(true);
    let marker = harness.spawn_marker();
    let socket = harness.socket.clone();
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));
    let lock = crate::app::lock::acquire(&harness.state_dir.join("app.lock")).expect("lock");
    let child = DaemonChild::start(&app, &control).expect("the daemon starts");
    let (keeper, done) = binder.join().expect("the fake is bound");
    let pid = harness.daemon_pid();
    assert!(child.is_owned() && is_running(pid));
    {
        // a start that failed after the spawn: the guard goes out of scope, then the lock
        let _failed = Spawned::of(child);
    }
    assert!(!is_running(pid), "a failed start leaves no daemon behind");
    drop(lock);
    drop(done);
    keeper.join().expect("the keeper ends");
}

#[test]
fn a_daemon_a_failed_start_only_attached_to_is_left_running() {
    let harness = Harness::new("start-fails-attached");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let app = AppConfig::load(&harness.app_config).expect("app.toml");
    let child = DaemonChild::start(&app, &harness.never_daemon()).expect("attach");
    assert!(!child.is_owned());
    drop(Spawned::of(child));
    assert!(
        crate::protocol::client::ControlClient::new(&harness.socket).ping(),
        "an attached daemon is not ours to stop"
    );
    drop(fake);
}

#[test]
fn a_ui_toml_that_is_a_directory_no_longer_stops_the_start() {
    // the reviewer's probe: the preferences file cannot be read
    let harness = Harness::new("prefs-directory");
    std::fs::create_dir_all(harness.prefs_path()).expect("a directory in the place of ui.toml");
    let (core, sink, harness, _keeper) =
        spawned_in(harness, true, Answers::up(), Paces::DOCUMENTED);
    assert_eq!(core.prefs(), super::prefs::UiPrefs::default());
    assert_eq!(
        sink.notices()
            .into_iter()
            .filter(|notice| matches!(notice, Notice::PrefsRestored { .. }))
            .count(),
        1,
        "the window opens on the defaults and says why"
    );
    let pid = harness.daemon_pid();
    assert!(core.owns_daemon() && is_running(pid));
    core.force_quit();
    assert!(!is_running(pid));
}

#[test]
fn the_lifecycle_attach_is_made_again_when_the_daemon_comes_back() {
    let harness = Harness::new("reattach");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(harness.options(), quick_paces(), &sink)
        .expect("the core starts against a daemon that answers");
    let allowed = |core: &DesktopCore| core.product_snapshot().attached_lifecycle_allowed;
    wait_until("the first attach", PATIENCE, || allowed(&core));
    // the window asks the daemon to shut down: the service lets go of the lifecycle controls
    let id = core
        .dispatch(ProductAction::Control {
            command: ControlAction::Shutdown,
        })
        .expect("a shutdown is part of the vocabulary");
    wait_until("the shutdown job to settle", PATIENCE, || {
        core.product_snapshot()
            .jobs
            .iter()
            .any(|job| job.id == id && job.status == JobStatus::Succeeded)
    });
    assert!(!allowed(&core), "the controls are given up with the daemon");
    // the daemon is gone, and another comes back on the socket
    fake.go_offline();
    let watching = Arc::clone(&sink);
    wait_until("the connection is lost", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Lost)
    });
    fake.come_online();
    wait_until("the controls are granted again", PATIENCE, || {
        allowed(&core)
    });
    assert_eq!(core.connection(), ConnectionState::Connected);
    core.force_quit();
}

#[test]
fn the_reads_a_view_pulls_on_a_timer_are_tagged_like_the_polls() {
    let harness = Harness::new("read-tags");
    let answers = Answers {
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, fake, _sink) = attach(&harness, answers);
    core.gateway().expect("the gateway read");
    core.telemetry_history().expect("the history read");
    core.telemetry_requests().expect("the requests read");
    for route in [
        "GET /gateway",
        "GET /telemetry/history",
        "GET /telemetry/requests",
    ] {
        let request = fake
            .requests()
            .into_iter()
            .find(|request| request.starts_with(route))
            .unwrap_or_else(|| panic!("the fake saw no {route}"));
        assert!(
            request.contains("X-Inference-Brain-Client: gui-poll"),
            "{route} would crowd the request history: {request}"
        );
    }
    core.quit(Duration::from_secs(5)).expect("quit");
}
