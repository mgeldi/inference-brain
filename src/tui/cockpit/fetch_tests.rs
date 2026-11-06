//! The parts of a snapshot as `Fetch` says them: what the screen shows for a part that was
//! never fetched or that failed, and that every consumer of the startup state asks the enum.

use super::app_tests::{LENT, RUNNING_READY, WALL_MS, fresh, now_at, render};
use super::model::{Logs, Phase, ViewModel};
use crate::protocol::status::{StartupState, StatusDto};
use crate::tui::data::status_model_ready;
use crate::tui::{AppState, DashboardData, Fetch};
use serde_json::{Value, json};

#[test]
fn fetch_not_fetched_renders_the_loading_placeholder() {
    // A snapshot in which nothing has been fetched yet is the connecting screen, not an
    // empty daemon and not an error.
    let mut cockpit = fresh();
    cockpit.ingest(DashboardData::loading(), now_at(0));
    let screen = render(&cockpit, 105, 40);
    for wanted in ["CONNECTING", "connecting to the daemon"] {
        assert!(screen.contains(wanted), "no {wanted:?} in\n{screen}");
    }
    assert!(!screen.contains("not reachable"), "{screen}");
    assert_eq!(cockpit.vm.phase, Phase::Connecting);
    assert_eq!(cockpit.vm.logs, Logs::NotLoaded);
    assert!(cockpit.vm.calls.is_empty());
    assert!(cockpit.vm.models.is_empty() && cockpit.vm.all_models.is_empty());
    assert_eq!(cockpit.vm.gpu, None);

    // A status that failed is the other screen, with the client's own words.
    let mut data = DashboardData::loading();
    data.status = Fetch::Failed("connection refused".to_string());
    let mut failed = fresh();
    failed.ingest(data, now_at(0));
    let screen = render(&failed, 105, 40);
    for wanted in ["NO DAEMON", "not reachable", "connection refused"] {
        assert!(screen.contains(wanted), "no {wanted:?} in\n{screen}");
    }
    assert_eq!(
        failed.vm.phase,
        Phase::Disconnected("connection refused".to_string())
    );
}

#[test]
fn logs_that_failed_are_told_apart_from_logs_never_asked_for() {
    let mut data = DashboardData::from_dashboard(RUNNING_READY);
    assert_eq!(data.raw_logs, Fetch::NotFetched);
    let mut cockpit = fresh();
    cockpit.ingest(data.clone(), now_at(0));
    assert_eq!(cockpit.vm.logs, Logs::NotLoaded);

    data.raw_logs = Fetch::Failed("HTTP 500: busy".to_string());
    cockpit.ingest(data, now_at(1_000));
    assert_eq!(cockpit.vm.logs, Logs::Failed("HTTP 500: busy".to_string()));
}

/// A dashboard of the ready fixture whose status says the launch is in `word`.
fn dashboard_with_startup(word: &str) -> DashboardData {
    let mut value: Value = serde_json::from_str(RUNNING_READY).expect("a fixture is JSON");
    value["status"]["startup"]["state"] = json!(word);
    DashboardData::from_dashboard(&value.to_string())
}

#[test]
fn startup_state_drives_every_loading_predicate() {
    // Every word the daemon writes, and one it does not.
    let mut cases: Vec<(String, StartupState)> = StartupState::KNOWN
        .iter()
        .map(|state| (state.to_string(), *state))
        .collect();
    cases.push((
        "a word from a newer daemon".to_string(),
        StartupState::Unknown,
    ));
    assert_eq!(cases.len(), 8, "the seven words, and an unknown one");

    for (word, state) in cases {
        let status = json!({"pid": 7, "state": "running", "startup": {"state": word}});

        // The control plane asks whether a process is still reading its weights.
        let as_status: StatusDto = serde_json::from_value(status.clone()).expect("a status");
        assert_eq!(
            as_status.weights_are_loading(),
            state.is_loading(),
            "control plane: {word}"
        );

        // The TUI asks whether the model serves.
        let typed: Fetch<StatusDto> = Fetch::from_body(&status.to_string());
        assert_eq!(
            status_model_ready(&typed),
            state.is_ready(),
            "tui data: {word}"
        );

        // The cockpit shows a model that is up and not ready as loading, with the word the
        // daemon wrote (`unknown` for one this build has none for); a ready one is not
        // loading.
        let mut app = AppState::loading();
        app.ingest(dashboard_with_startup(&word));
        let model = ViewModel::build(&app, WALL_MS);
        match &model.phase {
            Phase::Loading(loading) => {
                assert!(!state.is_ready(), "cockpit: {word} is ready");
                assert_eq!(loading.state, Some(state), "cockpit: {word}");
            }
            other => assert!(state.is_ready(), "cockpit: {word} reads as {other:?}"),
        }
    }

    // No launch at all is neither.
    let none = json!({"pid": null, "state": "stopped", "startup": null});
    let stopped: StatusDto = serde_json::from_value(none.clone()).expect("a status");
    assert!(!stopped.weights_are_loading());
    assert!(!status_model_ready(&Fetch::from_body(&none.to_string())));
}

#[test]
fn a_holder_without_figures_names_no_pid() {
    let mut value: Value = serde_json::from_str(LENT).expect("a fixture is JSON");
    value["status"]["lease"]["holders"] = json!([{"holder": "render-job"}]);
    let mut app = AppState::loading();
    app.ingest(DashboardData::from_dashboard(&value.to_string()));

    let Phase::Lent(lent) = ViewModel::build(&app, WALL_MS).phase else {
        panic!("a lease reads as lent");
    };

    assert_eq!(lent.holder.as_deref(), Some("render-job"));
    assert_eq!(lent.pid, None, "a pid of 0 is no process");
    assert_eq!(lent.reason, None);
    assert_eq!(lent.holders, ["render-job"]);
}
