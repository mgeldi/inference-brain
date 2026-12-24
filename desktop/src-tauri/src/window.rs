//! The window's life: what a close request does, how a stop runs and reports, and the first-paint
//! watchdog.
//!
//! Five decisions of AD-4 live here, and they are the shell's, not the core's: closing the window
//! hides it to the tray, also while a stop runs (only the Force stop button cuts a stop short); the
//! stop of the daemon runs on a thread of its own and counts the seconds out to the window; an
//! exit request that is not the stop's own end is held until the stop reports; the last window
//! going away is not the end of the app, because the tray is (the webview is destroyed when the
//! window is closed, and built again when it is shown); and a webview that never paints is
//! reported with the words and the one variable that helps.
//!
//! [`Door`] is what these decisions may ask of a window: the production door is the Tauri app, a
//! test door records what it was asked. [`Stopper`] is the daemon side, so the runner is tested
//! against a stop that answers when the test says so. Both traits are the shell's own vocabulary;
//! no method of the library is reached around them.
//!
//! The counting thread's handle goes back to the caller ([`crate::shell::Shell`]), which keeps it.
//! Nothing joins it: the runner ends by itself when the daemon is gone, and it is the runner that
//! then asks the process to leave ([`Door::exit`]), so the process outlives it by construction. A
//! stop that is under way is cut short by the force stop from any thread, which is the core's rule
//! (AD-4). No lock is taken here: the state is atomics, because a std `Mutex::lock` is not this
//! crate's policy (rule 2).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use inference_brain::desktop::{StopKind, WindowState};
use serde_json::Value;

use crate::commands::ShellError;
use crate::text::{Lang, StopProblem, blank_window_words, stop_problem, title};

/// How long the window waits for the page's first report before it calls the window blank.
pub(crate) const BLANK_BOUND: Duration = Duration::from_secs(8);
/// The pace at which a stop counts its seconds to the window.
pub(crate) const QUIT_PACE: Duration = Duration::from_secs(1);
/// The bound of a stop: the tray's 150 s, at whose end a running model and the daemon we own are
/// killed (AD-4).
pub(crate) const QUIT_BOUND: Duration = Duration::from_secs(150);

/// One thing the toolkit told the shell about the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowFact {
    /// The keyboard focus came or went.
    Focused(bool),
    /// The window went to the task bar, or came back from it.
    Minimised(bool),
    /// The toolkit has destroyed the window: it is off screen, its webview and the processes behind
    /// it are gone, and the next show builds a new one. A compositor that hides a window without
    /// saying so is the gap AD-5 names, and the page reports its own.
    Destroyed,
}

/// What the window's decisions may ask of the shell.
pub(crate) trait Door: Send + Sync {
    /// The label of the window the shell owns.
    fn main_label(&self) -> &'static str;
    /// The language of the shell's words.
    fn language(&self) -> Lang;
    /// Show it and give it the keyboard focus. A window that is not there is built first, on the
    /// page the last one closed on.
    fn show_main(&self);
    /// Hide it to the tray: the window is destroyed, with its webview, so that the hidden state
    /// holds no page.
    fn hide_main(&self);
    /// Zoom the webview of the window by `factor`: the whole window — text, spacing, controls and
    /// the width in CSS pixels the page lays out at — and not the text alone. A window that is not
    /// there is not zoomed: the next one is built at the factor the preferences say.
    fn zoom(&self, factor: f64);
    /// Whether a window exists, and is not on its way out: a show builds one when this is false, and
    /// the first-paint watchdog reports no window that is not there.
    fn has_window(&self) -> bool;
    /// The toolkit has finished destroying the window. A show that came while it was closing is
    /// carried out now.
    fn window_destroyed(&self);
    /// The window was minimised, or came back: a page nobody sees gives back the memory it can.
    fn rest(&self, minimised: bool);
    /// Whether it is on screen: there, shown and not minimised.
    fn is_visible(&self) -> bool;
    /// Whether it has the keyboard focus.
    fn is_focused(&self) -> bool;
    /// Tell the core what the window is doing, so the poller's pace follows it (AD-5).
    fn note_window(&self, state: WindowState);
    /// One event to the webview, on `channel` and with the bare `payload` its schema reads. The
    /// payload is lent: the dashboard's is the document the mailbox holds, and a copy of it per
    /// event is what lending saves.
    fn emit(&self, channel: &str, payload: &Value);
    /// One second of a stop that is under way, for the window to show, and whether the stop has a
    /// model's memory to save (the window says so only then).
    fn emit_quit_progress(&self, elapsed_s: u64, saves_state: bool);
    /// A system notification: the way the shell reaches a person who is not looking.
    fn notify(&self, title: &str, body: &str);
    /// The stop is over: mark it so, then ask the process to leave. The order matters, because
    /// the exit request that follows is held while a stop runs ([`exit_requested`]).
    fn exit(&self);
    /// Whether a stop is under way or over: the window then hides, as it always does.
    fn quitting(&self) -> bool;
    /// Whether the stop that began has ended: only then may the process leave.
    fn stop_finished(&self) -> bool;
}

/// Where a stop stands: not begun, begun, or over. The shell and its door share one.
#[derive(Debug, Default)]
pub(crate) struct Lifecycle {
    quitting: AtomicBool,
    finished: AtomicBool,
}

impl Lifecycle {
    /// Marks the stop as begun, and says whether it had already been.
    pub(crate) fn begin(&self) -> bool {
        self.quitting.swap(true, Ordering::SeqCst)
    }

    /// The stop could not be started: nothing is under way after all.
    pub(crate) fn cancel(&self) {
        self.quitting.store(false, Ordering::SeqCst);
    }

    /// Whether a stop has begun (and may be over).
    pub(crate) fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// The stop has ended: the process may leave.
    pub(crate) fn finish(&self) {
        self.finished.store(true, Ordering::SeqCst);
    }

    /// Whether the stop that began has ended.
    pub(crate) fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

/// The daemon side of a stop: the core, reached through the shell that owns it.
pub(crate) trait Stopper: Send + Sync {
    /// Asks the daemon to shut down and waits up to `timeout`. A zero timeout is the force stop:
    /// kill what we own, ask of nothing.
    fn stop(&self, timeout: Duration) -> Result<(), ShellError>;
    /// What this stop does, looked at before it begins: the daemon is asked to stop with a model's
    /// memory saved first, asked to stop with nothing to save, or left alone. The window says only
    /// what is true of it.
    fn stop_kind(&self) -> StopKind;
}

/// The state of a window that is off screen and has no focus.
const fn hid() -> WindowState {
    WindowState {
        visible: false,
        focused: false,
    }
}

/// A close request on the window named `label`: the main window is hidden to the tray and the
/// process stays, also while a stop runs: a person who closes the window to get it out of
/// the way must not cut a model's shutdown short, and only the Force stop button does that. Any
/// other window is left to close for good and answers for nothing: it hides no main window, marks
/// no stop as over, and above all never asks the process to leave. That request is the main
/// window's decision, and a Quit that holds the exit for its stop ends when the stop says so
/// ([`exit_requested`]) — not when a window the shell does not own is dismissed (NEW-2).
pub(crate) fn close_requested(door: &dyn Door, label: &str, prevent_close: &dyn Fn()) {
    if label != door.main_label() {
        return;
    }
    prevent_close();
    door.hide_main();
    door.note_window(hid());
}

/// What the shell does with a request of the toolkit to exit the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitAction {
    /// Let it happen: no stop is under way, or the one that was has ended.
    Allow,
    /// Hold it: a stop is under way and the process leaves when the runner says so, or the last
    /// window went away and the tray is what keeps the app.
    Hold,
}

/// Who asks the process to exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitCause {
    /// The toolkit's own rule: its last window is gone, and it asks whether the app should end with
    /// it. It should not: the window is destroyed on every close, and the tray is the app.
    LastWindowGone,
    /// The shell asked on purpose: a stop's end, a start that cannot go on.
    Asked,
}

/// An exit request: held while a stop that began has not ended. The stop's own end asks for the
/// exit after it has marked itself over, so that request passes; any other (a compositor, the
/// toolkit's last-window rule) waits for it, because the daemon must be gone before the process.
///
/// [`ExitCause::LastWindowGone`] is held outright, with or without a stop: only a request the shell
/// made on purpose ends the app.
pub(crate) fn exit_requested(door: &dyn Door, cause: ExitCause) -> ExitAction {
    let stopping = door.quitting() && !door.stop_finished();
    let kept_by_the_tray = cause == ExitCause::LastWindowGone && !door.quitting();
    if stopping || kept_by_the_tray {
        ExitAction::Hold
    } else {
        ExitAction::Allow
    }
}

/// One fact the toolkit reported about the window, told to the core: the poller's pace follows the
/// window, and a compositor that sends nothing on a workspace change is not a silent one, because
/// the page reports its own visibility too (AD-5).
pub(crate) fn window_event(door: &dyn Door, label: &str, fact: WindowFact) {
    if label != door.main_label() {
        return;
    }
    match fact {
        WindowFact::Focused(focused) => door.note_window(WindowState {
            visible: door.is_visible(),
            focused,
        }),
        WindowFact::Minimised(minimised) => {
            door.rest(minimised);
            door.note_window(WindowState {
                visible: door.is_visible(),
                focused: door.is_focused(),
            });
        }
        WindowFact::Destroyed => {
            crate::timing_log::say_table("window_closed");
            door.note_window(hid());
            door.window_destroyed();
        }
    }
}

/// Starts a stop of the daemon on a thread of its own and counts the seconds out to the window.
///
/// The stop never runs on the caller's thread: the caller is the command's thread on the event loop,
/// and a daemon that takes its time unloading a model must not take the window with it (AD-4). The
/// answer is the handle of the counting thread, which the shell keeps and never joins: the runner
/// ends by itself when the daemon is gone, and it is the runner that then asks the process to leave,
/// so the process outlives it by construction (see the header).
pub(crate) fn quit(
    door: Arc<dyn Door>,
    stopper: Arc<dyn Stopper>,
    pace: Duration,
    bound: Duration,
) -> Result<JoinHandle<()>, ShellError> {
    std::thread::Builder::new()
        .name("desktop-quit".to_string())
        .spawn(move || count_and_stop(&door, stopper, pace, bound))
        .map_err(ShellError::window)
}

/// The counting loop: one report per second that passes, then the outcome of the stop, then the
/// window leaves.
fn count_and_stop(
    door: &Arc<dyn Door>,
    stopper: Arc<dyn Stopper>,
    pace: Duration,
    bound: Duration,
) {
    let started = Instant::now();
    // looked at before the stop begins: the stop moves the daemon out from under the dashboard
    let kind = stopper.stop_kind().within(bound);
    let (answered, answer) = channel();
    let words = |problem: StopProblem| {
        let lang = door.language();
        door.notify(title(lang), &stop_problem(&problem, lang));
    };
    let spawned = std::thread::Builder::new()
        .name("desktop-stop-daemon".to_string())
        .spawn(move || {
            let outcome = stopper.stop(bound);
            // best effort: a window that has left is a stop that still has to finish
            let _ = answered.send(());
            outcome
        });
    let stopped = match spawned {
        Ok(handle) => handle,
        Err(error) => {
            words(StopProblem::NotStarted(error.to_string()));
            door.exit();
            return;
        }
    };

    let mut told = 0_u64;
    while answer.recv_timeout(pace).is_err() {
        let secs = started.elapsed().as_secs();
        if secs > told {
            told = secs;
            // a stop that leaves the daemon alone has no seconds to count out
            if let Some(saves_state) = kind.progress() {
                door.emit_quit_progress(secs, saves_state);
            }
        }
    }
    match stopped.join() {
        Ok(Ok(())) => {}
        Ok(Err(error)) => words(StopProblem::Failed(error.to_string())),
        Err(_) => words(StopProblem::Panicked),
    }
    door.exit();
}

/// The first-paint watchdog: the page reports once it has painted. A window that never reported is
/// the blank window of the spike's finding (C1), and the owner needs the words and the one variable
/// that helps before they can guess at it.
///
/// It is not running until a window is shown ([`Watchdog::start`]): a tray-only run never maps a
/// window, and a window that is not on screen has no frame to paint. The report may come before the
/// start (a page that loaded while hidden); it is remembered. Every window the shell builds is a
/// new page that has to report on its own: [`Watchdog::restart`] puts the clock back to the build
/// and forgets the report of the page that is gone.
#[derive(Debug)]
pub(crate) struct Watchdog {
    /// The instant the nanoseconds of `started` count from.
    base: Instant,
    /// Nanoseconds since `base`, plus one; zero while no window has been shown.
    started: AtomicU64,
    ready: AtomicBool,
    told: AtomicBool,
}

impl Default for Watchdog {
    fn default() -> Self {
        Self {
            base: Instant::now(),
            started: AtomicU64::new(0),
            ready: AtomicBool::new(false),
            told: AtomicBool::new(false),
        }
    }
}

impl Watchdog {
    /// A watchdog that is not running.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A watchdog running since `started`.
    #[cfg(test)]
    pub(crate) fn started_at(started: Instant) -> Self {
        let watchdog = Self::new();
        watchdog.start(started);
        watchdog
    }

    /// `at` as the count `started` keeps; never zero, which is "not running".
    fn stamp(&self, at: Instant) -> u64 {
        let nanos = at.saturating_duration_since(self.base).as_nanos();
        u64::try_from(nanos)
            .unwrap_or(u64::MAX - 1)
            .saturating_add(1)
    }

    /// A window was shown at `at`. Only the first show counts: a later show of the same page finds
    /// the clock already running.
    pub(crate) fn start(&self, at: Instant) {
        // best effort: the first show wins, a later one finds the clock already running
        let _ =
            self.started
                .compare_exchange(0, self.stamp(at), Ordering::SeqCst, Ordering::SeqCst);
    }

    /// A new page was built at `at`: its report is awaited from now, and the word said about the
    /// page before it is not said about this one. Called before the page can load, so that its
    /// report cannot come ahead of the reset.
    pub(crate) fn restart(&self, at: Instant) {
        self.ready.store(false, Ordering::SeqCst);
        self.told.store(false, Ordering::SeqCst);
        self.started.store(self.stamp(at), Ordering::SeqCst);
    }

    /// Whether the clock is running.
    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.started.load(Ordering::SeqCst) != 0
    }

    /// How long ago the page now being waited for was built: `None` while no window has been shown.
    pub(crate) fn since_built(&self, now: Instant) -> Option<Duration> {
        let nanos = self.started.load(Ordering::SeqCst).checked_sub(1)?;
        let built = self.base.checked_add(Duration::from_nanos(nanos))?;
        Some(now.saturating_duration_since(built))
    }

    /// The page painted: stood down until the next page is built.
    pub(crate) fn reported(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }

    /// Whether `now` is past the bound with no report and no word said yet.
    fn due(&self, now: Instant) -> bool {
        let stamp = self.started.load(Ordering::SeqCst);
        let past_bound = stamp
            .checked_sub(1)
            .and_then(|nanos| self.base.checked_add(Duration::from_nanos(nanos)))
            .and_then(|started| started.checked_add(BLANK_BOUND))
            .is_some_and(|due| now >= due);
        past_bound && !self.ready.load(Ordering::SeqCst) && !self.told.load(Ordering::SeqCst)
    }
}

/// One look at the watchdog: at the bound, one notification and one log line naming the escape
/// hatch, and never a second report of the same window. A window that is not there (closed before
/// its page painted, and not shown again) is not blank, and is not reported: the next window that
/// is built restarts the clock.
pub(crate) fn watch_for_blank_window(door: &dyn Door, watchdog: &Watchdog, now: Instant) {
    if !door.has_window() || !watchdog.due(now) || watchdog.told.swap(true, Ordering::SeqCst) {
        return;
    }
    let (title, body) = blank_window_words(door.language());
    say!("inference-brain: {body}");
    door.notify(&title, &body);
}
