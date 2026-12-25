//! The one object of a run: the desktop core, the doors to the window and the clipboard, the tray,
//! and the threads the shell started.
//!
//! [`Shell`] is the [`Bridge`] every command is given, the [`Stopper`] of a stop, and the owner of
//! the tray's clicks. It is written against the shell's own traits ([`Door`], [`TokenClipboard`],
//! [`TrayView`]), not against the toolkit, so its decisions are tested with doors that record:
//! what an event of the core becomes ([`Shell::publish`]), when the first-paint watchdog starts
//! ([`Shell::show_main`]), which exit requests are held ([`Shell::exit_requested`]), and which
//! click of the tray is carried out on the thread that heard it ([`Shell::on_click`]).
//!
//! Threads, all owned (rule 6): the quit runner (`window::quit`, its handle kept here), the click
//! worker (`worker::Worker`: the tray's actions that can wait — a lease taken back, a model
//! started, a file written, a keyring answered), and the watch (`worker::Ticker`: the seconds of a
//! stop's end, the first-paint bound, the clipboard's expiry). The three clicks that answer at once
//! — the icon, "Open window" and "Quit" — are carried out on the thread that heard them, so a slow
//! job in the queue never stands between a person and their window. A second ticker asks the core
//! once a minute whether its daily look for a newer version of the app is due. Dropping the shell
//! ends the worker and the tickers; the process leaves long before that in practice, and
//! [`Shell::leave`] tells them to stop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use inference_brain::desktop::facts::ProfileFacts;
use inference_brain::desktop::prefs::{SessionLanguage, Theme};
use inference_brain::desktop::preview::ProfilePreview;
use inference_brain::desktop::preview_costs::{CostCandidate, CostPreview};
use inference_brain::desktop::preview_edits::StagedEdits;
use inference_brain::desktop::preview_reader::StagedReader;
use inference_brain::desktop::scan;
use inference_brain::desktop::timing::{self, Kind, Stopwatch};
use inference_brain::desktop::tray::TrayAction;
use inference_brain::desktop::tray::TrayState;
use inference_brain::desktop::{
    ConnectionState, CrashSummary, CredentialsView, DashboardView, DesktopCore, DesktopError,
    DesktopEvent, EnergyHistory, EnergyQuery, FoundInstall, GatewayInfo, Language, Listing, Notice,
    RoleUsage, StopKind, UiPrefs, WindowState,
};
use inference_brain::product::recipes::tuning::{AutoFit, RecipeView};
use inference_brain::product::{
    AppUpdate, ControlAction, EngineFacts, FolderSetupRequest, JobSnapshot, LocatedRuntime,
    PairSetupRequest, ProbeHold, ProductAction, ProductSnapshot, locate_runtime,
};
use serde_json::Value;

use crate::Flags;
use crate::clipboard::TokenClipboard;
use crate::commands::{self, AppInfo, Bridge, ShellError};
use crate::doors::arm_once;
use crate::sent::{Sending, Sent};
use crate::text::{self, Lang};
use crate::timing_log;
use crate::told::Told;
use crate::tray::{self, TrayView};
use crate::window::{
    self, Door, ExitAction, ExitCause, Lifecycle, QUIT_BOUND, QUIT_PACE, Stopper, Watchdog,
};
use crate::worker::{Ticker, Worker};

/// The pace of the shell's own watch.
const WATCH_PACE: Duration = Duration::from_secs(1);
/// How often the core is asked whether its daily look for a newer version is due; the first time
/// this long after the start.
const UPDATE_LOOK_PACE: Duration = Duration::from_secs(60);

/// The shell of one run.
pub(crate) struct Shell {
    door: Arc<dyn Door>,
    clipboard: Arc<dyn TokenClipboard>,
    lifecycle: Arc<Lifecycle>,
    /// The session's locale, read once: what `auto` means for the language.
    locale: Option<String>,
    /// This, as a `Weak`: the jobs the shell hands to its threads hold it, and are held by them.
    me: Weak<Shell>,
    /// The core, once it has started. A command that comes before it is a command of a window with
    /// no daemon owner, which is what the answer says.
    owner: OnceLock<Arc<DesktopCore>>,
    /// The core is only the window of the tray app's daemon (`DesktopCore::window_only`), read
    /// once when the core is set: the shell then has no tray of its own and ends with its window.
    window_only: AtomicBool,
    flags: OnceLock<Flags>,
    tray: OnceLock<Arc<dyn TrayView>>,
    watchdog: Watchdog,
    clicks: OnceLock<Worker>,
    quit_thread: OnceLock<JoinHandle<()>>,
    /// The tray's Quit asked the window (`QUIT_ASK`): a window the show built tells it again once
    /// its page has painted, since the first event came before anyone listened.
    quit_asked: AtomicBool,
    watch: OnceLock<Ticker>,
    /// The refusal of the catalog that the Engines facts carried last: said to the log once while it stays.
    facts_error: Told,
    /// The dashboard the window was sent last: one that is the same again is not sent.
    sent: Sent,
    /// The daily look for a newer version, on a thread of its own: it waits for the network.
    update_look: OnceLock<Ticker>,
}

impl Shell {
    /// A shell before its window: the doors are armed with the toolkit's handles in `setup`.
    pub(crate) fn new(
        door: Arc<dyn Door>,
        clipboard: Arc<dyn TokenClipboard>,
        lifecycle: Arc<Lifecycle>,
        locale: Option<String>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            door,
            clipboard,
            lifecycle,
            locale,
            me: me.clone(),
            owner: OnceLock::new(),
            window_only: AtomicBool::new(false),
            flags: OnceLock::new(),
            tray: OnceLock::new(),
            watchdog: Watchdog::new(),
            clicks: OnceLock::new(),
            quit_thread: OnceLock::new(),
            quit_asked: AtomicBool::new(false),
            watch: OnceLock::new(),
            facts_error: Told::new(),
            sent: Sent::new(),
            update_look: OnceLock::new(),
        })
    }

    /// The flags of the run.
    pub(crate) fn set_flags(&self, flags: Flags) {
        arm_once(&self.flags, flags, "the shell's flags");
    }

    /// The core, once it is there.
    fn core(&self) -> Result<Arc<DesktopCore>, ShellError> {
        self.owner
            .get()
            .cloned()
            .ok_or_else(|| ShellError::window("this window has no daemon owner: it is stopping"))
    }

    pub(crate) fn set_core(&self, core: DesktopCore) {
        self.window_only.store(core.window_only(), Ordering::SeqCst);
        arm_once(&self.owner, Arc::new(core), "the shell's core");
    }

    /// Whether this run is only the window of the tray app's daemon: no tray icon of its own, the
    /// daemon and the lock the tray app's, and the process ends when the window closes.
    pub(crate) fn window_only(&self) -> bool {
        self.window_only.load(Ordering::SeqCst)
    }

    /// A shell that is the window beside the tray app, for a test that has no core to ask.
    #[cfg(test)]
    pub(crate) fn beside_the_tray_app(&self) {
        self.window_only.store(true, Ordering::SeqCst);
    }

    /// Whether the icon exists: Windows may not have taken it yet (`tray_start`).
    pub(crate) fn has_tray(&self) -> bool {
        self.tray.get().is_some()
    }

    /// Whether the run has an icon a hidden window can be reached from: its own, or (beside the tray
    /// app) the tray app's (`tray_start`).
    pub(crate) fn icon(&self) -> crate::tray_start::Icon {
        if self.has_tray() || self.window_only() {
            crate::tray_start::Icon::Present
        } else {
            crate::tray_start::Icon::Missing
        }
    }

    pub(crate) fn set_tray(&self, tray: Arc<dyn TrayView>) {
        arm_once(&self.tray, tray, "the shell's tray");
    }

    /// The language of the shell's words: the preference of `ui.toml` as the core reads it, `auto`
    /// being the session's locale. Before the core exists there is only the locale.
    pub(crate) fn language(&self) -> Lang {
        let preference = self
            .owner
            .get()
            .map_or(Language::Auto, |core| core.prefs().language);
        Lang::of(preference, self.locale.as_deref())
    }

    /// The page the window was closed on, for the window that is built next.
    pub(crate) fn route(&self) -> Option<String> {
        self.owner.get().and_then(|core| core.route())
    }

    /// The palette of the run's preference; a run whose core is not there yet follows the system.
    pub(crate) fn theme(&self) -> Theme {
        self.owner
            .get()
            .map_or(Theme::System, |core| core.prefs().theme)
    }

    /// The size the window draws at: the zoom factor of `ui.toml`'s `ui_size`, as the core reads
    /// it. A run whose core is not there yet draws at 100 %, which is what every window did before
    /// the size was a preference.
    pub(crate) fn size_zoom(&self) -> f64 {
        self.owner
            .get()
            .map_or(1.0, |core| core.prefs().ui_size.zoom())
    }

    /// `window.toml` of this run, beside `ui.toml`: where the window was left. A run whose core is
    /// not there yet has none.
    pub(crate) fn placement_file(&self) -> Option<std::path::PathBuf> {
        self.owner
            .get()
            .map(|core| inference_brain::desktop::placement::path_beside(core.prefs_path()))
    }

    /// The page the window is closing on (the part of its address after `#`).
    pub(crate) fn remember_route(&self, fragment: Option<&str>) {
        if let Some(core) = self.owner.get() {
            core.remember_route(fragment);
        }
    }

    /// The tray as the core says it now, for the shell's first build of it.
    pub(crate) fn tray_state(&self) -> Result<TrayState, ShellError> {
        Ok(self.core()?.tray_state())
    }

    /// Shows the window and gives it the focus. The window is built when it is not there: the
    /// hidden state is no window at all (the webview is destroyed on a close), so every show
    /// after a close is a new page, and a new page has to paint and report on its own. The
    /// first-paint watchdog is therefore put back to the build, before the page can load; a window
    /// that was never shown has no frame to paint, and a tray-only run never builds one.
    pub(crate) fn show_main(&self) {
        let now = Instant::now();
        if self.door.has_window() {
            self.watchdog.start(now);
        } else {
            self.watchdog.restart(now);
        }
        self.door.show_main();
        self.set_window_state(WindowState {
            visible: true,
            focused: self.door.is_focused(),
        });
    }

    /// A window was built in place of one that was closing, because a show waited for the toolkit
    /// to be done with it. The destroy had told the core that nothing is on screen, and nobody
    /// told it that the show came after; so the core is told now, and the poller keeps the pace
    /// of a window that is looked at instead of waiting for a focus event a compositor may not send.
    pub(crate) fn window_rebuilt(&self) {
        self.door.note_window(WindowState {
            visible: true,
            focused: self.door.is_focused(),
        });
    }

    /// The window of the run: shown, or never shown for a tray-only run (`--no-window`) and for a
    /// start at login (`--autostart`), which "Start at login" promises waits in the tray. A window
    /// beside the tray app has no tray to be "only" with: the window is all it is, so it is shown.
    pub(crate) fn present(&self, flags: &Flags) {
        let unreachable = crate::tray_start::window_despite_flags(self.icon());
        if (flags.no_window || flags.autostart) && !self.window_only() && !unreachable {
            self.window_never_shown();
        } else {
            self.show_main();
        }
    }

    /// A run with no window: the core is told, so the poller keeps the pace of a window that is
    /// not on screen instead of the pace of one that is.
    fn window_never_shown(&self) {
        self.set_window_state(WindowState {
            visible: false,
            focused: false,
        });
    }

    pub(crate) fn set_window_state(&self, state: WindowState) {
        if let Some(core) = self.owner.get() {
            core.set_window_state(state);
        }
    }

    /// Nobody looks at the window, or somebody does again: its page gives back what it can.
    pub(crate) fn rest(&self, resting: bool) {
        self.door.rest(resting);
    }

    /// Whether the first-paint watchdog is running, for the test that a tray-only run has none.
    #[cfg(test)]
    pub(crate) fn watchdog_running(&self) -> bool {
        self.watchdog.is_running()
    }

    /// One event of the core, on its channel and with its bare payload (the shapes the webview's
    /// schemas read), and the two things the shell does with it: a notice a person should hear, and
    /// a tray that shows the newest dashboard. A dashboard the window was sent as it stands is not
    /// sent again, and one whose model list the window holds goes without the list ([`Sent`]); the
    /// tray still shows every one, because the tray reads more than the document.
    pub(crate) fn publish(&self, event: DesktopEvent) {
        match self.sent.route(&event) {
            Sending::Nothing => timing_log::event_held_back(event.channel()),
            sending => forward(self.door.as_ref(), &event, sending.listing()),
        }
        match event {
            DesktopEvent::Notice(notice) => {
                self.publish_notice(&notice);
                if let Notice::DaemonStoppedByUser | Notice::DaemonGone { .. } = notice {
                    self.refresh_tray();
                }
            }
            DesktopEvent::Dashboard(_) => {
                timing::time(Kind::Poller, "tray", || self.refresh_tray())
            }
            DesktopEvent::Window(_)
            | DesktopEvent::Product(_)
            | DesktopEvent::ProductJobs(_)
            | DesktopEvent::Connection(_) => {}
        }
    }

    /// A notice the owner should hear, in the window's language. `is_alert` says which ones: a
    /// failed poll is the page head's words, not a noise the desktop makes.
    fn publish_notice(&self, notice: &Notice) {
        // the sentence of a daemon that did not start holds the library's words (a path, the
        // daemon's last words): it is for the log, and the setup says it in its own. The reason a
        // daemon that went left is for the log as well, beside the notification that carries it.
        if let Notice::DaemonStartFailed { .. } | Notice::DaemonGone { reason: Some(_) } = notice {
            say!("inference-brain: {notice}");
        }
        // the tray app tells the daemon's story itself: a window beside it says it a second time
        let told_elsewhere = self.window_only() && notice.is_told_by_the_tray_app();
        if notice.is_alert() && !told_elsewhere {
            let (title, body) = text::notice_text(notice, self.language());
            self.door.notify(&title, &body);
        }
    }

    /// The tray as the newest dashboard says it. Not while a stop runs: the tooltip then says so.
    fn refresh_tray(&self) {
        self.draw_tray(|tray, state, lang| tray.refresh(state, lang));
    }

    /// The tray drawn again whole, after a click: the toolkit flipped the box of a check item
    /// before the action ran, and an action that failed must not leave the mark wrong.
    fn redraw_tray(&self) {
        self.draw_tray(|tray, state, lang| tray.redraw(state, lang));
    }

    fn draw_tray(
        &self,
        draw: impl FnOnce(&dyn TrayView, &TrayState, Lang) -> Result<(), ShellError>,
    ) {
        if self.lifecycle.is_quitting() {
            return;
        }
        let (Some(tray), Some(core)) = (self.tray.get(), self.owner.get()) else {
            return;
        };
        if let Err(error) = draw(tray.as_ref(), &core.tray_state(), self.language()) {
            say!("inference-brain: the tray was not updated: {error}");
        }
    }

    /// A click on the tray. The three clicks that answer at once — the icon, "Open window" and
    /// "Quit" — are carried out here, on the thread that heard them, and every other is handed to
    /// the worker and returned from at once.
    ///
    /// The split is the re-review's ruling (NEW-1): the worker is one serial thread, and a slow
    /// click in its queue — a lease taken back from a daemon that accepts and does not answer is
    /// bound to 180 s — stood between a person and their window, and between them and the tray's
    /// Quit. What is left in the queue is what can wait: a request bound to seconds, a spawn, a
    /// file write, a keyring that waits for a person, and every entry whose check box the tray has
    /// to be drawn again for.
    pub(crate) fn on_click(&self, id: &str) {
        if tray::answers_at_once(id) {
            self.run_here(id);
        } else {
            self.enqueue_click(id);
        }
    }

    /// A click handed to the worker: the toolkit's main thread is the one that heard it and the one
    /// that draws the window, and the job can wait.
    pub(crate) fn enqueue_click(&self, id: &str) {
        let Some(shell) = self.me.upgrade() else {
            return;
        };
        let click = id.to_string();
        let queued = self
            .clicks
            .get()
            .is_some_and(|worker| worker.submit(move || shell.run_click(&click)));
        if !queued {
            say!("inference-brain: the tray click {id:?} came with no worker to carry it out");
        }
    }

    /// One click, carried out on the thread that heard it: the action, and the words of a failure.
    /// The tray is not drawn again here: every `TrayIcon::set_*` is answered on this very thread,
    /// and a menu rebuilt from inside the click of one of its own entries is the toolkit's own
    /// risk to run. Neither of the clicks carried out here answers a check box, and a check box is
    /// what the redraw after a click exists for.
    fn run_here(&self, id: &str) {
        if let Err(error) = self.tray_clicked(id) {
            self.tell(&error);
        }
    }

    /// One click, carried out on the worker: the action, the words of a failure, the tray drawn
    /// again.
    fn run_click(&self, id: &str) {
        if let Err(error) = self.tray_clicked(id) {
            self.tell(&error);
        }
        self.redraw_tray();
    }

    /// The words of a failed click, in a notification: the way the shell reaches a person who is
    /// not looking at the window.
    fn tell(&self, error: &ShellError) {
        let lang = self.language();
        self.door
            .notify(text::title(lang), &text::click_failure(error, lang));
    }

    /// A click on the tray: the empty id is the icon itself, which opens the window; any other is
    /// looked up in the state the menu was built from.
    fn tray_clicked(&self, id: &str) -> Result<(), ShellError> {
        self.apply(&self.tray_action(id)?)
    }

    /// What a click on `id` asks for: the empty id is the icon itself, which opens the window, and
    /// any other is looked up in the state the menu was built from. The read of that state is the
    /// poller's newest snapshot, with no request behind it, so this answers at once.
    fn tray_action(&self, id: &str) -> Result<TrayAction, ShellError> {
        if id.is_empty() {
            return Ok(TrayAction::OpenWindow);
        }
        let state = self.core()?.tray_state();
        tray::action_of(&state, id).ok_or_else(|| ShellError::tray("no such tray entry"))
    }

    /// One entry of the tray menu, carried out on the core: the plan's list, and nothing else. A
    /// model start, a stop, a restart, a switch and a lease take-back are the core's own calls, so
    /// the tray asks the same questions the window does.
    fn apply(&self, action: &TrayAction) -> Result<(), ShellError> {
        use TrayAction as A;
        if matches!(action, A::OpenWindow) {
            self.show_main();
            return Ok(());
        }
        let core = self.core()?;
        match action {
            A::OpenWindow => {}
            A::OpenDashboard => core.open_terminal_dashboard()?,
            A::OpenHibernationSettings => core.open_hibernation_settings()?,
            A::StartDaemon => core.start_daemon()?,
            A::Start { model } => core.start_model(model)?,
            A::Stop => control(&core, ControlAction::Unload)?,
            A::Restart => control(&core, ControlAction::Restart)?,
            A::SetModelLoadingPaused(paused) => core.set_model_loading_paused(*paused)?,
            A::RevokeLease => core.revoke_lease()?,
            A::OpenLogs => core.open_logs()?,
            A::ToggleAutostart => core.set_autostart(!core.autostart())?,
            A::Quit => self.quit_from_tray(&core)?,
        }
        Ok(())
    }

    /// A system notification, through the door.
    pub(crate) fn notify(&self, title: &str, body: &str) {
        self.door.notify(title, body);
    }

    /// A link the window was asked to navigate to, in the system browser (a web address only).
    pub(crate) fn open_external(&self, url: &str) {
        let opened = self.core().and_then(|core| Ok(core.open_external(url)?));
        if let Err(error) = opened {
            self.door
                .notify(text::title(self.language()), &error.to_string());
        }
    }

    /// Starts the stop of the daemon on its own thread and counts the seconds to the window. A
    /// zero bound is the force stop: kill what this shell owns, ask of nothing (AD-4).
    ///
    /// A stop that is already under way is not started again. A Quit is then nothing new; a Force
    /// cuts the running one short (the core brings its deadline to now and returns when the kill is
    /// done), so the seconds are counted by one runner only. A stop that cannot be started is
    /// not under way: the next Quit tries again.
    ///
    /// This returns at once, which is what lets the tray's Quit run on the thread that heard the
    /// click. The one thing it asks of the tray is the tooltip that says what the shell is doing: a
    /// `set_tooltip`, answered on this thread when the caller is the tray's handler, and on the
    /// toolkit's when the caller is a command's thread.
    fn stop_running(&self, bound: Duration) -> Result<(), ShellError> {
        if self.lifecycle.begin() {
            if bound.is_zero() {
                self.cut_short();
            }
            return Ok(());
        }
        let Some(me) = self.me.upgrade() else {
            self.lifecycle.cancel();
            return Err(ShellError::window("the shell is not armed"));
        };
        match window::quit(Arc::clone(&self.door), me, QUIT_PACE, bound) {
            Ok(runner) => {
                arm_once(&self.quit_thread, runner, "the thread of a stop");
                // The tray says what it is doing while the window counts the seconds.
                if let Some(tray) = self.tray.get() {
                    tray.say(text::quitting_text(self.language()));
                }
                Ok(())
            }
            Err(error) => {
                self.lifecycle.cancel();
                Err(error)
            }
        }
    }

    /// The tray's Quit. A one-button setup runs in this process and would end with it, unasked,
    /// so while one is under way the window is shown and asked; its answer is its own
    /// Quit, or nothing. With no setup the stop begins.
    fn quit_from_tray(&self, core: &DesktopCore) -> Result<(), ShellError> {
        let Some(job) = core.setup_underway() else {
            return self.quit_app();
        };
        self.quit_asked.store(true, Ordering::SeqCst);
        self.door.show_main();
        self.door.emit(crate::QUIT_ASK, &quit_ask_payload(&job));
        Ok(())
    }

    /// The Force stop of a stop that runs: kills what the core owns and returns when that is done.
    fn cut_short(&self) {
        if let Some(core) = self.owner.get() {
            core.force_quit();
        }
    }

    /// Starts the worker of the tray's clicks and the watch. Called once the core is there.
    pub(crate) fn start_background(&self) {
        match Worker::start("desktop-tray-clicks") {
            Ok(worker) => arm_once(&self.clicks, worker, "the click worker"),
            Err(error) => say!("inference-brain: no worker for the tray: {error}"),
        }
        let weak = self.me.clone();
        let ticker = Ticker::start("desktop-watch", WATCH_PACE, move || {
            weak.upgrade().is_some_and(|shell| {
                shell.tick(Instant::now());
                true
            })
        });
        match ticker {
            Ok(ticker) => arm_once(&self.watch, ticker, "the watch thread"),
            Err(error) => {
                say!("inference-brain: no watch thread for this window: {error}")
            }
        }
        let weak = self.me.clone();
        let look = Ticker::start("desktop-app-update", UPDATE_LOOK_PACE, move || {
            weak.upgrade().is_some_and(|shell| {
                shell.look_for_update();
                true
            })
        });
        match look {
            Ok(look) => arm_once(&self.update_look, look, "the look for updates"),
            Err(error) => say!("inference-brain: no thread looks for updates: {error}"),
        }
    }

    /// A test's door onto the worker of the clicks: armed with a worker of its own, so the test can
    /// hold a job in the queue and see what the shell carries out beside it.
    #[cfg(test)]
    pub(crate) fn arm_clicks(&self, worker: Worker) {
        arm_once(&self.clicks, worker, "the click worker");
    }

    /// One tick of the watch: the blank-window bound, the clipboard's expiry, and a session that is
    /// ending (the operating system asked the shell to stop).
    pub(crate) fn tick(&self, now: Instant) {
        window::watch_for_blank_window(self.door.as_ref(), &self.watchdog, now);
        self.clipboard.expire(now);
        let ending = self
            .owner
            .get()
            .is_some_and(|core| core.shutdown_requested());
        if ending {
            // best effort: the words of a stop that cannot start go to the window
            let _ = self.stop_running(QUIT_BOUND);
        }
    }

    /// The toolkit asks the process to exit. While a stop that began has not ended the request is
    /// held (`hold`): the daemon must be gone before the process, and the stop's own end asks again
    /// after it has marked itself over. So is the toolkit's own request when its last window is
    /// gone ([`ExitCause::LastWindowGone`]): the tray is the app, and a closed window is no window.
    /// Otherwise the shell's threads are told to end.
    ///
    /// A window beside the tray app is not kept by a tray (it has none; the tray app is the icon),
    /// so its last window going is its end, on purpose: the process leaves, and the tray app and
    /// its daemon run on.
    pub(crate) fn exit_requested(&self, cause: ExitCause, hold: &dyn Fn()) {
        let cause = if self.window_only() && cause == ExitCause::LastWindowGone {
            ExitCause::Asked
        } else {
            cause
        };
        match window::exit_requested(self.door.as_ref(), cause) {
            ExitAction::Hold => hold(),
            ExitAction::Allow => self.leave(),
        }
    }

    /// The process is leaving: end the watch and the click worker. A stop is not forced here: one
    /// that is under way holds the exit (see [`Shell::exit_requested`]), and only the Force stop
    /// button cuts it short.
    fn leave(&self) {
        timing_log::say_table("exit");
        if let Some(watch) = self.watch.get() {
            watch.stop();
        }
        if let Some(clicks) = self.clicks.get() {
            clicks.stop();
        }
        if let Some(look) = self.update_look.get() {
            look.stop();
        }
    }

    /// The core's daily look for a newer version, once there is a core.
    fn look_for_update(&self) {
        if let Some(core) = self.owner.get() {
            core.look_for_app_update();
        }
    }

    /// Starts the newer version that waits for this one to end, if any.
    fn start_successor(&self, core: &DesktopCore) {
        if let Err(error) = core.start_app_update() {
            say!("inference-brain: the update did not start: {error}");
            let lang = self.language();
            self.notify(text::title(lang), &text::update_not_started(&error, lang));
        }
    }

    /// A start that failed after the core had begun: what this shell started is stopped before the
    /// process leaves, so a failed start never leaves a daemon of its own behind.
    pub(crate) fn abandon(&self) {
        self.cut_short();
        self.leave();
    }

    /// The refusal of the catalog that the Engines facts carry, said to the log once while it
    /// stays: the window says it in plain words, and what the loader said is for the log.
    fn note_facts(&self, facts: &EngineFacts) {
        let fresh = self.facts_error.fresh(facts.configuration_error.as_deref());
        if let (true, Some(error)) = (fresh, &facts.configuration_error) {
            say!(
                "inference-brain: the catalog does not load whole, so the engines come from the catalog file alone: {error}"
            );
        }
    }
}

/// One control command through the core's dispatch, as the tray sends it.
fn control(core: &DesktopCore, command: ControlAction) -> Result<(), ShellError> {
    core.dispatch(ProductAction::Control { command })?;
    Ok(())
}

/// One event of the core on the channel it names, with its bare payload. A payload that cannot be
/// written is said on stderr and not sent: the window keeps the last good one. A dashboard is
/// written with or without its model list as `listing` says; any other event is the same either way.
pub(crate) fn forward(door: &dyn Door, event: &DesktopEvent, listing: Listing) {
    let channel = event.channel();
    let making = Stopwatch::start();
    let payload = event.payload_listing(listing);
    let made = making.elapsed();
    match payload {
        Ok(payload) => {
            let bytes = timing_log::json_bytes(&payload);
            let sending = Stopwatch::start();
            door.emit(channel, &payload);
            timing_log::event_sent(
                timing_log::event_name(channel, listing),
                made,
                &sending,
                bytes,
            );
        }
        Err(error) => {
            say!("inference-brain: the {channel} event has no payload: {error}");
        }
    }
}

impl Bridge for Shell {
    fn app_info(&self) -> Result<AppInfo, ShellError> {
        let core = self.core()?;
        Ok(AppInfo {
            name: text::title(self.language()),
            version: env!("CARGO_PKG_VERSION"),
            socket: core.socket().display().to_string(),
            attach_only: self.window_only()
                || self.flags.get().is_some_and(|flags| flags.attach_only),
            owns_daemon: core.owns_daemon(),
            commands: commands::COMMANDS,
        })
    }

    fn dashboard(&self) -> Result<DashboardView, ShellError> {
        // one copy, for the page that asks once when it starts
        let view = self.core()?.dashboard()?;
        Ok(DashboardView::clone(&view))
    }

    fn telemetry_history(&self) -> Result<Value, ShellError> {
        Ok(self.core()?.telemetry_history()?)
    }

    fn telemetry_requests(&self) -> Result<Value, ShellError> {
        Ok(self.core()?.telemetry_requests()?)
    }

    fn gateway(&self) -> Result<GatewayInfo, ShellError> {
        Ok(self.core()?.gateway()?)
    }

    fn role_usage(&self) -> Result<RoleUsage, ShellError> {
        Ok(self.core()?.role_usage()?)
    }

    fn energy_history(&self, query: EnergyQuery) -> Result<EnergyHistory, ShellError> {
        Ok(self.core()?.energy_history(&query)?)
    }

    fn credentials(&self) -> Result<CredentialsView, ShellError> {
        Ok(self.core()?.credentials())
    }

    fn product_dispatch(&self, action: ProductAction) -> Result<String, ShellError> {
        Ok(self.core()?.dispatch(action)?)
    }

    fn product_cancel(&self, id: String) -> Result<(), ShellError> {
        Ok(self.core()?.cancel_job(&id)?)
    }

    fn product_snapshot(&self) -> Result<ProductSnapshot, ShellError> {
        Ok(self.core()?.product_snapshot())
    }

    fn profile_preview(
        &self,
        model_key: String,
        edits: StagedEdits,
        args: Option<Vec<String>>,
        reader: Option<StagedReader>,
    ) -> Result<ProfilePreview, ShellError> {
        Ok(self
            .core()?
            .profile_preview_staged(&model_key, &edits, args.as_deref(), reader)?)
    }

    fn profile_costs(
        &self,
        model_key: String,
        candidates: Vec<CostCandidate>,
    ) -> Result<CostPreview, ShellError> {
        Ok(self.core()?.profile_costs(&model_key, &candidates)?)
    }

    fn profile_facts(&self, model_key: String) -> Result<ProfileFacts, ShellError> {
        Ok(self.core()?.profile_facts(&model_key)?)
    }

    fn scan_installs(&self) -> Result<Vec<FoundInstall>, ShellError> {
        Ok(scan::existing_installs())
    }

    fn locate_runtime(&self, backend: String, path: String) -> Result<LocatedRuntime, ShellError> {
        // A model that serves holds the version probe back, as it holds the builds' probes back:
        // a window that cannot tell yet (no core, or the connection not settled) waits for the
        // background service, and the probe runs only when the core says a model does not run.
        let core = self.core();
        let hold = move || match core.as_ref() {
            Ok(core) => core.probe_hold(),
            Err(_) => ProbeHold::Waiting,
        };
        locate_runtime(&backend, std::path::Path::new(&path), hold).map_err(|error| {
            // The window shows a sentence of its own; what the system said stays in the log.
            eprintln!(
                "inference-brain: the look for the {backend} program in {path} failed: {error}"
            );
            ShellError::from(DesktopError::from(error))
        })
    }

    fn recipes_list(&self) -> Result<Vec<RecipeView>, ShellError> {
        Ok(self.core()?.recipes_list()?)
    }

    fn recipes_fit(&self, id: String) -> Result<AutoFit, ShellError> {
        Ok(self.core()?.recipes_fit(&id)?)
    }

    fn setup_pair(&self, request: PairSetupRequest) -> Result<String, ShellError> {
        Ok(self.core()?.set_up_pair(&request)?)
    }

    fn setup_model_folder(&self, request: FolderSetupRequest) -> Result<String, ShellError> {
        Ok(self.core()?.set_up_model_folder(&request)?)
    }

    fn engine_facts(&self) -> Result<EngineFacts, ShellError> {
        let facts = self.core()?.engine_facts()?;
        self.note_facts(&facts);
        Ok(facts)
    }

    fn engine_offers_set(&self, enabled: bool) -> Result<(), ShellError> {
        Ok(self.core()?.set_engine_offers(enabled)?)
    }

    fn engine_release_check(&self) -> Result<EngineFacts, ShellError> {
        let facts = self.core()?.check_engine_releases()?;
        self.note_facts(&facts);
        Ok(facts)
    }

    fn app_update(&self) -> Result<AppUpdate, ShellError> {
        Ok(self.core()?.app_update())
    }

    fn app_update_check(&self) -> Result<AppUpdate, ShellError> {
        Ok(self.core()?.check_app_update()?)
    }

    fn app_update_set(&self, automatic: bool) -> Result<AppUpdate, ShellError> {
        Ok(self.core()?.set_app_update_automatic(automatic)?)
    }

    fn app_update_install(&self) -> Result<(), ShellError> {
        self.core()?.begin_app_update()?;
        self.quit_app()
    }

    fn token_copy(&self) -> Result<(), ShellError> {
        Ok(self.core()?.token_copy(self.clipboard.as_ref())?)
    }

    fn token_reveal(&self) -> Result<String, ShellError> {
        let revealed = self.core()?.token_reveal()?;
        Ok(revealed.expose().to_string())
    }

    fn token_regenerate(&self) -> Result<bool, ShellError> {
        Ok(self.core()?.token_regenerate()?)
    }

    fn prefs_get(&self) -> Result<UiPrefs, ShellError> {
        Ok(self.core()?.prefs())
    }

    fn port_taken(&self, port: u16, address: &str) -> Result<bool, ShellError> {
        Ok(inference_brain::desktop::port_taken(
            port,
            inference_brain::desktop::LoopbackFamily::of_address(address),
        ))
    }

    fn model_name(&self, path: String) -> Result<String, ShellError> {
        Ok(inference_brain::product::proposed_name(
            std::path::Path::new(&path),
        ))
    }

    fn session_language(&self) -> Result<SessionLanguage, ShellError> {
        // The locale `language()` reads for `auto`, so the tray, the shell's words and the window agree.
        Ok(SessionLanguage::of_locale(self.locale.as_deref()))
    }

    fn prefs_set(&self, prefs: UiPrefs) -> Result<(), ShellError> {
        self.core()?.set_prefs(prefs)?;
        // The size is the window's own: the file is written first — it is the truth of the next
        // start — and the webview that is open now is zoomed to it, so the change is seen at once.
        self.door.zoom(prefs.ui_size.zoom());
        Ok(())
    }

    fn window_hide(&self) -> Result<(), ShellError> {
        self.door.hide_main();
        self.set_window_state(WindowState {
            visible: false,
            focused: false,
        });
        Ok(())
    }

    fn quit_app(&self) -> Result<(), ShellError> {
        self.stop_running(QUIT_BOUND)
    }

    fn force_quit(&self) -> Result<(), ShellError> {
        self.stop_running(Duration::ZERO)
    }

    fn open_logs(&self) -> Result<(), ShellError> {
        Ok(self.core()?.open_logs()?)
    }

    /// The models folder of this PC, in the file manager of the desktop. The core resolves the
    /// folder from the catalog it edits; the shell hands over no path.
    fn open_models_folder(&self) -> Result<(), ShellError> {
        Ok(self.core()?.open_models_folder()?)
    }

    /// The last lines of one crash folder of this install, read by the library off its own log
    /// directory. The reply is the library's document; the shell adds nothing.
    fn crash_summary(&self, path: String) -> Result<CrashSummary, ShellError> {
        Ok(self.core()?.crash_summary(&path)?)
    }

    /// One crash folder of this install, in the file manager of the desktop.
    fn open_crash_folder(&self, path: String) -> Result<(), ShellError> {
        Ok(self.core()?.open_crash_folder(&path)?)
    }

    fn open_terminal_dashboard(&self) -> Result<(), ShellError> {
        Ok(self.core()?.open_terminal_dashboard()?)
    }

    /// The page has painted. The answer is where the connection stands: a window that was built
    /// after the old one went away has heard none of the changes it missed, and the poller tells a
    /// change only. It is an answer and not an event on purpose: the page's listeners may not be
    /// attached yet, and an answer cannot be lost.
    fn app_ready(&self) -> Result<Option<ConnectionState>, ShellError> {
        self.watchdog.reported();
        // a page that has painted holds what it read and heard before its listeners were attached,
        // which may not be the newest: the next dashboard goes to it whatever it is
        self.sent.forget();
        timing_log::page_painted(self.watchdog.since_built(Instant::now()));
        if self.quit_asked.swap(false, Ordering::SeqCst)
            && let Some(job) = self.owner.get().and_then(|core| core.setup_underway())
        {
            self.door.emit(crate::QUIT_ASK, &quit_ask_payload(&job));
        }
        Ok(self.owner.get().and_then(|core| core.connection_known()))
    }

    fn daemon_start(&self) -> Result<(), ShellError> {
        Ok(self.core()?.start_daemon()?)
    }

    fn lease_revoke(&self) -> Result<(), ShellError> {
        Ok(self.core()?.revoke_lease()?)
    }
}

impl Stopper for Shell {
    fn stop_kind(&self) -> StopKind {
        // a shell with no core has no daemon of its own to stop either
        self.owner
            .get()
            .map_or(StopKind::LeavesDaemon, |core| core.stop_kind())
    }

    fn stop(&self, timeout: Duration) -> Result<(), ShellError> {
        let core = self.core()?;
        if timeout.is_zero() {
            core.force_quit();
            return Ok(());
        }
        let stopped = core.quit(timeout);
        // Also after a stop that failed: this process leaves either way, and the installer of the
        // newer version ends what is left of the old one.
        self.start_successor(&core);
        Ok(stopped?)
    }
}

/// What the window is told when the tray's Quit would end a setup: the model it sets up and the
/// bytes it has so far, as its job counts them.
fn quit_ask_payload(job: &JobSnapshot) -> Value {
    serde_json::json!({
        "label": job.setup.as_ref().map_or(job.label.as_str(), |setup| setup.label.as_str()),
        "downloaded_bytes": job.downloaded_bytes,
        "total_bytes": job.total_bytes,
    })
}
