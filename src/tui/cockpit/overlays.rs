//! What the pop-ups do with keys: the picker (filter, sort, load), the tune pop-up (modes, the
//! context probe), the settings pop-up (colours, the electricity price), the debug pop-up's
//! cursors, and the confirmation that stands between a key and anything that acts on the model.
//!
//! These are more of [`Cockpit`]'s methods; [`super::state`] has its data, its clock and the
//! dispatch of a key to a command.

use super::colors::{ColorChoice, ModeChoice, Slot, parse_hex};
use super::config::{PriceInput, format_price, parse_price_input};
use super::keys::Command;
use super::model::{Logs, Phase, PickerRow};
use super::state::{
    Cockpit, DebugState, DebugTab, Effect, HexEdit, Overlay, PickerSort, PriceEdit, SettingsRow,
    TuneTab,
};
use super::theme::Theme;
use crate::protocol::requests::ProbeProfile;
use crate::runtime_modes::PRESET_MODE_LABELS;
use crate::tui::probe::{context_probe_apply_candidate, context_probe_finished_since};
use crate::tui::{Fetch, PendingAction, RefreshInterest};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;
use std::cmp::Reverse;

/// The most characters the price field takes.
const PRICE_CHARS: usize = 10;
/// The most characters the colour field takes: `#` and six digits.
const HEX_CHARS: usize = 7;

/// What a key did to a one-line field being typed in (see [`field_key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldKey {
    /// A chord, or a key the field has no use for: nothing changed.
    Ignored,
    /// Esc: the caller closes the field and keeps what was there before.
    Cancel,
    /// Enter: the caller judges the text.
    Submit,
    /// A character was added or taken away, and any verdict on the old text is gone.
    Edited,
}

/// The keys the price and the colour fields share: a character `accepts` (which also says what
/// is stored for it) is added while the text has room, Backspace takes the last one away, and
/// Enter and Esc are handed back to the caller. A chord (Ctrl-C and the like) is not text.
pub(super) fn field_key(
    key: KeyEvent,
    text: &mut String,
    invalid: &mut bool,
    limit: usize,
    accepts: impl Fn(char, &str) -> Option<char>,
) -> FieldKey {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return FieldKey::Ignored;
    }
    match key.code {
        KeyCode::Esc => return FieldKey::Cancel,
        KeyCode::Enter => return FieldKey::Submit,
        KeyCode::Backspace => {
            text.pop();
        }
        KeyCode::Char(ch) if text.len() < limit => match accepts(ch, text) {
            Some(stored) => text.push(stored),
            None => return FieldKey::Ignored,
        },
        _ => return FieldKey::Ignored,
    }
    *invalid = false;
    FieldKey::Edited
}

impl Cockpit {
    /// The picker's filter takes every character until Enter or Esc.
    pub(super) fn filter_key(&mut self, key: KeyEvent) -> Effect {
        // A chord (Ctrl-C and the like) is not text.
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return Effect::None;
        }
        match key.code {
            KeyCode::Esc => {
                self.picker.filter.clear();
                self.picker.filtering = false;
            }
            KeyCode::Enter => self.picker.filtering = false,
            KeyCode::Backspace => {
                self.picker.filter.pop();
            }
            KeyCode::Char(ch) => self.picker.filter.push(ch),
            _ => return Effect::None,
        }
        self.picker.selected = 0;
        self.dirty = true;
        Effect::None
    }

    /// The price field takes digits and one decimal separator until Enter (which saves) or
    /// Esc (which leaves the old price alone).
    pub(super) fn price_key(&mut self, key: KeyEvent) -> Effect {
        let Some(edit) = self.settings.price_edit.as_mut() else {
            return Effect::None;
        };
        let price_char = |ch: char, text: &str| {
            (ch.is_ascii_digit() || (matches!(ch, '.' | ',') && !text.contains(['.', ','])))
                .then_some(ch)
        };
        match field_key(
            key,
            &mut edit.text,
            &mut edit.invalid,
            PRICE_CHARS,
            price_char,
        ) {
            FieldKey::Ignored => return Effect::None,
            FieldKey::Cancel => self.settings.price_edit = None,
            FieldKey::Submit => match parse_price_input(&edit.text) {
                PriceInput::Invalid => edit.invalid = true,
                PriceInput::Clear => return self.save_price(None),
                PriceInput::Price(price) => return self.save_price(Some(price)),
            },
            FieldKey::Edited => {}
        }
        self.dirty = true;
        Effect::None
    }

    /// The typed price is good: the field closes and the price goes to the background service,
    /// in the currency the tariff already has (or the euro for a price that is set for the
    /// first time). An emptied field clears the price.
    fn save_price(&mut self, price: Option<f64>) -> Effect {
        self.settings.price_edit = None;
        self.dirty = true;
        let currency = self
            .vm
            .energy
            .as_ref()
            .and_then(|energy| energy.tariff.as_ref())
            .map_or_else(|| "EUR".to_string(), |tariff| tariff.currency.clone());
        match price {
            Some(price) => Effect::Start(PendingAction::SetTariff {
                per_kwh: price,
                currency,
            }),
            // The clear empties the price timeline of both clients, so it asks first.
            None => {
                self.open_confirm(PendingAction::ClearTariff);
                Effect::None
            }
        }
    }

    /// The colour field takes hex digits (and a `#` first) until Enter (which sets the colour
    /// if it is one) or Esc (which keeps the old one).
    pub(super) fn hex_key(&mut self, key: KeyEvent) -> Effect {
        let Some(edit) = self.settings.hex_edit.as_mut() else {
            return Effect::None;
        };
        let hex_char = |ch: char, text: &str| {
            (ch.is_ascii_hexdigit() || (ch == '#' && text.is_empty()))
                .then_some(ch.to_ascii_lowercase())
        };
        match field_key(key, &mut edit.text, &mut edit.invalid, HEX_CHARS, hex_char) {
            FieldKey::Ignored => return Effect::None,
            FieldKey::Cancel => self.settings.hex_edit = None,
            FieldKey::Submit => match parse_hex(&edit.text) {
                None => edit.invalid = true,
                Some(rgb) => {
                    self.settings.hex_edit = None;
                    if let SettingsRow::Colour(slot) = self.settings_row() {
                        self.set_colour(slot, ColorChoice::Rgb(rgb));
                    }
                }
            },
            FieldKey::Edited => {}
        }
        self.dirty = true;
        Effect::None
    }

    // ---- settings -----------------------------------------------------------------------

    /// The selected row of the settings pop-up.
    pub(crate) fn settings_row(&self) -> SettingsRow {
        SettingsRow::ALL[self.settings.row.min(SettingsRow::ALL.len() - 1)]
    }

    /// Opens the settings pop-up with the cursor on `row`.
    pub(super) fn open_settings(&mut self, row: SettingsRow) {
        self.settings.row = SettingsRow::ALL
            .iter()
            .position(|candidate| *candidate == row)
            .unwrap_or(0);
        self.settings.hex_edit = None;
        self.settings.price_edit = None;
        self.overlay = Overlay::Settings;
    }

    /// Builds the theme again from what the settings say, so the cockpit behind the pop-up
    /// shows the change at once.
    pub(super) fn rebuild_theme(&mut self) {
        self.theme = Theme::resolve(&self.theme_inputs, &self.settings.colors);
        self.dirty = true;
    }

    fn set_colour(&mut self, slot: Slot, choice: ColorChoice) {
        self.settings.colors.set(slot, choice);
        self.rebuild_theme();
    }

    /// `←` and `→`: the previous or next preset of a colour, the previous or next mode.
    pub(super) fn settings_step(&mut self, forward: bool) {
        match self.settings_row() {
            SettingsRow::Mode => {
                self.settings.colors.mode = self.settings.colors.mode.cycle(forward);
                self.rebuild_theme();
            }
            SettingsRow::Colour(slot) => {
                let next = self.settings.colors.choice(slot).cycle(forward);
                self.set_colour(slot, next);
            }
            SettingsRow::Price => {}
        }
    }

    /// `Enter`: opens the hex field on a colour and the price field on the price; the next mode
    /// on the mode.
    pub(super) fn settings_edit(&mut self) {
        match self.settings_row() {
            SettingsRow::Mode => self.settings_step(true),
            SettingsRow::Colour(slot) => {
                let text = match self.settings.colors.choice(slot) {
                    ColorChoice::Rgb(_) => self.settings.colors.choice(slot).text(),
                    _ => "#".to_string(),
                };
                self.settings.hex_edit = Some(HexEdit {
                    text,
                    invalid: false,
                });
            }
            SettingsRow::Price => {
                let text = self
                    .vm
                    .energy
                    .as_ref()
                    .and_then(|energy| energy.tariff.as_ref())
                    .map_or_else(String::new, |tariff| format_price(tariff.per_kwh));
                self.settings.price_edit = Some(PriceEdit {
                    text,
                    invalid: false,
                });
            }
        }
    }

    /// `x` and `Backspace`: a colour (or the mode) back to automatic.
    pub(super) fn settings_reset(&mut self) {
        match self.settings_row() {
            SettingsRow::Mode => {
                self.settings.colors.mode = ModeChoice::Auto;
                self.rebuild_theme();
            }
            SettingsRow::Colour(slot) => self.set_colour(slot, ColorChoice::Auto),
            SettingsRow::Price => {}
        }
    }

    // ---- confirmation -------------------------------------------------------------------

    /// Asks before `action`, remembering what was open to come back to.
    pub(super) fn open_confirm(&mut self, action: PendingAction) {
        self.confirm_origin = std::mem::replace(&mut self.overlay, Overlay::Confirm(action));
        self.dirty = true;
    }

    /// The answer to the open question. A no goes back to where the question came from, and
    /// so does a yes to a context probe step (its progress is on that tab); any other yes
    /// shows the main screen while the action runs. A memory preflight question is answered
    /// once: what it asked about is forgotten either way, and its `y` is guarded
    /// (`cockpit::preflight`) so that a key in the same breath as the box answers nothing.
    /// Whichever way a question ends, a probe offer that waited behind it is delivered.
    pub(super) fn answer(&mut self, yes: bool) -> Effect {
        let Overlay::Confirm(action) = &self.overlay else {
            return Effect::None;
        };
        let action = action.clone();
        if yes && self.override_guarded(&action) {
            return Effect::None;
        }
        let blocked = self.preflight.blocked.take();
        let origin = std::mem::replace(&mut self.confirm_origin, Overlay::None);
        // The question may have gone stale while it was open: taking the GPU back is only
        // asked of a GPU a client still holds. If the last lease has ended since, the model
        // is on its way back and `y` would skip the wait for the card to settle.
        if yes && action == PendingAction::LeaseRevoke && !self.gpu_is_held() {
            self.overlay = origin;
            self.notice(match self.vm.phase {
                Phase::Lent(_) => {
                    "the lease has ended: the model reloads once the card has settled"
                }
                _ => "the GPU is no longer lent",
            });
            self.deliver_probe_offer();
            return Effect::None;
        }
        // The same for a refusal the model has outlived: it started meanwhile, or the finding
        // the question was opened with is gone.
        if yes && let Some(why) = self.stale_override(&action, blocked.as_ref()) {
            self.overlay = origin;
            self.notice(why);
            self.deliver_probe_offer();
            return Effect::None;
        }
        let stays = matches!(
            action,
            PendingAction::ContextProbeStart { .. }
                | PendingAction::ContextProbeCancel
                | PendingAction::ContextProbeApply
        );
        self.overlay = if !yes || stays { origin } else { Overlay::None };
        if action == PendingAction::ContextProbeApply {
            self.tune.probe_answered = self.vm.probe.last.as_ref().and_then(|last| last.id);
            self.tune.run_finished = false;
        }
        self.dirty = true;
        self.deliver_probe_offer();
        if yes {
            Effect::Start(action)
        } else {
            Effect::None
        }
    }

    /// A client holds the GPU: a lease is out, and none has ended into a reload yet.
    pub(crate) fn gpu_is_held(&self) -> bool {
        matches!(&self.vm.phase, Phase::Lent(lent) if !lent.holders.is_empty())
    }

    /// A probe finished while the probe tab was open: offer to apply what it recommends,
    /// once per result. The offer is not opened over an open question — a box answered under
    /// the "Start anyway?" box would consume the refusal that box quotes — it waits for the
    /// question that is open to be answered.
    pub(super) fn offer_probe_apply(&mut self, previous: &Fetch<Value>) {
        let current = &self.core.data.context_probe;
        let Some(candidate) = context_probe_apply_candidate(current) else {
            return;
        };
        if self.tune.probe_answered == Some(candidate.result_id)
            || !context_probe_finished_since(previous, current)
        {
            return;
        }
        self.tune.run_finished = true;
        if matches!(self.overlay, Overlay::Confirm(_)) {
            self.tune.probe_offer = Some(candidate.result_id);
            return;
        }
        self.open_confirm(PendingAction::ContextProbeApply);
    }

    /// The probe offer that waited behind a question, delivered once the box is out of the way
    /// and the result it is about is still the one to apply.
    fn deliver_probe_offer(&mut self) {
        let Some(result_id) = self.tune.probe_offer else {
            return;
        };
        if matches!(self.overlay, Overlay::Confirm(_)) || self.too_small {
            return; // another question is in the way: it waits for that one too
        }
        self.tune.probe_offer = None;
        let current = &self.core.data.context_probe;
        let same = context_probe_apply_candidate(current)
            .is_some_and(|candidate| candidate.result_id == result_id);
        if !same || self.tune.probe_answered == Some(result_id) {
            return;
        }
        self.tune.run_finished = true;
        self.open_confirm(PendingAction::ContextProbeApply);
    }

    /// Whether the probe tab is what the owner is looking at: open, or under the question that
    /// stands in front of it. A run that finishes behind a question is noticed, and offered
    /// after it.
    pub(super) fn probe_tab_shown(&self) -> bool {
        let on_tab = |overlay: &Overlay| *overlay == Overlay::Tune(TuneTab::Probe);
        on_tab(&self.overlay)
            || (matches!(self.overlay, Overlay::Confirm(_)) && on_tab(&self.confirm_origin))
    }

    // ---- the pop-ups --------------------------------------------------------------------

    /// Closes the pop-up. Closing the settings saves the colours, when they changed.
    pub(super) fn close_overlay(&mut self) -> Effect {
        let was_settings = self.overlay == Overlay::Settings;
        self.overlay = Overlay::None;
        self.picker.filtering = false;
        self.settings.price_edit = None;
        self.settings.hex_edit = None;
        self.dirty = true;
        if was_settings && self.settings.colors != self.settings.saved {
            return Effect::SaveColors(self.settings.colors.clone());
        }
        Effect::None
    }

    /// Opens the picker with the cursor on the model in use, or on the one idle would load (the
    /// idle screen's ▸, which stays where the owner moved it).
    pub(super) fn open_models(&mut self) {
        let pointer = self.idle_pointer();
        self.picker.filter.clear();
        self.picker.filtering = false;
        let rows = self.picker_rows();
        let home = rows
            .iter()
            .position(|row| row.running)
            .or_else(|| {
                let pointer = pointer.as_ref()?;
                rows.iter().position(|row| row.key == *pointer)
            })
            .unwrap_or(0);
        self.picker.selected = home;
        self.overlay = Overlay::Models;
    }

    pub(super) fn open_debug(&mut self) {
        let crashed = matches!(self.vm.phase, Phase::Crashed(_));
        self.debug = DebugState {
            stream: self.debug.stream,
            ..DebugState::default()
        };
        // After a crash the first thing to read is the model's own log.
        self.overlay = Overlay::Debug(if crashed {
            DebugTab::Logs
        } else {
            DebugTab::Events
        });
    }

    /// The rows the picker lists, filtered by the text typed and in the order chosen: the
    /// models on disk (and the loaded one), or every model with `a`.
    pub(crate) fn picker_rows(&self) -> Vec<&PickerRow> {
        let source = if self.picker.show_all {
            &self.vm.all_models
        } else {
            &self.vm.models
        };
        let query = self.picker.filter.to_lowercase();
        let mut rows: Vec<&PickerRow> = source
            .iter()
            .filter(|row| {
                query.is_empty()
                    || row.name.to_lowercase().contains(&query)
                    || row.key.to_lowercase().contains(&query)
            })
            .collect();
        // Every sort is stable, so equal rows stay in the daemon's order.
        match self.picker.sort {
            PickerSort::Name => {
                rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.key.clone()));
            }
            PickerSort::Decode => rows.sort_by(|a, b| match (a.decode_tps, b.decode_tps) {
                (Some(a), Some(b)) => b.total_cmp(&a),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }),
            // The smallest need first: what fits is at the top; unknown last.
            PickerSort::Vram => rows.sort_by_key(|row| {
                let need = row.need_mib().map(|(mib, _)| mib);
                (need.is_none(), need)
            }),
            PickerSort::LastUsed => rows.sort_by_key(|row| Reverse(row.last_used_ms)),
        }
        rows
    }

    /// Enter in the picker: an idle daemon loads the model at once, any other state asks
    /// first, and a model that is on no disk or is already loaded is only said so.
    pub(super) fn load_selected(&mut self) -> Effect {
        let Some(row) = self
            .picker_rows()
            .get(self.picker.selected)
            .copied()
            .cloned()
        else {
            return Effect::None;
        };
        if !row.available && !row.running {
            self.notice(format!("{} is not on disk", row.name));
            return Effect::None;
        }
        if row.running
            && !matches!(
                self.vm.phase,
                Phase::Idle | Phase::Lent(_) | Phase::Crashed(_)
            )
        {
            self.notice(format!("{} is already loaded", row.name));
            return Effect::None;
        }
        let action = PendingAction::Switch { model: row.key };
        if self.vm.phase == Phase::Idle {
            self.overlay = Overlay::None;
            self.dirty = true;
            return Effect::Start(action);
        }
        self.open_confirm(action);
        Effect::None
    }

    fn tune_tab(&self) -> Option<TuneTab> {
        match self.overlay {
            Overlay::Tune(tab) => Some(tab),
            _ => None,
        }
    }

    /// Preserve-thinking as the next mode will be applied: what `v` set, else what the loaded
    /// model runs with.
    pub(crate) fn preserve_thinking(&self) -> bool {
        self.tune
            .preserve
            .or(self.vm.tuning.preserve_thinking)
            .unwrap_or(false)
    }

    /// The model the context probe acts on: the loaded one; while none is loaded, the one the
    /// owner picked in the picker, and before they have picked any the one idle would load
    /// (the `▸` on the idle screen), which is where the picker starts.
    pub(crate) fn probe_target(&self) -> Option<String> {
        self.vm.header.model.clone().or_else(|| self.idle_pointer())
    }

    /// Stop, restart or fall back: asks, unless there is nothing for it to act on.
    pub(super) fn ask_about_model(&mut self, action: PendingAction) -> Effect {
        if let Some(reason) = self.model_action_refusal(&action) {
            self.notice(reason);
            return Effect::None;
        }
        // A crashed model stays stopped and the daemon has forgotten it: `/restart` would
        // start the fallback model. `R` starts the crashed one again, by name.
        let action = match (&self.vm.phase, action) {
            (Phase::Crashed(crash), PendingAction::Restart) => match &crash.model {
                Some(model) => PendingAction::Switch {
                    model: model.clone(),
                },
                None => {
                    self.notice("the model that crashed is not known: m picks one to start");
                    return Effect::None;
                }
            },
            (_, action) => action,
        };
        self.open_confirm(action);
        Effect::None
    }

    /// Why `action` (stop, restart or fall back) has nothing to act on, if it has not: no
    /// daemon, no model to stop or restart, or a GPU lent out, where the daemon refuses (a
    /// client holds it) or the model is already on its way back (the lease has ended).
    fn model_action_refusal(&self, action: &PendingAction) -> Option<String> {
        match (&self.vm.phase, action) {
            (Phase::Connecting, _) => Some("not connected to the daemon yet".to_string()),
            (Phase::Disconnected(_), _) => Some("the daemon is not reachable".to_string()),
            (Phase::Lent(lent), _) => Some(match lent.holders.first() {
                Some(holder) => format!("the GPU is lent to {holder}: G takes it back first"),
                None => {
                    "the lease has ended: the model reloads once the card has settled".to_string()
                }
            }),
            (Phase::Idle, PendingAction::Stop) => Some("no model is loaded to stop".to_string()),
            (Phase::Idle, PendingAction::Restart) => {
                Some("no model is loaded to restart".to_string())
            }
            (Phase::Crashed(_), PendingAction::Stop) => {
                Some("the model is not running: nothing to stop".to_string())
            }
            _ => None,
        }
    }

    /// Whether a model is loaded for the modes to apply to; says so when none is.
    fn tunable(&mut self) -> bool {
        let loaded = matches!(self.vm.phase, Phase::Running(_) | Phase::Ready);
        if !loaded {
            self.notice("no model is loaded to tune");
        }
        loaded
    }

    /// The keys of the tune pop-up, each on the tab it belongs to.
    pub(super) fn tune_key(&mut self, command: Command) -> Effect {
        let Some(tab) = self.tune_tab() else {
            return Effect::None;
        };
        match (tab, command) {
            (TuneTab::Modes, Command::Mode(number)) => {
                if !self.confirm_mode(number) {
                    return Effect::None;
                }
            }
            (TuneTab::Modes, Command::TogglePreserve) => {
                // Only a loaded model has a mode to carry it: nothing is remembered otherwise.
                if !self.tunable() {
                    return Effect::None;
                }
                self.tune.preserve = Some(!self.preserve_thinking());
            }
            // The price lives in the settings: `p` is the way there from Tune.
            (TuneTab::Modes, Command::EditPrice) => {
                self.open_settings(SettingsRow::Price);
                self.settings_edit();
            }
            (TuneTab::Probe, Command::ProbeEstimate) => return self.estimate_context(),
            (TuneTab::Probe, Command::ProbeQuick | Command::ProbeDeep) => {
                if !self.confirm_probe(command == Command::ProbeQuick) {
                    return Effect::None;
                }
            }
            (TuneTab::Probe, Command::ProbeCancel) => {
                if !self.confirm_probe_cancel() {
                    return Effect::None;
                }
            }
            (TuneTab::Probe, Command::ProbeApply) => {
                if !self.confirm_probe_apply() {
                    return Effect::None;
                }
            }
            // A key of the other tab.
            _ => return Effect::None,
        }
        self.dirty = true;
        Effect::None
    }

    /// Asks to apply preset mode `number` (counted from 1). Returns whether it asked: not when
    /// no model is loaded or there is no such mode.
    fn confirm_mode(&mut self, number: u8) -> bool {
        if !self.tunable() {
            return false;
        }
        let Some(mode) = PRESET_MODE_LABELS.get(usize::from(number).wrapping_sub(1)) else {
            return false;
        };
        self.open_confirm(PendingAction::Mode {
            mode: (*mode).to_string(),
            preserve_thinking: self.preserve_thinking(),
        });
        true
    }

    fn estimate_context(&mut self) -> Effect {
        let Some(model) = self.probe_target() else {
            self.notice("no model to estimate a context for");
            return Effect::None;
        };
        Effect::Start(PendingAction::ContextProbeEstimate { model })
    }

    /// Asks to start a quick or a deep context probe. Returns whether it asked.
    fn confirm_probe(&mut self, quick: bool) -> bool {
        let Some(model) = self.probe_target() else {
            self.notice("no model to probe");
            return false;
        };
        let profile = if quick {
            ProbeProfile::Quick
        } else {
            ProbeProfile::Deep
        };
        self.open_confirm(PendingAction::ContextProbeStart { model, profile });
        true
    }

    fn confirm_probe_cancel(&mut self) -> bool {
        if self.vm.probe.active.is_none() {
            self.notice("no context probe is running");
            return false;
        }
        self.open_confirm(PendingAction::ContextProbeCancel);
        true
    }

    fn confirm_probe_apply(&mut self) -> bool {
        if !self.vm.probe.can_apply {
            self.notice("no finished context probe recommends anything to apply");
            return false;
        }
        self.tune.run_finished = false;
        self.open_confirm(PendingAction::ContextProbeApply);
        true
    }

    /// The model the owner chose, if it is still on disk (the list is read again every
    /// second, and a model can go): the one Enter loads from the idle screen.
    pub(crate) fn idle_choice(&self) -> Option<&str> {
        let key = self.picker.choice.as_deref()?;
        self.vm
            .models
            .iter()
            .any(|row| row.key == key)
            .then_some(key)
    }

    /// The key of the model the idle screen's ▸ is on: the one the owner chose (the same one
    /// Enter loads and the probe aims at), else the one used last.
    pub(crate) fn idle_pointer(&self) -> Option<String> {
        self.idle_choice()
            .map(str::to_string)
            .or_else(|| self.vm.last_model.as_ref().map(|row| row.key.clone()))
    }

    /// Whether the idle screen's model list has the focus: an idle daemon with a model on disk
    /// and nothing open over the main screen.
    pub(crate) fn idle_list_focused(&self) -> bool {
        self.overlay == Overlay::None
            && matches!(self.vm.phase, Phase::Idle)
            && !self.vm.models.is_empty()
    }

    /// Moves the idle screen's ▸ by `delta` rows of the list as it is drawn. The move lands in
    /// the picker's selection, so Enter, the probe and the `m` pop-up all agree on it.
    fn idle_step(&mut self, delta: isize) {
        if !self.idle_list_focused() {
            return;
        }
        let pointer = self.idle_pointer();
        let at = self
            .vm
            .models
            .iter()
            .position(|row| Some(&row.key) == pointer.as_ref())
            .unwrap_or(0);
        let next = at
            .saturating_add_signed(delta)
            .min(self.vm.models.len() - 1);
        if next == at {
            return;
        }
        self.picker.choice = Some(self.vm.models[next].key.clone());
    }

    /// Moves the selection (the picker, the debug lists, the idle model list), the scroll
    /// position (help, a log) by `delta` rows.
    pub(super) fn step(&mut self, delta: isize) {
        match self.overlay {
            Overlay::None => self.idle_step(delta),
            Overlay::Models => {
                self.picker.selected = self.picker.selected.saturating_add_signed(delta);
                self.clamp_picker();
                // The row under the cursor is the model chosen, whichever way the list is
                // sorted or filtered.
                self.picker.choice = self
                    .picker_rows()
                    .get(self.picker.selected)
                    .map(|row| row.key.clone());
            }
            Overlay::Settings => {
                let last = SettingsRow::ALL.len() - 1;
                self.settings.row = self.settings.row.saturating_add_signed(delta).min(last);
            }
            Overlay::Help => {
                let last = super::view::help::line_count().saturating_sub(1);
                self.help_scroll = self.help_scroll.saturating_add_signed(delta).min(last);
            }
            Overlay::Debug(DebugTab::Events) => {
                self.debug.event = self.debug.event.saturating_add_signed(delta);
                self.clamp_debug();
            }
            Overlay::Debug(DebugTab::Calls) => {
                self.debug.call = self.debug.call.saturating_add_signed(delta);
                self.clamp_debug();
            }
            // Up goes back in time.
            Overlay::Debug(DebugTab::Logs) => {
                self.debug.log_back = self
                    .debug
                    .log_back
                    .saturating_add_signed(delta.saturating_neg());
                self.clamp_debug();
            }
            // The energy pop-up scrolls its buckets, clamped to what loaded.
            Overlay::Energy(_) => {
                self.energy_scroll = self.energy_scroll.saturating_add_signed(delta);
                self.clamp_energy();
            }
            _ => {}
        }
    }

    /// Keeps the energy scroll inside the buckets that loaded, so a page down past the end
    /// does not trap the scroll where an up key reaches it no more.
    pub(super) fn clamp_energy(&mut self) {
        let buckets = match &self.vm.energy_history {
            Fetch::Loaded(answer) => answer.history.buckets.len(),
            _ => 0,
        };
        self.energy_scroll = self.energy_scroll.min(buckets.saturating_sub(1));
    }

    /// Keeps the picker's cursor on a row.
    pub(super) fn clamp_picker(&mut self) {
        let rows = self.picker_rows().len();
        self.picker.selected = self.picker.selected.min(rows.saturating_sub(1));
    }

    /// Keeps the debug pop-up's cursors and scroll position inside what there is.
    pub(super) fn clamp_debug(&mut self) {
        self.debug.event = self.debug.event.min(self.vm.events.len().saturating_sub(1));
        self.debug.call = self.debug.call.min(self.vm.calls.len().saturating_sub(1));
        let lines = match &self.vm.logs {
            Logs::Loaded(logs) => logs.streams[self.debug.stream].len(),
            _ => 0,
        };
        self.debug.log_back = self.debug.log_back.min(lines.saturating_sub(1));
    }

    /// What the refresh worker should fetch besides the dashboard: the logs and the control
    /// calls only while their tabs are open, the energy history only while its pop-up is.
    pub(crate) fn refresh_interest(&self) -> RefreshInterest {
        let logs = self.overlay == Overlay::Debug(DebugTab::Logs);
        let requests = self.overlay == Overlay::Debug(DebugTab::Calls);
        // A daemon without an energy component keeps no history: the overlay says so, and
        // nothing is fetched for it.
        let energy = match self.overlay {
            Overlay::Energy(period) if self.vm.energy.is_some() => {
                Some(period.query(self.vm.now_ms, crate::platform::local_offset))
            }
            _ => None,
        };
        RefreshInterest {
            logs,
            requests,
            models_rev: self.core.data.models_revision,
            // While a request runs the numbers move, so the dashboard is polled four times a
            // second. The tabs that fetch a body of their own do not get that rate for it.
            live: self.vm.phase.is_generating() && !logs && !requests,
            energy,
        }
    }
}
