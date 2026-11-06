//! `DesktopCore::restart_daemon`: the shell stops the daemon it owns and starts the idle one again,
//! and a window that may not stop or start a daemon is refused. The daemon is a bash script the
//! core spawns, and its socket is a fake the test serves.

use super::core::{DesktopCore, DesktopOptions};
use super::core_tests::spawned;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Gate, Harness, RecordingSink, dashboard_document, quick_paces,
    status_naming_nothing,
};
use super::error::DesktopError;
use super::events::ConnectionState;
use super::restart_guard::RestartBusy;
use crate::product::{ControlAction, JobStatus, ProductAction};
use crate::testkit::backend::write_fake_server;
use crate::testkit::{PATIENCE, is_running, wait_until};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// A daemon that leaves when the shutdown marker appears and takes the marker with it, so the
/// next daemon the core spawns does not find a shutdown already asked for.
fn leaving_daemon(harness: &Harness) -> std::path::PathBuf {
    let path = harness.dir.join("leaving-daemon.sh");
    write_fake_server(
        &path,
        &format!(
            "#!/usr/bin/env bash\necho $$ > '{pid}'\ntouch '{ran}'\nwhile [ ! -f '{marker}' ]; do sleep 0.05; done\nrm -f '{marker}'\n",
            pid = harness.daemon_pid_file().display(),
            ran = harness.spawn_marker().display(),
            marker = harness.shutdown_marker().display(),
        ),
    );
    path
}

/// The thread that keeps a fake socket answering, and the channel whose end stops it.
type Keeper = (JoinHandle<()>, mpsc::Sender<()>);

/// Ends the fake socket of a daemon that is going: the restart is about to replace it.
fn end(keeper: Keeper) {
    let (thread, done) = keeper;
    drop(done);
    thread.join().expect("the keeper thread ends");
}

/// A core that spawned [`leaving_daemon`] and the fake socket that speaks for it.
fn core_on_a_leaving_daemon(harness: &Harness) -> (DesktopCore, Arc<RecordingSink>, Keeper) {
    core_on_a_leaving_daemon_answering(harness, Answers::up())
}

/// [`core_on_a_leaving_daemon`] whose fake socket answers `answers`, and leaves when asked to.
fn core_on_a_leaving_daemon_answering(
    harness: &Harness,
    answers: Answers,
) -> (DesktopCore, Arc<RecordingSink>, Keeper) {
    let answers = Answers {
        shutdown_marker: Some(harness.shutdown_marker()),
        shutdown_closes: true,
        ..answers
    };
    let options = harness.spawning(leaving_daemon(harness));
    let sink = RecordingSink::shared();
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let (bound_tx, bound_rx) = mpsc::channel();
    let binder = std::thread::spawn(move || {
        let _ = bound_tx.send(FakeDaemon::serving_when(marker, socket, answers));
    });
    let core = harness
        .start_at(options, quick_paces(), &sink)
        .expect("the core starts on the daemon it spawned");
    let (keeper, done) = bound_rx
        .recv_timeout(PATIENCE)
        .expect("the socket of the spawned daemon answers");
    binder.join().expect("the binding thread ends");
    (core, sink, (keeper, done))
}

#[test]
fn restart_daemon_stops_the_daemon_it_owns_and_starts_the_idle_one_again() {
    let harness = Harness::new("restart-daemon");
    let (core, sink, keeper) = core_on_a_leaving_daemon(&harness);
    let old = harness.daemon_pid();
    assert!(is_running(old) && core.owns_daemon());
    // the daemon of the restart announces itself the way the first one did
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));

    core.restart_daemon().expect("the daemon restarts");

    end(keeper);
    let (second, done) = binder.join().expect("the second fake is bound");
    let new = harness.daemon_pid();
    assert_ne!(new, old, "a new daemon, not the old one");
    assert!(!is_running(old), "the old daemon is gone");
    assert!(
        is_running(new) && core.owns_daemon(),
        "and the core owns the new one"
    );
    let watching = Arc::clone(&sink);
    wait_until("the connection comes back", PATIENCE, move || {
        watching.connections().last() == Some(&ConnectionState::Connected)
    });
    core.force_quit();
    assert!(!is_running(new));
    drop(done);
    second.join().expect("the second keeper ends");
}

#[test]
fn the_window_s_restart_is_a_finished_job() {
    let harness = Harness::new("restart-daemon-job");
    let (core, _sink, keeper) = core_on_a_leaving_daemon(&harness);
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");
    let (marker, socket) = (harness.spawn_marker(), harness.socket);
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));

    let id = core
        .dispatch(ProductAction::Control {
            command: ControlAction::RestartDaemon,
        })
        .expect("the restart is queued and done");

    let job = core
        .product_snapshot()
        .jobs
        .into_iter()
        .find(|job| job.id == id)
        .expect("the job is in the snapshot");
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    assert_eq!(job.result, Some(serde_json::json!({"restarted": true})));
    end(keeper);
    let (second, done) = binder.join().expect("the second fake is bound");
    core.force_quit();
    drop(done);
    second.join().expect("the second keeper ends");
}

#[test]
fn restart_daemon_is_refused_by_a_window_that_only_attaches() {
    let harness = Harness::new("attach-only-restart");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        attach_only: true,
        ..harness.options()
    };
    let core = harness.start(options, &sink).expect("attach");

    let error = core
        .restart_daemon()
        .expect_err("attach-only never stops one");

    assert!(
        matches!(error, DesktopError::NoDaemonStart { .. }),
        "{error}"
    );
    assert!(
        !fake.saw("POST /shutdown"),
        "the daemon of the owner was left alone"
    );
    assert!(!harness.daemon_spawned());
}

#[test]
fn restart_daemon_is_refused_once_a_quit_has_begun() {
    let (core, _sink, _harness, _keeper) = spawned(true, Answers::up());
    core.force_quit();

    let error = core
        .restart_daemon()
        .expect_err("nothing is restarted while the shell stops");

    assert!(
        matches!(error, DesktopError::NoDaemonStart { .. }),
        "{error}"
    );
}

/// What a refused restart leaves behind: the daemon still running, still the core's, and never
/// asked to go.
fn assert_left_running(core: &DesktopCore, harness: &Harness, old: u32) {
    assert!(is_running(old), "the daemon was left running");
    assert!(
        !harness.shutdown_marker().exists(),
        "and was not asked to shut down"
    );
    assert!(core.owns_daemon(), "and is still the core's");
}

/// A restart asked while `answers` describe the daemon is refused with the words `busy` accepts.
fn refused_while(label: &str, answers: Answers, busy: impl Fn(&RestartBusy) -> bool) {
    let harness = Harness::new(label);
    let (core, _sink, keeper) = core_on_a_leaving_daemon_answering(&harness, answers);
    let old = harness.daemon_pid();
    core.dashboard().expect("the newest dashboard");

    let error = core.restart_daemon().expect_err("a restart is refused");

    match &error {
        DesktopError::RestartBusy(reason) if busy(reason) => {}
        other => panic!("not the refusal asked for: {other}"),
    }
    assert_left_running(&core, &harness, old);
    core.force_quit();
    end(keeper);
}

#[test]
fn restart_daemon_is_refused_while_a_gpu_lease_is_held() {
    let status = r#"{"state":"running","model":"first-model","lease":{"holders":[{"id":"1","holder":"game","pid":7}]},"request_telemetry":{"gateway":{"in_flight":0}}}"#;

    refused_while(
        "restart-lease",
        Answers::with_status(status.to_owned()),
        |busy| matches!(busy, RestartBusy::LeaseHeld { holder } if holder == "game"),
    );
}

#[test]
fn restart_daemon_is_refused_while_a_model_waits_for_the_card() {
    let status = r#"{"state":"stopped","lease":{"holders":[],"resume":{"model":"first-model","need_mib":9000}},"request_telemetry":{"gateway":{"in_flight":0}}}"#;

    refused_while(
        "restart-lease-resume",
        Answers::with_status(status.to_owned()),
        |busy| matches!(busy, RestartBusy::LeaseResume { model } if model == "first-model"),
    );
}

#[test]
fn restart_daemon_is_refused_while_a_switch_is_under_way() {
    let status = r#"{"state":"running","model":"first-model","transition":{"generation":7,"phase":"loading","requested_model":"second-model","active_model":"first-model","error":null,"state":"running","action":"second-model"},"request_telemetry":{"gateway":{"in_flight":0}}}"#;

    refused_while(
        "restart-switch",
        Answers::with_status(status.to_owned()),
        |busy| *busy == RestartBusy::Switch,
    );
}

#[test]
fn restart_daemon_is_refused_while_a_context_probe_runs() {
    let document = dashboard_document("full").replace(
        r#""context_probe":{"active":null}"#,
        r#""context_probe":{"active":{"id":4,"model":"first-model","status":"running"}}"#,
    );
    let answers = Answers {
        dashboards: vec![document],
        ..Answers::up()
    };

    refused_while("restart-probe", answers, |busy| *busy == RestartBusy::Probe);
}

#[test]
fn restart_daemon_is_refused_while_a_job_of_the_window_is_running() {
    let harness = Harness::new("restart-job");
    let gate = Gate::closed();
    let answers = Answers {
        post_gate: Some(gate.clone()),
        ..Answers::up()
    };
    let (core, _sink, keeper) = core_on_a_leaving_daemon_answering(&harness, answers);
    let old = harness.daemon_pid();
    core.dashboard().expect("the newest dashboard");
    // a request the daemon has not answered: the job is still open
    core.dispatch(ProductAction::Control {
        command: ControlAction::Unload,
    })
    .expect("the job is queued");
    wait_until("the daemon to hold the job's request", PATIENCE, || {
        gate.entered() == 1
    });

    let error = core.restart_daemon().expect_err("a restart is refused");

    assert!(
        matches!(&error, DesktopError::RestartBusy(RestartBusy::Job { .. })),
        "{error}"
    );
    assert_left_running(&core, &harness, old);
    gate.open();
    core.force_quit();
    end(keeper);
}

#[test]
fn restart_daemon_with_no_catalog_leaves_the_daemon_running() {
    let harness = Harness::new("restart-no-catalog");
    let (core, _sink, keeper) = core_on_a_leaving_daemon(&harness);
    let old = harness.daemon_pid();
    harness.remove_catalog();

    let error = core.restart_daemon().expect_err("there is no catalog");

    assert!(
        matches!(error, DesktopError::CatalogMissing { .. }),
        "{error}"
    );
    assert_left_running(&core, &harness, old);
    core.force_quit();
    end(keeper);
}

/// A core that attached to a daemon it did not start, which answers `answers` and leaves when
/// asked to.
fn core_on_a_foreign_daemon(harness: &Harness, answers: Answers) -> (DesktopCore, FakeDaemon) {
    let fake = FakeDaemon::serving(
        harness,
        Answers {
            shutdown_marker: Some(harness.shutdown_marker()),
            shutdown_closes: true,
            ..answers
        },
    );
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(harness.options(), quick_paces(), &sink)
        .expect("the core attaches");
    assert!(!core.owns_daemon());
    (core, fake)
}

#[test]
fn restart_daemon_leaves_a_foreign_daemon_on_another_catalog_running() {
    let harness = Harness::new("restart-foreign-other");
    let other = harness.dir.join("another.models.toml");
    let (core, fake) = core_on_a_foreign_daemon(&harness, Answers::naming(&other));

    let error = core
        .restart_daemon()
        .expect_err("not the catalog of app.toml");

    assert!(
        matches!(&error, DesktopError::RestartOtherCatalog { runs, .. } if *runs == other),
        "{error}"
    );
    assert!(
        !fake.saw("POST /shutdown"),
        "the daemon was not asked to go"
    );
    assert!(!harness.daemon_spawned());
    core.force_quit();
}

#[test]
fn restart_daemon_leaves_a_foreign_daemon_that_names_no_catalog_running() {
    let harness = Harness::new("restart-foreign-unknown");
    let answers = Answers::with_status(status_naming_nothing());
    let (core, fake) = core_on_a_foreign_daemon(&harness, answers);

    let error = core
        .restart_daemon()
        .expect_err("which catalog is not known");

    assert!(
        matches!(error, DesktopError::RestartCatalogUnknown { .. }),
        "{error}"
    );
    assert!(
        !fake.saw("POST /shutdown"),
        "the daemon was not asked to go"
    );
    assert!(!harness.daemon_spawned());
    core.force_quit();
}

#[test]
fn restart_daemon_replaces_a_foreign_daemon_that_runs_the_catalog_of_app_toml() {
    let harness = Harness::new("restart-foreign-same");
    let catalog = harness.catalog_path();
    let (core, fake) = core_on_a_foreign_daemon(&harness, Answers::naming(&catalog));
    // the daemon of the restart announces itself once the core has spawned it
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder = std::thread::spawn(move || {
        FakeDaemon::serving_when(marker, socket, Answers::naming(&catalog))
    });

    core.restart_daemon().expect("the daemon is replaced");

    assert!(
        fake.saw("POST /shutdown"),
        "the foreign daemon was asked to go"
    );
    assert!(harness.daemon_spawned() && core.owns_daemon());
    let (second, done) = binder.join().expect("the second fake is bound");
    core.force_quit();
    drop(done);
    second.join().expect("the second keeper ends");
}
