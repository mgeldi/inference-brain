//! The cockpit's terminal loop.
//!
//! One iteration polls the action worker, takes the newest snapshot, draws if (and only if)
//! the state changed, then sleeps in `event::poll` until the next thing that could change the
//! screen: input, a snapshot check, a frame of the big number still easing, a spinner frame, a
//! toast expiring or the next minute.

use super::colors::{self, ColorSettings};
use super::config;
use super::state::{Cockpit, Effect, Now};
use super::theme::{self, PaletteReply, Theme, ThemeInputs};
use super::view;
use crate::tui::error::TuiError;
use crate::tui::{
    ActionWorker, RefreshInterest, SnapshotReceiver, fetch_json, spawn_refresh_worker,
};
use crossterm::cursor::Show;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
#[cfg(unix)]
use std::io::IsTerminal;
#[cfg(unix)]
use std::os::fd::AsFd;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

/// How long the palette query may wait for the terminal in all.
#[cfg(unix)]
const PALETTE_TIMEOUT: Duration = Duration::from_millis(150);
/// The daemon is polled once a second ...
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// ... and four times a second while a request is in flight, so that the live speed moves.
const LIVE_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// ... and the energy history, while its pop-up is open, at most this often: a day of buckets
/// does not change by the second.
const ENERGY_POLL_INTERVAL: Duration = Duration::from_secs(30);
/// How long after the palette query a late answer may still arrive (a slow SSH link).
const LATE_REPLY_WINDOW: Duration = Duration::from_secs(1);

/// Raw mode and the alternate screen, put back when this is dropped, however the loop ends.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<TerminalGuard, TuiError> {
        enable_raw_mode().map_err(TuiError::EnableRawMode)?;
        let guard = TerminalGuard;
        execute!(std::io::stdout(), EnterAlternateScreen)
            .map_err(TuiError::EnterAlternateScreen)?;
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Leaves the alternate screen and raw mode. Every step is tried whatever the others do: this
/// runs while unwinding and must not add a panic of its own.
fn restore_terminal() {
    // best effort: restoring a terminal that is already gone cannot be reported anywhere
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen, Show);
    // best effort: restoring a terminal that is already gone cannot be reported anywhere
    let _ = disable_raw_mode();
}

/// A panic on the UI thread puts the terminal back first, so its message is readable, then
/// goes on to the hook that was there before. A panic on another thread (a worker) leaves the
/// terminal alone: the UI is still using it.
fn install_panic_hook() {
    install_panic_hook_with(restore_terminal);
}

/// [`install_panic_hook`] with what puts the terminal back supplied, so that a test can count
/// the times it is called. "The UI thread" is the one that installs the hook.
pub(super) fn install_panic_hook_with(restore: fn()) {
    let ui_thread = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == ui_thread {
            restore();
        }
        previous(info);
    }));
}

/// The palette query waits 150 ms for the terminal, and an answer that arrives later (over
/// SSH) turns up as key presses: `ESC ]` is Alt+`]`, the answer's characters follow as
/// letters and digits, and `ESC \` or BEL (Ctrl+G) ends it. Some of those letters are keys
/// of the cockpit, so for a moment after the query everything from an Alt+`]` up to the
/// terminator is dropped.
pub(super) struct LateReply {
    until: Instant,
    inside: bool,
}

impl LateReply {
    pub(super) fn after_query(now: Instant) -> LateReply {
        LateReply {
            until: now + LATE_REPLY_WINDOW,
            inside: false,
        }
    }

    /// Whether `event` belongs to a late palette answer and is to be dropped.
    pub(super) fn drops(&mut self, event: &Event, now: Instant) -> bool {
        if now >= self.until {
            self.inside = false;
            return false;
        }
        let Event::Key(key) = event else {
            return false;
        };
        if key.kind != KeyEventKind::Press {
            return self.inside;
        }
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char(']') if alt => {
                self.inside = true;
                true
            }
            // The end of the answer is dropped as well.
            KeyCode::Char('\\') if alt => std::mem::take(&mut self.inside),
            KeyCode::Char('g') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                std::mem::take(&mut self.inside)
            }
            _ => self.inside,
        }
    }
}

pub(crate) fn run(socket: &Path) -> Result<(), TuiError> {
    let _guard = TerminalGuard::enter()?;
    install_panic_hook();
    let inputs = detect_inputs();
    let (colors, colors_notice) = config::load_colors();
    let theme = Theme::resolve(&inputs, &colors);
    if theme.mode != theme::Mode::Mono {
        // crossterm drops every colour while `NO_COLOR` is set. A mode chosen in Settings or by
        // `INFERENCE_BRAIN_TUI_COLORS` is the more specific request, so it wins here as it does in
        // `ThemeInputs::mode`.
        crossterm::style::force_color_output(true);
    }
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))
        .map_err(TuiError::CreateTerminal)?;
    let start = Start {
        theme,
        inputs,
        colors,
        colors_notice,
    };
    run_loop(&mut terminal, socket, start)
}

/// What the cockpit starts with besides the daemon's socket.
struct Start {
    theme: Theme,
    inputs: ThemeInputs,
    colors: ColorSettings,
    /// What `tui.toml` had that was ignored, to say once.
    colors_notice: Option<String>,
}

// ---- the palette --------------------------------------------------------------------------

/// What decides the colours for this terminal: what it answers about its palette, the
/// `INFERENCE_BRAIN_TUI_COLORS` override, `NO_COLOR`, a terminal that has no colours at all, and
/// whether it takes true colour.
fn detect_inputs() -> ThemeInputs {
    // best effort: unset or non-Unicode means colours are detected
    let forced = std::env::var("INFERENCE_BRAIN_TUI_COLORS").ok();
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let colourless = colourless_terminal(
        std::env::var("TERM").ok().as_deref(),
        crossterm::style::available_color_count(),
    );
    // Mono is settled without asking the terminal anything when nothing can turn colour back
    // on: a terminal without colours, or `INFERENCE_BRAIN_TUI_COLORS=mono`. `NO_COLOR` alone still asks,
    // because a mode chosen in Settings overrides it.
    let decided_mono = colourless
        || theme::classify(&PaletteReply::default(), false, forced.as_deref()) == theme::Mode::Mono;
    let reply = if decided_mono {
        PaletteReply::default()
    } else {
        query_palette()
    };
    ThemeInputs {
        reply,
        no_color,
        colourless,
        forced,
        truecolor: colors::truecolor_from(std::env::var("COLORTERM").ok().as_deref()),
    }
}

/// Whether the terminal has fewer than 8 colours: `TERM` says `dumb` or nothing, or crossterm's
/// own count (which reads `COLORTERM` and `TERM`, and never reports fewer than 8 itself)
/// says so.
pub(super) fn colourless_terminal(term: Option<&str>, colours: u16) -> bool {
    colours < 8 || matches!(term, None | Some("" | "dumb"))
}

/// Asks the terminal crossterm reads: standard input when that is a terminal, else
/// `/dev/tty`. Anything else gets no question.
#[cfg(windows)]
fn query_palette() -> PaletteReply {
    PaletteReply::default()
}

#[cfg(unix)]
fn query_palette() -> PaletteReply {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return theme::query_terminal(stdin.as_fd(), PALETTE_TIMEOUT);
    }
    match crate::platform::tty::open_controlling_terminal() {
        Ok(tty) => theme::query_terminal(tty.as_fd(), PALETTE_TIMEOUT),
        Err(_) => PaletteReply::default(),
    }
}

// ---- the loop -----------------------------------------------------------------------------

/// Fetches `/telemetry/history` once, off the UI thread.
fn fetch_history(socket: &Path) -> Receiver<String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let socket = socket.to_path_buf();
    std::thread::spawn(move || {
        // best effort: the cockpit closed before the fetch finished
        let _ = sender.send(fetch_json(&socket, "/telemetry/history"));
    });
    receiver
}

/// Hands an action to the worker, saves the colours or the comparison preference, or leaves
/// the loop.
pub(super) fn apply(cockpit: &mut Cockpit, effect: Effect, actions: &mut ActionWorker) -> bool {
    apply_saving(
        cockpit,
        effect,
        actions,
        &Savers {
            colors: &config::save_colors,
            comparison_pin: &config::save_comparison_pin,
        },
    )
}

/// Where each preference is written: injectable, so a test can watch or break the file.
pub(super) struct Savers<'a> {
    pub colors: &'a dyn Fn(&ColorSettings) -> Result<(), TuiError>,
    pub comparison_pin: &'a dyn Fn(bool) -> Result<(), TuiError>,
}

/// [`apply`] with injectable colour and comparison preference writers.
pub(super) fn apply_saving(
    cockpit: &mut Cockpit,
    effect: Effect,
    actions: &mut ActionWorker,
    savers: &Savers<'_>,
) -> bool {
    match effect {
        Effect::None => {}
        Effect::Quit => return true,
        Effect::Start(action) => {
            let label = action.label();
            let started = actions.start(action);
            cockpit.action_started(&label, started);
        }
        Effect::SaveColors(colors) => {
            let saved = (savers.colors)(&colors);
            cockpit.colors_saved(&colors, saved);
        }
        Effect::SaveComparisonPin(pinned) => {
            cockpit.comparison_pin_saved(pinned, (savers.comparison_pin)(pinned));
        }
    }
    false
}

/// Tells the refresh worker what the screen needs, when that changed.
pub(super) fn sync_interest(
    cockpit: &Cockpit,
    wake: &SyncSender<RefreshInterest>,
    sent: &mut RefreshInterest,
) {
    let wanted = cockpit.refresh_interest();
    if wanted != *sent && wake.try_send(wanted).is_ok() {
        *sent = wanted;
    }
}

/// Takes what a finished action left: its message in the footer, and a wake-up for the refresh
/// worker (with what the open pop-up needs), so that the screen shows the outcome at once.
/// Returns whether an action had finished.
pub(super) fn collect_action(
    cockpit: &mut Cockpit,
    actions: &mut ActionWorker,
    wake: &SyncSender<RefreshInterest>,
    now: Now,
) -> bool {
    if !actions.poll() {
        return false;
    }
    cockpit.action_finished(actions.take_outcome(), now);
    // best effort: a full channel already holds a wake-up
    let _ = wake.try_send(cockpit.refresh_interest());
    true
}

/// The newest snapshot waiting in the mailbox, if any; `false` once the worker has stopped.
fn newest_snapshot(mailbox: &SnapshotReceiver) -> (Option<crate::tui::DashboardData>, bool) {
    let mut latest = None;
    loop {
        match mailbox.try_recv() {
            Ok(data) => latest = Some(data),
            Err(TryRecvError::Empty) => return (latest, true),
            Err(TryRecvError::Disconnected) => return (latest, false),
        }
    }
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    socket: &Path,
    start: Start,
) -> Result<(), TuiError> {
    let mut cockpit = new_cockpit(terminal, socket, start);
    let mut late_reply = LateReply::after_query(Instant::now());
    let (wake, mailbox) = spawn_refresh_worker(
        socket.to_path_buf(),
        POLL_INTERVAL,
        LIVE_POLL_INTERVAL,
        ENERGY_POLL_INTERVAL,
    );
    let mut actions = ActionWorker::new(socket.to_path_buf());
    let mut interest = cockpit.refresh_interest();
    let history = fetch_history(socket);
    let mut history_pending = true;
    let mut worker_reported = false;

    loop {
        let now = Now::current();
        collect_action(&mut cockpit, &mut actions, &wake, now);
        if history_pending && let Ok(body) = history.try_recv() {
            cockpit.offer_history(body);
            history_pending = false;
        }
        let (snapshot, worker_alive) = newest_snapshot(&mailbox);
        if let Some(data) = snapshot {
            cockpit.ingest(data, now);
        }
        // What an ingest decided to do (the one-time move of the price): start it now.
        if let Some(effect) = cockpit.pending_effect.take()
            && apply(&mut cockpit, effect, &mut actions)
        {
            return Ok(());
        }
        if !worker_alive && !worker_reported {
            cockpit.worker_stopped();
            worker_reported = true;
        }
        sync_interest(&cockpit, &wake, &mut interest);
        cockpit.on_tick(now);

        cockpit
            .draw_if_dirty(|cockpit| {
                terminal
                    .draw(|frame| view::draw(frame, cockpit))
                    .map(|_| ())
            })
            .map_err(TuiError::Draw)?;

        let timeout = cockpit.next_deadline(Now::current());
        if !event::poll(timeout).map_err(TuiError::PollInput)? {
            continue;
        }
        if handle_typed_input(&mut cockpit, &mut actions, &mut late_reply)? {
            return Ok(());
        }
    }
}

/// The cockpit as it starts: the theme and colours resolved at launch, the saved preferences,
/// the daemon's socket and the size of the terminal.
fn new_cockpit(
    terminal: &Terminal<CrosstermBackend<std::io::Stdout>>,
    socket: &Path,
    start: Start,
) -> Cockpit {
    let mut cockpit = Cockpit::new(start.theme, Now::current());
    cockpit.theme_inputs = start.inputs;
    cockpit.settings.saved = start.colors.clone();
    cockpit.settings.colors = start.colors;
    if let Some(notice) = start.colors_notice {
        cockpit.notice(notice);
    }
    cockpit.handover.settings(config::config_path());
    cockpit.comparison_pinned = config::load_comparison_pin();
    cockpit.socket = socket.display().to_string();
    if let Ok(size) = terminal.size() {
        cockpit.resize(size.width, size.height);
    }
    cockpit
}

/// Handles everything already typed, before the next draw. Returns whether the cockpit was
/// asked to quit.
fn handle_typed_input(
    cockpit: &mut Cockpit,
    actions: &mut ActionWorker,
    late_reply: &mut LateReply,
) -> Result<bool, TuiError> {
    loop {
        let event: Event = event::read().map_err(TuiError::ReadInput)?;
        if !late_reply.drops(&event, Instant::now()) {
            let effect = cockpit.handle_event(&event);
            if apply(cockpit, effect, actions) {
                return Ok(true);
            }
        }
        if !event::poll(Duration::ZERO).map_err(TuiError::PollInput)? {
            return Ok(false);
        }
    }
}
