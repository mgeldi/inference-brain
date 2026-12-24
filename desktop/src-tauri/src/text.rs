//! The shell's own words: one small table, English and German, for the tray, the notifications and
//! the two states the window shows without the webview's help.
//!
//! AD-7 gives the interface its language through the `i18n` catalog of the front end; the tray and
//! the notifications are Rust's, and the owner reads them with the same preference they set for the
//! window. So the table is keyed by the labels of [`inference_brain::desktop::tray::TrayLabel`] —
//! keys, never sentences — and [`Lang`] says which language: the word `ui.toml` holds for the
//! interface. `auto` is the language of the desktop's locale (`LC_ALL`, `LC_MESSAGES`, `LANG`, in
//! that order, and on Windows its display language: `prefs::session_locale`), the way the front
//! end resolves it; a locale that is not German is English.
//!
//! The daemon's status line, the lease line and the notice bodies are data in the library (a
//! label with its model, a holder with its time), and the table words them here, so a German
//! tray is German in the tooltip and the menu's first lines as well.
//!
//! Every string the owner sees in Rust is here, and no string is a secret: the token door has no
//! words in this table (AD-3). A new tray entry, notice kind or window state is a row in both
//! languages, and `text_tests.rs` walks [`TrayLabel::ALL`] and every [`Notice`] kind, so a key
//! without German words fails.
//!
//! Start at [`tray_text`].

use inference_brain::desktop::events::Notice;
use inference_brain::desktop::prefs::Language;
use inference_brain::desktop::tray::{
    InfoLine, LeaseLine, MemoryUse, StatusLabel, StatusLine, TrayLabel, TrayState,
};
use inference_brain::desktop::{DMABUF_ENV, DesktopError};

use crate::commands::ShellError;

/// The language of the shell's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lang {
    /// English: the words the tray app has always used.
    En,
    /// German.
    De,
}

impl Lang {
    /// The language of a preference. `auto` is the desktop's: `locale` is the value of the first
    /// of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set, or `None`.
    pub(crate) fn of(language: Language, locale: Option<&str>) -> Self {
        match language {
            Language::De => Self::De,
            Language::En => Self::En,
            Language::Auto => Self::of_locale(locale),
        }
    }

    /// German for a `de` locale, English for every other: the library's reading
    /// (`prefs::is_german_locale`).
    pub(crate) fn of_locale(locale: Option<&str>) -> Self {
        if inference_brain::desktop::prefs::is_german_locale(locale) {
            Self::De
        } else {
            Self::En
        }
    }
}

/// The stable id of one tray entry: what a click comes back as. A key of the shell, in one table,
/// so the words may change and the ids may not.
pub(crate) const fn label_key(label: TrayLabel) -> &'static str {
    match label {
        TrayLabel::OpenWindow => "open-window",
        TrayLabel::OpenDashboard => "open-dashboard",
        TrayLabel::StartDaemon => "start-daemon",
        TrayLabel::StartModel => "start-model",
        TrayLabel::StopModel => "stop-model",
        TrayLabel::WakeModel => "wake-model",
        TrayLabel::CancelReload => "cancel-reload",
        TrayLabel::RestartModel => "restart-model",
        TrayLabel::PauseModelLoading => "pause-model-loading",
        TrayLabel::Models => "models",
        TrayLabel::TakeBackGpu => "take-back-gpu",
        TrayLabel::HibernationSettings => "hibernation-settings",
        TrayLabel::OpenLogs => "open-logs",
        TrayLabel::StartAtLogin => "start-at-login",
        TrayLabel::Quit => "quit",
    }
}

/// The words of one tray entry.
pub(crate) fn tray_text(label: TrayLabel, lang: Lang) -> &'static str {
    match (label, lang) {
        (TrayLabel::OpenWindow, Lang::En) => "Open window",
        (TrayLabel::OpenWindow, Lang::De) => "Fenster öffnen",
        (TrayLabel::OpenDashboard, Lang::En) => "Open dashboard (TUI)",
        (TrayLabel::OpenDashboard, Lang::De) => "Dashboard im Terminal öffnen (TUI)",
        (TrayLabel::StartDaemon, Lang::En) => "Start Inference Brain",
        (TrayLabel::StartDaemon, Lang::De) => "Inference Brain starten",
        (TrayLabel::StartModel, Lang::En) => "Start model",
        (TrayLabel::StartModel, Lang::De) => "Modell starten",
        (TrayLabel::StopModel, Lang::En) => "Stop model",
        (TrayLabel::StopModel, Lang::De) => "Modell stoppen",
        (TrayLabel::WakeModel, Lang::En) => "Wake model",
        (TrayLabel::WakeModel, Lang::De) => "Modell wecken",
        (TrayLabel::CancelReload, Lang::En) => "Cancel reload",
        (TrayLabel::CancelReload, Lang::De) => "Neuladen abbrechen",
        (TrayLabel::RestartModel, Lang::En) => "Restart model",
        (TrayLabel::RestartModel, Lang::De) => "Modell neu starten",
        (TrayLabel::PauseModelLoading, Lang::En) => "Pause model loading",
        (TrayLabel::PauseModelLoading, Lang::De) => "Modellladen pausieren",
        (TrayLabel::Models, Lang::En) => "Model",
        (TrayLabel::Models, Lang::De) => "Modell",
        (TrayLabel::TakeBackGpu, Lang::En) => "Take back GPU now",
        (TrayLabel::TakeBackGpu, Lang::De) => "GPU jetzt zurückholen",
        (TrayLabel::HibernationSettings, Lang::En) => "Sleep and memory",
        (TrayLabel::HibernationSettings, Lang::De) => "Schlaf und Gedächtnis",
        (TrayLabel::OpenLogs, Lang::En) => "Open logs",
        (TrayLabel::OpenLogs, Lang::De) => "Logs öffnen",
        (TrayLabel::StartAtLogin, Lang::En) => "Start at login",
        (TrayLabel::StartAtLogin, Lang::De) => "Beim Anmelden starten",
        (TrayLabel::Quit, Lang::En) => "Quit",
        (TrayLabel::Quit, Lang::De) => "Beenden",
    }
}

/// The name of the app, in the title of a tooltip and of a notification.
pub(crate) const fn title(_lang: Lang) -> &'static str {
    "Inference Brain"
}

/// The tooltip beside the icon: the app and the daemon's status line, in `lang`. The line of no
/// daemon names the app itself, so it stands alone.
pub(crate) fn tooltip(state: &TrayState, lang: Lang) -> String {
    match state.status {
        StatusLine::NoDaemon => status_text(&state.status, lang),
        StatusLine::Daemon { .. } => {
            format!("{} · {}", title(lang), status_text(&state.status, lang))
        }
    }
}

/// A decimal figure in the language: German writes a comma.
fn figure(value: f64, lang: Lang) -> String {
    let text = format!("{value:.1}");
    match lang {
        Lang::En => text,
        Lang::De => text.replace('.', ","),
    }
}

/// GiB of a MiB figure, with one decimal.
fn gib(mib: u64, lang: Lang) -> String {
    figure(mib as f64 / 1024.0, lang)
}

/// The words after the model's name in the status line.
fn label_text(label: &StatusLabel, lang: Lang) -> String {
    match (label, lang) {
        (StatusLabel::GpuLent, Lang::En) => "GPU lent".to_string(),
        (StatusLabel::GpuLent, Lang::De) => "GPU verliehen".to_string(),
        (StatusLabel::Reloading { model }, Lang::En) => {
            format!("reloading {model} once the GPU settles")
        }
        (StatusLabel::Reloading { model }, Lang::De) => {
            format!("lädt {model} neu, sobald die GPU frei ist")
        }
        (StatusLabel::NativeEngineStopped, Lang::En) => "native engine stopped".to_string(),
        (StatusLabel::NativeEngineStopped, Lang::De) => "native Engine gestoppt".to_string(),
        (StatusLabel::StoppedFromOutside { model }, Lang::En) => {
            format!("{model} stopped unexpectedly")
        }
        (StatusLabel::StoppedFromOutside { model }, Lang::De) => {
            format!("{model} unerwartet gestoppt")
        }
        (StatusLabel::StartFailed, Lang::En) => "start failed".to_string(),
        (StatusLabel::StartFailed, Lang::De) => "Start fehlgeschlagen".to_string(),
        (StatusLabel::Sleeping { cold_reload: true }, Lang::En) => {
            "sleeping · cold reload on wake".to_string()
        }
        (StatusLabel::Sleeping { cold_reload: true }, Lang::De) => {
            "schläft · Kaltstart beim Aufwecken".to_string()
        }
        (StatusLabel::Sleeping { cold_reload: false }, Lang::En) => "sleeping".to_string(),
        (StatusLabel::Sleeping { cold_reload: false }, Lang::De) => "schläft".to_string(),
        (StatusLabel::SavingBeforeSleep, Lang::En) => "saving before sleep".to_string(),
        (StatusLabel::SavingBeforeSleep, Lang::De) => "speichert vor dem Schlafen".to_string(),
        (StatusLabel::Waking, Lang::En) => "waking".to_string(),
        (StatusLabel::Waking, Lang::De) => "wacht auf".to_string(),
        (StatusLabel::Ready, Lang::En) => "ready".to_string(),
        (StatusLabel::Ready, Lang::De) => "bereit".to_string(),
        (StatusLabel::Loading, Lang::En) => "loading".to_string(),
        (StatusLabel::Loading, Lang::De) => "lädt".to_string(),
        (StatusLabel::Idle, Lang::En) => "idle".to_string(),
        (StatusLabel::Idle, Lang::De) => "Leerlauf".to_string(),
    }
}

/// The status line of the menu and the tooltip: the model, how it stands, the card.
pub(crate) fn status_text(status: &StatusLine, lang: Lang) -> String {
    match status {
        StatusLine::NoDaemon => match lang {
            Lang::En => "Inference Brain daemon not running".to_string(),
            Lang::De => "Inference-Brain-Daemon läuft nicht".to_string(),
        },
        StatusLine::Daemon {
            model,
            label,
            memory,
        } => {
            let none = match lang {
                Lang::En => "no model",
                Lang::De => "kein Modell",
            };
            let card = memory
                .map(
                    |MemoryUse {
                         used_mib,
                         total_mib,
                     }| {
                        format!(" · {} / {} GB", gib(used_mib, lang), gib(total_mib, lang))
                    },
                )
                .unwrap_or_default();
            format!(
                "{} · {}{card}",
                model.as_deref().unwrap_or(none),
                label_text(label, lang)
            )
        }
    }
}

/// The installer of a newer version could not be started, after the app had stopped for it.
pub(crate) fn update_not_started(error: &std::io::Error, lang: Lang) -> String {
    match lang {
        Lang::En => format!("The update could not be started: {error}"),
        Lang::De => format!("Das Update konnte nicht gestartet werden: {error}"),
    }
}

/// The lease line: who holds the card and since when.
pub(crate) fn lease_text(lease: &LeaseLine, lang: Lang) -> String {
    match lang {
        Lang::En => format!("GPU lent to {} since {}", lease.holder, lease.since),
        Lang::De => format!("GPU verliehen an {} seit {}", lease.holder, lease.since),
    }
}

/// A line of the menu that answers no click.
pub(crate) fn info_text(line: &InfoLine, lang: Lang) -> String {
    match line {
        InfoLine::Status(status) => status_text(status, lang),
        InfoLine::Lease(lease) => lease_text(lease, lang),
    }
}

/// The words of a notice: a title the owner reads first, and the body, which names the model or the
/// path it is about, in the same language.
pub(crate) fn notice_text(notice: &Notice, lang: Lang) -> (String, String) {
    (
        notice_title(notice, lang).to_string(),
        notice_body(notice, lang),
    )
}

fn notice_title(notice: &Notice, lang: Lang) -> &'static str {
    match (notice, lang) {
        (Notice::ModelStoppedFromOutside { .. }, Lang::En) => "Model stopped",
        (Notice::ModelStoppedFromOutside { .. }, Lang::De) => "Modell gestoppt",
        (Notice::ModelReloaded { .. }, Lang::En) => "Model reloaded",
        (Notice::ModelReloaded { .. }, Lang::De) => "Modell geladen",
        (Notice::ResumeGaveUp { .. }, Lang::En) => "Model not reloaded",
        (Notice::ResumeGaveUp { .. }, Lang::De) => "Modell nicht geladen",
        (Notice::LoadRefusedByPause { .. }, Lang::En) => "Model loading is paused",
        (Notice::LoadRefusedByPause { .. }, Lang::De) => "Modellladen ist pausiert",
        (Notice::DaemonGone { .. }, Lang::En) => "Inference Brain stopped",
        (Notice::DaemonGone { .. }, Lang::De) => "Inference Brain beendet",
        (Notice::DaemonStoppedByUser, Lang::En) => "Daemon stopped",
        (Notice::DaemonStoppedByUser, Lang::De) => "Daemon gestoppt",
        (Notice::PrefsRestored { .. }, Lang::En) => "Window preferences restored",
        (Notice::PrefsRestored { .. }, Lang::De) => "Fenster-Einstellungen wiederhergestellt",
        (Notice::TokenRegenerated, Lang::En) => "New gateway token",
        (Notice::TokenRegenerated, Lang::De) => "Neues Gateway-Token",
        (Notice::PollFailed { .. }, Lang::En) => "The status is not updating",
        (Notice::PollFailed { .. }, Lang::De) => "Der Status aktualisiert sich nicht",
        (Notice::DownloadNotAdded { .. }, Lang::En) => "A downloaded model was not added",
        (Notice::DownloadNotAdded { .. }, Lang::De) => {
            "Ein geladenes Modell wurde nicht hinzugefügt"
        }
        (Notice::DaemonStartFailed { .. }, Lang::En) => "The background service did not start",
        (Notice::DaemonStartFailed { .. }, Lang::De) => {
            "Der Hintergrunddienst wurde nicht gestartet"
        }
        (Notice::AppUpdateAvailable { .. }, Lang::En) => "Update available",
        (Notice::AppUpdateAvailable { .. }, Lang::De) => "Update verfügbar",
    }
}

/// Who asked for a model during the pause.
fn refused_by_pause(client: Option<&str>, lang: Lang) -> String {
    match lang {
        Lang::En => format!(
            "{} asked for a model and was turned away",
            client.unwrap_or("A program")
        ),
        Lang::De => format!(
            "{} wollte ein Modell nutzen und wurde abgewiesen",
            client.unwrap_or("Ein Programm")
        ),
    }
}

/// A newer version of the app is out.
fn update_available(version: &str, lang: Lang) -> String {
    match lang {
        Lang::En => format!("Inference Brain {version} is out. Open the window to install it."),
        Lang::De => {
            format!("Inference Brain {version} ist da. Im Fenster lässt es sich installieren.")
        }
    }
}

fn notice_body(notice: &Notice, lang: Lang) -> String {
    match (notice, lang) {
        (Notice::ModelStoppedFromOutside { model }, Lang::En) => {
            format!("{model} was stopped outside Inference Brain")
        }
        (Notice::ModelStoppedFromOutside { model }, Lang::De) => {
            format!("{model} wurde außerhalb von Inference Brain gestoppt")
        }
        (Notice::ModelReloaded { model }, Lang::En) => format!("{model} is loaded again"),
        (Notice::ModelReloaded { model }, Lang::De) => format!("{model} ist wieder geladen"),
        (Notice::ResumeGaveUp { model }, Lang::En) => {
            format!("Inference Brain stopped trying to bring {model} back")
        }
        (Notice::ResumeGaveUp { model }, Lang::De) => {
            format!("Inference Brain versucht nicht mehr, {model} zurückzuholen")
        }
        (Notice::LoadRefusedByPause { client }, _) => refused_by_pause(client.as_deref(), lang),
        (Notice::DaemonGone { reason: None }, Lang::En) => "the daemon is gone".to_string(),
        (Notice::DaemonGone { reason: None }, Lang::De) => "Der Daemon ist beendet".to_string(),
        (Notice::DaemonGone { reason: Some(reason) }, Lang::En) => {
            format!("the daemon is gone: {reason}")
        }
        (Notice::DaemonGone { reason: Some(reason) }, Lang::De) => {
            format!("Der Daemon ist beendet: {reason}")
        }
        (Notice::DaemonStoppedByUser, Lang::En) => "the daemon was stopped".to_string(),
        (Notice::DaemonStoppedByUser, Lang::De) => "Der Daemon wurde gestoppt".to_string(),
        (Notice::PrefsRestored { path }, Lang::En) => format!(
            "the window preferences at {} could not be read; the defaults are in use",
            path.display()
        ),
        (Notice::PrefsRestored { path }, Lang::De) => format!(
            "Die Fenster-Einstellungen unter {} konnten nicht gelesen werden; die Standardwerte sind aktiv",
            path.display()
        ),
        (Notice::AppUpdateAvailable { version }, _) => update_available(version, lang),
        (Notice::TokenRegenerated, Lang::En) => {
            "a new gateway token is stored: restart the daemon so it uses the new value".to_string()
        }
        (Notice::TokenRegenerated, Lang::De) => {
            "Ein neues Gateway-Token ist gespeichert: Starten Sie den Daemon neu, damit er den neuen Wert nutzt"
                .to_string()
        }
        (Notice::PollFailed { message }, Lang::En) => format!("the last poll failed: {message}"),
        (Notice::PollFailed { message }, Lang::De) => {
            format!("Die letzte Abfrage ist fehlgeschlagen: {message}")
        }
        (Notice::DownloadNotAdded { file, .. }, Lang::En) => format!(
            "{file} is in your models folder, but it is not on your model list. Add it from Models."
        ),
        (Notice::DownloadNotAdded { file, .. }, Lang::De) => format!(
            "{file} liegt im Modellordner, steht aber nicht in Ihrer Modellliste. Fügen Sie es unter Modelle hinzu."
        ),
        (Notice::DaemonStartFailed { message }, Lang::En) => {
            format!("the daemon could not be started: {message}")
        }
        (Notice::DaemonStartFailed { message }, Lang::De) => {
            format!("Der Daemon konnte nicht gestartet werden: {message}")
        }
    }
}

/// The words of a start that failed: what the owner sees when the window never opens. The lock
/// held by the tray app or another window is the common case and gets its own sentence, as do a
/// daemon that exited while it started (the reason it gave on its standard error, and where the
/// rest is) and a socket path too long to bind; any other failure keeps the core's own words,
/// which name the file or the socket.
pub(crate) fn start_failure_words(error: &DesktopError, lang: Lang) -> (String, String) {
    let title = match lang {
        Lang::En => "Inference Brain could not start",
        Lang::De => "Inference Brain konnte nicht starten",
    };
    let body = match (error, lang) {
        (DesktopError::AlreadyRunning { path }, Lang::En) => format!(
            "Another Inference Brain owns the daemon (the tray app or another window; the lock is \
             {}). Quit it first, then start this one again.",
            path.display()
        ),
        (DesktopError::AlreadyRunning { path }, Lang::De) => format!(
            "Ein anderes Inference Brain besitzt den Daemon (die Tray-App oder ein anderes \
             Fenster; die Sperre ist {}). Beenden Sie es zuerst und starten Sie dieses danach \
             erneut.",
            path.display()
        ),
        (DesktopError::DaemonExitedDuringStart { reason, .. }, lang) => {
            daemon_exited_words(reason.as_deref(), lang)
        }
        (DesktopError::SocketPathTooLong { path, bytes, limit }, Lang::En) => format!(
            "The socket path is too long: {} ({bytes} bytes, at most {limit} are allowed). Set \
             a shorter path as socket in app.toml or in INFERENCE_BRAIN_SOCKET.",
            path.display()
        ),
        (DesktopError::SocketPathTooLong { path, bytes, limit }, Lang::De) => format!(
            "Der Socket-Pfad ist zu lang: {} ({bytes} Bytes, erlaubt sind höchstens {limit}). In \
             der app.toml bei socket oder in INFERENCE_BRAIN_SOCKET einen kürzeren Pfad \
             eintragen.",
            path.display()
        ),
        (other, _) => other.to_string(),
    };
    (title.to_string(), body)
}

/// The body for a daemon that exited while it started: what happened, the reason it gave on its
/// own line as it stands (a sentence another program writes is not copy), then the one next step
/// (`docs/development/copy.md`, rule 4).
fn daemon_exited_words(reason: Option<&str>, lang: Lang) -> String {
    let (what, next) = match lang {
        Lang::En => (
            "The background service (daemon) stopped while starting.",
            "Details are in the logs.",
        ),
        Lang::De => (
            "Der Hintergrunddienst (Daemon) wurde beim Start beendet.",
            "Details stehen in den Logs.",
        ),
    };
    match reason {
        Some(reason) => format!("{what}\n{reason}\n{next}"),
        None => format!("{what}\n{next}"),
    }
}

/// The body of the notification for a click of the tray that failed: the core's own sentence, except
/// for a daemon that exited while it started and a socket path too long to bind, which have words in
/// both languages (the same ones the boot dialog shows) and keep the path of the log file, an
/// absolute path under the person's home, out of a notification.
pub(crate) fn click_failure(error: &ShellError, lang: Lang) -> String {
    match error {
        ShellError::Core(
            core @ (DesktopError::DaemonExitedDuringStart { .. }
            | DesktopError::SocketPathTooLong { .. }),
        ) => start_failure_words(core, lang).1,
        other => other.to_string(),
    }
}

/// What went wrong with a stop of the daemon, for the notification that says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StopProblem {
    /// The thread that stops the daemon could not be started.
    NotStarted(String),
    /// The core answered the stop with a failure.
    Failed(String),
    /// The thread that stops the daemon ended by a panic.
    Panicked,
}

/// The notification body for a stop that did not go as asked.
pub(crate) fn stop_problem(problem: &StopProblem, lang: Lang) -> String {
    match (problem, lang) {
        (StopProblem::NotStarted(why), Lang::En) => {
            format!("The shell could not start the stop of the daemon: {why}")
        }
        (StopProblem::NotStarted(why), Lang::De) => {
            format!("Das Beenden des Daemons konnte nicht gestartet werden: {why}")
        }
        (StopProblem::Failed(why), Lang::En) => format!("The daemon did not stop as asked: {why}"),
        (StopProblem::Failed(why), Lang::De) => {
            format!("Der Daemon wurde nicht wie gewünscht beendet: {why}")
        }
        (StopProblem::Panicked, Lang::En) => {
            "The stop of the daemon ended by a panic; the window is leaving".to_string()
        }
        (StopProblem::Panicked, Lang::De) => {
            "Das Beenden des Daemons ist abgestürzt; das Fenster wird geschlossen".to_string()
        }
    }
}

/// The words of a window that never painted. The body names the escape hatch: the variable the
/// owner sets, and the reason it helps (`docs/configuration.md` has the row).
pub(crate) fn blank_window_words(lang: Lang) -> (String, String) {
    match lang {
        Lang::En => (
            "Inference Brain: a blank window".to_string(),
            format!(
                "The window has not reported a first painting. If it is empty on your screen, \
                 start Inference Brain with {DMABUF_ENV}=1: the webview then draws without the GPU \
                 buffer that stays blank with the NVIDIA driver.",
            ),
        ),
        Lang::De => (
            "Inference Brain: ein leeres Fenster".to_string(),
            format!(
                "Das Fenster hat keine erste Zeichnung gemeldet. Wenn es bei Ihnen leer ist, \
                 starten Sie Inference Brain mit {DMABUF_ENV}=1: Der Webview zeichnet dann ohne \
                 den GPU-Puffer, der mit dem NVIDIA-Treiber leer bleibt.",
            ),
        ),
    }
}

/// The line the tray shows while the daemon is being stopped. The window counts the seconds; the
/// tray says what is happening.
pub(crate) fn quitting_text(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Quitting: stopping the model",
        Lang::De => "Beenden: das Modell wird gestoppt",
    }
}
