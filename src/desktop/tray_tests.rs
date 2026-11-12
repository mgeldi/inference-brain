//! The tray as data: the entries the menu carries, and the state that decides them. The documents
//! are the front end's scenarios, whose shapes the contract tests pin against the daemon's types.

use super::dashboard::DashboardView;
use super::tray::{self, TrayAction, TrayIcon, TrayItem, TrayLabel, TrayState};
use serde_json::Value;
use std::path::Path;

fn scenario(name: &str) -> DashboardView {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("desktop/ui/src/api/scenarios")
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let whole: Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()));
    let dashboard = whole
        .get("dashboard")
        .filter(|part| part.is_object())
        .cloned()
        .unwrap_or_else(|| panic!("{name}: the scenario has no dashboard document"));
    DashboardView::from_json(&dashboard).expect("a dashboard document the scenario wrote")
}

fn actions(state: &TrayState) -> Vec<TrayAction> {
    state
        .items
        .iter()
        .filter_map(|item| match item {
            TrayItem::Action { action, .. } | TrayItem::Checked { action, .. } => {
                Some(action.clone())
            }
            TrayItem::Models { .. } | TrayItem::Separator | TrayItem::Info(_) => None,
        })
        .collect()
}

/// The entries a click can answer now: what the tray means by "there is nothing to do".
fn enabled(state: &TrayState) -> Vec<TrayAction> {
    state
        .items
        .iter()
        .filter_map(|item| match item {
            TrayItem::Action {
                action,
                enabled: true,
                ..
            }
            | TrayItem::Checked {
                action,
                enabled: true,
                ..
            } => Some(action.clone()),
            _ => None,
        })
        .collect()
}

fn model_list(state: &TrayState) -> (Vec<(String, bool)>, bool) {
    state
        .items
        .iter()
        .find_map(|item| match item {
            TrayItem::Models {
                entries, enabled, ..
            } => Some((entries.clone(), *enabled)),
            _ => None,
        })
        .expect("the model list is in the menu")
}

#[test]
fn the_menu_of_a_running_daemon_offers_the_plan_of_the_shell() {
    let state = tray::tray_state(&scenario("ready"), true);
    let got = actions(&state);

    assert!(state.daemon_up, "the daemon answers");
    assert!(!state.status_line.is_empty(), "the menu says what it shows");
    for want in [
        TrayAction::OpenWindow,
        TrayAction::OpenDashboard,
        TrayAction::OpenLogs,
        TrayAction::ToggleAutostart,
        TrayAction::Quit,
    ] {
        assert!(got.contains(&want), "the menu must offer {want:?}: {got:?}");
    }
    let (entries, list_open) = model_list(&state);
    assert!(entries.len() >= 2, "the list is the catalog's rows");
    assert!(
        entries.iter().any(|(_, selected)| *selected),
        "one row is the model the daemon runs"
    );
    assert!(list_open, "a daemon that answers takes a switch");
    assert!(
        state.items.iter().any(|item| matches!(
            item,
            TrayItem::Checked {
                label: TrayLabel::StartAtLogin,
                checked: true,
                ..
            }
        )),
        "the toggle shows the state of the file"
    );
    assert!(
        !state.items.iter().any(|item| matches!(
            item,
            TrayItem::Action {
                label: TrayLabel::StartDaemon,
                ..
            }
        )),
        "a daemon that runs is not started again"
    );
}

#[test]
fn a_lease_adds_the_holder_line_and_the_way_to_take_it_back() {
    let state = tray::tray_state(&scenario("lease"), false);

    assert_eq!(state.icon, TrayIcon::Lent, "the card is lent");
    assert!(
        actions(&state).contains(&TrayAction::RevokeLease),
        "the way back is in the menu"
    );
    assert!(
        state.items.iter().any(|item| matches!(
            item,
            TrayItem::Info(line) if line.english().contains("render-job")
        )),
        "the line names who holds it: {:?}",
        state.items
    );
}

#[test]
fn a_sleeping_model_offers_the_wake_and_not_the_restart() {
    let state = tray::tray_state(&scenario("sleeping"), false);
    let got = actions(&state);

    assert_eq!(state.icon, TrayIcon::Sleeping, "the model sleeps");
    assert!(
        got.contains(&TrayAction::Start {
            model: "aster-35b-a3b".to_string()
        }),
        "the wake is the start of the model that sleeps: {got:?}"
    );
    assert!(
        state.items.iter().any(|item| matches!(
            item,
            TrayItem::Action {
                label: TrayLabel::WakeModel,
                enabled: true,
                ..
            }
        )),
        "the wake entry is enabled"
    );
    assert!(
        !state.items.iter().any(|item| matches!(
            item,
            TrayItem::Action {
                label: TrayLabel::RestartModel,
                enabled: true,
                ..
            }
        )),
        "a sleeping model is not restarted"
    );
}

#[test]
fn a_daemon_that_is_not_running_offers_only_start_and_the_opens() {
    let state = tray::tray_state_without_daemon(false);
    let got = actions(&state);

    assert_eq!(
        state.icon,
        TrayIcon::Gone,
        "the icon says there is no daemon"
    );
    assert!(!state.daemon_up);
    let open = enabled(&state);
    assert!(
        open.contains(&TrayAction::StartDaemon) && open.contains(&TrayAction::OpenWindow),
        "the window can start what it does not have: {open:?}"
    );
    for closed in [TrayAction::OpenDashboard, TrayAction::Restart] {
        assert!(
            !open.contains(&closed) && got.contains(&closed),
            "the entry {closed:?} is there and disabled, not answerable"
        );
    }
    for absent in [TrayAction::Stop, TrayAction::RevokeLease] {
        assert!(
            !got.contains(&absent),
            "a daemon that is not there has no model to {absent:?} and no lease to take back"
        );
    }
    assert!(
        !state
            .items
            .iter()
            .any(|item| matches!(item, TrayItem::Checked { checked: true, .. })),
        "the toggle shows the file as it stands"
    );
}

#[test]
fn every_entry_the_menu_builds_has_its_key_in_the_list() {
    let names = ["ready", "lease", "sleeping", "loading", "failed", "empty"];
    let mut seen: Vec<TrayLabel> = Vec::new();

    for name in names {
        for item in tray::tray_state(&scenario(name), false).items {
            let label = match item {
                TrayItem::Action { label, .. } | TrayItem::Checked { label, .. } => label,
                TrayItem::Models { .. } => TrayLabel::Models,
                TrayItem::Separator | TrayItem::Info(_) => continue,
            };
            if !seen.contains(&label) {
                seen.push(label);
            }
        }
    }

    assert!(!seen.is_empty(), "the scenarios build a menu");
    for label in seen {
        assert!(
            TrayLabel::ALL.contains(&label),
            "the entry {label:?} is not in the list the shell has words for"
        );
    }
}

#[test]
fn a_dashboard_with_no_status_is_a_daemon_that_is_not_there() {
    let empty = DashboardView::from_json(&Value::Object(serde_json::Map::new()))
        .expect("an object is a document");
    let state = tray::tray_state(&empty, false);

    assert_eq!(
        state.icon,
        TrayIcon::Gone,
        "a document with no status is a daemon that is not there"
    );
    assert!(
        actions(&state).contains(&TrayAction::StartDaemon),
        "and the menu says so"
    );
    assert!(
        DashboardView::from_json(&Value::String("a word".to_string())).is_err(),
        "a document that is not an object is an error"
    );
}

#[test]
fn the_status_and_lease_lines_are_data_that_the_shell_words_in_any_language() {
    let lent = tray::tray_state(&scenario("lease"), false);
    let lines: Vec<&tray::InfoLine> = lent
        .items
        .iter()
        .filter_map(|item| match item {
            TrayItem::Info(line) => Some(line),
            _ => None,
        })
        .collect();

    assert!(
        matches!(
            lines.first(),
            Some(tray::InfoLine::Status(tray::StatusLine::Daemon {
                label: tray::StatusLabel::GpuLent,
                ..
            }))
        ),
        "the first line is the daemon's state, as a label and not a sentence: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| matches!(line, tray::InfoLine::Lease(lease) if lease.holder.contains("render-job"))),
        "the lease line keeps the holder apart from the words: {lines:?}"
    );
    assert_eq!(
        lines[0].english(),
        lent.status_line,
        "the English line is the data written out, as the tray app writes it"
    );

    let gone = tray::tray_state_without_daemon(false);
    assert_eq!(gone.status, tray::StatusLine::NoDaemon);
    assert_eq!(gone.status.english(), gone.status_line);
}

#[test]
fn a_daemon_with_nothing_loaded_starts_the_default_model() {
    // WIN-131: "Start model" was greyed with no model loaded although the catalog names a default.
    let state = tray::tray_state(&scenario("stopped-by-user"), true);
    assert!(
        enabled(&state).contains(&TrayAction::Start {
            model: "aster-35b-a3b".into()
        }),
        "the start loads the default model: {:?}",
        enabled(&state)
    );
}
