//! The one poller: the dashboard contract of the terminal UI, the paces of the shell, and the
//! states the window is told about.
//!
//! One thread, kept as a `JoinHandle` (rule 6), reads `GET /dashboard?models_rev=N` through a
//! client tagged `gui-poll`, so the daemon keeps the polls out of its request history. The reply
//! is parsed once; the `{"unchanged": true}` marker is merged on this side, so every event
//! carries the whole model list; the newest view replaces an unread one in [`Mailbox`] (one slot,
//! never a queue) and goes out through the [`EventSink`].
//!
//! The pace is the window's: [`Paces::DOCUMENTED`] is one second, a quarter second while the
//! public port has a request in flight, two seconds once the window has been unfocused for a minute
//! (one while a request runs: it may stand on a second screen, watched), and five seconds while it is
//! hidden, because the tray still needs the status. A poll that answers nothing
//! is counted by [`Liveness`]: three misses in a row are a [`ConnectionState::Lost`], one answer
//! after them is [`ConnectionState::Connected`] again, and the exit of a daemon we own is
//! [`ConnectionState::Gone`]. `Gone` settles: the exited child leaves the ownership cell (as the
//! tray's `forget_exited_daemon` does), `Lost` is not said again over it, and only an answer
//! moves the state on.
//!
//! `Lost` is for a daemon there was: one that answered at least once, or one the ownership cell
//! holds (owned or attached). A core with neither has no daemon to lose — a first run, where the
//! start opens none until the setup has made a catalog — so its first failed poll says
//! [`ConnectionState::Gone`] at once ("no daemon"), with no wait for three misses, and the window
//! can open the setup. The daemon the setup then starts moves the state on with its first answer.
//!
//! The first model of a first run starts the first daemon: the poller sees the product snapshot move
//! from a catalog with no model to one with a row ([`idle_start::first_model`]) and, with no daemon
//! held, starts the idle one through [`IdleStart::start_for_first_model`], on its own thread and
//! under the gate every other start takes, and polls at once when it is up. It is the first run
//! only: once a daemon has been held or has answered in this core, a catalog that loses its last
//! model and gets one back starts nothing (the person may have stopped the daemon). The start can
//! take ten seconds, during which no poll is made; it ends within one look (100 ms, up to three seconds while a ping waits on a silent socket) when this
//! thread is asked to stop or a Force stop begins (the daemon it spawned is killed and reaped
//! first), so a stop and a `Drop` that join the thread do not wait for a daemon that is not
//! coming. A failure is a [`Notice::DaemonStartFailed`], which the shell notes in `desktop.log`, and
//! the window's "Try again" is the core's own start. A catalog that was already configured when the core began is not a first
//! model, and a core that only attaches never starts a daemon.
//!
//! A daemon this core owns that **died** (exited with a failure: killed, crashed) is started again
//! on this thread, through the same idle start, a few times and no more ([`Revival`]); one
//! that exited with success was stopped on purpose and stays stopped, and a daemon this core only
//! attached to is never started in its place.
//!
//! Every dashboard the poll answers is offered to the hand-over of an older electricity price
//! (`energy_handover`): it decides on the first one that has an `energy` component, takes the
//! preferences cell for a copy and for the store of its result, and talks to the socket and the
//! file with no lock held, so it adds nothing to the lock order below.
//!
//! With `INFERENCE_BRAIN_TIMING=1` every turn is timed (`timing`): the poll, the revival and the product watch,
//! the read of the dashboard (`fetch`, which waits for the daemon) apart from what is done with the
//! answer (`answer`: the merge, the mailbox, the event and the notices), and the whole turn.
//!
//! The product service is watched on every turn, whatever the poll answered ([`ProductWatch`]):
//! an engine install or a model download runs while the daemon is down, and the webview does not
//! poll. When the connection comes back the lifecycle attach of the service is made again if it
//! was lost.
//!
//! Lock order, outermost first: the gate of `idle` (taken by the first model's start, with nothing of
//! the poller's held), `daemon`, `window`, `connection`, `mailbox`. No lock is held
//! across a socket read. The `daemon` lock is held across `note_status`, which reads one
//! process's start time in `/proc` and nothing else, and across the `try_wait` of an owned child;
//! it is the ownership cell `quit` blocks on, and neither call waits for anything.

use super::catalog_link::CatalogLink;
use super::dashboard::DashboardView;
use super::energy_handover::Handover;
use super::error::DesktopError;
use super::events::{ConnectionState, DesktopEvent, EventSink, Notice, WindowState};
use super::idle_start::{self, IdleStart};
use super::login_watch::LoginWatch;
use super::product_link::{ProductChange, ProductWatch};
use super::revive::{Revival, Turn};
use super::timing::{self, Kind, Stopwatch};
use crate::app::daemon_child::{DaemonChild, Liveness};
use crate::app::model;
use crate::product::ProductService;
use crate::protocol::GUI_POLL_TAG;
use crate::protocol::client::{ControlClient, READ_TIMEOUT};
use crate::protocol::dashboard::dashboard_path;
use crate::protocol::status::StatusDto;
use crate::sync::LockExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a window may be unfocused before the poll goes one pace down.
pub(crate) const FOCUS_SLOW_AFTER: Duration = Duration::from_secs(60);

/// The paces of a shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Paces {
    /// A request is in flight and the window is on screen: watch the numbers move.
    pub(crate) live: Duration,
    /// The window is on screen: the tray's pace.
    pub(crate) normal: Duration,
    /// The window is on screen and has been unfocused for a minute, with nothing running.
    pub(crate) aside: Duration,
    /// The window is hidden.
    pub(crate) hidden: Duration,
}

impl Paces {
    /// The paces the plan fixes: one second, a quarter second, two and five seconds.
    pub(crate) const DOCUMENTED: Paces = Paces {
        live: Duration::from_millis(250),
        normal: Duration::from_secs(1),
        aside: Duration::from_secs(2),
        hidden: Duration::from_secs(5),
    };

    /// The pace of a window in `state`, with a request in flight (`live`) and unfocused for
    /// `blurred_for`.
    pub(crate) fn for_window(
        self,
        state: WindowState,
        live: bool,
        blurred_for: Duration,
    ) -> Duration {
        if !state.visible {
            return self.hidden;
        }
        let aside = !state.focused && blurred_for >= FOCUS_SLOW_AFTER;
        match (aside, live) {
            (false, true) => self.live,
            (false, false) | (true, true) => self.normal,
            (true, false) => self.aside,
        }
    }
}

/// The window's state, with the moment it lost its focus. A fresh cell is a window on screen and
/// focused: what a shell that opened one reports.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WindowCell {
    pub(crate) state: WindowState,
    pub(crate) blurred_at: Option<Instant>,
}

impl WindowCell {
    /// The state the shell reported, and the focus clock that goes with it.
    pub(crate) fn set(&mut self, state: WindowState) {
        if self.state.focused && !state.focused {
            self.blurred_at = Some(Instant::now());
        }
        if state.focused {
            self.blurred_at = None;
        }
        self.state = state;
    }

    /// Whether nobody looks at the window: it is off screen, or has been unfocused for a minute.
    pub(crate) fn is_resting(self) -> bool {
        !self.state.visible || (!self.state.focused && self.blurred_for() >= FOCUS_SLOW_AFTER)
    }

    /// How long the window has been unfocused.
    pub(crate) fn blurred_for(self) -> Duration {
        self.blurred_at.map_or(Duration::ZERO, |at| {
            Instant::now().saturating_duration_since(at)
        })
    }
}

/// The state of the connection, and whether the window has been told it. A core starts as `Gone`
/// before its first poll, and that start is not news: the first state the poller or a quit settles
/// on is published even when it equals the start, so a daemon that exits before it ever answered
/// still reaches the window as a `Gone`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    state: ConnectionState,
    announced: bool,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            state: ConnectionState::Gone,
            announced: false,
        }
    }
}

impl Link {
    /// The state as it stands.
    pub(crate) fn state(self) -> ConnectionState {
        self.state
    }

    /// The state, once one has been told to the window; `None` before the first.
    pub(crate) fn announced_state(self) -> Option<ConnectionState> {
        self.announced.then_some(self.state)
    }

    /// Takes `state`, and says whether the window must be told: it differs from the last one, or
    /// no state has been told yet.
    pub(crate) fn settle(&mut self, state: ConnectionState) -> bool {
        let tell = !self.announced || self.state != state;
        self.state = state;
        self.announced = true;
        tell
    }
}

/// The newest view, in one slot: a publish replaces what no one has read. The slot holds an
/// `Arc`, so a reader (a command, the tray, a guard of a stop) takes the view by a pointer, never
/// by a copy of a document that is as big as the catalog.
#[derive(Default)]
pub(crate) struct Mailbox {
    slot: Mutex<Option<Arc<DashboardView>>>,
}

impl Mailbox {
    /// Puts `view` in the slot, dropping an unread one.
    pub(crate) fn publish(&self, view: Arc<DashboardView>) {
        *self.slot.lock_recover() = Some(view);
    }

    /// The newest view, leaving it in the slot.
    pub(crate) fn latest(&self) -> Option<Arc<DashboardView>> {
        self.slot.lock_recover().clone()
    }

    /// The newest view, emptying the slot: what a shell takes when it wants the view once. The
    /// mailbox test is its user.
    #[cfg(test)]
    pub(crate) fn take(&self) -> Option<Arc<DashboardView>> {
        self.slot.lock_recover().take()
    }
}

/// What the poller reads, and what it publishes to.
pub(crate) struct PollerOptions {
    /// The daemon's control socket.
    pub(crate) socket: PathBuf,
    /// The window's subscription.
    pub(crate) sink: Arc<dyn EventSink>,
    /// The paces of this run.
    pub(crate) paces: Paces,
    /// The ownership cell, so a poll can tell `DaemonChild` what the status named.
    pub(crate) daemon: Arc<Mutex<Option<DaemonChild>>>,
    /// The window, as the shell last set it.
    pub(crate) window: Arc<Mutex<WindowCell>>,
    /// The one-slot mailbox the shell reads.
    pub(crate) mailbox: Arc<Mailbox>,
    /// The connection state, shared with the core.
    pub(crate) connection: Arc<Mutex<Link>>,
    /// The product service, when the core has one: its jobs are the `ib://product` events.
    pub(crate) service: Option<ProductService>,
    /// Which catalog the service is bound to: every status the poll reads is told to it, so a
    /// daemon that is reloaded onto another file is followed within one poll.
    pub(crate) catalog: Option<Arc<CatalogLink>>,
    /// "Start at login" as `app.toml` has it, shown in every product snapshot in place of the
    /// service's own copy of the toggle.
    pub(crate) autostart: Option<Arc<LoginWatch>>,
    /// The start of the idle daemon, for the first model of a first run; `None` for a core that
    /// never starts a daemon.
    pub(crate) idle: Option<Arc<IdleStart>>,
    /// The hand-over of an older electricity price to the daemon, offered every dashboard until it
    /// has decided; `None` for a poller that has no preferences to hand over.
    pub(crate) handover: Option<Arc<Handover>>,
}

impl PollerOptions {
    /// The options of a poller test: a socket, a sink and paces, with nothing owned and a window
    /// on screen.
    #[cfg(all(test, unix))]
    pub(crate) fn of(socket: PathBuf, sink: Arc<dyn EventSink>, paces: Paces) -> Self {
        Self {
            socket,
            sink,
            paces,
            daemon: Arc::new(Mutex::new(None)),
            window: Arc::new(Mutex::new(WindowCell::default())),
            mailbox: Arc::new(Mailbox::default()),
            connection: Arc::new(Mutex::new(Link::default())),
            service: None,
            catalog: None,
            autostart: None,
            idle: None,
            handover: None,
        }
    }
}

/// The poller thread, owned by the core that started it.
pub(crate) struct Poller {
    wake: SyncSender<()>,
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl Poller {
    /// Starts the thread: one poll at once, then the pace of the window.
    pub(crate) fn start(options: PollerOptions) -> Self {
        let (wake, woken) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let state = Loop::new(options);
        let flag = Arc::clone(&stop);
        let handle = std::thread::spawn(move || state.run(&woken, &flag));
        Self {
            wake,
            stop,
            handle: Mutex::new(Some(handle)),
        }
    }

    /// Tells the thread to end after the poll it is in, without waiting for it: a Force stop does
    /// not stand behind a read of up to three seconds.
    pub(crate) fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // best effort: a full or closed wake box still leaves the stop flag for the loop
        let _ = self.wake.try_send(());
    }

    /// Stops the thread and joins it: a poll is bounded by its own read timeout, and a start of the
    /// first daemon, which it may be in, ends within one look of the request (100 ms, up to three seconds while a ping waits) (it kills the daemon it
    /// spawned), so this returns within a pace plus one read, or plus the kill of that daemon.
    pub(crate) fn stop(&self) {
        self.request_stop();
        let handle = self.handle.lock_recover().take();
        if let Some(handle) = handle {
            // A poller thread that ended on a panic has said so on the test's stdout; the loop
            // holds no lock the shell needs, so the join's answer is a line, not a panic here.
            if handle.join().is_err() {
                eprintln!("[inference-brain desktop] the poller thread ended on a panic");
            }
        }
    }

    /// Asks for the next poll now, as the tray's `poll_soon` does after any mutation.
    pub(crate) fn wake_now(&self) {
        // best effort: a wake already pending is the same wake
        let _ = self.wake.try_send(());
    }
}

/// The loop's own state: what it last saw, and what the window looks like.
struct Loop {
    client: ControlClient,
    sink: Arc<dyn EventSink>,
    paces: Paces,
    daemon: Arc<Mutex<Option<DaemonChild>>>,
    window: Arc<Mutex<WindowCell>>,
    mailbox: Arc<Mailbox>,
    connection: Arc<Mutex<Link>>,
    product: ProductWatch,
    /// Which catalog the product service is bound to, told every status the poll reads.
    catalog: Option<Arc<CatalogLink>>,
    /// The revision of the model list the last answer carried.
    revision: Option<u64>,
    /// Whether the daemon advertises a revision at all: an old one answers a query with a 404.
    advertised: bool,
    /// The last status, for the notices.
    previous: Option<StatusDto>,
    liveness: Liveness,
    /// The words of the failure that is already a notice, so a streak of them is one notice.
    failure: Option<String>,
    /// A request in flight, as the last answer said.
    live: bool,
    /// The daemon we owned exited and has been said to be gone: `Lost` is not said over it, and
    /// only an answer ends it.
    gone: bool,
    /// The start of the idle daemon, for the first model of a first run.
    idle: Option<Arc<IdleStart>>,
    /// The hand-over of an older electricity price, offered every dashboard.
    handover: Option<Arc<Handover>>,
    /// Whether the catalog held a model in the product snapshot seen last.
    configured: Option<bool>,
    /// A poll has been answered at least once: there was a daemon, so silence after it is `Lost`.
    answered_once: bool,
    /// A daemon has been held at some turn of this core: opened at the start, attached to, or
    /// started by the poller. With `answered_once` it closes the first run (see `watch_product`).
    ever_held: bool,
    /// The starts of an owned daemon that died, when the idle start makes them.
    revival: Revival,
    /// Whether the shell was last told that nobody looks at the window.
    resting: bool,
}

impl Loop {
    fn new(options: PollerOptions) -> Self {
        Self {
            client: ControlClient::new(&options.socket).with_client_tag(GUI_POLL_TAG),
            sink: options.sink,
            paces: options.paces,
            daemon: options.daemon,
            window: options.window,
            mailbox: options.mailbox,
            connection: options.connection,
            product: ProductWatch::new(options.service).showing_autostart(options.autostart),
            catalog: options.catalog,
            revision: None,
            advertised: false,
            previous: None,
            liveness: Liveness::default(),
            failure: None,
            live: false,
            gone: false,
            idle: options.idle,
            handover: options.handover,
            configured: None,
            answered_once: false,
            ever_held: false,
            revival: Revival::default(),
            resting: false,
        }
    }

    /// One poll and one look at the product service, then the sleep of the pace, cut short by a
    /// wake or the stop.
    fn run(mut self, woken: &Receiver<()>, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) {
            self.tell_rest();
            let turn = Stopwatch::start();
            timing::time(Kind::Poller, "poll", || self.poll());
            timing::time(Kind::Poller, "revive", || self.revive(stop));
            timing::time(Kind::Poller, "product", || self.watch_product(stop));
            turn.stop(Kind::Poller, "turn");
            let pace = self.pace();
            match woken.recv_timeout(pace) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Tells the shell when the window begins or ends to rest.
    fn tell_rest(&mut self) {
        let resting = self.window.lock_recover().is_resting();
        if resting != self.resting {
            self.resting = resting;
            self.sink.rest(resting);
        }
    }

    /// The pace of the window now.
    fn pace(&self) -> Duration {
        let cell = *self.window.lock_recover();
        self.paces
            .for_window(cell.state, self.live, cell.blurred_for())
    }

    /// The revision to name in the next poll, when the daemon has shown it keeps one.
    fn held_revision(&self) -> Option<u64> {
        self.advertised.then_some(self.revision).flatten()
    }

    /// One read of the dashboard, and what its answer says to the window. An unchanged marker with
    /// no list to put back (the daemon was asked about a revision this side does not hold) is
    /// asked again for the whole list, once; it is never published as if it were one.
    fn poll(&mut self) {
        let mut held = self.held_revision();
        for _ in 0..2 {
            let view = match timing::time(Kind::Poller, "fetch", || self.fetch(held)) {
                Ok(view) => view,
                Err(words) => return self.failed(&words),
            };
            match view.merged_with(self.mailbox.latest().as_deref()) {
                Some(merged) => {
                    let merged = Arc::new(merged);
                    return timing::time(Kind::Poller, "answer", || self.answered(&merged));
                }
                None => {
                    self.revision = None;
                    self.advertised = false;
                    held = None;
                }
            }
        }
        self.failed("the daemon answered an unchanged model list to a poll that held none");
    }

    /// The dashboard document the daemon serves for a poll that holds `held`.
    fn fetch(&self, held: Option<u64>) -> Result<DashboardView, String> {
        let body = self
            .client
            .get_text(&dashboard_path(held), READ_TIMEOUT)
            .map_err(|error| error.to_string())?;
        DashboardView::from_body(&body).map_err(|error| error.to_string())
    }

    /// A dashboard answer: the publish, the connection, the notices, the ownership note. The view
    /// is made once and shared: the mailbox and the event hold the same `Arc`, and its status was
    /// decoded when it was made.
    fn answered(&mut self, merged: &Arc<DashboardView>) {
        self.revision = merged.models_revision();
        self.advertised = self.revision.is_some();
        // the fast pace re-sends nothing the daemon keeps a revision for: without one, every
        // poll would carry the whole model list, so a daemon that keeps none is polled normally
        self.live = merged.in_flight() && self.advertised;
        self.mailbox.publish(Arc::clone(merged));
        self.sink.emit(DesktopEvent::Dashboard(Arc::clone(merged)));
        self.failures_end();
        self.gone = false;
        self.answered_once = true;
        self.set_connection(ConnectionState::Connected);
        self.note_status(merged);
        if let Some(handover) = &self.handover {
            handover.offer(merged);
        }
        if let Some(status) = merged.status() {
            if let Some(catalog) = &self.catalog {
                catalog.status_seen(status);
            }
            self.detect_notices(&Some(status.clone()), None);
        }
    }

    /// A poll that answered nothing usable: the last good view stays, the next poll holds no
    /// revision (a daemon that comes back may be another build), and the streak is one notice.
    fn failed(&mut self, words: &str) {
        if self.failure.as_deref() != Some(words) {
            self.failure = Some(words.to_owned());
            self.sink.emit(DesktopEvent::Notice(Notice::PollFailed {
                message: words.to_owned(),
            }));
        }
        self.advertised = false;
        self.live = false;
        let missed = self.liveness.observe(false);
        // an exit is looked for first: a daemon that is gone is not said to be lost on its way
        self.daemon_may_be_gone();
        if self.gone {
            return;
        }
        if !self.answered_once && !self.holds_daemon() {
            // no daemon was ever here, so none is lost: say so at once, not after three misses
            self.set_connection(ConnectionState::Gone);
        } else if missed {
            self.set_connection(ConnectionState::Lost);
        }
    }

    /// Whether the ownership cell holds a daemon, owned or attached.
    fn holds_daemon(&self) -> bool {
        self.daemon.lock_recover().is_some()
    }

    /// The streak of failures is over: the next one is a notice again.
    fn failures_end(&mut self) {
        self.failure = None;
        self.liveness.observe(true);
    }

    /// Publishes the connection state when it changed. A way back to `Connected` is also the
    /// moment to see that the service still holds the daemon's lifecycle controls.
    fn set_connection(&mut self, state: ConnectionState) {
        let tell = self.connection.lock_recover().settle(state);
        if !tell {
            return;
        }
        self.sink.emit(DesktopEvent::Connection(state));
        if state == ConnectionState::Connected {
            self.product.reattach_if_needed();
        }
    }

    /// Tells the ownership cell what the status named as the model server, so a quit can stop it.
    fn note_status(&self, view: &DashboardView) {
        let Some(status) = view.status() else { return };
        let mut daemon = self.daemon.lock_recover();
        if let Some(child) = daemon.as_mut() {
            child.note_status(status);
        }
    }

    /// The notices of what changed in the status since the last poll. `why_gone` is the reason a
    /// daemon this core started left, when the notice is that it went.
    fn detect_notices(&mut self, status: &Option<StatusDto>, why_gone: Option<&str>) {
        let notices = model::detect_notices(&self.previous, status);
        self.previous = status.clone();
        for notice in notices {
            let notice = match Notice::from(notice) {
                Notice::DaemonGone { .. } => Notice::DaemonGone {
                    reason: why_gone.map(str::to_owned),
                },
                other => other,
            };
            self.sink.emit(DesktopEvent::Notice(notice));
        }
    }

    /// A daemon that is ours and has exited is gone, not lost: its handle leaves the cell, so
    /// the exit is seen once and `quit` has nothing of it left to stop. The window says it by the
    /// state (`Gone`) and by the notice, which carries the reason the daemon left in its last
    /// words, if it left one.
    fn daemon_may_be_gone(&mut self) {
        let exit = {
            let mut cell = self.daemon.lock_recover();
            let exit = cell
                .as_mut()
                .filter(|child| child.is_owned())
                .and_then(DaemonChild::exited_unexpectedly);
            if exit.is_some() {
                *cell = None;
            }
            exit
        };
        if let Some(exit) = exit {
            if exit.died() && self.idle.as_ref().is_some_and(|idle| idle.revives()) {
                self.revival.died();
            }
            self.gone = true;
            self.detect_notices(&None, exit.reason());
            self.set_connection(ConnectionState::Gone);
        }
    }

    /// The start of a daemon of ours that died, when [`Revival`] says it is time: under the gate
    /// every other start takes, cancelled by this thread's stop and a Force stop, and never in an
    /// attach-only core (which has no idle start).
    fn revive(&mut self, stop: &AtomicBool) {
        let Some(idle) = self.idle.as_ref().map(Arc::clone) else {
            return;
        };
        match self.revival.turn(Instant::now()) {
            Turn::Wait => {}
            Turn::GiveUp => self
                .sink
                .emit(DesktopEvent::Notice(Notice::DaemonStartFailed {
                    message: format!(
                        "the daemon stopped {} times within {} minutes and is not started again on its own",
                        super::revive::ATTEMPTS,
                        super::revive::WINDOW.as_secs() / 60
                    ),
                })),
            Turn::Try => self.try_revive(&idle, stop),
        }
    }

    /// One start of a daemon that died. A start that failed is a notice, and the next turn tries
    /// again, spaced and bounded by [`Revival`].
    fn try_revive(&mut self, idle: &IdleStart, stop: &AtomicBool) {
        let cancelled = || stop.load(Ordering::SeqCst) || idle.forced();
        match idle.start_unless_held(&cancelled) {
            Ok(started) => {
                self.revival.done();
                if started {
                    self.poll();
                }
            }
            // a stop has begun: no daemon is wanted
            Err(DesktopError::NoDaemonStart { .. }) => self.revival.done(),
            Err(error) => self
                .sink
                .emit(DesktopEvent::Notice(Notice::DaemonStartFailed {
                    message: error.to_string(),
                })),
        }
    }

    /// One product event when the service's state moved, whatever the poll answered.
    fn watch_product(&mut self, stop: &AtomicBool) {
        self.ever_held |= self.holds_daemon();
        let change = self.product.changed();
        if let Some(ProductChange::Jobs(jobs)) = change {
            let notices = self.product.notices(&jobs);
            self.sink.emit(DesktopEvent::ProductJobs(jobs));
            for notice in notices {
                self.sink.emit(DesktopEvent::Notice(notice));
            }
        } else if let Some(ProductChange::Whole(snapshot)) = change {
            let notices = self.product.notices(&snapshot.jobs);
            let first_model = idle_start::first_model(self.configured, snapshot.catalog.configured);
            self.configured = Some(snapshot.catalog.configured);
            self.sink.emit(DesktopEvent::Product(snapshot));
            for notice in notices {
                self.sink.emit(DesktopEvent::Notice(notice));
            }
            // the first run only: once a daemon has been here, a catalog that loses its last model
            // and gets one back is a person's business, and the daemon they stopped stays stopped
            if first_model && !self.answered_once && !self.ever_held {
                self.start_for_first_model(stop);
            }
        }
    }

    /// The first model is in the catalog: the daemon that lists it, and works out what fits, is
    /// started when no one holds one (`IdleStart::start_for_first_model`). The wait for it ends at
    /// once when this thread is asked to stop or the stop is forced, because a stop joins it. The
    /// first poll follows the start at once, so the window does not wait a pace for the list.
    fn start_for_first_model(&mut self, stop: &AtomicBool) {
        let Some(idle) = self.idle.as_ref().map(Arc::clone) else {
            return;
        };
        let cancelled = || stop.load(Ordering::SeqCst) || idle.forced();
        match idle.start_for_first_model(&cancelled) {
            // a stop has begun: no daemon is wanted, and nothing is to be said of it
            Err(DesktopError::NoDaemonStart { .. }) | Ok(false) => {}
            Err(error) => self
                .sink
                .emit(DesktopEvent::Notice(Notice::DaemonStartFailed {
                    message: error.to_string(),
                })),
            Ok(true) => self.poll(),
        }
    }
}
