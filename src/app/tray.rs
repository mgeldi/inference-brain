//! The StatusNotifierItem: renders `TrayModel` + `menu_items`, turns clicks into events,
//! and runs the app's main loop. The tray host draws everything; this process owns no
//! window and no GPU context.
use crate::app::autostart::{self, LoginStart, Origin, Shown};
use crate::app::client::{self, MUTATION_TIMEOUT};
use crate::app::config::{self, AppConfig};
use crate::app::daemon_child::{DaemonChild, QUIT_TIMEOUT};
use crate::app::desktop_window;
use crate::app::error::AppError;
use crate::app::icons::Icons;
use crate::app::language::{self, Lang};
use crate::app::menu::{
    AppAction, HibernationSetting, MenuSpec, WindowEntry, activate_action, escape_label, menu_items,
};
use crate::app::model::{Notice, TrayModel, detect_notices};
use crate::app::notify::Notifier;
use crate::app::words::{self, Failed, LoginRefusal, NoticeButton};
use crate::protocol::client::ControlClient;
use crate::protocol::models::ModelsDto;
use crate::protocol::status::StatusDto;
use ksni::blocking::{Handle, TrayMethods};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const GPU_INTERVAL: Duration = Duration::from_secs(5);
const MODELS_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub(crate) enum Event {
    Action(AppAction),
    Failed { what: Failed, error: AppError },
}

pub(crate) struct InferenceBrainTray {
    model: TrayModel,
    autostart: bool,
    /// The language of the menu and the tooltip, read from the window's setting at every poll.
    lang: Lang,
    /// Whether the desktop window's program was found at the last poll.
    window: WindowEntry,
    icons: Arc<Icons>,
    events: Sender<Event>,
}

impl InferenceBrainTray {
    fn send(&self, action: AppAction) {
        // best effort: the receiver is gone only while the tray is quitting
        let _ = self.events.send(Event::Action(action));
    }
}

impl ksni::Tray for InferenceBrainTray {
    fn id(&self) -> String {
        "inference-brain".to_string()
    }

    fn title(&self) -> String {
        "Inference Brain".to_string()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons
            .for_state(self.model.icon)
            .iter()
            .map(|pixmap| ksni::Icon {
                width: pixmap.width,
                height: pixmap.height,
                data: pixmap.data.clone(),
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Inference Brain".to_string(),
            description: self.model.status_words(self.lang),
            icon_name: String::new(),
            icon_pixmap: Vec::new(),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        if let Some(action) = activate_action(&self.model, self.window) {
            self.send(action);
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        menu_items(&self.model, self.autostart, self.window, self.lang)
            .into_iter()
            .map(to_ksni)
            .collect()
    }
}

fn to_ksni(spec: MenuSpec) -> ksni::MenuItem<InferenceBrainTray> {
    use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
    match spec {
        MenuSpec::Label(label) => StandardItem {
            label: escape_label(&label),
            enabled: false,
            ..Default::default()
        }
        .into(),
        MenuSpec::Action {
            label,
            action,
            enabled,
        } => StandardItem {
            label: escape_label(&label),
            enabled,
            activate: Box::new(move |tray: &mut InferenceBrainTray| tray.send(action.clone())),
            ..Default::default()
        }
        .into(),
        MenuSpec::Check {
            label,
            checked,
            action,
            enabled,
        } => CheckmarkItem {
            label: escape_label(&label),
            checked,
            enabled,
            activate: Box::new(move |tray: &mut InferenceBrainTray| tray.send(action.clone())),
            ..Default::default()
        }
        .into(),
        MenuSpec::SubMenu {
            label,
            entries,
            enabled,
        } => SubMenu {
            label: escape_label(&label),
            enabled,
            submenu: entries.into_iter().map(to_ksni).collect(),
            ..Default::default()
        }
        .into(),
        MenuSpec::Models {
            label,
            entries,
            names,
            enabled,
        } => models_submenu(&label, &entries, &names, enabled),
        MenuSpec::Separator => ksni::MenuItem::Separator,
    }
}

/// The radio list of models: a click on one switches to it.
fn models_submenu(
    label: &str,
    entries: &[(String, bool)],
    names: &std::collections::BTreeMap<String, String>,
    enabled: bool,
) -> ksni::MenuItem<InferenceBrainTray> {
    use ksni::menu::{RadioGroup, RadioItem, SubMenu};
    let selected = entries
        .iter()
        .position(|(_, checked)| *checked)
        .unwrap_or(entries.len());
    let keys: Vec<String> = entries.iter().map(|(key, _)| key.clone()).collect();
    SubMenu {
        label: escape_label(label),
        enabled,
        submenu: vec![
            RadioGroup {
                selected,
                select: Box::new(move |tray: &mut InferenceBrainTray, index| {
                    if let Some(key) = keys.get(index) {
                        tray.send(AppAction::Switch(key.clone()));
                    }
                }),
                options: entries
                    .iter()
                    .map(|(key, _)| RadioItem {
                        label: escape_label(names.get(key).unwrap_or(key)),
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
        ],
        ..Default::default()
    }
    .into()
}

/// The notification of `notice` in `lang`: its title, its body and the button it offers.
fn notice_text(
    notice: &Notice,
    lang: Lang,
) -> (String, String, Vec<(&'static str, &'static str, AppAction)>) {
    let (title, body) = words::notice_text(notice, lang);
    let button = |key, kind, action| vec![(key, words::notice_button(kind, lang), action)];
    let actions = match notice {
        Notice::ModelStoppedFromOutside { model } => button(
            "start-again",
            NoticeButton::Again,
            AppAction::Switch(model.clone()),
        ),
        Notice::ModelReloaded { .. } => Vec::new(),
        Notice::ResumeGaveUp { .. } => button("start", NoticeButton::Model, AppAction::Start),
        Notice::LoadRefusedByPause { .. } => button(
            "resume-loading",
            NoticeButton::Resume,
            AppAction::SetModelLoadingPaused(false),
        ),
        Notice::DaemonGone { .. } => button(
            "start-inference",
            NoticeButton::Daemon,
            AppAction::StartInferenceBrain,
        ),
    };
    (title, body, actions)
}

/// The terminal with the dashboard, the file manager on the log folder and the desktop window are
/// the user's own windows: they stay open when the tray quits, so they are the only kind of spawn
/// that is not owned (the daemon, which belongs to the app, is: `DaemonChild`).
fn spawn_detached(command: &mut Command) -> Result<(), AppError> {
    Ok(crate::platform::process::spawn_detached(command)?)
}

fn open_terminal(cfg: &AppConfig, exe: &Path, args: &[&str]) -> Result<(), AppError> {
    let argv = cfg.terminal_argv(exe, args, std::env::var("TERMINAL").ok().as_deref())?;
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env("INFERENCE_BRAIN_SOCKET", &cfg.socket);
    spawn_detached(&mut command)
}

/// Whether the desktop window's program can be started now.
fn window_entry() -> WindowEntry {
    if desktop_window::find().is_some() {
        WindowEntry::Installed
    } else {
        WindowEntry::NotInstalled
    }
}

/// The desktop window, attached to the daemon of the tray that runs on `cfg_path`. The program is
/// looked for again at the click: the menu may have been drawn before it was removed.
fn open_window(cfg_path: &Path) -> Result<(), AppError> {
    let program = desktop_window::find().ok_or(AppError::NoDesktopWindow {
        name: desktop_window::program_name(),
    })?;
    spawn_detached(&mut desktop_window::window_command(&program, cfg_path))
}

struct App {
    cfg: AppConfig,
    cfg_path: PathBuf,
    exe: PathBuf,
    daemon: Option<DaemonChild>,
    /// Why the daemon this app started went, from the last words it left, until the notification
    /// of its going is shown.
    gone_reason: Option<String>,
    events: Sender<Event>,
    notifier: Option<Notifier>,
    hibernation_changes: Sender<HibernationSetting>,
    /// The session's locale, read once: what `auto` means for the language.
    locale: Option<String>,
    /// The directory of the "Start at login" entry (the session's, or one a test names).
    autostart_dir: PathBuf,
    /// Where this program is from, judged once at the start: a build writes no entry.
    origin: Origin,
}

/// What a session start runs for this program: the tray app with the flag that obeys the toggle.
fn login_start(exe: &Path, origin: Origin) -> LoginStart<'_> {
    LoginStart {
        exe,
        args: &["app", "--autostart"],
        origin,
    }
}

impl App {
    /// The language of the menu now: the window's setting, else the session's locale.
    fn lang(&self) -> Lang {
        language::current(&self.cfg_path, self.locale.as_deref())
    }

    /// What the menu may say of "Start at login" now. The setting is read from `app.toml` again (the
    /// window beside the tray toggles it too) and the entry is looked at: on only when the
    /// product's own entry is in place and starts a program that is there.
    fn autostart_shown(&mut self) -> Shown {
        if let Some(setting) = autostart::setting_in(&self.cfg_path) {
            self.cfg.autostart = setting;
        }
        autostart::shown(
            self.cfg.autostart,
            &self.autostart_dir,
            &login_start(&self.exe, self.origin),
        )
    }

    /// Says what became of the write of the entry at the start. A file that is not the product's
    /// and a build folder are not failures, only a line on standard error; a write that failed is
    /// that line with its cause and a notification in the language of the menu.
    fn tell_login_entry(&self, error: &AppError) {
        eprintln!(
            "[inference-brain app] \"Start at login\": no entry was written, and the setting is not shown as on: {error}"
        );
        if login_refusal_of(error).is_none() {
            let (title, body) = words::login_entry_failed(self.lang());
            self.notify(title, body, Vec::new());
        }
    }

    fn mutate(&self, what: Failed, path: &str, body: Option<Value>) {
        let Some(daemon) = &self.daemon else {
            return;
        };
        let socket = daemon.socket().to_path_buf();
        let events = self.events.clone();
        let path = path.to_string();
        // Lifecycle calls can take minutes; the tray keeps updating meanwhile.
        std::thread::spawn(move || {
            let client = ControlClient::new(socket);
            let result = match &body {
                Some(body) => client.post_text(&path, body, MUTATION_TIMEOUT).map(|_| ()),
                None => client.post_empty(&path, MUTATION_TIMEOUT),
            };
            if let Err(error) = result {
                // best effort: the tray may have quit while the call ran
                let _ = events.send(Event::Failed {
                    what,
                    error: AppError::daemon(error),
                });
            }
        });
    }

    fn notify(&self, summary: &str, body: &str, actions: Vec<(&str, &str, AppAction)>) {
        match &self.notifier {
            Some(notifier) => notifier.show(summary, body, actions),
            None => eprintln!("[inference-brain app] {summary}: {body}"),
        }
    }

    /// A daemon that exited on its own is no longer ours to poll. The owner hears of it from the
    /// "daemon is gone" notification; the reason the daemon left in its last words, if it left
    /// one, is kept for that notification (`gone_reason`).
    fn forget_exited_daemon(&mut self) {
        let exit = self
            .daemon
            .as_mut()
            .and_then(DaemonChild::exited_unexpectedly);
        if let Some(exit) = exit {
            self.gone_reason = exit.reason().map(str::to_owned);
            self.daemon = None;
        }
    }

    /// Tells the owner what changed between two polls.
    fn announce_notices(&mut self, previous: &Option<StatusDto>, status: &Option<StatusDto>) {
        for notice in detect_notices(previous, status) {
            // An unanswered poll is not a dead daemon; only our child's exit is.
            if matches!(notice, Notice::DaemonGone { .. }) && self.daemon.is_some() {
                continue;
            }
            let notice = match notice {
                Notice::DaemonGone { .. } => Notice::DaemonGone {
                    reason: self.gone_reason.take(),
                },
                other => other,
            };
            let (summary, body, actions) = notice_text(&notice, self.lang());
            self.notify(&summary, &body, actions);
        }
    }

    /// A daemon counted as gone that answers again (a busy attached one) is still shut down:
    /// Quit must not leave a supervisor or its model behind.
    fn retake_answering_daemon(&mut self) {
        if self.daemon.is_some() || !ControlClient::new(&self.cfg.socket).ping() {
            return;
        }
        match DaemonChild::start(&self.cfg, &self.exe) {
            Ok(daemon) => self.daemon = Some(daemon),
            Err(error) => {
                eprintln!(
                    "[inference-brain] cannot take over the answering daemon to quit it: {error}"
                );
            }
        }
    }

    /// The "Start at login" toggle: the entry names this program with `app --autostart`, the line a
    /// session start obeys. The desktop shell writes the same entry for its own binary
    /// (`desktop::open::set_autostart`).
    fn toggle_autostart(&mut self) -> Result<(), AppError> {
        let turn_on = !self.autostart_shown().on;
        autostart::set(
            turn_on,
            &mut self.cfg,
            &self.cfg_path,
            &self.autostart_dir,
            &login_start(&self.exe, self.origin),
        )
    }

    fn set_model_loading_paused(&self, paused: bool) {
        self.mutate(
            Failed::ModelLoading,
            "/model-loading",
            Some(crate::protocol::to_value(
                &crate::protocol::requests::ModelLoadingRequest::pause_and_unload(paused),
            )),
        );
    }

    fn handle(&mut self, action: AppAction) {
        let result = match action {
            AppAction::Start => {
                self.mutate(Failed::StartModel, "/start", None);
                Ok(())
            }
            AppAction::Stop => {
                self.mutate(Failed::StopModel, "/unload", None);
                Ok(())
            }
            AppAction::Restart => {
                self.mutate(Failed::RestartModel, "/restart", None);
                Ok(())
            }
            AppAction::Switch(model) => {
                let body = serde_json::json!({ "model": model });
                self.mutate(Failed::SwitchModel, "/switch", Some(body));
                Ok(())
            }
            AppAction::RevokeLease => {
                self.mutate(Failed::TakeBackGpu, "/lease/revoke", None);
                Ok(())
            }
            AppAction::OpenWindow => open_window(&self.cfg_path),
            AppAction::OpenDashboard => open_terminal(&self.cfg, &self.exe, &["tui"]),
            AppAction::OpenHibernationSettings => {
                open_terminal(&self.cfg, &self.exe, &["hibernation", "settings"])
            }
            AppAction::SetHibernation(setting) => self
                .hibernation_changes
                .send(setting)
                .map_err(|_| AppError::HibernationWorkerStopped),
            AppAction::OpenLogs => spawn_detached(Command::new("xdg-open").arg(&self.cfg.log_dir)),
            AppAction::ToggleAutostart => self.toggle_autostart(),
            AppAction::SetModelLoadingPaused(paused) => {
                self.set_model_loading_paused(paused);
                Ok(())
            }
            AppAction::StartInferenceBrain => {
                if self.daemon.is_none() {
                    DaemonChild::start(&self.cfg, &self.exe)
                        .map(|daemon| self.daemon = Some(daemon))
                } else {
                    Ok(())
                }
            }
            AppAction::Quit => Ok(()),
        };
        if let Err(error) = result {
            let lang = self.lang();
            let body = match login_refusal_of(&error) {
                Some(refusal) => words::login_refusal(refusal, lang).to_owned(),
                None => error.to_string(),
            };
            self.notify(words::action_failed_title(lang), &body, Vec::new());
        }
    }
}

/// The refusal of the "Start at login" toggle that has plain words, when `error` is one.
fn login_refusal_of(error: &AppError) -> Option<LoginRefusal> {
    match error {
        #[cfg(unix)]
        AppError::AutostartForeignEntry { .. } => Some(LoginRefusal::ForeignEntry),
        AppError::AutostartBuildFolder => Some(LoginRefusal::BuildFolder),
        _ => None,
    }
}

/// What `call` reads from the daemon's socket, `None` without a daemon or when it does not answer.
fn read<T>(
    daemon: &Option<DaemonChild>,
    call: impl FnOnce(&Path) -> Result<T, AppError>,
) -> Option<T> {
    daemon
        .as_ref()
        .and_then(|daemon| call(daemon.socket()).ok())
}

/// Applies tray settings in click order against the latest policy. A slow control response
/// never blocks polling or silently overwrites another tray setting. The worker ends when the
/// returned sender is dropped.
fn spawn_hibernation_worker(socket: PathBuf, events: Sender<Event>) -> Sender<HibernationSetting> {
    let (changes, updates) = mpsc::channel();
    std::thread::spawn(move || {
        for setting in updates {
            if let Err(error) = client::update_hibernation_policy(&socket, &setting) {
                // best effort: the receiver is gone only while the tray is quitting
                let _ = events.send(Event::Failed {
                    what: Failed::Hibernation,
                    error,
                });
            }
        }
    });
    changes
}

/// The notification service, or `None` (said once on stderr) when the bus has none.
fn connect_notifier(events: Sender<Event>) -> Option<Notifier> {
    match Notifier::connect(events) {
        Ok(notifier) => Some(notifier),
        Err(error) => {
            eprintln!("[inference-brain app] notifications unavailable: {error}");
            None
        }
    }
}

/// What the poll loop keeps between rounds: the last reads and when each was taken.
struct Poller {
    previous: Option<StatusDto>,
    gpu: Option<Value>,
    models: Option<ModelsDto>,
    last_status: Instant,
    last_gpu: Instant,
    last_models: Instant,
}

impl Poller {
    /// A poller whose first round is due at once.
    fn new() -> Self {
        let never = crate::clock::instant_ago(MODELS_INTERVAL);
        Self {
            previous: None,
            gpu: None,
            models: None,
            last_status: never,
            last_gpu: never,
            last_models: never,
        }
    }

    /// Make the next round due now (after an action, to show its effect).
    fn poll_soon(&mut self) {
        self.last_status = crate::clock::instant_ago(MODELS_INTERVAL);
    }

    fn poll_if_due(&mut self, app: &mut App, handle: &Handle<InferenceBrainTray>) {
        if self.last_status.elapsed() >= crate::app::POLL_INTERVAL {
            self.poll(app, handle);
        }
    }

    fn poll(&mut self, app: &mut App, handle: &Handle<InferenceBrainTray>) {
        self.last_status = Instant::now();
        app.forget_exited_daemon();
        let status = read(&app.daemon, client::status);
        if let (Some(daemon), Some(status)) = (app.daemon.as_mut(), &status) {
            daemon.note_status(status);
        }
        self.refresh_slow_reads(&app.daemon);
        app.announce_notices(&self.previous, &status);
        let model =
            TrayModel::from_snapshot(status.as_ref(), self.gpu.as_ref(), self.models.as_ref());
        let (autostart, lang) = (app.autostart_shown().on, app.lang());
        let window = window_entry();
        handle.update(move |tray| {
            tray.model = model;
            tray.autostart = autostart;
            tray.lang = lang;
            tray.window = window;
        });
        if status.is_some() || app.daemon.is_none() {
            self.previous = status;
        }
    }

    /// The GPU and the model list change slowly: each is read on its own, longer interval.
    fn refresh_slow_reads(&mut self, daemon: &Option<DaemonChild>) {
        if self.last_gpu.elapsed() >= GPU_INTERVAL {
            self.last_gpu = Instant::now();
            self.gpu = read(daemon, |socket| client::get(socket, "/gpu"));
        }
        if self.models.is_none() || self.last_models.elapsed() >= MODELS_INTERVAL {
            self.last_models = Instant::now();
            self.models = read(daemon, client::models);
        }
    }
}

pub(crate) fn run(
    cfg: AppConfig,
    cfg_path: PathBuf,
    exe: PathBuf,
    daemon: DaemonChild,
) -> Result<(), AppError> {
    let (events, inbox) = mpsc::channel();
    let hibernation_changes = spawn_hibernation_worker(cfg.socket.clone(), events.clone());
    let icons = Arc::new(Icons::load()?);
    let locale = language::session_locale();
    let autostart_dir = config::xdg_autostart_dir();
    let origin = Origin::of_process(&exe);
    let tray = InferenceBrainTray {
        model: TrayModel::from_snapshot(None, None, None),
        autostart: autostart::shown(cfg.autostart, &autostart_dir, &login_start(&exe, origin)).on,
        lang: language::current(&cfg_path, locale.as_deref()),
        window: window_entry(),
        icons,
        events: events.clone(),
    };
    // Assume SNI support: at login the tray host may come up after us.
    let handle = tray
        .assume_sni_available(true)
        .spawn()
        .map_err(AppError::Tray)?;
    // Only a tray that is up gets a login entry: a start with no session bus (ssh, a headless box)
    // fails above and leaves nothing behind. The setting is on until a person turns it off and
    // nothing wrote its entry: write it now.
    let login_entry = autostart::ensure_entry(&cfg, &autostart_dir, &login_start(&exe, origin));
    let notifier = connect_notifier(events.clone());
    let app = App {
        cfg,
        cfg_path,
        exe,
        daemon: Some(daemon),
        gone_reason: None,
        events,
        notifier,
        hibernation_changes,
        locale,
        autostart_dir,
        origin,
    };
    if let Err(error) = &login_entry {
        app.tell_login_entry(error);
    }
    serve(app, &inbox, &handle)
}

/// The main loop: poll the daemon, carry out what the menu asked for, until Quit or a signal.
fn serve(
    mut app: App,
    inbox: &mpsc::Receiver<Event>,
    handle: &Handle<InferenceBrainTray>,
) -> Result<(), AppError> {
    let mut poller = Poller::new();
    loop {
        if crate::platform::signals::SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }
        poller.poll_if_due(&mut app, handle);
        match inbox.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Action(AppAction::Quit)) => break,
            Ok(Event::Action(action)) => {
                app.handle(action);
                poller.poll_soon();
            }
            Ok(Event::Failed { what, error }) => {
                app.notify(
                    &words::failed_title(what, app.lang()),
                    &error.to_string(),
                    Vec::new(),
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    quit(app, handle)
}

/// Stops the daemon the app owns and takes the tray down.
fn quit(mut app: App, handle: &Handle<InferenceBrainTray>) -> Result<(), AppError> {
    // Keep the icon while the model unloads, so a slow quit is visible.
    handle.update(|tray| {
        tray.model.icon = crate::app::model::IconState::Loading;
        tray.model.quitting = true;
    });
    app.retake_answering_daemon();
    let quit = match app.daemon.take() {
        Some(daemon) => daemon.quit(QUIT_TIMEOUT),
        None => Ok(()),
    };
    handle.shutdown().wait();
    quit
}

#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod dbus_tests;
