//! What the cockpit makes of a switch's memory preflight: the warning in the footer, and the
//! "Start anyway?" question a block opens.
//!
//! `report` is called with every finished action. It takes over only a switch whose reply the
//! preflight had something to say about; every other outcome, and every other finding, keeps the
//! one-line toast `summarize` builds. The question a block opens is the cockpit's confirmation
//! (`overlays::answer`) with its own keys (`Scope::ConfirmAnyway`: only `y` says yes), carrying
//! `PendingAction::SwitchAnyway` for the model of the switch that was sent: `no` sends nothing,
//! `yes` asks the daemon again with `"override": true`.
//!
//! The findings come from `tui::preflight`, which reads the daemon's reply; this module decides
//! what each is worth on screen. A warning stays in the footer until `Esc` dismisses it or a
//! newer error replaces it (`retire_warning`, on every snapshot): a model that was warned about
//! and then fails to load must not keep saying "may not fit" over the failure. The question never
//! takes over what the owner is doing — a text field being typed into, or another question —
//! and in those cases the refusal reaches the footer as every other refusal does.
//!
//! The box opens by itself, when the reply comes in, over a key the owner is already pressing:
//! a `y` inside `KEY_GUARD_MS` of its opening is ignored, and only a later one answers it.

use super::model::Phase;
use super::state::{Cockpit, Overlay, Toast, ToastKind};
use crate::protocol::preflight::PreflightFacts;
use crate::telemetry::EventSeverity;
use crate::tui::preflight::{Finding, needs_and_available, of_reply, weights_and_machine};
use crate::tui::{ActionOutcome, PendingAction, first_line};

/// The longest a model key is in the footer's line, so that its figures keep their room.
const NAME_CHARS: usize = 18;
/// The longest line of the daemon's that is shown whole (the footer cuts it to its room).
const WHOLE_LINE: usize = 400;
/// How long after the box opens a `y` is ignored: a double-tapped key, or the auto-repeat of the
/// one that answered the question before it, must not be what sends the override. Counted on the
/// loop's clock (`Cockpit::at_ms`), the same clock a tick arrives with, so a test sets it.
pub(super) const KEY_GUARD_MS: u64 = 400;

/// What the cockpit keeps of the memory preflight of its last switch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Preflight {
    /// The refusal the open "Start anyway?" question is about, kept until it is answered.
    pub blocked: Option<Blocked>,
    /// The newest event the daemon's log had when the warning in the footer went up: an error
    /// with a later id is newer than the warning and replaces it.
    warned_after: Option<u64>,
    /// The moment of the loop's clock the box went open at, for the guard of its `y`.
    asked_at_ms: Option<u64>,
}

impl Preflight {
    /// The box went open at this moment.
    pub(super) fn asked(&mut self, at_ms: u64) {
        self.asked_at_ms = Some(at_ms);
    }

    /// Whether a `y` at `at_ms` lands inside the guard: too close to the opening of the box to be
    /// an answer to it.
    pub(super) fn guarded(&self, at_ms: u64) -> bool {
        self.asked_at_ms
            .is_some_and(|asked| at_ms.saturating_sub(asked) < KEY_GUARD_MS)
    }
}

/// A refusal of a switch for memory, as the question quotes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blocked {
    /// The model of the switch that was sent.
    pub model: String,
    /// The daemon's words, without the advice for a command line.
    words: String,
}

impl Blocked {
    /// The sentence the question quotes: the daemon's words, with the model by `name`, the name
    /// the catalog gives it, where the words open with the model's key.
    pub(crate) fn sentence(&self, name: &str) -> String {
        match self.words.strip_prefix(&format!("model {} ", self.model)) {
            Some(rest) => format!("{name} {rest}"),
            None => self.words.clone(),
        }
    }
}

/// Shows the preflight finding of a finished `outcome`, which arrived at `at_ms` of the loop's
/// clock: `true` when this module took it over, `false` when the caller shows the usual toast.
pub(super) fn report(cockpit: &mut Cockpit, outcome: &ActionOutcome, at_ms: u64) -> bool {
    let (PendingAction::Switch { model } | PendingAction::SwitchAnyway { model }) = &outcome.action
    else {
        return false;
    };
    match of_reply(&outcome.result) {
        Some(Finding::Warning { line, facts }) => {
            cockpit.preflight_warning(warning_text(model, &line, facts.as_ref()));
            true
        }
        Some(Finding::Overridden { line, facts }) => {
            cockpit.preflight_warning(overridden_text(model, &line, facts.as_ref()));
            true
        }
        // Only a switch that has not overridden can be asked about; a daemon that refuses an
        // override anyway is a refusal like any other.
        Some(Finding::Blocked { words, .. })
            if matches!(outcome.action, PendingAction::Switch { .. }) && cockpit.can_ask() =>
        {
            cockpit.ask_to_start_anyway(model, words, at_ms);
            true
        }
        _ => false,
    }
}

/// `▲ MODEL may not fit: needs ~N MiB, M MiB available`, from the reply's typed figures, or from
/// the two its line states when the daemon wrote no object, or the line as it came when it has
/// no figures this build can read. The numbers are the part that must stay readable, so the
/// sentence is cut short and not the figures.
fn warning_text(model: &str, line: &str, facts: Option<&PreflightFacts>) -> String {
    let model = first_line(model, NAME_CHARS);
    match needs_and_available(facts, line) {
        Some((needs, available)) => {
            format!("▲ {model} may not fit: needs ~{needs} MiB, {available} MiB available")
        }
        None => format!("▲ {}", first_line(line, WHOLE_LINE)),
    }
}

/// `▲ MODEL started over the preflight: weights W > M MiB`, from the reply's typed figures (the
/// weights, and the sum of the two totals they exceeded), or from the two its line states when
/// the daemon wrote no object, or the line as it came when it has no readable figures.
fn overridden_text(model: &str, line: &str, facts: Option<&PreflightFacts>) -> String {
    let model = first_line(model, NAME_CHARS);
    match weights_and_machine(facts, line) {
        Some((weights, machine)) => {
            format!("▲ {model} started over the preflight: weights {weights} > {machine} MiB")
        }
        None => format!(
            "▲ {model} started over the preflight: {}",
            first_line(line, WHOLE_LINE)
        ),
    }
}

impl Cockpit {
    /// The switch went ahead and the daemon said what may not fit: the line in the warn style,
    /// with no expiry, so that it is read and not flashed past.
    fn preflight_warning(&mut self, text: String) {
        self.toast = Some(Toast {
            text,
            kind: ToastKind::Warn,
            expires: None,
        });
        self.preflight.warned_after = self.vm.events.iter().filter_map(|event| event.id).max();
        self.dirty = true;
    }

    /// Whether the question may open now: the screen draws a pop-up, no text field is being
    /// typed into, and no other question is waiting for its answer.
    fn can_ask(&self) -> bool {
        let typing = (self.overlay == Overlay::Models && self.picker.filtering)
            || self.settings.price_edit.is_some()
            || self.settings.hex_edit.is_some();
        !self.too_small && !typing && !matches!(self.overlay, Overlay::Confirm(_))
    }

    /// The preflight refused the switch and nothing stopped: keep what it said (the box quotes
    /// it) and ask whether to start it anyway. A pop-up that was open stays behind the box, and
    /// answering no goes back to it. The box guards its `y` from `at_ms` for `KEY_GUARD_MS`.
    fn ask_to_start_anyway(&mut self, model: &str, words: String, at_ms: u64) {
        self.preflight.blocked = Some(Blocked {
            model: model.to_string(),
            words,
        });
        self.preflight.asked(at_ms);
        self.open_confirm(PendingAction::SwitchAnyway {
            model: model.to_string(),
        });
    }

    /// Whether the open box must ignore a `y` on `action`: inside its guard, the key is the one
    /// that answered (or was held for) the question before it, not an answer to this box. Nothing
    /// is sent and the box, with the refusal it quotes, stays.
    pub(super) fn override_guarded(&self, action: &PendingAction) -> bool {
        matches!(action, PendingAction::SwitchAnyway { .. }) && self.preflight.guarded(self.at_ms)
    }

    /// Why a yes to `action` must send nothing, when the question has gone stale since it was
    /// opened: the model it offers to start is the one that runs or loads now, or the refusal it
    /// was about is gone. `blocked` is what the question was opened with.
    pub(super) fn stale_override(
        &self,
        action: &PendingAction,
        blocked: Option<&Blocked>,
    ) -> Option<String> {
        let PendingAction::SwitchAnyway { model } = action else {
            return None;
        };
        if blocked.is_none_or(|blocked| blocked.model != *model) {
            return Some("the question is out of date".to_string());
        }
        let current = match &self.vm.phase {
            Phase::Running(_) | Phase::Ready => self.vm.header.model.as_deref(),
            Phase::Loading(loading) => loading.target.as_deref(),
            _ => None,
        };
        (current == Some(model.as_str())).then(|| {
            let name = self
                .vm
                .all_models
                .iter()
                .find(|row| row.key == *model)
                .map_or(model.as_str(), |row| row.name.as_str());
            format!("{name} is already loaded")
        })
    }
}

/// A warning is replaced by an error the daemon's log gained since it went up: it said the
/// model may not fit, and the log now says what happened. Called with every snapshot.
pub(super) fn retire_warning(cockpit: &mut Cockpit) {
    let warned = cockpit
        .toast
        .as_ref()
        .is_some_and(|toast| toast.kind == ToastKind::Warn);
    let newer_error = cockpit.vm.events.iter().any(|event| {
        event.severity == EventSeverity::Error && event.id > cockpit.preflight.warned_after
    });
    if warned && newer_error {
        cockpit.toast = None;
        cockpit.dirty = true;
    }
}
