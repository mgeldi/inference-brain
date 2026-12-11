//! The tray menu as data: what `tray.rs` renders, testable without D-Bus.
//!
//! Every string a person reads comes from `words` in the language `menu_items` is asked for
//! (`language`: the window's setting, else the session's locale).
use crate::app::language::Lang;
use crate::app::model::TrayModel;
use crate::app::words::{self, Label};
use crate::hibernation_policy::{GIB_BYTES, HibernationPolicy, UnsupportedBackendPolicy};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HibernationSetting {
    Enabled(bool),
    IdleMinutes(u64),
    MaxContexts(usize),
    MaxCacheBytes(u64),
    UnsupportedBackend(UnsupportedBackendPolicy),
}

/// What a menu entry or notification button asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppAction {
    Start,
    Stop,
    Restart,
    Switch(String),
    RevokeLease,
    /// The desktop window, attached to the daemon of this tray.
    OpenWindow,
    /// The terminal dashboard.
    OpenDashboard,
    OpenLogs,
    ToggleAutostart,
    SetModelLoadingPaused(bool),
    SetHibernation(HibernationSetting),
    OpenHibernationSettings,
    StartInferenceBrain,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuSpec {
    /// Informational, never clickable.
    Label(String),
    Action {
        label: String,
        action: AppAction,
        enabled: bool,
    },
    Check {
        label: String,
        checked: bool,
        action: AppAction,
        enabled: bool,
    },
    /// Radio list of catalog models; selecting one switches to it.
    Models {
        label: String,
        entries: Vec<(String, bool)>,
        /// The name each key is shown by, where it has one.
        names: BTreeMap<String, String>,
        enabled: bool,
    },
    SubMenu {
        label: String,
        entries: Vec<MenuSpec>,
        enabled: bool,
    },
    Separator,
}

/// DBusMenu treats `_` as the access-key marker; a literal one is written twice.
pub(crate) fn escape_label(label: &str) -> String {
    label.replace('_', "__")
}

fn action(label: &str, action: AppAction, enabled: bool) -> MenuSpec {
    MenuSpec::Action {
        label: label.to_string(),
        action,
        enabled,
    }
}

/// An entry whose words are `label` in `lang`.
fn entry(label: Label, lang: Lang, action_asked: AppAction, enabled: bool) -> MenuSpec {
    action(words::label(label, lang), action_asked, enabled)
}

/// Whether the desktop window can be opened from this tray: its program was found
/// (`desktop_window::find`) or was not. The entry is there either way, so that a machine without
/// the window says why instead of showing nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowEntry {
    Installed,
    NotInstalled,
}

/// The first entry: the desktop window. It needs the daemon like the terminal dashboard does (the
/// window opened from the tray attaches to the daemon this tray runs, and starts none), and the
/// program; a missing program is told in the label, not by a silent gap.
fn open_window(model: &TrayModel, window: WindowEntry, lang: Lang) -> MenuSpec {
    match window {
        WindowEntry::Installed => entry(
            Label::OpenWindow,
            lang,
            AppAction::OpenWindow,
            model.daemon_up,
        ),
        WindowEntry::NotInstalled => {
            entry(Label::OpenWindowMissing, lang, AppAction::OpenWindow, false)
        }
    }
}

/// What a left click on the tray icon asks for: the window when its program is installed, the
/// terminal dashboard when it is not, and nothing while no daemon answers (both need it).
pub(crate) fn activate_action(model: &TrayModel, window: WindowEntry) -> Option<AppAction> {
    if !model.daemon_up {
        return None;
    }
    Some(match window {
        WindowEntry::Installed => AppAction::OpenWindow,
        WindowEntry::NotInstalled => AppAction::OpenDashboard,
    })
}

/// The entries that start, stop, wake or restart the model, for the state the daemon is in.
fn model_controls(model: &TrayModel, lang: Lang) -> Vec<MenuSpec> {
    let mut items = Vec::new();
    if !model.daemon_up {
        items.push(entry(
            Label::StartInferenceBrain,
            lang,
            AppAction::StartInferenceBrain,
            true,
        ));
    } else if model.sleeping && model.can_start {
        items.push(entry(Label::WakeModel, lang, AppAction::Start, true));
        items.push(entry(
            Label::StopModel,
            lang,
            AppAction::Stop,
            model.can_stop,
        ));
    } else if model.reload_pending {
        items.push(entry(Label::CancelReload, lang, AppAction::Stop, true));
    } else if model.can_stop {
        items.push(entry(Label::StopModel, lang, AppAction::Stop, true));
    } else {
        items.push(entry(
            Label::StartModel,
            lang,
            AppAction::Start,
            model.can_start,
        ));
    }
    items.push(MenuSpec::Models {
        label: words::label(Label::Model, lang).to_owned(),
        entries: model.model_entries.clone(),
        names: model.model_names.clone(),
        enabled: model.daemon_up && model.can_switch && !model.model_entries.is_empty(),
    });
    items.push(entry(
        Label::RestartModel,
        lang,
        AppAction::Restart,
        model.can_switch && model.can_stop && !model.reload_pending && !model.sleeping,
    ));
    items
}

/// The whole menu for `model`, in `lang`.
pub(crate) fn menu_items(
    model: &TrayModel,
    autostart: bool,
    window: WindowEntry,
    lang: Lang,
) -> Vec<MenuSpec> {
    let mut items = vec![
        open_window(model, window, lang),
        entry(
            Label::OpenDashboard,
            lang,
            AppAction::OpenDashboard,
            model.daemon_up,
        ),
        MenuSpec::Separator,
        MenuSpec::Label(model.status_words(lang)),
        MenuSpec::Separator,
    ];
    items.extend(model_controls(model, lang));
    items.push(MenuSpec::Check {
        label: words::label(Label::PauseModelLoading, lang).to_owned(),
        checked: model.model_loading_paused,
        action: AppAction::SetModelLoadingPaused(!model.model_loading_paused),
        enabled: model.daemon_up,
    });
    if let Some(lease) = &model.lease {
        items.push(MenuSpec::Separator);
        items.push(MenuSpec::Label(words::lease_text(lease, lang)));
        items.push(entry(
            Label::TakeBackGpu,
            lang,
            AppAction::RevokeLease,
            true,
        ));
    }
    if let Some(policy) = &model.hibernation_policy {
        items.push(MenuSpec::Separator);
        items.push(hibernation_menu(policy, lang));
    }
    items.push(MenuSpec::Separator);
    items.push(entry(Label::OpenLogs, lang, AppAction::OpenLogs, true));
    items.push(MenuSpec::Check {
        label: words::label(Label::StartAtLogin, lang).to_owned(),
        checked: autostart,
        action: AppAction::ToggleAutostart,
        enabled: true,
    });
    items.push(MenuSpec::Separator);
    items.push(entry(Label::Quit, lang, AppAction::Quit, true));
    items
}

/// Decimal GiB, for labels and the editor. Blank input preserves the exact byte value.
pub(crate) fn format_gib(bytes: u64) -> String {
    format!("{:.9}", bytes as f64 / GIB_BYTES as f64)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn choices<T: Copy + Ord>(
    current: T,
    presets: &[T],
    label: impl Fn(T) -> String,
    setting: impl Fn(T) -> HibernationSetting,
) -> Vec<MenuSpec> {
    let mut values = presets.to_vec();
    if !values.contains(&current) {
        values.push(current);
        values.sort_unstable();
    }
    values
        .into_iter()
        .map(|value| MenuSpec::Check {
            label: label(value),
            checked: value == current,
            action: AppAction::SetHibernation(setting(value)),
            enabled: true,
        })
        .collect()
}

/// The two ways to treat a model whose backend cannot save its state.
fn unsupported_choices(policy: &HibernationPolicy, lang: Lang) -> Vec<MenuSpec> {
    [
        (Label::UnloadWhenIdle, UnsupportedBackendPolicy::Unload),
        (Label::KeepLoaded, UnsupportedBackendPolicy::KeepLoaded),
    ]
    .into_iter()
    .map(|(label, value)| MenuSpec::Check {
        label: words::label(label, lang).to_owned(),
        checked: policy.unsupported_backend == value,
        action: AppAction::SetHibernation(HibernationSetting::UnsupportedBackend(value)),
        enabled: true,
    })
    .collect()
}

/// A submenu of choices under `label`.
fn submenu(label: Label, lang: Lang, entries: Vec<MenuSpec>) -> MenuSpec {
    MenuSpec::SubMenu {
        label: words::label(label, lang).to_owned(),
        entries,
        enabled: true,
    }
}

fn hibernation_menu(policy: &HibernationPolicy, lang: Lang) -> MenuSpec {
    let cache_sizes = [8, 16, 32, 64, 128].map(|gib| gib * GIB_BYTES);
    let entries = vec![
        MenuSpec::Check {
            label: words::label(Label::SleepAfterInactivity, lang).to_owned(),
            checked: policy.enabled,
            action: AppAction::SetHibernation(HibernationSetting::Enabled(!policy.enabled)),
            enabled: true,
        },
        submenu(
            Label::IdleTimeout,
            lang,
            choices(
                policy.idle_minutes,
                &[1, 5, 10, 30, 60],
                |value| words::minutes(value, lang),
                HibernationSetting::IdleMinutes,
            ),
        ),
        submenu(
            Label::SavedConversations,
            lang,
            choices(
                policy.max_contexts,
                &[1, 2, 4, 8, 16],
                |value| words::conversations(value, lang),
                HibernationSetting::MaxContexts,
            ),
        ),
        submenu(
            Label::CacheSize,
            lang,
            choices(
                policy.max_cache_bytes,
                &cache_sizes,
                |value| words::gib_size(&format_gib(value), lang),
                HibernationSetting::MaxCacheBytes,
            ),
        ),
        submenu(
            Label::ModelsWithoutSavedState,
            lang,
            unsupported_choices(policy, lang),
        ),
        MenuSpec::Separator,
        entry(
            Label::CustomSettings,
            lang,
            AppAction::OpenHibernationSettings,
            true,
        ),
    ];
    submenu(Label::Hibernation, lang, entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::from_documents;
    use serde_json::json;

    fn labels(items: &[MenuSpec]) -> Vec<(String, bool)> {
        items
            .iter()
            .filter_map(|item| match item {
                MenuSpec::Label(label) => Some((label.clone(), false)),
                MenuSpec::Action { label, enabled, .. } => Some((label.clone(), *enabled)),
                MenuSpec::Check { label, enabled, .. } => Some((label.clone(), *enabled)),
                MenuSpec::Models { label, enabled, .. } => Some((label.clone(), *enabled)),
                MenuSpec::SubMenu { label, enabled, .. } => Some((label.clone(), *enabled)),
                MenuSpec::Separator => None,
            })
            .collect()
    }

    #[test]
    fn hibernation_menu_shows_custom_limits_and_settings_entry() {
        let status = json!({"state":"running","model":"qwen","startup":{"state":"ready"},
            "lease":{"holders":[],"resume":null},"hibernation":{"state":"loaded","policy":{
            "enabled":true,"idle_minutes":37,"max_contexts":7,"max_cache_bytes":9663676416_u64}}});
        let model = from_documents(Some(&status), None, None);
        let shown = format!(
            "{:?}",
            menu_items(&model, false, WindowEntry::Installed, Lang::En)
        );
        assert!(shown.contains("Sleep and memory"), "{shown}");
        assert!(shown.contains("37 minutes"), "{shown}");
        assert!(shown.contains("7 conversations"), "{shown}");
        assert!(shown.contains("9 GiB"), "{shown}");
        assert!(shown.contains("Custom settings…"), "{shown}");
        let MenuSpec::SubMenu { entries, .. } = menu_items(
            &model,
            false,
            WindowEntry::Installed,
            Lang::En,
        )
        .into_iter()
        .find(|item| matches!(item, MenuSpec::SubMenu { label, .. } if label == "Sleep and memory"))
        .unwrap() else {
            panic!("hibernation menu missing")
        };
        assert!(entries.iter().any(|entry| matches!(
            entry,
            MenuSpec::Check {
                checked: true,
                action: AppAction::SetHibernation(HibernationSetting::Enabled(false)),
                enabled: true,
                ..
            }
        )));
        for (label, expected) in [
            ("Idle timeout", HibernationSetting::IdleMinutes(37)),
            ("Saved conversations", HibernationSetting::MaxContexts(7)),
            (
                "Cache size",
                HibernationSetting::MaxCacheBytes(9 * GIB_BYTES),
            ),
        ] {
            let submenu = entries
                .iter()
                .find_map(|item| match item {
                    MenuSpec::SubMenu {
                        label: candidate,
                        entries,
                        ..
                    } if candidate == label => Some(entries),
                    _ => None,
                })
                .unwrap();
            assert!(submenu.iter().any(|entry| matches!(entry,
                MenuSpec::Check { checked: true, action: AppAction::SetHibernation(value), enabled: true, .. } if *value == expected)));
            assert_eq!(
                submenu
                    .iter()
                    .filter(|entry| matches!(entry, MenuSpec::Check { checked: true, .. }))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn a_sleeping_model_offers_both_wake_and_manual_stop() {
        let status = json!({"state":"stopped","model":null,"lease":{"holders":[],"resume":null},
            "hibernation":{"state":"sleeping","remembered_model":"qwen"}});
        let model = from_documents(Some(&status), None, None);
        let shown = labels(&menu_items(&model, false, WindowEntry::Installed, Lang::En));
        assert!(
            shown.contains(&("Wake model".to_string(), true)),
            "{shown:?}"
        );
        assert!(
            shown.contains(&("Stop model".to_string(), true)),
            "{shown:?}"
        );
        assert!(
            shown.contains(&("Restart model".to_string(), false)),
            "{shown:?}"
        );
    }

    #[test]
    fn a_ready_model_offers_stop_restart_and_the_model_list_in_order() {
        let status = json!({"state":"running","model":"q5_k_s","startup":{"state":"ready"},
            "lease":{"holders":[],"resume":null},"recovery":null});
        let models =
            json!({"models":[{"key":"q5_k_s","available":true},{"key":"other","available":true}]});
        let model = from_documents(Some(&status), None, Some(&models));
        let items = menu_items(&model, true, WindowEntry::Installed, Lang::En);
        let shown: Vec<String> = labels(&items).into_iter().map(|(label, _)| label).collect();
        assert_eq!(
            shown,
            vec![
                "Open Inference Brain".to_string(),
                "Open dashboard (terminal)".into(),
                "q5_k_s · ready".into(),
                "Stop model".into(),
                "Model".into(),
                "Restart model".into(),
                "Pause model loading".into(),
                "Open logs folder".into(),
                "Start at login".into(),
                "Quit".into(),
            ]
        );
        assert!(items.iter().any(|item| matches!(
            item,
            MenuSpec::Action {
                action: AppAction::Stop,
                ..
            }
        )));
        assert!(
            items
                .iter()
                .any(|item| matches!(item, MenuSpec::Check { checked: true, .. }))
        );
    }

    #[test]
    fn a_paused_daemon_offers_resume_and_keeps_stop_available() {
        let status = json!({"state":"running","model":"qwen","startup":{"state":"ready"},
            "model_loading_paused":true});
        let models = json!({"models":[{"key":"qwen","available":true}]});
        let model = from_documents(Some(&status), None, Some(&models));
        let items = menu_items(&model, false, WindowEntry::Installed, Lang::En);
        assert!(items.iter().any(|item| matches!(
            item,
            MenuSpec::Check {
                checked: true,
                action: AppAction::SetModelLoadingPaused(false),
                enabled: true,
                ..
            }
        )));
        let shown = labels(&items);
        assert!(shown.contains(&("Stop model".to_owned(), true)));
        assert!(shown.contains(&("Model".to_owned(), false)));
        assert!(shown.contains(&("Restart model".to_owned(), false)));
    }

    #[test]
    fn a_lease_adds_the_holder_line_and_take_back() {
        let status = json!({"state":"stopped","model":null,
            "lease":{"holders":[{"id":"l1","holder":"render","pid":7,"since_ms":0}],"resume":null},"recovery":null});
        let model = from_documents(Some(&status), None, None);
        let shown = labels(&menu_items(&model, false, WindowEntry::Installed, Lang::En));
        assert!(
            shown
                .iter()
                .any(|(label, _)| label.starts_with("GPU lent to render"))
        );
        assert!(shown.contains(&("Take back GPU now".to_string(), true)));
        assert!(shown.contains(&("Start model".to_string(), false)));
        assert!(shown.contains(&("Model".to_string(), false)));
    }

    #[test]
    fn with_the_daemon_gone_only_start_inference_logs_login_and_quit_work() {
        let model = from_documents(None, None, None);
        let enabled: Vec<String> =
            labels(&menu_items(&model, true, WindowEntry::Installed, Lang::En))
                .into_iter()
                .filter(|(_, enabled)| *enabled)
                .map(|(label, _)| label)
                .collect();
        assert_eq!(
            enabled,
            vec![
                "Start Inference Brain",
                "Open logs folder",
                "Start at login",
                "Quit"
            ]
        );
    }

    #[test]
    fn the_model_menu_is_disabled_when_no_model_is_on_disk() {
        let status = json!({"state":"stopped","model":null,
            "lease":{"holders":[],"resume":null},"recovery":null});
        let models = json!({"models":[{"key":"missing","available":false}]});
        let model = from_documents(Some(&status), None, Some(&models));
        assert!(
            labels(&menu_items(&model, true, WindowEntry::Installed, Lang::En))
                .contains(&("Model".to_string(), false))
        );
    }

    #[test]
    fn underscores_are_escaped_for_dbusmenu() {
        assert_eq!(escape_label("model_q4_k"), "model__q4__k");
    }

    #[test]
    fn a_pending_reload_can_be_cancelled_from_the_menu() {
        let status = json!({"state":"stopped","model":null,
            "lease":{"holders":[],"resume":{"model":"qwen","need_mib":29000}},"recovery":null});
        let model = from_documents(Some(&status), None, None);
        let items = menu_items(&model, true, WindowEntry::Installed, Lang::En);
        assert!(items.iter().any(|item| matches!(item,
            MenuSpec::Action { label, action: AppAction::Stop, enabled: true } if label == "Cancel reload")));
        assert!(
            items.iter().any(|item| matches!(item,
            MenuSpec::Action { label, enabled: false, .. } if label == "Restart model")),
            "restart without a model would boot the fallback"
        );
    }
    fn ready_model() -> TrayModel {
        let status = json!({"state":"running","model":"q5_k_s","startup":{"state":"ready"},
            "lease":{"holders":[],"resume":null},"recovery":null});
        from_documents(Some(&status), None, None)
    }

    #[test]
    fn the_window_comes_first_and_the_terminal_dashboard_second() {
        let items = menu_items(&ready_model(), true, WindowEntry::Installed, Lang::En);
        assert!(
            matches!(&items[0], MenuSpec::Action { label, action: AppAction::OpenWindow, enabled: true }
                if label == "Open Inference Brain"),
            "{:?}",
            items[0]
        );
        assert!(
            matches!(&items[1], MenuSpec::Action { label, action: AppAction::OpenDashboard, enabled: true }
                if label == "Open dashboard (terminal)"),
            "{:?}",
            items[1]
        );
    }

    #[test]
    fn a_window_that_is_not_installed_is_shown_disabled_with_its_reason() {
        let items = menu_items(&ready_model(), true, WindowEntry::NotInstalled, Lang::En);
        assert!(
            matches!(&items[0], MenuSpec::Action { label, action: AppAction::OpenWindow, enabled: false }
                if label == "Open Inference Brain (not installed)"),
            "a daemon that answers does not enable a program that is not there: {:?}",
            items[0]
        );
        assert!(
            matches!(
                &items[1],
                MenuSpec::Action {
                    action: AppAction::OpenDashboard,
                    enabled: true,
                    ..
                }
            ),
            "the terminal dashboard does not depend on the window: {:?}",
            items[1]
        );
    }

    #[test]
    fn a_left_click_opens_the_window_and_falls_back_to_the_terminal_without_it() {
        let model = ready_model();
        assert_eq!(
            activate_action(&model, WindowEntry::Installed),
            Some(AppAction::OpenWindow),
            "the window is what a person expects from the icon"
        );
        assert_eq!(
            activate_action(&model, WindowEntry::NotInstalled),
            Some(AppAction::OpenDashboard),
            "no window installed: the terminal dashboard, as before"
        );
    }

    #[test]
    fn a_left_click_does_nothing_while_no_daemon_answers() {
        let gone = from_documents(None, None, None);
        for window in [WindowEntry::Installed, WindowEntry::NotInstalled] {
            assert_eq!(activate_action(&gone, window), None, "{window:?}");
        }
    }

    /// Every label of a menu, submenus included, in order.
    fn every_label(items: &[MenuSpec]) -> Vec<String> {
        let mut found = Vec::new();
        for item in items {
            match item {
                MenuSpec::Label(label)
                | MenuSpec::Action { label, .. }
                | MenuSpec::Check { label, .. }
                | MenuSpec::Models { label, .. } => found.push(label.clone()),
                MenuSpec::SubMenu { label, entries, .. } => {
                    found.push(label.clone());
                    found.extend(every_label(entries));
                }
                MenuSpec::Separator => {}
            }
        }
        found
    }

    #[test]
    fn the_whole_menu_is_in_the_language_it_is_asked_for() {
        let status = json!({"state":"running","model":"qwen","startup":{"state":"ready"},
            "lease":{"holders":[{"id":"l1","holder":"render","pid":7,"since_ms":0}],"resume":null},
            "hibernation":{"state":"loaded","policy":{"enabled":true,"idle_minutes":1,
            "max_contexts":4,"max_cache_bytes":9663676416_u64}}});
        let models = json!({"models":[{"key":"qwen","available":true}]});
        let model = from_documents(Some(&status), None, Some(&models));
        let english = every_label(&menu_items(&model, true, WindowEntry::Installed, Lang::En));
        let german = every_label(&menu_items(&model, true, WindowEntry::Installed, Lang::De));

        assert_eq!(
            english.len(),
            german.len(),
            "the same entries in both languages"
        );
        assert!(
            english.len() > 20,
            "the lease and the hibernation entries are in: {english:?}"
        );
        for (en, de) in english.iter().zip(&german) {
            // the cache sizes are figures, and a GiB figure reads the same where it has no decimal
            if en.ends_with(" GiB") {
                continue;
            }
            assert_ne!(en, de, "{en:?} has no German words yet");
        }
        for word in [
            "Beenden",
            "Beim Anmelden starten",
            "Schlaf und Gedächtnis",
            "1 Minute",
            "4 Gespräche",
        ] {
            assert!(
                german.iter().any(|label| label == word),
                "{word}: {german:?}"
            );
        }
        assert!(
            german
                .iter()
                .all(|label| !label.contains("Quit") && !label.contains("minute")),
            "{german:?}"
        );
    }

    #[test]
    fn a_menu_without_a_daemon_says_so_in_german_too() {
        let gone = from_documents(None, None, None);
        let german = every_label(&menu_items(
            &gone,
            false,
            WindowEntry::NotInstalled,
            Lang::De,
        ));
        assert!(
            german.contains(&"Inference-Brain-Daemon läuft nicht".to_owned()),
            "{german:?}"
        );
        assert!(
            german.contains(&"Inference Brain öffnen (nicht installiert)".to_owned()),
            "{german:?}"
        );
        assert!(
            german.contains(&"Inference Brain starten".to_owned()),
            "{german:?}"
        );
    }

    #[test]
    fn the_window_waits_for_the_daemon_like_the_terminal_dashboard() {
        let gone = from_documents(None, None, None);
        let items = menu_items(&gone, true, WindowEntry::Installed, Lang::En);
        assert!(
            matches!(&items[0], MenuSpec::Action { label, action: AppAction::OpenWindow, enabled: false }
                if label == "Open Inference Brain"),
            "{:?}",
            items[0]
        );
    }
}
