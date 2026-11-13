//! A first run, from the core's side: no catalog and so no daemon, a window told `gone` and never
//! `lost`, the setup's first write making the starter catalog, the catalog's first model bringing the
//! idle daemon up by itself (the poller, `idle_start`), attached to the service, the window
//! `connected`, and the start of a model that finds no daemon starting one (`core::first_run`). The
//! daemon is a bash script and a fake socket (`daemon_fixture_tests`); the poller tests at the top
//! hold the rule of `Lost` and `Gone` on its own.

use super::catalog_tests::{mistyped, save_settings};
use super::core::DesktopCore;
use super::core_tests::{DEADLINE, attach, spawned_at};
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, quick_paces, status_naming_nothing, still_paces,
};
use super::error::DesktopError;
use super::events::{ConnectionState, EventSink, Notice};
use super::exit::Exit;
use super::idle_start::{IdleStart, first_model};
use super::poller::{Poller, PollerOptions};
use super::start::Tuning;
use crate::app::config::AppConfig;
use crate::app::daemon_child::DaemonChild;
use crate::backend_kind::BackendKind;
use crate::platform::process::{Scope, Signal, signal_pid};
use crate::product::{
    CatalogState, ControlAction, JobId, JobStatus, ModelDraft, ProductAction, RuntimeOwnership,
    RuntimeRegistration,
};
use crate::sync::LockExt;
use crate::testkit::backend::write_fake_server;
use crate::testkit::{PATIENCE, is_running, wait_until};
use crate::units::Pid;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// A poller over a socket nothing listens on, with the ownership cell as the test fills it.
fn silent_poller(label: &str, holding: bool) -> (Poller, Arc<RecordingSink>, Harness) {
    let harness = Harness::new(label);
    let sink = RecordingSink::shared();
    let options = PollerOptions::of(
        harness.socket.clone(),
        Arc::clone(&sink) as Arc<dyn EventSink>,
        quick_paces(),
    );
    if holding {
        *options.daemon.lock_recover() = Some(DaemonChild::attached(&harness.socket));
    }
    (Poller::start(options), sink, harness)
}

#[test]
fn a_core_that_holds_no_daemon_and_never_heard_one_says_gone_at_once_and_never_lost() {
    let (poller, sink, _harness) = silent_poller("first-run-poller-gone", false);

    wait_until("the first failed poll is told", PATIENCE, || {
        !sink.connection_events().is_empty()
    });
    // negative assertion: bounded observation window (at a 20 ms pace this is a dozen polls, four
    // times the three misses that used to say `lost`)
    std::thread::sleep(Duration::from_millis(250));
    poller.stop();

    assert_eq!(
        sink.connection_events(),
        vec![ConnectionState::Gone],
        "one word, said once: there is no daemon, and none was lost"
    );
}

#[test]
fn a_daemon_the_core_holds_that_never_answers_is_lost_after_three_misses_not_gone() {
    let (poller, sink, _harness) = silent_poller("first-run-poller-held", true);

    wait_until("three misses are told", PATIENCE, || {
        sink.connections().contains(&ConnectionState::Lost)
    });
    poller.stop();

    assert_eq!(
        sink.connections(),
        vec![ConnectionState::Lost],
        "a daemon that is held and silent is the lost one, from the first word"
    );
}

#[test]
fn a_daemon_that_answered_and_then_fell_silent_is_lost_even_when_nothing_is_held() {
    let harness = Harness::new("first-run-poller-silenced");
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let options = PollerOptions::of(
        harness.socket,
        Arc::clone(&sink) as Arc<dyn EventSink>,
        quick_paces(),
    );
    let poller = Poller::start(options);
    wait_until("the first answer", PATIENCE, || {
        sink.connections() == vec![ConnectionState::Connected]
    });

    fake.go_offline();
    wait_until("three misses are told", PATIENCE, || {
        sink.connections().contains(&ConnectionState::Lost)
    });
    poller.stop();

    assert_eq!(
        sink.connections(),
        vec![ConnectionState::Connected, ConnectionState::Lost],
        "it had answered, so its silence is a loss; `gone` is for an exit we saw or none ever there"
    );
}

pub(super) fn adopt_a_program(harness: &Harness) -> ProductAction {
    let program = harness.dir.join("engine/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    ProductAction::AdoptRuntime {
        registration: RuntimeRegistration {
            id: "llama-cpp-1.0".into(),
            backend: BackendKind::LlamaCpp.as_str().into(),
            label: "llama.cpp".into(),
            version: "1.0".into(),
            program,
            runtime_dir: None,
            ownership: RuntimeOwnership::Adopted,
            source: None,
            integrity: None,
            previous: Vec::new(),
        },
    }
}

/// A bash daemon that, like the real one, exits at once when its catalog holds no model: `ib
/// --config <catalog> daemon ...` cannot load a default model that is not a row. With a model it
/// writes its pid and the spawn marker, and leaves when the shutdown marker appears.
pub(super) fn catalog_reading_daemon(harness: &Harness) -> PathBuf {
    let pid = harness.daemon_pid_file().display().to_string();
    let ran = harness.spawn_marker().display().to_string();
    let leave = harness.shutdown_marker().display().to_string();
    let path = harness.dir.join("catalog-reading-daemon.sh");
    write_fake_server(
        &path,
        &format!(
            "#!/usr/bin/env bash\ngrep -q '^\\[\\[models\\]\\]' \"$2\" || exit 1\n\
             echo $$ > '{pid}'\ntouch '{ran}'\n\
             while [ ! -f '{leave}' ]; do sleep 0.05; done\n"
        ),
    );
    path
}

/// The row the setup's model step adds: a file that is there, on the engine adopted before it.
fn register_a_model(harness: &Harness) -> ProductAction {
    let file = harness.dir.join("models/first-model.gguf");
    std::fs::create_dir_all(file.parent().expect("a parent")).expect("the models directory");
    std::fs::write(&file, crate::testkit::WHOLE_GGUF).expect("a model file");
    ProductAction::RegisterModel {
        draft: ModelDraft {
            key: "first-model".into(),
            display_name: "First model".into(),
            backend: BackendKind::LlamaCpp.as_str().into(),
            runtime_id: "llama-cpp-1.0".into(),
            artifact: file,
            model_ref: None,
            context: 4096,
            fields: serde_json::json!({}),
        },
    }
}

fn start_a_model() -> ProductAction {
    ProductAction::Control {
        command: ControlAction::StartModel {
            model: "first-model".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: false,
        },
    }
}

pub(super) fn succeeded(core: &super::core::DesktopCore, id: &JobId) -> bool {
    core.product_snapshot()
        .jobs
        .iter()
        .any(|job| &job.id == id && job.status == JobStatus::Succeeded)
}

#[test]
fn a_first_run_has_no_daemon_the_setup_makes_the_catalog_and_the_first_model_brings_the_daemon_up_by_itself()
 {
    let harness = Harness::new("first-run-flow");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let options = harness.spawning(catalog_reading_daemon(&harness));
    let core = harness
        .start_at(options, quick_paces(), &sink)
        .expect("a first run starts without a catalog");

    // the start: no daemon was opened, and the window is told it is gone, not lost
    wait_until("the window is told there is no daemon", PATIENCE, || {
        core.connection_known() == Some(ConnectionState::Gone)
    });
    assert!(!core.owns_daemon() && !harness.daemon_spawned());
    assert!(matches!(
        core.product_snapshot().catalog_state,
        CatalogState::Missing { .. }
    ));

    // a write that is not the setup's is refused for the missing file and makes none
    match core.dispatch(save_settings()) {
        Err(DesktopError::CatalogMissing { .. }) => {}
        other => panic!("a settings write has no catalog to land in: {other:?}"),
    }
    assert!(!harness.catalog_path().exists());

    // the setup's first write makes the starter catalog and the engine lands in it
    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write is let through");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    let made = std::fs::read_to_string(harness.catalog_path()).expect("the starter catalog");
    assert!(
        made.contains("schema = 2") && made.contains("llama-cpp-1.0"),
        "{made}"
    );
    assert_eq!(core.product_snapshot().catalog_state, CatalogState::Present);
    assert!(
        !core.owns_daemon() && !harness.daemon_spawned(),
        "an engine does not start a daemon: the starter catalog holds no model to load"
    );

    // a start now, before any model, is refused in the words of the setup and spawns nothing
    match core.dispatch(start_a_model()) {
        Err(DesktopError::CatalogUnconfigured { path }) => assert_eq!(path, harness.catalog_path()),
        other => panic!("a catalog with no model cannot start a daemon: {other:?}"),
    }
    assert!(core.start_daemon().is_err() && !harness.daemon_spawned());

    // the model step adds the row, which makes the catalog one a daemon can load: the poller sees
    // the first model and starts the daemon by itself, and the window hears it
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));
    let register = core
        .dispatch(register_a_model(&harness))
        .expect("the model step's write is let through");
    wait_until("the model is registered", PATIENCE, || {
        succeeded(&core, &register)
    });
    assert!(core.product_snapshot().catalog.configured);
    let (keeper, done) = binder.join().expect("the fake is bound");
    let pid = harness.daemon_pid();
    wait_until("the daemon is the core's own", PATIENCE, || {
        core.owns_daemon()
    });
    assert!(is_running(pid));
    wait_until("the window hears the daemon", PATIENCE, || {
        core.connection() == ConnectionState::Connected && !sink.views().is_empty()
    });
    assert!(core.dashboard().is_ok(), "a dashboard is there to read");
    wait_until("the service is attached", PATIENCE, || {
        core.product_snapshot().attached_lifecycle_allowed
    });
    assert_eq!(
        sink.connections(),
        vec![ConnectionState::Gone, ConnectionState::Connected],
        "gone before the setup, connected after it, and never lost in between"
    );

    // the first start of a model finds the daemon there: it spawns no second one, and reaches it
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");
    let start = core
        .dispatch(start_a_model())
        .expect("the start of a model is queued for the daemon there is");
    wait_until("the model start reaches the daemon", PATIENCE, || {
        succeeded(&core, &start)
    });
    assert!(!harness.daemon_spawned(), "no second daemon is started");

    core.force_quit();
    assert!(!is_running(pid));
    drop(done);
    keeper.join().expect("the keeper ends");
}

#[test]
fn a_relaunch_with_a_catalog_that_holds_no_model_opens_the_setup_and_spawns_nothing() {
    let harness = Harness::new("first-run-relaunch");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &sink,
        )
        .expect("a first run starts without a catalog");
    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write is let through");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    // the person quits here: the starter stays, with an engine and no model
    core.force_quit();
    drop(core);

    let again = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &again,
        )
        .expect(
            "the next launch is not a fatal error: the catalog is not one a daemon can load yet",
        );

    wait_until("the window is told there is no daemon", PATIENCE, || {
        core.connection_known() == Some(ConnectionState::Gone)
    });
    assert!(!core.owns_daemon() && !harness.daemon_spawned());
    assert_eq!(core.product_snapshot().catalog_state, CatalogState::Present);
    assert!(!core.product_snapshot().catalog.configured);
    match core.start_daemon() {
        Err(DesktopError::CatalogUnconfigured { path }) => assert_eq!(path, harness.catalog_path()),
        other => panic!("a start before the first model is refused for the setup: {other:?}"),
    }
    match core.restart_daemon() {
        Err(DesktopError::CatalogUnconfigured { .. }) => {}
        other => panic!("so is a restart: {other:?}"),
    }
    assert!(!harness.daemon_spawned());
    assert_eq!(again.connections(), vec![ConnectionState::Gone]);
    core.force_quit();
}

#[test]
fn a_catalog_app_toml_names_not_is_made_beside_it_and_pinned_never_in_the_working_directory() {
    let harness = Harness::new("first-run-pin");
    harness.remove_catalog();
    // an app.toml that names neither the catalog nor the working directory of the daemon
    let text = std::fs::read_to_string(&harness.app_config).expect("app.toml");
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("config =") && !line.starts_with("workdir ="))
        .collect();
    std::fs::write(&harness.app_config, kept.join("\n")).expect("an app.toml without them");
    let product_catalog = harness.dir.join("config/inference-brain.models.toml");
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &sink,
        )
        .expect("a first run starts without a catalog");
    assert_eq!(
        core.product_snapshot().catalog_state,
        CatalogState::Missing {
            path: product_catalog.clone()
        },
        "the catalog this run would make is beside app.toml"
    );

    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write is let through");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });

    assert!(product_catalog.is_file(), "the starter is beside app.toml");
    assert!(
        !harness.dir.join("working-directory").exists(),
        "nothing is made in the working directory"
    );
    let named = crate::app::config::named_in(&harness.app_config);
    assert!(named.config && named.workdir, "app.toml now names both");
    let pinned =
        crate::app::config::AppConfig::load(&harness.app_config).expect("the pinned app.toml");
    assert_eq!(pinned.catalog_path(), product_catalog);
    core.force_quit();
    drop(core);

    // the next launch, from anywhere, reads the same catalog
    let again = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &again,
        )
        .expect("the next launch starts");
    assert_eq!(core.product_snapshot().catalog_state, CatalogState::Present);
    assert_eq!(core.product_snapshot().paths.catalog, product_catalog);
    core.force_quit();
}

#[test]
fn a_model_start_leaves_a_daemon_that_is_held_alone() {
    let harness = Harness::new("first-run-held");
    let (core, fake, _sink) = attach(&harness, Answers::up());

    let start = core
        .dispatch(start_a_model())
        .expect("the start is queued for the daemon there is");
    wait_until("the model start reaches the daemon", PATIENCE, || {
        succeeded(&core, &start)
    });

    assert!(
        fake.saw("POST /switch"),
        "the request went to the daemon that was attached"
    );
    assert!(
        !harness.daemon_spawned(),
        "no second daemon is started beside it"
    );
    core.force_quit();
}

#[test]
fn a_model_start_on_a_first_run_without_a_catalog_is_refused_and_starts_nothing() {
    let (harness, nested) = mistyped("first-run-no-catalog");
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(harness.spawned_daemon(false)),
            quick_paces(),
            &sink,
        )
        .expect("the core starts");

    match core.dispatch(start_a_model()) {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, nested),
        other => panic!("there is no catalog to start a daemon on: {other:?}"),
    }
    assert!(!harness.daemon_spawned() && !core.owns_daemon());
    core.force_quit();
}

#[test]
fn an_attach_only_core_never_starts_a_daemon_for_a_model_start() {
    let harness = Harness::new("first-run-attach-only");
    let fake = FakeDaemon::serving(&harness, Answers::with_status(status_naming_nothing()));
    let sink = RecordingSink::shared();
    let mut options = harness.spawning(harness.spawned_daemon(false));
    options.attach_only = true;
    let core = harness
        .start_at(options, quick_paces(), &sink)
        .expect("the core attaches");

    // the fake names no catalog, so a catalog write is refused; the start itself is not a write
    let start = core
        .dispatch(start_a_model())
        .expect("queued for the daemon attached to");
    wait_until("the model start reaches the daemon", PATIENCE, || {
        succeeded(&core, &start)
    });

    assert!(
        !harness.daemon_spawned(),
        "an attach-only core spawns nothing"
    );
    assert!(fake.saw("POST /switch"));
    core.force_quit();
}

/// A core whose daemon has gone and a model start, on a thread, that has spawned the next daemon
/// and waits for its socket to answer until the test lets it bind.
struct HeldModelStart {
    core: Arc<DesktopCore>,
    jobs_before: usize,
    start: std::thread::JoinHandle<Result<JobId, DesktopError>>,
    bind: mpsc::Sender<()>,
    fake: std::thread::JoinHandle<(std::thread::JoinHandle<()>, mpsc::Sender<()>)>,
}

impl HeldModelStart {
    fn begin() -> (Self, Harness) {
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
        let jobs_before = core.product_snapshot().jobs.len();
        let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
        let (bind, released) = mpsc::channel::<()>();
        let fake = std::thread::spawn(move || {
            let spawned = marker.clone();
            wait_until("the new daemon is spawned", PATIENCE, move || {
                spawned.exists()
            });
            // the answer does not matter: the test sends to bind, or drops the sender
            let _ = released.recv_timeout(PATIENCE);
            FakeDaemon::serving_when(marker, socket, Answers::up())
        });
        let starter = Arc::clone(&core);
        let start = std::thread::spawn(move || starter.dispatch(start_a_model()));
        let spawned = harness.spawn_marker();
        wait_until("the start has spawned its daemon", PATIENCE, move || {
            spawned.exists()
        });
        (
            Self {
                core,
                jobs_before,
                start,
                bind,
                fake,
            },
            harness,
        )
    }

    /// Lets the daemon bind and ends the threads; what the start answered.
    fn finish(self) -> (Result<JobId, DesktopError>, Arc<DesktopCore>, usize) {
        self.bind.send(()).expect("the fake is waiting to bind");
        let answer = self.start.join().expect("the start thread");
        let (keeper, done) = self.fake.join().expect("the fake daemon thread");
        drop(done);
        keeper.join().expect("the keeper ends");
        (answer, self.core, self.jobs_before)
    }
}

#[test]
fn a_quit_that_begins_while_a_model_start_spawns_the_daemon_refuses_the_start_and_queues_nothing() {
    let (held, _harness) = HeldModelStart::begin();
    held.core
        .quit(DEADLINE)
        .expect("the quit finds nothing running and ends");

    let (answer, core, jobs_before) = held.finish();

    match answer {
        Err(DesktopError::NoDaemonStart { .. }) => {}
        other => panic!("a start that a quit cut short is refused: {other:?}"),
    }
    assert_eq!(
        core.product_snapshot().jobs.len(),
        jobs_before,
        "no attach and no start was queued on a daemon that is being stopped"
    );
    assert!(!core.owns_daemon());
}

#[test]
fn a_first_daemon_that_does_not_start_is_told_as_a_notice_for_the_shell_to_log() {
    let harness = Harness::new("first-run-start-fails");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    // an engine of a daemon that exits at once, as one that cannot load its catalog does
    let failing = harness.dir.join("failing-daemon.sh");
    write_fake_server(
        &failing,
        "#!/usr/bin/env bash\necho 'cannot load the catalog' >&2\nexit 3\n",
    );
    let core = harness
        .start_at(harness.spawning(failing), quick_paces(), &sink)
        .expect("a first run starts without a catalog");
    for action in [adopt_a_program(&harness), register_a_model(&harness)] {
        let id = core.dispatch(action).expect("the setup's write");
        wait_until("the setup's write is done", PATIENCE, || {
            succeeded(&core, &id)
        });
    }

    wait_until("the failed start is told", PATIENCE, || {
        sink.notices().iter().any(
            |notice| matches!(notice, Notice::DaemonStartFailed { message } if !message.is_empty()),
        )
    });
    assert!(!core.owns_daemon());
    assert_eq!(core.connection(), ConnectionState::Gone);
    core.force_quit();
}

/// A first run, with its engine adopted and a model registered, whose first daemon the poller
/// spawns and then waits for for as long as a test chooses: the daemon is a script that does not
/// bind a socket, and the wait for it is two minutes. Returns the core and the pid of that daemon.
fn first_daemon_that_never_comes_up(label: &str) -> (DesktopCore, Harness, u32) {
    let harness = Harness::new(label);
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let tuning = Tuning {
        start_timeout: Some(Duration::from_secs(120)),
        ..harness.tuning(quick_paces())
    };
    let core = DesktopCore::start_with(
        harness.spawning(catalog_reading_daemon(&harness)),
        &tuning,
        Arc::clone(&sink) as Arc<dyn EventSink>,
    )
    .expect("a first run starts without a catalog");
    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    let register = core
        .dispatch(register_a_model(&harness))
        .expect("the model step's write");
    wait_until("the model is registered", PATIENCE, || {
        succeeded(&core, &register)
    });
    let spawned = harness.spawn_marker();
    wait_until("the poller has spawned the daemon", PATIENCE, move || {
        spawned.exists()
    });
    let pid = harness.daemon_pid();
    assert!(
        is_running(pid),
        "the daemon is up as a process, and binds no socket"
    );
    (core, harness, pid)
}

/// Runs `stop` on the core on a thread of its own and hands the core back once it has returned: a
/// stop that waits for the daemon of a start with a two-minute wait is never seen to return by a
/// test that waits for it for `PATIENCE`.
fn returns_the_core(core: DesktopCore, stop: fn(DesktopCore) -> DesktopCore) -> DesktopCore {
    let (done, returned) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        // best effort: the test has gone when the receiver has
        let _ = done.send(stop(core));
    });
    let core = returned
        .recv_timeout(PATIENCE)
        .expect("a stop does not wait for a daemon that is not coming");
    thread.join().expect("the stopping thread");
    core
}

#[test]
fn a_force_stop_does_not_wait_for_the_daemon_the_poller_is_starting() {
    let (core, _harness, pid) = first_daemon_that_never_comes_up("first-run-force-start");

    let core = returns_the_core(core, |core| {
        core.force_quit();
        core
    });

    assert!(!is_running(pid), "the daemon that never came up is killed");
    assert!(!core.owns_daemon());
}

#[test]
fn a_quit_does_not_wait_for_the_daemon_the_poller_is_starting_either() {
    let (core, _harness, pid) = first_daemon_that_never_comes_up("first-run-quit-start");

    let core = returns_the_core(core, |core| {
        core.quit(DEADLINE)
            .expect("the quit finds no daemon to stop and ends");
        core
    });

    assert!(!is_running(pid), "the daemon that never came up is killed");
    assert!(!core.owns_daemon());
}

#[test]
fn dropping_a_core_does_not_wait_for_the_daemon_the_poller_is_starting() {
    let (core, _harness, pid) = first_daemon_that_never_comes_up("first-run-drop-start");

    // the drop is the stop: it hands back a core that is gone, so a unit stands for it
    let (done, returned) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        drop(core);
        // best effort: the test has gone when the receiver has
        let _ = done.send(());
    });
    returned
        .recv_timeout(PATIENCE)
        .expect("a drop does not wait for a daemon that is not coming");
    thread.join().expect("the dropping thread");

    assert!(!is_running(pid), "the daemon that never came up is killed");
}

/// The first model starts the first daemon, once: a daemon that has run in this core and was
/// stopped is not started again when the catalog loses its last model and gets one back.
#[test]
fn a_daemon_that_ran_and_was_stopped_is_not_started_again_when_the_catalog_gets_a_model_back() {
    let harness = Harness::new("first-run-stopped-stays");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &sink,
        )
        .expect("a first run starts without a catalog");
    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));
    let register = core
        .dispatch(register_a_model(&harness))
        .expect("the model step's write");
    wait_until("the model is registered", PATIENCE, || {
        succeeded(&core, &register)
    });
    let (keeper, done) = binder.join().expect("the fake is bound");
    wait_until("the daemon is up", PATIENCE, || {
        core.connection() == ConnectionState::Connected
    });

    // the person stops the service: the socket goes and the process exits
    let pid = harness.daemon_pid();
    drop(done);
    keeper.join().expect("the keeper ends");
    signal_pid(Pid::from(pid), Scope::Process, Signal::Kill).expect("stop the daemon");
    wait_until("the stop is seen", PATIENCE, || {
        core.connection() == ConnectionState::Gone && !core.owns_daemon()
    });
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");

    // the last model is removed, and a model is added again, with the daemon stopped
    let remove = core
        .dispatch(ProductAction::RemoveModel {
            key: "first-model".into(),
            delete_artifact: false,
        })
        .expect("the last model is removed");
    wait_until("the model is removed", PATIENCE, || {
        succeeded(&core, &remove)
    });
    assert!(!core.product_snapshot().catalog.configured);
    let again = core
        .dispatch(register_a_model(&harness))
        .expect("a model is added again");
    wait_until("the model is added again", PATIENCE, || {
        succeeded(&core, &again)
    });
    assert!(core.product_snapshot().catalog.configured);

    // negative assertion: bounded observation window (dozens of turns of the poller at its test pace)
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !harness.daemon_spawned() && !core.owns_daemon(),
        "a daemon the person stopped stays stopped: this is not a first model"
    );
    core.force_quit();
}

#[test]
fn a_daemon_that_is_held_is_not_started_again_for_the_first_model() {
    // a config whose socket and catalog are the test's own: a regression of the check must not ping
    // the person's real daemon
    let harness = Harness::new("first-run-held-idle");
    let app = AppConfig::load(&harness.app_config).expect("the harness's app.toml");
    let held = Arc::new(Mutex::new(Some(DaemonChild::attached(&harness.socket))));
    let idle = IdleStart::new(
        Arc::new(Mutex::new(app)),
        harness.never_daemon(),
        Arc::new(Exit::default()),
        held,
    );

    assert!(
        !idle
            .start_for_first_model(&|| false)
            .expect("nothing to start")
    );
    assert!(!harness.daemon_spawned());
}

#[test]
fn only_a_catalog_that_gains_its_first_model_is_a_first_model() {
    assert!(first_model(Some(false), true), "no model, then one");
    assert!(
        !first_model(None, true),
        "configured at the first look: the core's start opened it"
    );
    assert!(
        !first_model(Some(true), true),
        "a second model is not the first"
    );
    assert!(!first_model(Some(false), false), "nothing changed");
    assert!(!first_model(Some(true), false), "a model removed");
}

/// A first run whose catalog was deleted again while a daemon of this core (an older one, that names
/// no catalog) runs: the setup's first write must not make the file under a daemon.
#[test]
fn the_setups_first_write_makes_no_catalog_while_a_daemon_is_held() {
    let harness = Harness::new("first-run-held-door");
    let (core, _fake, _sink) = attach(&harness, Answers::with_status(status_naming_nothing()));
    harness.remove_catalog();

    match core.dispatch(adopt_a_program(&harness)) {
        Err(DesktopError::AttachedCatalogUnknown { .. }) => {}
        other => panic!("a daemon that names no catalog refuses the write: {other:?}"),
    }
    assert!(!harness.catalog_path().exists(), "nothing is made under it");
    core.force_quit();
}

#[test]
fn the_setups_first_write_makes_no_catalog_under_a_daemon_this_core_started_that_names_none() {
    let (core, _sink, harness, _keeper) = spawned_at(
        false,
        Answers::with_status(status_naming_nothing()),
        quick_paces(),
    );
    harness.remove_catalog();

    match core.dispatch(adopt_a_program(&harness)) {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, harness.catalog_path()),
        other => panic!("a daemon of ours is running: the file is not made under it: {other:?}"),
    }
    assert!(!harness.catalog_path().exists());
    core.force_quit();
}

#[test]
fn the_setups_first_write_makes_no_file_at_the_path_a_daemon_that_has_gone_once_named() {
    let harness = Harness::new("first-run-left-behind");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &sink,
        )
        .expect("a first run starts without a catalog");
    // somebody else's daemon names a catalog of its own, which is not there either, and then exits
    let elsewhere = harness.dir.join("elsewhere/inference-brain.models.toml");
    let theirs = FakeDaemon::serving(&harness, Answers::naming(&elsewhere));
    wait_until("the service follows that daemon", PATIENCE, || {
        core.product_snapshot().paths.catalog == elsewhere
    });
    theirs.go_offline();

    match core.dispatch(adopt_a_program(&harness)) {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, elsewhere),
        other => panic!("the file of a daemon that is gone is not ours to make: {other:?}"),
    }
    assert!(!elsewhere.exists(), "nothing is made at the path it named");
    assert!(
        !harness.catalog_path().exists(),
        "nor at the one app.toml names"
    );
    core.force_quit();
}

#[test]
fn the_exit_of_an_owned_daemon_is_told_by_the_poller_even_when_a_model_start_came_first() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), still_paces());
    let pid = harness.daemon_pid();
    wait_until("the first view", PATIENCE, || !sink.views().is_empty());
    // the daemon dies and its socket goes; the poller sleeps for an hour and has not seen it
    drop(keeper);
    signal_pid(Pid::from(pid), Scope::Process, Signal::Kill).expect("kill the daemon");
    wait_until("the daemon is dead", PATIENCE, || !is_running(pid));
    std::fs::remove_file(harness.spawn_marker()).expect("forget the first spawn");

    // a start of a model now finds the handle in the cell: the exit is the poller's to tell
    let _ = core.dispatch(start_a_model());
    assert!(
        !harness.daemon_spawned(),
        "the start did not take the exit away and spawn a second daemon"
    );

    core.poll_now();
    wait_until("the exit is told", PATIENCE, || {
        sink.connections().contains(&ConnectionState::Gone)
    });
    assert!(
        sink.notices()
            .iter()
            .any(|notice| matches!(notice, Notice::DaemonGone { .. })),
        "the window is told the daemon is gone"
    );
    assert_eq!(core.connection(), ConnectionState::Gone);
    core.force_quit();
}

#[test]
fn an_app_toml_that_names_its_catalog_beside_itself_is_never_rewritten() {
    let harness = Harness::new("first-run-named-beside");
    let beside = harness.dir.join("config/inference-brain.models.toml");
    harness.name_the_catalog(&beside.display().to_string());
    harness.remove_catalog();
    // a comment and blank lines that a rewrite of the file would lose
    let text = std::fs::read_to_string(&harness.app_config).expect("app.toml");
    let written = format!("# kept as written\n\n{text}\n\n# the end\n");
    std::fs::write(&harness.app_config, &written).expect("a commented app.toml");
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(
            harness.spawning(catalog_reading_daemon(&harness)),
            quick_paces(),
            &sink,
        )
        .expect("a first run starts without a catalog");

    let adopt = core
        .dispatch(adopt_a_program(&harness))
        .expect("the setup's first write is let through");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });

    assert!(beside.is_file(), "the starter is where app.toml names it");
    assert_eq!(
        std::fs::read_to_string(&harness.app_config).expect("app.toml"),
        written,
        "an app.toml that names the catalog is not touched"
    );
    core.force_quit();
}
