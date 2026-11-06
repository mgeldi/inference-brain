//! When a Quit may say that it saves a model's memory: a model runs and has reached ready, no switch
//! is in flight, its row keeps its prompt cache, and its launch is one slot. Every other stop is a
//! plain stop, and a Quit that leaves the daemon alone is no stop.

use super::dashboard::DashboardView;
use super::stop_saves::{StopKind, stop_saves_state};
use serde_json::{Value, json};
use std::time::Duration;

/// A dashboard of a daemon in `state` whose model `model` has the startup `startup` and the
/// transition `phase`, and whose catalog row is `row`.
fn dashboard_in(
    state: &str,
    model: Option<&str>,
    startup: &str,
    phase: &str,
    row: &Value,
) -> DashboardView {
    DashboardView::from_json(&json!({
        "status": {
            "state": state,
            "model": model,
            "startup": { "state": startup },
            "transition": { "phase": phase, "state": "idle" },
        },
        "models": { "default_model": "aster", "models": [row] },
    }))
    .expect("a document")
}

/// A ready, settled daemon in `state` that names `model`.
fn dashboard(state: &str, model: Option<&str>, row: &Value) -> DashboardView {
    dashboard_in(state, model, "ready", "idle", row)
}

fn row(key: &str, cache: bool, parallel_slots: Option<u32>) -> Value {
    json!({ "key": key, "prompt_cache_enabled": cache, "parallel_slots": parallel_slots })
}

#[test]
fn no_dashboard_yet_is_a_plain_stop() {
    assert!(!stop_saves_state(None));
}

#[test]
fn a_ready_model_whose_row_keeps_its_prompt_cache_is_a_stop_that_saves() {
    let view = dashboard("running", Some("aster"), &row("aster", true, None));
    assert!(stop_saves_state(Some(&view)));
    let one = dashboard("running", Some("aster"), &row("aster", true, Some(1)));
    assert!(
        stop_saves_state(Some(&one)),
        "a launch that states one slot is the single slot a snapshot covers"
    );
}

#[test]
fn a_row_with_the_prompt_cache_off_is_a_plain_stop() {
    let off = dashboard("running", Some("aster"), &row("aster", false, None));
    assert!(
        !stop_saves_state(Some(&off)),
        "the setting, the row's consent or the backend said no: nothing is captured on shutdown"
    );
    let older = DashboardView::from_json(&json!({
        "status": { "state": "running", "model": "aster", "startup": { "state": "ready" } },
        "models": { "models": [{ "key": "aster", "backend_kind": "llama-cpp" }] },
    }))
    .expect("a document");
    assert!(
        !stop_saves_state(Some(&older)),
        "a daemon that does not say reads as no: the sentence claims nothing it was not told"
    );
}

#[test]
fn a_worker_pool_is_not_snapshotted_and_is_a_plain_stop() {
    let pool = dashboard("running", Some("aster"), &row("aster", true, Some(4)));
    assert!(!stop_saves_state(Some(&pool)));
}

#[test]
fn a_model_that_is_still_loading_has_nothing_to_save() {
    for startup in ["starting", "main_loop", "restoring_cache"] {
        let view = dashboard_in(
            "running",
            Some("aster"),
            startup,
            "loading",
            &row("aster", true, None),
        );
        assert!(
            !stop_saves_state(Some(&view)),
            "{startup}: a launch that has not reached ready is skipped by the save"
        );
    }
    let no_startup = DashboardView::from_json(&json!({
        "status": { "state": "running", "model": "aster" },
        "models": { "models": [row("aster", true, None)] },
    }))
    .expect("a document");
    assert!(
        !stop_saves_state(Some(&no_startup)),
        "no launch is known to be ready"
    );
}

#[test]
fn a_switch_in_flight_names_its_target_and_saves_nothing_it_can_promise() {
    for phase in [
        "spawning",
        "loading",
        "stopping",
        "saving_cache",
        "releasing_gpu",
    ] {
        let view = dashboard_in(
            "running",
            Some("target"),
            "ready",
            phase,
            &row("target", true, None),
        );
        assert!(
            !stop_saves_state(Some(&view)),
            "{phase}: `model` can be the target of the switch, not the model that would be saved"
        );
    }
}

#[test]
fn no_model_running_is_a_plain_stop() {
    for state in ["stopped", "crashed"] {
        let view = dashboard(state, Some("aster"), &row("aster", true, None));
        assert!(
            !stop_saves_state(Some(&view)),
            "a model that is {state} has nothing in memory to save"
        );
    }
    let idle = dashboard("running", None, &row("aster", true, None));
    assert!(
        !stop_saves_state(Some(&idle)),
        "a daemon with no model loaded has none to save"
    );
}

#[test]
fn a_model_the_catalog_does_not_list_is_a_plain_stop() {
    let unlisted = dashboard("running", Some("other"), &row("aster", true, None));
    assert!(!stop_saves_state(Some(&unlisted)));
    let no_list = DashboardView::from_json(&json!({
        "status": { "state": "running", "model": "aster", "startup": { "state": "ready" } },
    }))
    .expect("a document");
    assert!(!stop_saves_state(Some(&no_list)));
}

#[test]
fn a_force_stop_saves_nothing_and_a_quit_that_leaves_the_daemon_alone_shows_nothing() {
    let none = Duration::ZERO;
    let wait = Duration::from_secs(150);
    assert_eq!(StopKind::SavesMemory.within(wait), StopKind::SavesMemory);
    assert_eq!(
        StopKind::SavesMemory.within(none),
        StopKind::Plain,
        "a Force stop kills what the core owns and asks of nothing: it saves nothing"
    );
    assert_eq!(StopKind::LeavesDaemon.within(none), StopKind::LeavesDaemon);
    assert_eq!(StopKind::Plain.within(none), StopKind::Plain);

    assert_eq!(StopKind::SavesMemory.progress(), Some(true));
    assert_eq!(StopKind::Plain.progress(), Some(false));
    assert_eq!(
        StopKind::LeavesDaemon.progress(),
        None,
        "there is no stop of a service to count the seconds of"
    );
}
