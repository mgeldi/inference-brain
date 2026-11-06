//! What the function-limit work changed in how the cockpit reads and shows the status.
use super::app_tests::{LOADING, fresh, now_at, render_rows};
use super::state::Cockpit;
use crate::tui::DashboardData;
use serde_json::Value;

/// The loading fixture with the daemon's switch in `phase`.
fn loading_in_phase(phase: &str) -> Cockpit {
    loading_in(phase, "starting")
}

/// The loading fixture with the daemon's switch in `phase` and the launch in `startup`.
fn loading_in(phase: &str, startup: &str) -> Cockpit {
    let mut value: Value = serde_json::from_str(LOADING).expect("a fixture is JSON");
    value["transition"]["phase"] = Value::from(phase);
    value["status"]["transition"]["phase"] = Value::from(phase);
    value["status"]["startup"]["state"] = Value::from(startup);
    let mut cockpit = fresh();
    cockpit.ingest(DashboardData::from_dashboard(&value.to_string()), now_at(0));
    cockpit
}

/// The whole cockpit on a 150 by 40 screen.
fn screen(cockpit: &Cockpit) -> String {
    render_rows(cockpit, 150, 40).join("\n")
}

/// The header row of the cockpit on a 150 by 40 screen.
fn header(cockpit: &Cockpit) -> String {
    render_rows(cockpit, 150, 40)[0].clone()
}

#[test]
fn a_switch_phase_from_a_newer_daemon_is_said_and_the_runtime_is_still_shown() {
    // A known phase of a switch in flight: the runtime in the header is the outgoing model's,
    // so its mode is left out and the step is the phase's.
    let known = header(&loading_in_phase("spawning"));
    assert!(known.contains("· starting"), "{known}");
    assert!(!known.contains("deep"), "{known}");

    // A phase this build has no word for says so, as every other unknown word does, and does
    // not blank the right-hand side: nothing says the runtime is the outgoing model's.
    let unknown = header(&loading_in_phase("migrating"));
    assert!(unknown.contains("· unknown"), "{unknown}");
    assert!(!unknown.contains("loading weights"), "{unknown}");
    assert!(unknown.contains("deep · think on"), "{unknown}");
    assert!(unknown.contains(":8081"), "{unknown}");
}

#[test]
fn a_startup_state_from_a_newer_daemon_is_said_in_the_header_and_in_now() {
    // Its own states keep their own steps.
    let warming = loading_in("loading", "main_loop");
    assert!(
        header(&warming).contains("· warming up"),
        "{}",
        header(&warming)
    );
    assert!(
        screen(&warming).contains("▸ warmup"),
        "{}",
        screen(&warming)
    );

    // A state this build has no word for is said so, and not read as "loading weights".
    let unknown = loading_in("loading", "warming_up");
    let head = header(&unknown);
    assert!(head.contains("· unknown"), "{head}");
    assert!(!head.contains("loading weights"), "{head}");
    let now = screen(&unknown);
    assert!(now.contains("▸ unknown"), "{now}");
    assert!(!now.contains("▸ loading weights"), "{now}");
}

#[test]
fn a_switch_phase_from_a_newer_daemon_is_said_in_now_as_well() {
    let unknown = loading_in("migrating", "starting");
    let now = screen(&unknown);
    assert!(now.contains("▸ unknown"), "{now}");
    assert!(!now.contains("▸ loading weights"), "{now}");
}

#[test]
fn a_known_phase_that_is_not_moving_leaves_the_step_to_the_startup_state() {
    for phase in ["idle", "ready", "failed"] {
        let cockpit = loading_in(phase, "starting");
        assert!(header(&cockpit).contains("· loading weights"), "{phase}");
        assert!(screen(&cockpit).contains("▸ loading weights"), "{phase}");
    }
}
