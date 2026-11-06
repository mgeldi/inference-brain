//! Whether the wall clock still agrees with the clock that keeps time since boot.
//!
//! Every sample of the sampler is compared with the last one that agreed: the wall time that
//! passed against the time since boot that passed (`platform::boot`, which on Linux counts a
//! suspend, as the wall clock does). More than ten minutes apart is a **jump** of the wall clock
//! (a typo, a bad real-time clock, a broken time source). Where the boot clock cannot count a
//! suspend (everywhere but Linux) a suspend looks the same, and is treated the same. While jumped, the watch keeps measuring
//! against the timeline from before the jump, and says one of three things: the clock is
//! `Steady` (it agrees, or it came back to the old timeline), `Jumped` (it does not), or
//! `Reanchored` (it has not agreed for more than 48 hours of boot-clock time, so the new time is
//! taken as the right one and the old timeline is dropped). The ledger records the ticks of a
//! jumped clock but never learns trust from them (`trust`). Pure; start at [`ClockWatch::observe`].

use std::time::Duration;

/// How far the two clocks may drift apart over a sample before the wall clock is said to have
/// jumped, in milliseconds.
const TOLERANCE_MS: u64 = 10 * 60_000;
/// How long a jumped clock must stay where it is, in boot-clock time, to be taken as right.
const CONFIRM: Duration = Duration::from_secs(48 * 3_600);

/// What the watch says of the wall clock at a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockState {
    Steady,
    Jumped,
    /// The jump was confirmed: the clock is taken as right from here on.
    Reanchored,
}

/// The last sample at which the clocks agreed, and since when they have not.
#[derive(Debug, Default)]
pub(crate) struct ClockWatch {
    agreed: Option<(Duration, u64)>,
    jumped_since: Option<Duration>,
}

impl ClockWatch {
    /// The state of the wall clock at a sample: `boot` the time since boot (`platform::boot::time`),
    /// `wall_ms` the wall clock in Unix milliseconds.
    pub(crate) fn observe(&mut self, boot: Duration, wall_ms: u64) -> ClockState {
        let Some((agreed_boot, agreed_wall)) = self.agreed else {
            self.agreed = Some((boot, wall_ms));
            return ClockState::Steady;
        };
        let passed = boot.saturating_sub(agreed_boot);
        let passed_ms = u64::try_from(passed.as_millis()).unwrap_or(u64::MAX);
        let expected = agreed_wall.saturating_add(passed_ms);
        let agrees = wall_ms.abs_diff(expected) <= TOLERANCE_MS;
        match (self.jumped_since, agrees) {
            // Agreeing, or back on the old timeline.
            (_, true) => {
                self.jumped_since = None;
                self.agreed = Some((boot, wall_ms));
                ClockState::Steady
            }
            (None, false) => {
                self.jumped_since = Some(boot);
                ClockState::Jumped
            }
            (Some(since), false) if boot.saturating_sub(since) > CONFIRM => {
                self.jumped_since = None;
                self.agreed = Some((boot, wall_ms));
                ClockState::Reanchored
            }
            (Some(_), false) => ClockState::Jumped,
        }
    }
}
