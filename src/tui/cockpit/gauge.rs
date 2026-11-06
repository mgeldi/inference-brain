//! The big number as a speed gauge.
//!
//! The daemon's live rate arrives a few times a second and moves in steps (a speculative
//! decoder commits several tokens at once). The number on screen eases toward the newest
//! reading, like a needle, so it moves between readings instead of jumping with them. It
//! never invents one: a reading that is not a moving quantity (an average), a different kind
//! of reading (the prompt speed giving way to the decode speed) and a reading that comes
//! from or goes to nothing are shown as they are, at once.
//!
//! Nothing here reads a clock or draws. The loop hands in the instant, steps the gauge when
//! [`Gauge::wait`] says a frame is due, and redraws only when a step changed the digits, so a
//! gauge that has arrived costs nothing.

use super::derive::rate;
use std::time::{Duration, Instant};

/// How fast the shown number closes in on the reading: it covers 63 % of the distance in
/// this long.
pub(crate) const TAU: Duration = Duration::from_millis(300);
/// The shortest time between two steps: about 15 frames a second.
pub(crate) const FRAME: Duration = Duration::from_millis(66);

/// What the big number says, which is also what its caption says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GaugeKind {
    /// The speed at which the prompt is being read.
    Prompt,
    /// The speed at which tokens are being generated.
    Decode,
    /// The session average, shown while there is no live rate yet. It does not move.
    Average,
}

impl GaugeKind {
    /// The second line of the caption beside the digits.
    pub(crate) fn caption(self) -> &'static str {
        match self {
            GaugeKind::Prompt => "prompt",
            GaugeKind::Decode => "decode",
            GaugeKind::Average => "avg decode",
        }
    }

    /// Whether the reading is a live speed that may be eased toward.
    fn is_live(self) -> bool {
        self != GaugeKind::Average
    }
}

/// A reading: what it is and its tokens per second.
pub(crate) type Aim = (GaugeKind, f64);

#[derive(Clone, Debug, Default)]
pub(crate) struct Gauge {
    /// The newest reading.
    aim: Option<Aim>,
    /// What is on screen: the reading, or somewhere on the way to it.
    shown: Option<f64>,
    /// When the shown number last moved (or started to), for the length of the next step.
    stepped: Option<Instant>,
}

impl Gauge {
    /// Points the gauge at the newest reading. Returns whether the digits on screen changed,
    /// which only a snap does: easing starts from where the number is.
    pub(crate) fn aim(&mut self, aim: Option<Aim>, now: Instant) -> bool {
        let before = self.drawn();
        let was_moving = self.moving();
        let previous = self.aim;
        self.aim = aim;
        match (previous, aim) {
            (Some((from, _)), Some((kind, value))) if from == kind && kind.is_live() => {
                self.ease_toward(value, was_moving, now);
            }
            (_, Some((_, value))) => {
                self.shown = Some(value);
                self.stepped = Some(now);
            }
            (_, None) => {
                self.shown = None;
                self.stepped = None;
            }
        }
        self.drawn() != before
    }

    /// A new reading of the same live kind: the shown number eases toward it, unless the digits
    /// would not change.
    fn ease_toward(&mut self, value: f64, was_moving: bool, now: Instant) {
        let shown = self.shown.unwrap_or(value);
        if rate(shown) == rate(value) {
            // The same digits: nothing to ease.
            self.shown = Some(value);
            return;
        }
        self.shown = Some(shown);
        if !was_moving {
            self.stepped = Some(now);
        }
    }

    /// Moves the shown number toward the reading if a frame has passed since it last moved.
    /// Returns whether its digits changed, that is whether the screen needs a redraw.
    pub(crate) fn step(&mut self, now: Instant) -> bool {
        let (Some((_, target)), Some(shown), Some(stepped)) = (self.aim, self.shown, self.stepped)
        else {
            return false;
        };
        let elapsed = now.saturating_duration_since(stepped);
        if shown == target || elapsed < FRAME {
            return false;
        }
        let before = rate(shown);
        let closed = 1.0 - (-elapsed.as_secs_f64() / TAU.as_secs_f64()).exp();
        let next = shown + (target - shown) * closed;
        // Once the digits agree there is nothing left to show: land on the reading itself.
        let next = if rate(next) == rate(target) {
            target
        } else {
            next
        };
        self.shown = Some(next);
        self.stepped = Some(now);
        rate(next) != before
    }

    /// How long until the next step is due while the number is still moving; `None` once it
    /// has arrived (or has nothing to show), when the gauge needs no wake-up at all.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        if !self.moving() {
            return None;
        }
        let stepped = self.stepped?;
        Some(FRAME.saturating_sub(now.saturating_duration_since(stepped)))
    }

    /// What is on screen.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<f64> {
        self.shown
    }

    /// The number to draw for `number`, the one the snapshot's view model has: the eased one
    /// while the gauge follows that reading, the reading itself otherwise (the view model was
    /// changed without the gauge being told).
    pub(crate) fn display(&self, number: Option<Aim>) -> Option<f64> {
        if self.aim == number {
            self.shown
        } else {
            number.map(|(_, value)| value)
        }
    }

    fn moving(&self) -> bool {
        matches!((self.aim, self.shown), (Some((_, target)), Some(shown)) if shown != target)
    }

    fn drawn(&self) -> Option<String> {
        self.shown.map(rate)
    }
}
