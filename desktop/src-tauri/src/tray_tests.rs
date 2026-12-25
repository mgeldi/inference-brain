//! The tray as the shell renders it: the plan's actions, in the language the owner chose, the id of
//! a click resolved back to the action it asks for, and which of those ids the shell carries out
//! itself. The menu is data here; the toolkit object needs a running event loop and a tray host,
//! which this lane has not.
//!
//! The states are the front end's scenarios (`desktop/ui/src/api/scenarios`), whose shapes the Rust
//! contract tests pin against the daemon's types: the shell renders what a real poll answers with.

use serde_json::{Value, json};
use std::path::Path;

use inference_brain::desktop::DashboardView;
use inference_brain::desktop::tray::{
    TrayAction, TrayIcon, TrayState, tray_state, tray_state_without_daemon,
};

use tauri::tray::{MouseButton, MouseButtonState};

use inference_brain::desktop::tray::TrayItem;

use crate::text::Lang;
use crate::text::tooltip;
use crate::tray::{
    Kind, Redraw, Seen, action_of, answers_at_once, entries, menu_print, opens_window,
    registered_tooltip, tray_image,
};

fn scenario(name: &str) -> DashboardView {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ui/src/api/scenarios")
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let whole: Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()));
    let dashboard = whole
        .get("dashboard")
        .filter(|part| part.is_object())
        .cloned()
        .expect("the scenario has a dashboard document");
    DashboardView::from_json(&dashboard).expect("a dashboard document the scenario wrote")
}

/// The entries a click can answer now.
fn open(state: &TrayState) -> Vec<TrayAction> {
    entries(state, Lang::En)
        .into_iter()
        .filter(|entry| entry.enabled)
        .filter_map(|entry| entry.action)
        .collect()
}

#[test]
fn the_tray_entries_carry_the_actions_of_the_plan() {
    let state = tray_state(&scenario("ready"), true);
    let english = entries(&state, Lang::En);
    let german = entries(&state, Lang::De);
    let answers = open(&state);

    for want in [
        TrayAction::OpenWindow,
        TrayAction::OpenDashboard,
        TrayAction::Start {
            model: "aster-35b-a3b".to_string(),
        },
        TrayAction::OpenLogs,
        TrayAction::ToggleAutostart,
        TrayAction::SetModelLoadingPaused(true),
        TrayAction::Quit,
    ] {
        assert!(
            answers.contains(&want),
            "the tray offers {want:?}: {answers:?}"
        );
    }
    assert!(
        english
            .iter()
            .any(|entry| entry.checked && entry.action == Some(TrayAction::ToggleAutostart)),
        "the autostart entry shows the toggle as it stands"
    );
    assert_eq!(
        english.len(),
        german.len(),
        "the menu is the same length in both languages"
    );
    for (en, de) in english.iter().zip(&german) {
        assert_eq!(en.action, de.action, "the same entry, in both languages");
        assert_eq!(
            en.id, de.id,
            "a click resolves the same way in both languages"
        );
        if en.label.is_some() && en.text.len() > 2 {
            assert_ne!(en.text, de.text, "not translated: {}", en.text);
        }
    }
    let status = english
        .iter()
        .find(|entry| entry.action.is_none() && entry.text.contains("Swift 1.5 IQ3_S"))
        .expect("the daemon's own status line, with the model's name, is in the menu");
    assert!(
        !status.enabled && status.text.contains("ready"),
        "an information line answers no click: {status:?}"
    );
}

#[test]
fn the_model_loading_check_and_action_follow_the_daemon() {
    let view = DashboardView::from_json(&json!({"status":{"model_loading_paused": true}})).unwrap();
    let state = tray_state(&view, false);
    let id = "tray:pause-model-loading";
    let entry = entries(&state, Lang::De)
        .into_iter()
        .find(|entry| entry.id == id)
        .unwrap();

    assert_eq!(entry.text, "Modellladen pausieren");
    assert_eq!(entry.kind, Kind::Check);
    assert!(entry.checked && entry.enabled);
    assert_eq!(
        action_of(&state, id),
        Some(TrayAction::SetModelLoadingPaused(false))
    );
}

#[test]
fn a_model_row_of_the_list_switches_to_that_model() {
    let state = tray_state(&scenario("ready"), true);
    let rows: Vec<String> = entries(&state, Lang::En)
        .iter()
        .filter(|entry| entry.id.starts_with("tray:model:"))
        .map(|entry| entry.id.clone())
        .collect();

    assert!(rows.len() >= 2, "the list has the catalog's rows: {rows:?}");
    for id in rows {
        assert_eq!(
            action_of(&state, &id),
            Some(TrayAction::Start {
                model: id.trim_start_matches("tray:model:").to_string()
            }),
            "the click of `{id}` switches to that model"
        );
    }
}

#[test]
fn a_menu_id_resolves_to_the_action_it_asks_for() {
    let state = tray_state(&scenario("lease"), false);

    for entry in entries(&state, Lang::En) {
        let Some(action) = entry.action.clone() else {
            continue;
        };
        assert_eq!(
            action_of(&state, &entry.id),
            Some(action),
            "the click of `{}` must answer with its action",
            entry.id
        );
    }
}

#[test]
fn a_daemon_that_is_not_running_offers_start_and_no_stop() {
    let state = tray_state_without_daemon(false);
    let answers = open(&state);
    let all: Vec<TrayAction> = entries(&state, Lang::En)
        .into_iter()
        .filter_map(|entry| entry.action)
        .collect();

    assert!(
        answers.contains(&TrayAction::StartDaemon) && answers.contains(&TrayAction::OpenWindow),
        "the window starts the daemon it does not have: {answers:?}"
    );
    for closed in [TrayAction::Restart, TrayAction::OpenDashboard] {
        assert!(
            !answers.contains(&closed) && all.contains(&closed),
            "{closed:?} is in the menu and disabled without a daemon"
        );
    }
    assert!(
        !all.contains(&TrayAction::Stop) && !all.contains(&TrayAction::RevokeLease),
        "there is no model to stop and no lease to take back: {all:?}"
    );
    assert_eq!(
        state.icon,
        TrayIcon::Gone,
        "the icon says the daemon is gone"
    );
}

#[test]
fn the_tooltip_is_the_status_line_of_the_daemon() {
    let state = tray_state(&scenario("ready"), true);

    let english = tooltip(&state, Lang::En);
    assert!(
        english.contains("Inference Brain"),
        "the tooltip names the app: {english}"
    );
    assert!(
        english.contains(&state.status_line),
        "the tooltip is the status line: {english}"
    );
    let german = tooltip(&state, Lang::De);
    assert!(
        german.contains("Inference Brain") && german.contains("Swift 1.5 IQ3_S"),
        "the app's name and the model's own name are not translated: {german}"
    );
    assert!(
        german.contains("bereit") && !german.contains("ready"),
        "the daemon's state is in the owner's language: {german}"
    );
}

#[test]
fn the_icon_is_registered_under_the_apps_name_and_no_status_that_goes_stale() {
    for lang in [Lang::En, Lang::De] {
        let registered = registered_tooltip(lang);
        assert_eq!(registered, "Inference Brain");
        for state in [
            tray_state_without_daemon(false),
            tray_state(&scenario("ready"), true),
        ] {
            assert_ne!(
                registered,
                tooltip(&state, lang),
                "the live status is set after the registration, never as it"
            );
        }
    }
}

#[test]
fn every_state_of_the_tray_has_its_picture() {
    for icon in [
        TrayIcon::Idle,
        TrayIcon::Loading,
        TrayIcon::Ready,
        TrayIcon::Sleeping,
        TrayIcon::Lent,
        TrayIcon::Error,
        TrayIcon::Gone,
    ] {
        let image = tray_image(icon);
        assert!(
            image.width() > 0 && image.height() > 0,
            "the icon of {icon:?} has no size"
        );
    }
}

/// `base` with its model list replaced: `selected` is the one the daemon runs.
fn with_models(base: &TrayState, selected: &str, others: &[&str]) -> TrayState {
    let mut state = base.clone();
    for item in &mut state.items {
        if let TrayItem::Models { entries, .. } = item {
            *entries = std::iter::once((selected.to_string(), true))
                .chain(others.iter().map(|key| ((*key).to_string(), false)))
                .collect();
        }
    }
    state
}

#[test]
fn a_switch_of_model_is_always_a_change_of_the_menu_print() {
    // the probe of the review: with a five-bit print, 24 of 1000 switches looked like no change
    let base = tray_state(&scenario("ready"), true);
    for round in 0..1000 {
        let one = format!("model-{round}");
        let before = with_models(&base, &one, &["other"]);
        let after = with_models(&base, "other", &[one.as_str()]);

        assert_ne!(
            menu_print(&before, Lang::En),
            menu_print(&after, Lang::En),
            "switch {round}: the tray would keep the old model checked"
        );
    }
}

#[test]
fn a_change_of_language_is_a_change_of_the_menu_print() {
    let state = tray_state(&scenario("ready"), true);

    assert_ne!(menu_print(&state, Lang::En), menu_print(&state, Lang::De));
    assert_eq!(menu_print(&state, Lang::De), menu_print(&state, Lang::De));
}

#[test]
fn the_seen_prints_say_which_part_of_the_tray_to_draw_again() {
    let seen = Seen::default();
    let ready = tray_state(&scenario("ready"), true);
    seen.update(&ready, Lang::En);

    assert_eq!(
        seen.update(&ready, Lang::En),
        Redraw {
            tooltip: false,
            icon: false,
            menu: false
        },
        "a poll that changed nothing redraws nothing"
    );
    assert_eq!(
        seen.update(&ready, Lang::De),
        Redraw {
            tooltip: true,
            icon: false,
            menu: true
        },
        "a language switch redraws the words, not the picture"
    );
    let lent = tray_state(&scenario("lease"), true);
    let redraw = seen.update(&lent, Lang::De);
    assert!(
        redraw.icon && redraw.menu,
        "a lease changes both: {redraw:?}"
    );
}

#[test]
fn start_at_login_is_a_check_item_also_when_it_is_off() {
    for on in [true, false] {
        let state = tray_state(&scenario("ready"), on);
        let toggle = entries(&state, Lang::En)
            .into_iter()
            .find(|entry| entry.action == Some(TrayAction::ToggleAutostart))
            .expect("the toggle is in the menu");

        assert_eq!(
            toggle.kind,
            Kind::Check,
            "the box is drawn when the setting is {on}"
        );
        assert_eq!(toggle.checked, on);
    }
}

#[test]
fn the_models_are_a_submenu_of_check_items() {
    let state = with_models(
        &tray_state(&scenario("ready"), true),
        "model-a",
        &["model-b"],
    );
    let all = entries(&state, Lang::En);

    let header = all
        .iter()
        .position(|entry| entry.kind == Kind::Submenu)
        .expect("the list has a header");
    assert!(
        all[header + 1..header + 3]
            .iter()
            .all(|entry| entry.kind == Kind::Check && entry.id.starts_with("tray:model:"))
    );
    assert!(all[header + 1].checked && !all[header + 2].checked);
}

#[test]
fn only_the_release_of_the_left_button_opens_the_window() {
    assert!(opens_window(MouseButton::Left, MouseButtonState::Up));
    assert!(
        !opens_window(MouseButton::Left, MouseButtonState::Down),
        "the press of a click"
    );
    assert!(
        !opens_window(MouseButton::Right, MouseButtonState::Up),
        "the right button opens the menu"
    );
    assert!(!opens_window(MouseButton::Middle, MouseButtonState::Up));
}

#[test]
fn only_the_window_and_the_quit_click_answer_at_once() {
    for name in [
        "ready",
        "sleeping",
        "lease",
        "stopped-by-user",
        "failed",
        "empty",
        "notel",
        "restoring",
        "many-models",
        "loading",
    ] {
        let state = tray_state(&scenario(name), true);
        for entry in entries(&state, Lang::En) {
            let quick = matches!(
                entry.action,
                Some(TrayAction::OpenWindow) | Some(TrayAction::Quit)
            );
            assert_eq!(
                answers_at_once(&entry.id),
                quick,
                "{name}: the {:?} entry {} ({}) must {} be carried out on the thread that heard \
                 the click",
                entry.action,
                entry.id,
                entry.text,
                if quick { "may" } else { "may not" }
            );
        }
        assert!(
            answers_at_once(""),
            "{name}: a click on the icon itself opens the window"
        );
    }
}

#[test]
fn a_lease_to_take_back_and_a_model_to_start_are_never_carried_in_the_handler() {
    // The clicks the re-review saw standing between a person and their window: one is a request
    // bound to 180 s, one starts a model, and the rest write a file, spawn a window, answer a
    // keyring, or carry a check box the tray has to be drawn again for.
    for id in [
        "tray:take-back-gpu",
        "tray:start-model",
        "tray:model-model-a",
        "tray:start-at-login",
        "tray:open-logs",
        "tray:stop-model",
        "tray:restart-model",
        "tray:start-daemon",
        "tray:open-dashboard",
        "tray:hibernation-settings",
        "tray:models",
    ] {
        assert!(
            !answers_at_once(id),
            "the {id} click can wait, so it goes to the worker"
        );
    }

    let leased = tray_state(&scenario("lease"), true);
    let revoke = entries(&leased, Lang::En)
        .into_iter()
        .find(|entry| entry.action == Some(TrayAction::RevokeLease))
        .expect("a held lease shows the entry that takes the GPU back");
    assert!(
        !answers_at_once(&revoke.id),
        "the id a real menu answers a lease take-back under ({}) is the worker's",
        revoke.id
    );
    assert_eq!(
        action_of(&leased, &revoke.id),
        Some(TrayAction::RevokeLease),
        "and it resolves to that action"
    );
}

/// The installed app's tray read the catalog keys (`strata-swift-1-5-iq3-s`) in its status
/// line and its model list. On the board of the owner's Windows PC (`windows`), both name the
/// models as the window does, and a click still answers with the key; with no daemon the tooltip
/// names the app once.
#[test]
fn the_status_line_and_the_model_list_name_the_models_and_a_click_answers_with_the_key() {
    let state = tray_state(&scenario("windows"), true);
    let shown = entries(&state, Lang::De);
    let texts: Vec<&str> = shown.iter().map(|entry| entry.text.as_str()).collect();
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("Swift 1.5 IQ3_S · bereit")),
        "{texts:?}"
    );
    assert!(texts.contains(&"Qwen3.5-2B-Q4_K_M"), "{texts:?}");
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("strata-swift-1-5-iq3-s")),
        "{texts:?}"
    );
    let swift = shown
        .iter()
        .find(|entry| entry.text == "Swift 1.5 IQ3_S")
        .expect("the model list names Swift");
    assert_eq!(
        swift.action,
        Some(TrayAction::Start {
            model: "strata-swift-1-5-iq3-s".into()
        })
    );
    assert!(tooltip(&state, Lang::En).starts_with("Inference Brain · Swift 1.5 IQ3_S"));
    let gone = tooltip(&tray_state_without_daemon(true), Lang::En);
    assert_eq!(gone.matches("Inference Brain").count(), 1, "{gone}");
}
