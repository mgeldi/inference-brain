//! The words of the tray app's menu and tooltip, in English and German.
//!
//! The menu is data (`menu::menu_items`) and the data names its words by [`Label`], a key and
//! never a sentence; this table says them in one language ([`label`]). The status line, the lease
//! line and the tooltip are built from the daemon's state as data (`model::StatusLine`,
//! `model::LeaseLine`) and written here ([`status_text`], [`lease_text`]). English is what the
//! tray app has always said (`StatusLine::english`), so the English side of those two is that
//! code, not a second copy of it. The German side follows the window's German
//! (`desktop/ui/src/i18n`) and the desktop shell's own tray (`desktop/src-tauri/src/text.rs`),
//! whose wording the lines below repeat on purpose: one app, one German.
//!
//! The notifications of the tray app are here too: the four notices (`notice_text`, with the words
//! of their buttons), the title of a call that failed (`failed_title`, `action_failed_title`), the
//! refusals of the "Start at login" toggle and the failed entry. What a typed error says of its
//! cause (`AppError`'s text, the daemon's own refusal) is the body of a "failed" notification as it
//! is: it is the detail, and it is English. Every string of the menu is a row of both languages,
//! and `tests` walks [`Label::ALL`] so that a key without German words fails. Start at [`label`].

use crate::app::language::Lang;
use crate::app::model::{LeaseLine, MemoryUse, Notice, StatusLabel, StatusLine};

/// One fixed label of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Label {
    /// The window, when its program is installed.
    OpenWindow,
    /// The window, when its program is not there.
    OpenWindowMissing,
    /// The terminal dashboard.
    OpenDashboard,
    /// Start the daemon.
    StartInferenceBrain,
    /// Wake a sleeping model.
    WakeModel,
    /// Stop the model.
    StopModel,
    /// Give up a reload that waits for the card.
    CancelReload,
    /// Start the model.
    StartModel,
    /// Restart the model.
    RestartModel,
    /// Pause model loading.
    PauseModelLoading,
    /// The list of models to switch to.
    Model,
    /// Take the GPU back from a lease holder.
    TakeBackGpu,
    /// The folder of the logs.
    OpenLogs,
    /// The "Start at login" toggle.
    StartAtLogin,
    /// Leave the app.
    Quit,
    /// The submenu of the hibernation limits.
    Hibernation,
    /// Hibernation on or off.
    SleepAfterInactivity,
    /// The submenu of the idle time.
    IdleTimeout,
    /// The submenu of the number of saved conversations.
    SavedConversations,
    /// The submenu of the size of the saved state.
    CacheSize,
    /// The submenu of what a model that cannot save its state does.
    ModelsWithoutSavedState,
    /// Unload such a model when idle.
    UnloadWhenIdle,
    /// Keep such a model loaded.
    KeepLoaded,
    /// The editor in the terminal.
    CustomSettings,
}

impl Label {
    /// Every label, for the test that asks each for both languages.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 24] = [
        Self::OpenWindow,
        Self::OpenWindowMissing,
        Self::OpenDashboard,
        Self::StartInferenceBrain,
        Self::WakeModel,
        Self::StopModel,
        Self::CancelReload,
        Self::StartModel,
        Self::RestartModel,
        Self::PauseModelLoading,
        Self::Model,
        Self::TakeBackGpu,
        Self::OpenLogs,
        Self::StartAtLogin,
        Self::Quit,
        Self::Hibernation,
        Self::SleepAfterInactivity,
        Self::IdleTimeout,
        Self::SavedConversations,
        Self::CacheSize,
        Self::ModelsWithoutSavedState,
        Self::UnloadWhenIdle,
        Self::KeepLoaded,
        Self::CustomSettings,
    ];
}

/// The words of one label.
pub(crate) fn label(label: Label, lang: Lang) -> &'static str {
    match (label, lang) {
        (Label::OpenWindow, Lang::En) => "Open Inference Brain",
        (Label::OpenWindow, Lang::De) => "Inference Brain öffnen",
        (Label::OpenWindowMissing, Lang::En) => "Open Inference Brain (not installed)",
        (Label::OpenWindowMissing, Lang::De) => "Inference Brain öffnen (nicht installiert)",
        (Label::OpenDashboard, Lang::En) => "Open dashboard (terminal)",
        (Label::OpenDashboard, Lang::De) => "Dashboard im Terminal öffnen",
        (Label::StartInferenceBrain, Lang::En) => "Start Inference Brain",
        (Label::StartInferenceBrain, Lang::De) => "Inference Brain starten",
        (Label::WakeModel, Lang::En) => "Wake model",
        (Label::WakeModel, Lang::De) => "Modell wecken",
        (Label::StopModel, Lang::En) => "Stop model",
        (Label::StopModel, Lang::De) => "Modell stoppen",
        (Label::CancelReload, Lang::En) => "Cancel reload",
        (Label::CancelReload, Lang::De) => "Neuladen abbrechen",
        (Label::StartModel, Lang::En) => "Start model",
        (Label::StartModel, Lang::De) => "Modell starten",
        (Label::RestartModel, Lang::En) => "Restart model",
        (Label::RestartModel, Lang::De) => "Modell neu starten",
        (Label::PauseModelLoading, Lang::En) => "Pause model loading",
        (Label::PauseModelLoading, Lang::De) => "Modellladen pausieren",
        (Label::Model, Lang::En) => "Model",
        (Label::Model, Lang::De) => "Modell",
        (Label::TakeBackGpu, Lang::En) => "Take back GPU now",
        (Label::TakeBackGpu, Lang::De) => "GPU jetzt zurückholen",
        (Label::OpenLogs, Lang::En) => "Open logs folder",
        (Label::OpenLogs, Lang::De) => "Logs-Ordner öffnen",
        (Label::StartAtLogin, Lang::En) => "Start at login",
        (Label::StartAtLogin, Lang::De) => "Beim Anmelden starten",
        (Label::Quit, Lang::En) => "Quit",
        (Label::Quit, Lang::De) => "Beenden",
        (Label::Hibernation, Lang::En) => "Sleep and memory",
        (Label::Hibernation, Lang::De) => "Schlaf und Gedächtnis",
        (Label::SleepAfterInactivity, Lang::En) => "Sleep after inactivity",
        (Label::SleepAfterInactivity, Lang::De) => "Bei Leerlauf schlafen legen",
        (Label::IdleTimeout, Lang::En) => "Idle timeout",
        (Label::IdleTimeout, Lang::De) => "Leerlaufzeit bis zum Schlafen",
        (Label::SavedConversations, Lang::En) => "Saved conversations",
        (Label::SavedConversations, Lang::De) => "Gesicherte Gespräche",
        (Label::CacheSize, Lang::En) => "Cache size",
        (Label::CacheSize, Lang::De) => "Größe des Zwischenspeichers",
        (Label::ModelsWithoutSavedState, Lang::En) => "Models without saved state",
        (Label::ModelsWithoutSavedState, Lang::De) => "Modelle ohne gesicherten Zustand",
        (Label::UnloadWhenIdle, Lang::En) => "Unload when idle",
        (Label::UnloadWhenIdle, Lang::De) => "Bei Leerlauf entladen",
        (Label::KeepLoaded, Lang::En) => "Keep loaded",
        (Label::KeepLoaded, Lang::De) => "Geladen lassen",
        (Label::CustomSettings, Lang::En) => "Custom settings…",
        (Label::CustomSettings, Lang::De) => "Eigene Einstellungen …",
    }
}

/// A count of minutes: `1 minute`, `5 minutes`.
pub(crate) fn minutes(count: u64, lang: Lang) -> String {
    match (count, lang) {
        (1, Lang::En) => "1 minute".to_owned(),
        (1, Lang::De) => "1 Minute".to_owned(),
        (_, Lang::En) => format!("{count} minutes"),
        (_, Lang::De) => format!("{count} Minuten"),
    }
}

/// A count of saved conversations: `1 conversation`, `4 conversations`.
pub(crate) fn conversations(count: usize, lang: Lang) -> String {
    match (count, lang) {
        (1, Lang::En) => "1 conversation".to_owned(),
        (1, Lang::De) => "1 Gespräch".to_owned(),
        (_, Lang::En) => format!("{count} conversations"),
        (_, Lang::De) => format!("{count} Gespräche"),
    }
}

/// A size in GiB, `figure` being the decimal number: German writes a comma.
pub(crate) fn gib_size(figure: &str, lang: Lang) -> String {
    match lang {
        Lang::En => format!("{figure} GiB"),
        Lang::De => format!("{} GiB", figure.replace('.', ",")),
    }
}

/// A decimal figure with one decimal in the language: German writes a comma.
fn figure(value: f64, lang: Lang) -> String {
    let text = format!("{value:.1}");
    match lang {
        Lang::En => text,
        Lang::De => text.replace('.', ","),
    }
}

/// GB of the card, as the status line writes them.
fn gb(mib: u64, lang: Lang) -> String {
    figure(mib as f64 / 1024.0, lang)
}

/// The words after the model's name in the German status line.
fn label_text_german(label: &StatusLabel) -> String {
    match label {
        StatusLabel::GpuLent => "GPU verliehen".to_owned(),
        StatusLabel::Reloading { model } => format!("lädt {model} neu, sobald die GPU frei ist"),
        StatusLabel::NativeEngineStopped => "native Engine gestoppt".to_owned(),
        StatusLabel::StoppedFromOutside { model } => format!("{model} von außen gestoppt"),
        StatusLabel::StartFailed => "Start fehlgeschlagen".to_owned(),
        StatusLabel::Sleeping { cold_reload: true } => {
            "schläft · Kaltstart beim Aufwecken".to_owned()
        }
        StatusLabel::Sleeping { cold_reload: false } => "schläft".to_owned(),
        StatusLabel::SavingBeforeSleep => "speichert vor dem Schlafen".to_owned(),
        StatusLabel::Waking => "wacht auf".to_owned(),
        StatusLabel::Ready => "bereit".to_owned(),
        StatusLabel::Loading => "lädt".to_owned(),
        StatusLabel::Idle => "Leerlauf".to_owned(),
    }
}

/// The status line of the menu and the tooltip: the model, how it stands, the card.
pub(crate) fn status_text(status: &StatusLine, lang: Lang) -> String {
    match (status, lang) {
        (status, Lang::En) => status.english(),
        (StatusLine::NoDaemon, Lang::De) => "Inference-Brain-Daemon läuft nicht".to_owned(),
        (
            StatusLine::Daemon {
                model,
                label,
                memory,
            },
            Lang::De,
        ) => {
            let card = memory
                .map(
                    |MemoryUse {
                         used_mib,
                         total_mib,
                     }| {
                        format!(" · {} / {} GB", gb(used_mib, lang), gb(total_mib, lang))
                    },
                )
                .unwrap_or_default();
            format!(
                "{} · {}{card}",
                model.as_deref().unwrap_or("kein Modell"),
                label_text_german(label)
            )
        }
    }
}

/// The lease line: who holds the card and since when.
pub(crate) fn lease_text(lease: &LeaseLine, lang: Lang) -> String {
    match lang {
        Lang::En => lease.english(),
        Lang::De => format!("GPU verliehen an {} seit {}", lease.holder, lease.since),
    }
}

/// The status line while the app stops the model on its way out.
pub(crate) fn quitting(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Quitting: stopping the model",
        Lang::De => "Wird beendet: das Modell wird gestoppt",
    }
}

/// What the notification says when the entry for "Start at login" could not be written at the
/// start: the title and the body. The cause is on standard error, not in the notification.
pub(crate) fn login_entry_failed(lang: Lang) -> (&'static str, &'static str) {
    match lang {
        Lang::En => (
            "Inference Brain: Start at login is off",
            "The login entry could not be written, so Inference Brain will not start with the session. Details are in the logs.",
        ),
        Lang::De => (
            "Inference Brain: Start beim Anmelden ist aus",
            "Der Eintrag für den Start beim Anmelden ließ sich nicht schreiben, daher startet Inference Brain nicht mit der Sitzung. Details stehen in den Logs.",
        ),
    }
}

/// A refusal of the "Start at login" toggle that has words of its own: the plain sentence the
/// window says too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoginRefusal {
    /// A file the product did not make is at the name of the entry.
    ForeignEntry,
    /// This copy runs from a build folder.
    BuildFolder,
}

/// The sentence of a refusal of the toggle.
pub(crate) fn login_refusal(refusal: LoginRefusal, lang: Lang) -> &'static str {
    match (refusal, lang) {
        (LoginRefusal::ForeignEntry, Lang::En) => {
            "An autostart entry that Inference Brain did not create is already there; it was left as it is."
        }
        (LoginRefusal::ForeignEntry, Lang::De) => {
            "Ein Autostart-Eintrag, den Inference Brain nicht angelegt hat, ist schon da; er wurde nicht verändert."
        }
        (LoginRefusal::BuildFolder, Lang::En) => "Not set up: this copy runs from a build folder.",
        (LoginRefusal::BuildFolder, Lang::De) => {
            "Nicht eingerichtet: Diese Kopie läuft aus einem Build-Ordner."
        }
    }
}

/// What a call the menu made could not do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// Start the model.
    StartModel,
    /// Stop the model.
    StopModel,
    /// Restart the model.
    RestartModel,
    /// Switch to another model.
    SwitchModel,
    /// Change whether models can load.
    ModelLoading,
    /// Take the GPU back from a lease holder.
    TakeBackGpu,
    /// Change a hibernation limit.
    Hibernation,
}

/// The title of the notification for a call that failed: `Inference Brain: Start model failed`.
pub(crate) fn failed_title(what: Failed, lang: Lang) -> String {
    let name = match (what, lang) {
        (Failed::StartModel, Lang::En) => "Start model",
        (Failed::StartModel, Lang::De) => "Modell starten",
        (Failed::StopModel, Lang::En) => "Stop model",
        (Failed::StopModel, Lang::De) => "Modell stoppen",
        (Failed::RestartModel, Lang::En) => "Restart model",
        (Failed::RestartModel, Lang::De) => "Modell neu starten",
        (Failed::SwitchModel, Lang::En) => "Switch model",
        (Failed::SwitchModel, Lang::De) => "Modell wechseln",
        (Failed::ModelLoading, Lang::En) => "Change model loading pause",
        (Failed::ModelLoading, Lang::De) => "Pause fürs Modellladen ändern",
        (Failed::TakeBackGpu, Lang::En) => "Take back GPU",
        (Failed::TakeBackGpu, Lang::De) => "GPU zurückholen",
        (Failed::Hibernation, Lang::En) => "Sleep and memory",
        (Failed::Hibernation, Lang::De) => "Schlaf und Gedächtnis",
    };
    match lang {
        Lang::En => format!("Inference Brain: {name} failed"),
        Lang::De => format!("Inference Brain: {name} fehlgeschlagen"),
    }
}

/// The title of the notification for a menu entry that failed and has no name of its own.
pub(crate) fn action_failed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Inference Brain: action failed",
        Lang::De => "Inference Brain: Aktion fehlgeschlagen",
    }
}

/// The button of a notice's notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeButton {
    /// Start the model that was stopped from outside.
    Again,
    /// Start a model.
    Model,
    /// Start the daemon.
    Daemon,
    /// Allow model loads again.
    Resume,
}

/// The words of a button of a notification.
pub(crate) fn notice_button(button: NoticeButton, lang: Lang) -> &'static str {
    match (button, lang) {
        (NoticeButton::Again, Lang::En) => "Start again",
        (NoticeButton::Again, Lang::De) => "Erneut starten",
        (NoticeButton::Model, Lang::En) => "Start model",
        (NoticeButton::Model, Lang::De) => "Modell starten",
        (NoticeButton::Daemon, Lang::En) => "Start Inference Brain",
        (NoticeButton::Daemon, Lang::De) => "Inference Brain starten",
        (NoticeButton::Resume, Lang::En) => "End the pause",
        (NoticeButton::Resume, Lang::De) => "Pause beenden",
    }
}

/// `body`, and on a line of its own the `reason` the daemon left (its words, as it said them),
/// under the label `label` of the language.
fn because(body: &str, reason: Option<&str>, label: &str) -> String {
    match reason {
        Some(reason) => format!("{body}\n{label}: {reason}"),
        None => body.to_owned(),
    }
}

/// The title and the body of the notification of `notice`.
pub(crate) fn notice_text(notice: &Notice, lang: Lang) -> (String, String) {
    match (notice, lang) {
        (Notice::ModelStoppedFromOutside { model }, Lang::En) => (
            "Model stopped".to_owned(),
            format!("{model} stopped unexpectedly. Inference Brain did not restart it."),
        ),
        (Notice::ModelStoppedFromOutside { model }, Lang::De) => (
            "Modell gestoppt".to_owned(),
            format!(
                "{model} wurde von außen gestoppt. Inference Brain hat es nicht neu gestartet."
            ),
        ),
        (Notice::ModelReloaded { model }, Lang::En) => (
            "Model reloaded".to_owned(),
            format!("{model} is back: the GPU was returned."),
        ),
        (Notice::ModelReloaded { model }, Lang::De) => (
            "Modell neu geladen".to_owned(),
            format!("{model} ist wieder da: die GPU wurde zurückgegeben."),
        ),
        (Notice::ResumeGaveUp { model }, Lang::En) => (
            "Model not reloaded".to_owned(),
            format!("The GPU did not settle within 30 minutes; {model} stays unloaded."),
        ),
        (Notice::ResumeGaveUp { model }, Lang::De) => (
            "Modell nicht neu geladen".to_owned(),
            format!(
                "Die GPU hat sich nicht innerhalb von 30 Minuten beruhigt; {model} bleibt entladen."
            ),
        ),
        (Notice::LoadRefusedByPause { client }, Lang::En) => (
            "Model loading is paused".to_owned(),
            format!(
                "{} asked for a model and was turned away.",
                client.as_deref().unwrap_or("A program")
            ),
        ),
        (Notice::LoadRefusedByPause { client }, Lang::De) => (
            "Modellladen ist pausiert".to_owned(),
            format!(
                "{} wollte ein Modell nutzen und wurde abgewiesen.",
                client.as_deref().unwrap_or("Ein Programm")
            ),
        ),
        (Notice::DaemonGone { reason }, Lang::En) => (
            "Inference Brain stopped".to_owned(),
            because(
                "The Inference Brain daemon exited unexpectedly. Nothing restarted it.",
                reason.as_deref(),
                "Reason",
            ),
        ),
        (Notice::DaemonGone { reason }, Lang::De) => (
            "Inference Brain beendet".to_owned(),
            because(
                "Der Inference-Brain-Daemon wurde unerwartet beendet. Nichts hat ihn neu gestartet.",
                reason.as_deref(),
                "Grund",
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_has_words_in_both_languages_and_german_is_not_english() {
        for key in Label::ALL {
            let english = label(key, Lang::En);
            let german = label(key, Lang::De);
            assert!(!english.is_empty() && !german.is_empty(), "{key:?}");
            assert_ne!(english, german, "{key:?} has no German words yet");
        }
    }

    #[test]
    fn english_is_what_the_tray_always_said() {
        assert_eq!(label(Label::StartAtLogin, Lang::En), "Start at login");
        assert_eq!(label(Label::OpenLogs, Lang::En), "Open logs folder");
        let line = StatusLine::Daemon {
            model: Some("qwen".to_owned()),
            label: StatusLabel::Ready,
            memory: Some(MemoryUse {
                used_mib: 28_800,
                total_mib: 32_600,
            }),
        };
        assert_eq!(status_text(&line, Lang::En), line.english());
        assert_eq!(
            status_text(&line, Lang::En),
            "qwen · ready · 28.1 / 31.8 GB"
        );
        let lease = LeaseLine {
            holder: "render".to_owned(),
            since: "09:41".to_owned(),
        };
        assert_eq!(
            lease_text(&lease, Lang::En),
            "GPU lent to render since 09:41"
        );
    }

    #[test]
    fn the_german_status_line_names_the_model_the_state_and_the_card_with_a_comma() {
        let line = StatusLine::Daemon {
            model: Some("qwen".to_owned()),
            label: StatusLabel::Ready,
            memory: Some(MemoryUse {
                used_mib: 28_800,
                total_mib: 32_600,
            }),
        };
        assert_eq!(
            status_text(&line, Lang::De),
            "qwen · bereit · 28,1 / 31,8 GB"
        );
        let none = StatusLine::Daemon {
            model: None,
            label: StatusLabel::Idle,
            memory: None,
        };
        assert_eq!(status_text(&none, Lang::De), "kein Modell · Leerlauf");
        assert_eq!(
            status_text(&StatusLine::NoDaemon, Lang::De),
            "Inference-Brain-Daemon läuft nicht"
        );
        let lease = LeaseLine {
            holder: "render".to_owned(),
            since: "09:41".to_owned(),
        };
        assert_eq!(
            lease_text(&lease, Lang::De),
            "GPU verliehen an render seit 09:41"
        );
    }

    #[test]
    fn every_state_of_the_status_line_has_german_words() {
        let labels = [
            StatusLabel::GpuLent,
            StatusLabel::Reloading { model: "m".into() },
            StatusLabel::NativeEngineStopped,
            StatusLabel::StoppedFromOutside { model: "m".into() },
            StatusLabel::StartFailed,
            StatusLabel::Sleeping { cold_reload: true },
            StatusLabel::Sleeping { cold_reload: false },
            StatusLabel::SavingBeforeSleep,
            StatusLabel::Waking,
            StatusLabel::Ready,
            StatusLabel::Loading,
            StatusLabel::Idle,
        ];
        for label in labels {
            let line = StatusLine::Daemon {
                model: Some("m".into()),
                label: label.clone(),
                memory: None,
            };
            assert_ne!(
                status_text(&line, Lang::De),
                status_text(&line, Lang::En),
                "{label:?}"
            );
        }
    }

    #[test]
    fn every_notification_has_words_in_both_languages() {
        let model = || "qwen".to_owned();
        for notice in [
            Notice::ModelStoppedFromOutside { model: model() },
            Notice::ModelReloaded { model: model() },
            Notice::ResumeGaveUp { model: model() },
            Notice::LoadRefusedByPause { client: None },
            Notice::DaemonGone { reason: None },
        ] {
            let (en_title, en_body) = notice_text(&notice, Lang::En);
            let (de_title, de_body) = notice_text(&notice, Lang::De);
            assert_ne!(en_title, de_title, "{notice:?}");
            assert_ne!(en_body, de_body, "{notice:?}");
        }
        assert_eq!(
            notice_text(&Notice::ModelReloaded { model: model() }, Lang::En).1,
            "qwen is back: the GPU was returned.",
            "the English words are the ones the tray always said"
        );
        for button in [
            NoticeButton::Again,
            NoticeButton::Model,
            NoticeButton::Daemon,
            NoticeButton::Resume,
        ] {
            assert_ne!(
                notice_button(button, Lang::En),
                notice_button(button, Lang::De)
            );
        }
    }

    #[test]
    fn a_call_that_failed_is_titled_in_the_language_of_the_menu() {
        for what in [
            Failed::StartModel,
            Failed::StopModel,
            Failed::RestartModel,
            Failed::SwitchModel,
            Failed::ModelLoading,
            Failed::TakeBackGpu,
            Failed::Hibernation,
        ] {
            assert_ne!(
                failed_title(what, Lang::En),
                failed_title(what, Lang::De),
                "{what:?}"
            );
        }
        assert_eq!(
            failed_title(Failed::StartModel, Lang::En),
            "Inference Brain: Start model failed"
        );
        assert_eq!(
            failed_title(Failed::StartModel, Lang::De),
            "Inference Brain: Modell starten fehlgeschlagen"
        );
        assert_eq!(
            action_failed_title(Lang::En),
            "Inference Brain: action failed"
        );
        assert_eq!(
            action_failed_title(Lang::De),
            "Inference Brain: Aktion fehlgeschlagen"
        );
    }

    #[test]
    fn the_refusals_of_the_toggle_are_plain_sentences_without_paths() {
        for refusal in [LoginRefusal::ForeignEntry, LoginRefusal::BuildFolder] {
            for lang in [Lang::En, Lang::De] {
                let text = login_refusal(refusal, lang);
                assert!(!text.contains('/') && !text.contains(".desktop"), "{text}");
            }
        }
        assert_eq!(
            login_refusal(LoginRefusal::ForeignEntry, Lang::En),
            "An autostart entry that Inference Brain did not create is already there; it was left as it is."
        );
        assert_eq!(
            login_refusal(LoginRefusal::BuildFolder, Lang::En),
            "Not set up: this copy runs from a build folder."
        );
        let (title, body) = login_entry_failed(Lang::De);
        assert!(
            title.contains("Anmelden") && !body.contains('/'),
            "{title} {body}"
        );
    }

    #[test]
    fn counts_agree_with_their_noun_in_both_languages() {
        assert_eq!(minutes(1, Lang::En), "1 minute");
        assert_eq!(minutes(37, Lang::En), "37 minutes");
        assert_eq!(minutes(1, Lang::De), "1 Minute");
        assert_eq!(minutes(37, Lang::De), "37 Minuten");
        assert_eq!(conversations(1, Lang::En), "1 conversation");
        assert_eq!(conversations(7, Lang::En), "7 conversations");
        assert_eq!(conversations(1, Lang::De), "1 Gespräch");
        assert_eq!(conversations(7, Lang::De), "7 Gespräche");
        assert_eq!(gib_size("9.5", Lang::En), "9.5 GiB");
        assert_eq!(gib_size("9.5", Lang::De), "9,5 GiB");
    }
}
