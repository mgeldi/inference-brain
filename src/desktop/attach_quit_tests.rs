//! The Quit of a core that only attaches (`--attach-only`), the fact the "Stopping" state is told
//! from, and the two things a window that is built again asks of the core: the page it closed on
//! and where the connection stands.
//!
//! `--attach-only` is documented as never starting, stopping or touching a daemon of the user's
//! (`docs/development.md`, "The real-window smoke"); the owner's first real run found a Quit that
//! asked such a daemon to shut down and waited for it. A core that attaches in the ordinary way
//! keeps AD-4: its Quit asks (`core_tests::quit_asks_for_shutdown_and_waits_for_exit`).

use super::core::{DesktopCore, DesktopOptions};
use super::core_tests::DEADLINE;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_with, quick_paces,
};
use super::events::ConnectionState;
use super::stop_saves::StopKind;
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;
use std::time::Duration;

/// The running status of the fake: a model that reached `ready`, with a catalog row that names its
/// backend and keeps its prompt cache (`prompt_cache_enabled`: what the daemon writes for a row
/// whose setting, consent and backend all say yes).
fn running_on(backend_kind: &str) -> Answers {
    running_with(backend_kind, r#""state":"ready""#, true)
}

/// The same with the startup `startup` (the inside of the `startup` object) and the row's flag.
fn running_with(backend_kind: &str, startup: &str, prompt_cache_enabled: bool) -> Answers {
    let status = format!(
        r#"{{"state":"running","model":"first-model","startup":{{{startup}}},"request_telemetry":{{"gateway":{{"in_flight":0}}}}}}"#
    );
    let row = format!(
        r#""available":true,"backend_kind":"{backend_kind}","prompt_cache_enabled":{prompt_cache_enabled}"#
    );
    Answers {
        dashboards: vec![dashboard_with(&status, "full").replace(r#""available":true"#, &row)],
        ..Answers::up()
    }
}

/// A core on the fake daemon of `answers`, attaching in the ordinary way or only attaching.
fn attached(
    harness: &Harness,
    answers: Answers,
    attach_only: bool,
) -> (DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let fake = FakeDaemon::serving(harness, answers);
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        attach_only,
        ..harness.options()
    };
    let core = harness
        .start_at(options, quick_paces(), &sink)
        .expect("the core attaches to the daemon that answers");
    (core, fake, sink)
}

#[test]
fn a_quit_that_only_attaches_leaves_the_daemon_alone_and_does_not_wait_for_it() {
    let harness = Harness::new("attach-only-quit");
    // a daemon that would never go: a quit that asked it and waited would end at its deadline with
    // the daemon "stuck", which is not an `Ok`
    let (core, fake, sink) = attached(&harness, running_on("llama-cpp"), true);
    fake.wait_for_polls(1);

    core.quit(DEADLINE)
        .expect("a quit of a core that only attaches ends: it waits for nothing");

    assert!(
        !fake.saw("POST /shutdown"),
        "the daemon of the user's is not asked to shut down"
    );
    assert!(harness.socket.exists(), "and it is still there");
    assert_eq!(
        sink.connections().last(),
        Some(&ConnectionState::Gone),
        "the window is told the poller has stopped, as at the end of any quit"
    );
    let polled = fake.polls();
    // negative assertion: bounded observation window (the poller stopped with the quit)
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fake.polls(), polled, "the quit leaves no poller running");
}

/// This pins a behavior that was already there: a Force stop never asks an attached daemon to shut
/// down, with or without the guard in `DesktopCore::stop_daemon`. The test that needs the guard is
/// the Quit above (`a_quit_that_only_attaches_leaves_the_daemon_alone_and_does_not_wait_for_it`).
#[test]
fn a_force_stop_that_only_attaches_touches_nothing_either() {
    let harness = Harness::new("attach-only-force");
    let (core, fake, _sink) = attached(&harness, running_on("llama-cpp"), true);
    fake.wait_for_polls(1);

    core.force_quit();

    assert!(!fake.saw("POST /shutdown"));
    assert!(harness.socket.exists());
}

#[test]
fn a_quit_that_attaches_in_the_ordinary_way_still_stops_the_daemon() {
    let harness = Harness::new("attach-ordinary-quit");
    let answers = Answers {
        shutdown_closes: true,
        ..running_on("llama-cpp")
    };
    let (core, fake, _sink) = attached(&harness, answers, false);
    fake.wait_for_polls(1);

    core.quit(Duration::from_secs(5)).expect("quit");

    assert!(
        fake.saw("POST /shutdown"),
        "Quit stops Inference Brain (AD-4): the daemon an app attached to is asked to go"
    );
    assert!(!harness.socket.exists(), "and waited for");
}

/// The kind of Quit a core on a fake daemon of `answers` would run.
fn kind_of(name: &str, answers: Answers, attach_only: bool) -> StopKind {
    let harness = Harness::new(name);
    let (core, _fake, _sink) = attached(&harness, answers, attach_only);
    core.dashboard().expect("the first dashboard");
    core.stop_kind()
}

#[test]
fn the_stopping_state_claims_a_save_only_when_the_quit_will_ask_for_one() {
    assert_eq!(
        kind_of("saves-state", running_on("llama-cpp"), false),
        StopKind::SavesMemory,
        "a ready model keeps its prompt cache and the quit asks the daemon to stop"
    );
}

#[test]
fn a_quit_that_leaves_the_daemon_alone_is_not_a_stop() {
    assert_eq!(
        kind_of("saves-state-attach-only", running_on("llama-cpp"), true),
        StopKind::LeavesDaemon,
        "the service stays up by design: no sentence about it shutting down is true"
    );
}

#[test]
fn a_model_that_is_still_loading_saves_nothing_on_a_quit() {
    let loading = running_with("llama-cpp", r#""state":"main_loop""#, true);
    assert_eq!(
        kind_of("saves-state-loading", loading, false),
        StopKind::Plain,
        "`Supervisor::save_prompt_cache` skips a launch that has not reached ready"
    );
}

#[test]
fn a_catalog_with_the_prompt_cache_off_saves_nothing_on_a_quit() {
    let off = running_with("llama-cpp", r#""state":"ready""#, false);
    assert_eq!(
        kind_of("saves-state-cache-off", off, false),
        StopKind::Plain,
        "the setting, the row's consent or the backend said no: nothing is captured on shutdown"
    );
}

#[test]
fn the_page_a_window_closed_on_comes_back_and_only_a_route_is_kept() {
    let harness = Harness::new("route");
    let (core, _fake, _sink) = attached(&harness, Answers::up(), false);
    assert_eq!(core.route(), None, "a first window opens on the start");

    core.remember_route(Some("/models/aster-35b"));
    assert_eq!(core.route().as_deref(), Some("/models/aster-35b"));

    core.remember_route(Some("https://example.org/"));
    assert_eq!(
        core.route(),
        None,
        "an address that is not a route is forgotten, not kept"
    );

    core.remember_route(Some("/settings"));
    core.remember_route(None);
    assert_eq!(
        core.route(),
        None,
        "a window that closed on nothing opens on the start"
    );
}

#[test]
fn a_window_that_is_built_again_can_ask_where_the_connection_stands() {
    let harness = Harness::new("connection-known");
    let (core, fake, sink) = attached(&harness, Answers::up(), false);
    let watching = Arc::clone(&sink);
    wait_until("the poller settles a state", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Connected)
    });
    assert_eq!(
        core.connection_known(),
        Some(ConnectionState::Connected),
        "what the poller told is what a new window is told"
    );

    // the daemon goes: the state a window that was closed missed is the one it is told on return
    fake.go_offline();
    let watching = Arc::clone(&sink);
    wait_until("the poller notices", PATIENCE, move || {
        watching.connections().last() != Some(&ConnectionState::Connected)
    });
    let left = core.connection_known();
    assert!(
        matches!(left, Some(ConnectionState::Lost | ConnectionState::Gone)),
        "the state the page is answered with is the one the poller settled: {left:?}"
    );
    assert_eq!(left.as_ref(), sink.connections().last());
}
