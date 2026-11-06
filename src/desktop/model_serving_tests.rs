//! What a dashboard document says a model that serves is in (`ServingState`): the question that
//! holds a program back from being started, as the builds' probes are held back. A process that
//! exists, in any state of coming up, and a switch, start or stop in flight are a model that
//! serves; a stopped or crashed daemon and an idle one with no process are not; no dashboard yet,
//! or a document with no status, is unknown. The window's version probe is held on all of the
//! states but the affirmative none.

use super::dashboard::{DashboardView, ServingState};
use serde_json::json;

fn dashboard(state: &str, startup: &str, phase: &str) -> DashboardView {
    DashboardView::from_json(&json!({
        "status": {
            "state": state,
            "startup": { "state": startup },
            "transition": { "phase": phase, "state": "idle" },
        },
    }))
    .expect("a document")
}

#[test]
fn the_states_the_document_states_are_serving_none_and_unknown() {
    assert_eq!(
        dashboard("running", "ready", "idle").serving_state(),
        ServingState::Serving
    );
    assert_eq!(
        dashboard("running", "starting", "idle").serving_state(),
        ServingState::Serving
    );
    assert_eq!(
        dashboard("stopped", "cancelled", "idle").serving_state(),
        ServingState::NotServing
    );
    assert_eq!(
        dashboard("crashed", "cancelled", "idle").serving_state(),
        ServingState::NotServing
    );
    let no_status =
        DashboardView::from_json(&json!({ "models": { "models": [] } })).expect("a document");
    assert_eq!(no_status.serving_state(), ServingState::Unknown);
}

#[test]
fn the_probe_runs_only_on_the_affirmative_none() {
    assert!(!ServingState::NotServing.holds_probe());
    assert!(ServingState::Serving.holds_probe());
    assert!(ServingState::Unknown.holds_probe());
}

#[test]
fn a_window_without_a_dashboard_yet_is_unknown_and_holds_the_probe() {
    assert_eq!(ServingState::from_view(None), ServingState::Unknown);
    assert!(
        ServingState::from_view(None).holds_probe(),
        "no dashboard yet is a model that might serve"
    );
    let view = dashboard("stopped", "cancelled", "idle");
    assert_eq!(
        ServingState::from_view(Some(&view)),
        ServingState::NotServing
    );
}
