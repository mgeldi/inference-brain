//! What the cockpit says about the words of the status: one reading of "loading" for every
//! state and phase, a word from a newer daemon shown as `unknown`, a status that cannot be read
//! told apart from a daemon that cannot be reached, and one wording for the warnings.

use super::app_tests::{CRASHED, IDLE, LOADING, RUNNING_READY, WALL_MS, fresh, now_at, render};
use super::model::{Phase, ViewModel};
use super::state::{Cockpit, Effect, Overlay};
use crate::app::model::{IconState, TrayModel};
use crate::protocol::status::{StartupState, StatusDto, TransitionPhase};
use crate::protocol::warnings::{StatusWarning, status_warnings};
use crate::tui::{AppState, DashboardData, Fetch, PendingAction};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};

/// A fixture with `edit` applied.
fn edited(body: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is JSON");
    edit(&mut value);
    value
}

/// A cockpit that has taken `dashboard` in the way the loop does.
fn cockpit_of(dashboard: &Value) -> Cockpit {
    let mut cockpit = fresh();
    cockpit.ingest(
        DashboardData::from_dashboard(&dashboard.to_string()),
        now_at(0),
    );
    cockpit
}

fn ingested(body: &str, edit: impl FnOnce(&mut Value)) -> Cockpit {
    cockpit_of(&edited(body, edit))
}

/// The status a dashboard carries, as the health report would read it.
fn status_of(dashboard: &Value) -> StatusDto {
    serde_json::from_value(dashboard["status"].clone()).expect("a status")
}

fn key(cockpit: &mut Cockpit, code: KeyCode) -> Effect {
    cockpit.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
}

// ---- one loading predicate -------------------------------------------------------------------

fn startup_words() -> Vec<StartupState> {
    let mut words = StartupState::KNOWN.to_vec();
    words.push(StartupState::Unknown);
    words
}

fn phase_words() -> Vec<TransitionPhase> {
    let mut words = TransitionPhase::KNOWN.to_vec();
    words.push(TransitionPhase::Unknown);
    words
}

/// The ready fixture, its process up or stopped, its launch in `startup` and its switch in
/// `phase`.
fn dashboard(running: bool, startup: StartupState, phase: TransitionPhase) -> Value {
    let mut value: Value = serde_json::from_str(RUNNING_READY).expect("a fixture is JSON");
    let status = &mut value["status"];
    if !running {
        status["state"] = json!("stopped");
        status["pid"] = Value::Null;
        status["model"] = Value::Null;
    }
    status["startup"]["state"] = json!(startup.to_string());
    status["transition"]["phase"] = json!(phase.to_string());
    value["transition"]["phase"] = json!(phase.to_string());
    value
}

#[test]
fn one_loading_predicate_for_every_state_and_phase() {
    for running in [true, false] {
        for startup in startup_words() {
            for phase in phase_words() {
                let value = dashboard(running, startup, phase);
                let why = format!("running {running}, startup {startup}, phase {phase}");

                // The cockpit: a model that is up and not ready is loading, and so is any
                // start or stop in flight.
                let mut app = AppState::loading();
                app.ingest(DashboardData::from_dashboard(&value.to_string()));
                let loading = matches!(ViewModel::build(&app, WALL_MS).phase, Phase::Loading(_));
                assert_eq!(
                    loading,
                    (running && !startup.is_ready()) || phase.is_moving(),
                    "cockpit: {why}"
                );

                // The tray: a stopped model is loading while a start or stop is in flight;
                // one that is up is ready when it is, and else loading, except where it
                // drew an error (a launch that failed, an engine that is gone).
                let status: StatusDto =
                    serde_json::from_value(value["status"].clone()).expect("a status");
                let icon = TrayModel::from_snapshot(Some(&status), None, None).icon;
                let wanted = match (running, startup) {
                    (false, _) if phase.is_moving() => IconState::Loading,
                    (false, _) => IconState::Idle,
                    (true, StartupState::Failed | StartupState::Unavailable) => IconState::Error,
                    (true, ready) if ready.is_ready() => IconState::Ready,
                    (true, _) => IconState::Loading,
                };
                assert_eq!(icon, wanted, "tray: {why}");

                // The control plane: the weights are being read only for a process that is
                // up and in the words `StartupState::is_loading` names.
                assert_eq!(
                    status.weights_are_loading(),
                    running && startup.is_loading(),
                    "control plane: {why}"
                );
            }
        }
    }
}

// ---- words from a newer daemon ---------------------------------------------------------------

#[test]
fn a_word_from_a_newer_daemon_shows_as_unknown_not_as_nothing() {
    // A crash whose cause this build has no word for.
    let crashed = ingested(CRASHED, |value| {
        value["status"]["recovery"]["cause"] = json!("thermal_shutdown");
    });
    let Phase::Crashed(crash) = &crashed.vm.phase else {
        panic!("{:?}", crashed.vm.phase);
    };
    assert_eq!(crash.reason.as_deref(), Some("unknown"));
    let screen = render(&crashed, 105, 40);
    assert!(screen.contains("· unknown"), "{screen}");

    // A launch and a switch in words this build has none for are still a load, and say so.
    let loading = ingested(LOADING, |value| {
        value["status"]["startup"]["state"] = json!("warming_up");
        value["transition"]["phase"] = json!("migrating");
    });
    let Phase::Loading(load) = &loading.vm.phase else {
        panic!("{:?}", loading.vm.phase);
    };
    assert_eq!(load.state, Some(StartupState::Unknown));
    assert_eq!(load.transition_phase, Some(TransitionPhase::Unknown));
    let screen = render(&loading, 105, 40);
    assert!(screen.contains("LOADING"), "{screen}");

    // A known word is still its own.
    let known = ingested(CRASHED, |_| {});
    let Phase::Crashed(crash) = &known.vm.phase else {
        panic!("{:?}", known.vm.phase);
    };
    assert_eq!(crash.reason.as_deref(), Some("unexpected_exit"));
}

// ---- a status that cannot be read ------------------------------------------------------------

#[test]
fn a_daemon_that_answered_with_a_status_nobody_can_read_is_not_a_missing_daemon() {
    let mut unreadable = ingested(RUNNING_READY, |value| {
        value["status"]["startup"]["elapsed_ms"] = json!("slow");
    });
    let Phase::Unreadable(why) = &unreadable.vm.phase else {
        panic!("{:?}", unreadable.vm.phase);
    };
    assert!(why.starts_with("decode the status: "), "{why}");

    let screen = render(&unreadable, 105, 40);
    for wanted in [
        "STATUS UNREADABLE",
        "the daemon answered, but its status is unreadable",
        "decode the status: invalid type",
    ] {
        assert!(screen.contains(wanted), "no {wanted:?} in\n{screen}");
    }
    for unwanted in ["NO DAEMON", "not reachable"] {
        assert!(!screen.contains(unwanted), "{unwanted:?} in\n{screen}");
    }

    // The model list came in its own part and reads: the picker opens on it and loads a model
    // like any other (it asks first, as it does when it cannot tell the daemon is idle).
    assert!(!unreadable.vm.models.is_empty());
    key(&mut unreadable, KeyCode::Char('m'));
    assert_eq!(unreadable.overlay, Overlay::Models);
    let picker = render(&unreadable, 105, 40);
    assert!(!picker.contains("not reachable"), "{picker}");
    let target = unreadable
        .picker_rows()
        .iter()
        .position(|row| row.available)
        .expect("a model on disk");
    for _ in 0..target {
        key(&mut unreadable, KeyCode::Down);
    }
    let model = unreadable.picker_rows()[target].key.clone();
    key(&mut unreadable, KeyCode::Enter);
    let action = PendingAction::Switch { model };
    assert_eq!(unreadable.overlay, Overlay::Confirm(action.clone()));
    assert_eq!(
        key(&mut unreadable, KeyCode::Char('y')),
        Effect::Start(action)
    );

    // Stop is not refused for want of a daemon either.
    unreadable.ask_about_model(PendingAction::Stop);
    assert_eq!(unreadable.overlay, Overlay::Confirm(PendingAction::Stop));
}

#[test]
fn a_dashboard_without_a_status_is_unreadable_and_a_failed_poll_is_not() {
    let missing = ingested(RUNNING_READY, |value| {
        value.as_object_mut().expect("an object").remove("status");
    });
    assert_eq!(
        missing.vm.phase,
        Phase::Unreadable("missing dashboard status".to_string())
    );

    // Nothing came back: that is the daemon being gone.
    let mut data = DashboardData::loading();
    data.status = Fetch::Failed("connection refused".to_string());
    let mut gone = fresh();
    gone.ingest(data, now_at(0));
    assert_eq!(
        gone.vm.phase,
        Phase::Disconnected("connection refused".to_string())
    );
}

// ---- warnings --------------------------------------------------------------------------------

#[test]
fn the_cockpit_and_the_health_report_word_a_warning_alike() {
    let late = edited(LOADING, |value| {
        value["status"]["startup"]["deadline_exceeded"] = json!(true);
        value["status"]["degraded"] = json!({"lifecycle_worker_panics": 3, "last_panic": "boom"});
    });
    let health: Vec<(&str, String)> = status_warnings(&status_of(&late))
        .into_iter()
        .map(|warning| (warning.badge(), warning.to_string()))
        .collect();
    assert_eq!(
        health,
        [
            (
                "DEADLINE",
                "readiness deadline exceeded (still loading)".to_string()
            ),
            (
                "DEGRADED",
                "DEGRADED: lifecycle worker panicked 3×".to_string()
            ),
        ]
    );
    let shown: Vec<(&str, String)> = cockpit_of(&late)
        .vm
        .warnings
        .iter()
        .map(|warning| (warning.badge, warning.text.clone()))
        .collect();
    assert_eq!(shown, health);

    // The cockpit drops a deadline that has no model loading behind it; the document keeps it.
    let stale = edited(IDLE, |value| {
        value["status"]["startup"] = json!({"state": "cancelled", "deadline_exceeded": true});
    });
    let cockpit = cockpit_of(&stale);
    assert!(cockpit.vm.warnings.is_empty(), "{:?}", cockpit.vm.warnings);
    assert_eq!(
        status_warnings(&status_of(&stale)),
        [StatusWarning::DeadlineExceeded]
    );
}
