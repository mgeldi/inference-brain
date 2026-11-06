//! The cockpit's state: what is open, what is selected, what the chart shows, and how a key
//! or a tick changes it. Nothing here draws or touches the terminal; the loop feeds it
//! snapshots, key events and clock ticks and reads back what to do ([`Effect`]) and whether
//! the screen is stale (`dirty`).

use super::colors::{ColorSettings, Slot};
use super::config::remove_kwh_price_key;
use super::derive::price;
use super::energy::EnergyPeriod;
use super::energy_handover::{Handover, HandoverAction, dropped_words};
use super::gauge::Gauge;
use super::keys::{Command, Scope, dispatch};
use super::layout::is_too_small;
use super::model::{LOG_STREAMS, LivePhase, Phase, ViewModel};
use super::preflight::{self, Preflight};
use super::speed_history::{ChartData, Counters, Finished, Sample, SpeedHistory};
use super::theme::{Theme, ThemeInputs};
use crate::tui::error::TuiError;
use crate::tui::{
    ActionOutcome, AppState, DashboardData, PendingAction, PrimaryIdentity, REASON_CHARS,
    first_line, summarize,
};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::fmt::Display;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the loop looks for a new snapshot when nothing else is due.
const MAILBOX_CHECK: Duration = Duration::from_millis(250);
/// The same while a request is in flight, when snapshots come four times a second: a look
/// every 100 ms keeps a snapshot from waiting a whole `MAILBOX_CHECK` to be seen.
const LIVE_MAILBOX_CHECK: Duration = Duration::from_millis(100);
/// The loading spinner's frame length.
const SPINNER_MS: u64 = 125;
const MINUTE_MS: u64 = 60_000;
/// How long a success or an information message stays in the footer.
pub(crate) const TOAST_LIFETIME: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Overlay {
    None,
    Models,
    Tune(TuneTab),
    Settings,
    Debug(DebugTab),
    Help,
    Confirm(PendingAction),
    Energy(EnergyPeriod),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpeedWindow {
    OneMin,
    TenMin,
    OneHour,
}

impl SpeedWindow {
    /// `w` cycles 1 min, 10 min, 1 h and back.
    pub(crate) fn next(self) -> SpeedWindow {
        match self {
            SpeedWindow::OneMin => SpeedWindow::TenMin,
            SpeedWindow::TenMin => SpeedWindow::OneHour,
            SpeedWindow::OneHour => SpeedWindow::OneMin,
        }
    }

    pub(crate) fn millis(self) -> u64 {
        match self {
            SpeedWindow::OneMin => MINUTE_MS,
            SpeedWindow::TenMin => 10 * MINUTE_MS,
            SpeedWindow::OneHour => 60 * MINUTE_MS,
        }
    }

    /// The window as the SPEED heading says it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            SpeedWindow::OneMin => "last min",
            SpeedWindow::TenMin => "last 10 min",
            SpeedWindow::OneHour => "last hour",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TuneTab {
    Modes,
    Probe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DebugTab {
    Events,
    Logs,
    Calls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastKind {
    Info,
    Success,
    /// The daemon did what was asked and said something must be read: the `▲` of its event log,
    /// in the warn colour, and it stays until dismissed, as an error does.
    Warn,
    Error,
}

/// A one-line message in the footer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// `None`: stays until dismissed.
    pub expires: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerState {
    pub selected: usize,
    pub filter: String,
    /// The filter is being typed: every character goes into it.
    pub filtering: bool,
    pub sort: PickerSort,
    pub show_all: bool,
    /// The model the owner has chosen to load from the idle screen, by key: set by moving the
    /// idle list's ▸ or the picker's cursor (not by filtering, sorting or showing every model,
    /// which only change what is listed), and forgotten once a model is loading. A row index
    /// would point at another model whenever the list is reordered, refiltered or changes.
    pub choice: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerSort {
    Name,
    Decode,
    Vram,
    LastUsed,
}

impl PickerSort {
    fn next(self) -> PickerSort {
        match self {
            PickerSort::Name => PickerSort::Decode,
            PickerSort::Decode => PickerSort::Vram,
            PickerSort::Vram => PickerSort::LastUsed,
            PickerSort::LastUsed => PickerSort::Name,
        }
    }
}

/// The tune pop-up's own state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuneState {
    /// Preserve-thinking as the owner set it with `v`; `None` follows the loaded model.
    pub preserve: Option<bool>,
    /// The context probe result the owner has been asked about last, so it is not asked twice.
    pub probe_answered: Option<u64>,
    /// The probe result whose apply offer is waiting behind an open question (a box, which must
    /// not be stolen from). Delivered when that question is answered (`overlays::answer`).
    pub probe_offer: Option<u64>,
    /// The apply question was opened by a run that has just finished, not by `A`.
    pub run_finished: bool,
}

/// The price as it is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PriceEdit {
    pub text: String,
    /// Enter was pressed on something that is not a price.
    pub invalid: bool,
}

/// A hex colour as it is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HexEdit {
    pub text: String,
    /// Enter was pressed on something that is not a colour.
    pub invalid: bool,
}

/// A row of the settings pop-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsRow {
    /// auto, semantic, accent or mono.
    Mode,
    Colour(Slot),
    Price,
}

impl SettingsRow {
    /// The rows in the order the pop-up lists them.
    pub(crate) const ALL: [SettingsRow; 10] = [
        SettingsRow::Mode,
        SettingsRow::Colour(Slot::Accent),
        SettingsRow::Colour(Slot::Prompt),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Speed)),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Time)),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Cache)),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Tokens)),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Energy)),
        SettingsRow::Colour(Slot::Family(super::theme::Family::Gpu)),
        SettingsRow::Price,
    ];
}

/// The settings pop-up's own state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SettingsState {
    /// The selected row, an index into [`SettingsRow::ALL`].
    pub row: usize,
    /// The colours in force: what the theme is built from and what closing the pop-up writes.
    pub colors: ColorSettings,
    /// What the settings file held when it was last read or written: closing saves only when
    /// the colours differ from it.
    pub saved: ColorSettings,
    /// A hex colour is being typed.
    pub hex_edit: Option<HexEdit>,
    /// The electricity price is being typed.
    pub price_edit: Option<PriceEdit>,
}

/// What is selected in the debug pop-up's tabs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DebugState {
    /// The selected event, counted from the newest.
    pub event: usize,
    /// The log stream shown, an index into `model::LOG_STREAMS`.
    pub stream: usize,
    /// How many lines the log is scrolled back from its newest.
    pub log_back: usize,
    /// The selected control call, counted from the newest.
    pub call: usize,
}

/// What the loop has to do after an input event.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    None,
    Quit,
    /// Start this action on the action worker.
    Start(PendingAction),
    /// Write these colours to the settings file.
    SaveColors(ColorSettings),
    /// Write the Models comparison preference to the settings file.
    SaveComparisonPin(bool),
}

/// The moment the loop is working at: the monotonic clock for deadlines, the wall clock for
/// everything a person reads (ages, minutes, the spinner's frame).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub at: Instant,
    pub wall_ms: u64,
}

impl Now {
    pub(crate) fn current() -> Now {
        Now {
            at: Instant::now(),
            wall_ms: crate::clock::unix_ms(),
        }
    }
}

pub(crate) struct Cockpit {
    /// The proven data path: ingest, the identity guards and the raw components.
    pub core: AppState,
    pub vm: ViewModel,
    pub overlay: Overlay,
    pub theme: Theme,
    /// What the terminal and the environment said about colour, kept so that a change in the
    /// settings can build the theme again.
    pub theme_inputs: ThemeInputs,
    pub speed: SpeedHistory,
    pub window: SpeedWindow,
    /// The big number in NOW, eased between readings.
    pub gauge: Gauge,
    /// The history charts' axes, peaks and load bars for the current window, rebuilt whenever
    /// a new second, the seeded history or the window changes, never while drawing.
    pub chart: ChartData,
    /// The one-time hand-over of the legacy settings price to the daemon: the decision and the
    /// file it reads; `settings` is `None` in the tests and until the loop sets it.
    pub handover: Handover,
    /// The effect `ingest` asked for (the one-time move of the settings price), until the loop
    /// applies it: the cockpit cannot reach the action worker itself.
    pub pending_effect: Option<Effect>,
    /// How far the ENERGY overlay is scrolled through its period's buckets.
    pub energy_scroll: usize,
    /// Keep Models alongside the main dashboard when the terminal has room.
    pub comparison_pinned: bool,
    /// The daemon's control socket, for the message when it cannot be reached; empty until
    /// the loop sets it.
    pub socket: String,
    pub toast: Option<Toast>,
    /// What the cockpit keeps of the memory preflight of the last switch (`cockpit::preflight`).
    pub preflight: Preflight,
    pub picker: PickerState,
    pub tune: TuneState,
    pub settings: SettingsState,
    pub debug: DebugState,
    /// The terminal is below the size the cockpit can draw: no pop-up is shown, so none of
    /// their keys act.
    pub too_small: bool,
    /// The screen no longer shows the state; the loop draws once and clears it.
    pub dirty: bool,
    /// How far the help screen is scrolled.
    pub help_scroll: usize,
    /// The loading spinner's frame counter (wall clock over the frame length).
    pub spinner: u64,
    /// The monotonic time of the loop's last look, which a message shown from a key press
    /// counts its lifetime from.
    pub(super) at: Instant,
    /// The wall clock of the loop's last look, which the guard of the "Start anyway?" box counts
    /// from (`cockpit::preflight`): a key press is judged against the moment the box opened.
    pub(super) at_ms: u64,
    /// Where a confirmation came from, for the cancel (and a confirmed probe) to go back to.
    pub(super) confirm_origin: Overlay,
    /// The wall-clock minute the view model was last built for.
    minute: u64,
    /// The model the speed history belongs to.
    speed_identity: Option<PrimaryIdentity>,
    /// A `/telemetry/history` answer that waits for a snapshot to say which lifecycle the
    /// daemon is in.
    pending_history: Option<String>,
}

impl Cockpit {
    pub(crate) fn new(theme: Theme, now: Now) -> Cockpit {
        let core = AppState::loading();
        let vm = ViewModel::build(&core, now.wall_ms);
        Cockpit {
            core,
            vm,
            overlay: Overlay::None,
            theme,
            theme_inputs: ThemeInputs::default(),
            speed: SpeedHistory::default(),
            window: SpeedWindow::TenMin,
            gauge: Gauge::default(),
            chart: ChartData::build(&[], SpeedWindow::TenMin),
            handover: Handover::default(),
            pending_effect: None,
            energy_scroll: 0,
            comparison_pinned: false,
            socket: String::new(),
            toast: None,
            preflight: Preflight::default(),
            picker: PickerState {
                selected: 0,
                filter: String::new(),
                filtering: false,
                sort: PickerSort::Name,
                show_all: false,
                choice: None,
            },
            tune: TuneState::default(),
            settings: SettingsState::default(),
            debug: DebugState::default(),
            too_small: false,
            dirty: true,
            help_scroll: 0,
            spinner: now.wall_ms / SPINNER_MS,
            at: now.at,
            at_ms: now.wall_ms,
            confirm_origin: Overlay::None,
            minute: now.wall_ms / MINUTE_MS,
            speed_identity: None,
            pending_history: None,
        }
    }

    // ---- data ---------------------------------------------------------------------------

    /// Takes a snapshot: the core's guards decide what it means, then the view model is
    /// rebuilt and one speed sample added.
    pub(crate) fn ingest(&mut self, data: DashboardData, now: Now) {
        self.at = now.at;
        self.at_ms = now.wall_ms;
        // A probe run that finishes while the owner is on the probe tab — open, or under a
        // question standing in front of it — is noticed by comparing snapshots.
        let previous_probe = self
            .probe_tab_shown()
            .then(|| self.core.data.context_probe.clone());
        self.core.ingest(data);
        self.vm = ViewModel::build(&self.core, now.wall_ms);
        self.minute = now.wall_ms / MINUTE_MS;
        if let Some(action) = self.handover.offer(self.vm.energy.as_ref()) {
            self.apply_handover(action);
        }

        // A different model process starts a different history.
        let identity = self.core.slot_primary_identity.clone();
        if let Some(identity) = identity {
            if self
                .speed_identity
                .as_ref()
                .is_some_and(|known| *known != identity)
            {
                self.speed.reset();
                // Its axes are of no use to the new one.
                self.chart = ChartData::build(&[], self.window);
            }
            self.speed_identity = Some(identity);
        }
        self.gauge.aim(self.vm.phase.big_number(), now.at);
        let (sample, counters) = speed_sample(&self.vm);
        let new_second = self.speed.push(sample, counters);
        self.seed_pending_history();
        // Requests too short for a live sample still get their bars from RECENT's records.
        let painted = self.speed.paint(&finished_requests(&self.vm));
        // The chart has a point a second, and snapshots come faster than that while a request
        // runs: it is rebuilt when a second has been added (or a request painted), not for each
        // snapshot.
        if new_second || painted {
            self.refresh_chart();
        }
        // With a model loaded the cursor of an earlier visit means nothing any more.
        if !matches!(self.vm.phase, Phase::Idle) {
            self.picker.choice = None;
        }
        self.clamp_picker();
        self.clamp_debug();
        if let Some(previous) = previous_probe {
            self.offer_probe_apply(&previous);
        }
        preflight::retire_warning(self);
        self.dirty = true;
    }

    /// Rebuilds the chart's data from the history for the current window; the axes the chart
    /// has stay while the data fits them.
    fn refresh_chart(&mut self) {
        self.chart = ChartData::build_held(self.speed.samples(), self.window, Some(&self.chart));
    }

    /// The daemon's history answer, fetched once at start. It is used as soon as a snapshot
    /// has said which lifecycle is current.
    pub(crate) fn offer_history(&mut self, history_json: String) {
        self.pending_history = Some(history_json);
        self.seed_pending_history();
    }

    fn seed_pending_history(&mut self) {
        let Some(generation) = self.core.data.generation else {
            return;
        };
        if let Some(history) = self.pending_history.take()
            && self.speed.seed(&history, Some(generation))
        {
            self.refresh_chart();
            self.dirty = true;
        }
    }

    // ---- time ---------------------------------------------------------------------------

    /// How long the loop may sleep: until the next frame of the number while it is still
    /// moving, the next spinner frame while loading, the toast's expiry, the next wall-clock
    /// minute, and never more than the mailbox check.
    pub(crate) fn next_deadline(&self, now: Now) -> Duration {
        let mut wait = if self.vm.phase.is_generating() {
            LIVE_MAILBOX_CHECK
        } else {
            MAILBOX_CHECK
        };
        if let Some(frame) = self.gauge.wait(now.at) {
            wait = wait.min(frame);
        }
        if matches!(self.vm.phase, Phase::Loading(_)) {
            wait = wait.min(Duration::from_millis(SPINNER_MS - now.wall_ms % SPINNER_MS));
        }
        if let Some(expires) = self.toast.as_ref().and_then(|toast| toast.expires) {
            wait = wait.min(expires.saturating_duration_since(now.at));
        }
        wait.min(Duration::from_millis(MINUTE_MS - now.wall_ms % MINUTE_MS))
    }

    /// Runs whatever has come due: a toast that expired, a step of the big number, a spinner
    /// frame, a new minute (which changes every relative time, so the view model is built
    /// again).
    pub(crate) fn on_tick(&mut self, now: Now) {
        self.at = now.at;
        self.at_ms = now.wall_ms;
        if self
            .toast
            .as_ref()
            .and_then(|toast| toast.expires)
            .is_some_and(|expires| expires <= now.at)
        {
            self.toast = None;
            self.dirty = true;
        }
        if self.gauge.step(now.at) {
            self.dirty = true;
        }
        if matches!(self.vm.phase, Phase::Loading(_)) && now.wall_ms / SPINNER_MS != self.spinner {
            self.spinner = now.wall_ms / SPINNER_MS;
            self.dirty = true;
        }
        if now.wall_ms / MINUTE_MS != self.minute {
            self.minute = now.wall_ms / MINUTE_MS;
            self.vm = ViewModel::build(&self.core, now.wall_ms);
            self.dirty = true;
        }
    }

    /// Draws when the screen is stale, and only then. Returns whether it did.
    pub(crate) fn draw_if_dirty<E>(
        &mut self,
        draw: impl FnOnce(&Cockpit) -> Result<(), E>,
    ) -> Result<bool, E> {
        if !self.dirty {
            return Ok(false);
        }
        draw(self)?;
        self.dirty = false;
        Ok(true)
    }

    // ---- toasts -------------------------------------------------------------------------

    /// An action has been handed to the worker.
    pub(crate) fn action_started(&mut self, label: &str, started: bool) {
        self.toast = Some(if started {
            Toast {
                text: format!("{label}…"),
                kind: ToastKind::Info,
                expires: None,
            }
        } else {
            Toast {
                text: "wait for the running action to finish".to_string(),
                kind: ToastKind::Info,
                expires: None,
            }
        });
        self.dirty = true;
    }

    /// The snapshot worker is gone: nothing will refresh the screen any more.
    pub(crate) fn worker_stopped(&mut self) {
        self.toast = Some(Toast {
            text: "✕ refresh worker stopped".to_string(),
            kind: ToastKind::Error,
            expires: None,
        });
        self.dirty = true;
    }

    /// An action finished: its outcome becomes a one-line toast, except for a switch the
    /// memory preflight had something to say about (`cockpit::preflight`) and the move of the
    /// settings price, which toasts its own words and then deletes the key it moved.
    pub(crate) fn action_finished(&mut self, outcome: Option<ActionOutcome>, now: Now) {
        if let Some(outcome) = outcome {
            self.finish_action(&outcome, now);
        }
        self.dirty = true;
    }

    /// One finished action: its toast, and, for a price the daemon took, the key that moves
    /// with it.
    fn finish_action(&mut self, outcome: &ActionOutcome, now: Now) {
        if preflight::report(self, outcome, now.wall_ms) {
            return;
        }
        if let Some(toast) = summarize(outcome, now.at) {
            self.toast = Some(toast);
        }
        // The key goes out of the settings file whatever the daemon's `applied` says: the
        // price is with the service, and a price that is gone is gone.
        if outcome.result.is_ok()
            && let PendingAction::MigrateTariff { per_kwh } = &outcome.action
        {
            self.retire_old_price(*per_kwh);
        }
    }

    /// The hand-over's decision, once, with the first snapshot that said anything: the daemon
    /// already has a price, so the key goes out and the footer says it was not handed over;
    /// the daemon takes ours, so the move starts (whose running words the action footer
    /// carries, and whose outcome [`finish_action`] toasts).
    fn apply_handover(&mut self, action: HandoverAction) {
        match action {
            HandoverAction::Send(price) => {
                self.pending_effect = Some(Effect::Start(PendingAction::MigrateTariff {
                    per_kwh: price,
                }));
            }
            HandoverAction::Drop(price) => {
                if self.retire_old_price(price) {
                    self.notice(dropped_words(price));
                }
            }
        }
    }

    /// Takes the old price's key out of the settings file after the hand-over has decided.
    /// Returns `true` when the key is gone (or there is no file to look in); a file that
    /// cannot be written keeps the key, the footer says so, and the next run tries again.
    fn retire_old_price(&mut self, per_kwh: f64) -> bool {
        let Some(path) = self.handover.settings_path().map(PathBuf::from) else {
            return true;
        };
        match remove_kwh_price_key(&path) {
            Ok(()) => true,
            Err(error) => {
                self.toast = Some(Toast {
                    text: format!(
                        "the older price {} in tui.toml stays: {}",
                        price(per_kwh, "EUR"),
                        first_line(&error.to_string(), REASON_CHARS)
                    ),
                    kind: ToastKind::Error,
                    expires: None,
                });
                self.dirty = true;
                false
            }
        }
    }

    /// A short information message in the footer, which clears itself.
    pub(super) fn notice(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            kind: ToastKind::Info,
            expires: Some(self.at + TOAST_LIFETIME),
        });
        self.dirty = true;
    }

    /// A preference was written (or could not be): `✓ what` for a write, which clears itself,
    /// and `✕ what, not saved: why` (the first line of the reason) for one that failed, which
    /// stays until it is dismissed.
    pub(crate) fn saved<E: Display>(&mut self, what: &str, result: Result<(), E>) {
        self.report_save(format!("✓ {what}"), &format!("✕ {what}, not saved"), result);
    }

    /// The toast of a write: `done` when it worked, else `failed` and the reason after it.
    fn report_save<E: Display>(&mut self, done: String, failed: &str, result: Result<(), E>) {
        self.toast = Some(match result {
            Ok(()) => Toast {
                text: done,
                kind: ToastKind::Success,
                expires: Some(self.at + TOAST_LIFETIME),
            },
            Err(reason) => Toast {
                text: format!(
                    "{failed}: {}",
                    first_line(&reason.to_string(), REASON_CHARS)
                ),
                kind: ToastKind::Error,
                expires: None,
            },
        });
        self.dirty = true;
    }

    /// The colours were written (or could not be): say so. They stay in force for the session
    /// either way, and a failed save is tried again the next time the pop-up closes.
    pub(crate) fn colors_saved(&mut self, colors: &ColorSettings, saved: Result<(), TuiError>) {
        if saved.is_ok() {
            self.settings.saved = colors.clone();
        }
        self.report_save("✓ colours saved".into(), "✕ colours not saved", saved);
    }

    /// The preference stays in force in this session even when writing it fails.
    pub(crate) fn comparison_pin_saved(&mut self, pinned: bool, saved: Result<(), TuiError>) {
        self.comparison_pinned = pinned;
        let what = if pinned {
            "models comparison pinned"
        } else {
            "models comparison unpinned"
        };
        self.saved(what, saved);
    }

    // ---- input --------------------------------------------------------------------------

    /// Handles one terminal event. Only key presses count (a terminal that reports releases
    /// and repeats would otherwise act twice); a resize only marks the screen stale.
    pub(crate) fn handle_event(&mut self, event: &Event) -> Effect {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(*key),
            Event::Resize(width, height) => {
                self.resize(*width, *height);
                Effect::None
            }
            _ => Effect::None,
        }
    }

    /// The terminal has this size: whether it is one the cockpit can draw decides whether the
    /// pop-ups' keys act at all.
    pub(crate) fn resize(&mut self, width: u16, height: u16) {
        self.too_small = is_too_small(width, height);
        self.dirty = true;
    }

    fn scope(&self) -> Scope {
        match self.overlay {
            Overlay::None => Scope::Main,
            Overlay::Models => Scope::Picker,
            Overlay::Tune(_) => Scope::Tune,
            Overlay::Settings => Scope::Settings,
            Overlay::Debug(_) => Scope::Debug,
            Overlay::Help => Scope::Help,
            Overlay::Energy(_) => Scope::Energy,
            Overlay::Confirm(PendingAction::SwitchAnyway { .. }) => Scope::ConfirmAnyway,
            Overlay::Confirm(_) => Scope::Confirm,
        }
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Effect {
        if self.too_small {
            return self.blind_key(key);
        }
        if self.overlay == Overlay::Models && self.picker.filtering {
            return self.filter_key(key);
        }
        if self.settings.price_edit.is_some() {
            return self.price_key(key);
        }
        if self.settings.hex_edit.is_some() {
            return self.hex_key(key);
        }
        let Some(command) = dispatch(self.scope(), key) else {
            return Effect::None;
        };
        self.run(command)
    }

    /// A key on a screen too small for anything to be drawn: nothing that acts on the model
    /// can be answered blind, so only Esc (which backs out of whatever is open) and `q`
    /// (which leaves, from the main screen) do anything.
    fn blind_key(&mut self, key: KeyEvent) -> Effect {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return Effect::None;
        }
        match (key.code, &self.overlay) {
            (KeyCode::Char('q'), Overlay::None) => Effect::Quit,
            (KeyCode::Esc, Overlay::Confirm(_)) => self.run(Command::No),
            (KeyCode::Esc, Overlay::None) => Effect::None,
            (KeyCode::Esc, _) => self.close_overlay(),
            _ => Effect::None,
        }
    }

    fn run(&mut self, command: Command) -> Effect {
        let scope = self.scope();
        match command {
            // These decide what happens next themselves.
            Command::Quit => Effect::Quit,
            Command::Close if scope != Scope::Main => self.close_overlay(),
            Command::Stop => self.ask_about_model(PendingAction::Stop),
            Command::Restart => self.ask_about_model(PendingAction::Restart),
            Command::Fallback => self.ask_about_model(PendingAction::Fallback),
            Command::Load if scope == Scope::Picker => self.load_selected(),
            Command::Load => self.load_from_main(),
            Command::Yes | Command::No => self.answer(command == Command::Yes),
            Command::Mode(_)
            | Command::TogglePreserve
            | Command::EditPrice
            | Command::ProbeEstimate
            | Command::ProbeQuick
            | Command::ProbeDeep
            | Command::ProbeCancel
            | Command::ProbeApply => self.tune_key(command),
            // The rest change what is shown, and the screen is redrawn.
            Command::OpenModels => self.reopened(Self::open_models),
            Command::OpenHelp => self.reopened(Self::open_help),
            Command::OpenTune => {
                self.redrawn(|cockpit| cockpit.overlay = Overlay::Tune(TuneTab::Modes))
            }
            Command::OpenSettings => {
                self.redrawn(|cockpit| cockpit.open_settings(SettingsRow::Mode))
            }
            // What the SESSION line's `p → price` hint points at.
            Command::OpenPrice => self.redrawn(|cockpit| cockpit.open_settings(SettingsRow::Price)),
            Command::OpenEnergy => self.redrawn(|cockpit| {
                cockpit.overlay = Overlay::Energy(EnergyPeriod::Today);
                cockpit.energy_scroll = 0;
            }),
            Command::OpenDebug => self.redrawn(Self::open_debug),
            Command::CycleWindow => self.redrawn(Self::cycle_window),
            Command::ToggleComparison => self.toggle_comparison(scope),
            Command::Filter => self.redrawn(|cockpit| cockpit.picker.filtering = true),
            // These change what the pop-up lists, not which model is chosen.
            Command::Sort => self.redrawn(Self::cycle_sort),
            Command::ShowAll => self.redrawn(Self::toggle_show_all),
            Command::Up => self.redrawn(|cockpit| cockpit.step(-1)),
            Command::Down => self.redrawn(|cockpit| cockpit.step(1)),
            Command::PageUp => self.redrawn(|cockpit| cockpit.step(-10)),
            Command::PageDown => self.redrawn(|cockpit| cockpit.step(10)),
            Command::Top => self.redrawn(|cockpit| cockpit.step(isize::MIN)),
            Command::Bottom => self.redrawn(|cockpit| cockpit.step(isize::MAX)),
            Command::PrevValue => self.redrawn(|cockpit| cockpit.settings_step(false)),
            Command::NextValue => self.redrawn(|cockpit| cockpit.settings_step(true)),
            Command::Edit => self.redrawn(Self::settings_edit),
            Command::ResetValue => self.redrawn(Self::settings_reset),
            // These redraw only when there was something to change.
            Command::Close => self.redrawn_if(Self::dismiss_message),
            Command::TakeBackGpu => self.redrawn_if(Self::take_back_gpu),
            Command::NextTab | Command::PrevTab => {
                self.redrawn_if(|cockpit| cockpit.switch_tab(command == Command::NextTab))
            }
            Command::NextStream => self.redrawn_if(Self::next_stream),
        }
    }

    /// Makes `change` to what is shown, and marks the screen stale.
    fn redrawn(&mut self, change: impl FnOnce(&mut Self)) -> Effect {
        change(self);
        self.dirty = true;
        Effect::None
    }

    /// [`Self::redrawn`] when `change` says it changed something.
    fn redrawn_if(&mut self, change: impl FnOnce(&mut Self) -> bool) -> Effect {
        let changed = change(self);
        self.dirty |= changed;
        Effect::None
    }

    /// Opens a pop-up with `open`. `m` and `?` open from the settings too: what was changed
    /// there is saved on the way.
    fn reopened(&mut self, open: impl FnOnce(&mut Self)) -> Effect {
        let effect = if self.overlay == Overlay::Settings {
            self.close_overlay()
        } else {
            Effect::None
        };
        open(self);
        self.dirty = true;
        effect
    }

    fn cycle_window(&mut self) {
        self.window = self.window.next();
        self.refresh_chart();
    }

    fn cycle_sort(&mut self) {
        self.picker.sort = self.picker.sort.next();
        self.picker.selected = 0;
    }

    fn toggle_show_all(&mut self) {
        self.picker.show_all = !self.picker.show_all;
        self.clamp_picker();
    }

    fn open_help(&mut self) {
        self.help_scroll = 0;
        self.overlay = Overlay::Help;
    }

    /// Esc on the main screen does nothing but dismiss a message that stays: an error, or a
    /// preflight warning. Returns whether there was one.
    fn dismiss_message(&mut self) -> bool {
        if self
            .toast
            .as_ref()
            .is_none_or(|toast| !matches!(toast.kind, ToastKind::Error | ToastKind::Warn))
        {
            return false;
        }
        self.toast = None;
        true
    }

    /// Asks to take the GPU back. Only while a client holds it: once every lease has ended the
    /// model is waiting for the card to settle, and taking it back would skip that wait.
    /// Returns whether it asked.
    fn take_back_gpu(&mut self) -> bool {
        if !self.gpu_is_held() {
            return false;
        }
        self.open_confirm(PendingAction::LeaseRevoke);
        true
    }

    fn toggle_comparison(&mut self, scope: Scope) -> Effect {
        self.comparison_pinned = !self.comparison_pinned;
        if scope == Scope::Picker {
            self.overlay = Overlay::None;
        }
        self.dirty = true;
        Effect::SaveComparisonPin(self.comparison_pinned)
    }

    /// `Enter` on the main screen: only an idle daemon loads, and it needs no confirmation.
    /// The picker's own Enter comes with its pop-up. The model the owner has moved the ▸ to,
    /// else the one used last.
    fn load_from_main(&self) -> Effect {
        let (Phase::Idle, Some(last)) = (&self.vm.phase, &self.vm.last_model) else {
            return Effect::None;
        };
        let model = self
            .idle_choice()
            .map_or_else(|| last.key.clone(), str::to_string);
        Effect::Start(PendingAction::Switch { model })
    }

    /// Moves to the other tab of the open Tune or Debug pop-up, or to the other side of the
    /// ENERGY overlay's period. Returns whether one is open.
    fn switch_tab(&mut self, forward: bool) -> bool {
        match &mut self.overlay {
            Overlay::Tune(tab) => {
                *tab = match tab {
                    TuneTab::Modes => TuneTab::Probe,
                    TuneTab::Probe => TuneTab::Modes,
                }
            }
            Overlay::Debug(tab) => {
                *tab = match (*tab, forward) {
                    (DebugTab::Events, true) | (DebugTab::Calls, false) => DebugTab::Logs,
                    (DebugTab::Logs, true) | (DebugTab::Events, false) => DebugTab::Calls,
                    (DebugTab::Calls, true) | (DebugTab::Logs, false) => DebugTab::Events,
                };
                self.debug.log_back = 0;
            }
            Overlay::Energy(period) => {
                *period = if forward {
                    period.next()
                } else {
                    period.prev()
                };
                self.energy_scroll = 0;
            }
            _ => return false,
        }
        true
    }

    /// Shows the next log stream, in the Debug pop-up's logs tab. Returns whether that is open.
    fn next_stream(&mut self) -> bool {
        if self.overlay != Overlay::Debug(DebugTab::Logs) {
            return false;
        }
        self.debug.stream = (self.debug.stream + 1) % LOG_STREAMS.len();
        self.debug.log_back = 0;
        true
    }
}

/// One speed sample from the view model: the live rates while a model is serving (a phase
/// that rules a rate out says zero, an unknown one says nothing), zero between requests, and
/// nothing at all while no model serves. GPU load and power are known whatever the model does.
fn speed_sample(vm: &ViewModel) -> (Sample, Option<Counters>) {
    let (decode_tps, prompt_tps) = match &vm.phase {
        Phase::Running(now) => match now.phase {
            LivePhase::Queued | LivePhase::Prefill => {
                (Some(now.decode_tps.unwrap_or(0.0)), now.prompt_tps)
            }
            LivePhase::Decode => (now.decode_tps, Some(now.prompt_tps.unwrap_or(0.0))),
            LivePhase::Processing => (now.decode_tps, now.prompt_tps),
        },
        Phase::Ready => (Some(0.0), Some(0.0)),
        _ => (None, None),
    };
    let sample = Sample {
        t_ms: vm.now_ms,
        decode_tps,
        prompt_tps,
        gpu_util: vm.gpu.as_ref().and_then(|gpu| gpu.util_pct),
        power_w: vm.gpu.as_ref().and_then(|gpu| gpu.power_w),
    };
    let counters = vm
        .gpu
        .as_ref()
        .and_then(|gpu| gpu.energy_mj)
        .zip(vm.session.as_ref().and_then(|session| session.generated))
        .map(|(energy_mj, generated)| Counters {
            energy_mj,
            generated,
        });
    (sample, counters)
}

/// RECENT's finished requests as the speed history paints them.
fn finished_requests(vm: &ViewModel) -> Vec<Finished> {
    vm.recent
        .iter()
        .map(|row| Finished {
            ended_ms: row.ended_ms,
            duration_ms: row.duration_ms,
            ttft_ms: row.ttft_ms,
            prompt_tokens: row.prompt_tokens,
            cached_tokens: row.cached_tokens,
            output_tokens: row.output_tokens,
            decode_tps: row.decode_tps,
        })
        .collect()
}
