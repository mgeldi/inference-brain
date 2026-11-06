//! Whether the wall clock may drive retention and roll-up.
//!
//! Retention deletes a day file ten years old and rolls a minute file older than 35 days up to
//! hours, both by the date the clock reads. A clock set far ahead (a typo, a bad real-time clock at
//! boot, a broken time source) would then delete or coarsen history that is not old at all. So the
//! ledger keeps the newest moment it has seen data at, and the clock is **trusted** only when it
//! reads at most 48 hours after it. A daemon that has recorded nothing yet has only the files it
//! found on disk to compare with, and a restart after a long pause is common, so for its first pass
//! the allowance is fourteen days; with no data at all there is nothing to lose and the clock is
//! trusted. An untrusted clock skips the pass and says so once ([`Trust::tell_once`]).
//!
//! Trust is never learned from the clock it checks. [`Trust::saw`] is fed only by ticks recorded
//! while the clock agrees with the boot clock (`watch`), so the data a wrong clock writes is
//! never the "newest" that the clock is measured against; [`Trust::reanchor`] takes the clock as
//! right only when the watch says so (it came back, or it stayed for 48 hours of boot-clock time).
//! And whatever the clock says, [`Budget`] lets one run of the daemon consume no more days of
//! history than the boot clock (`platform::boot`) says really passed. Pure; start at [`Trust::trusts`].

use std::time::Duration;

/// How far ahead of the newest data the clock may read, once the daemon has recorded something.
pub(super) const AHEAD_MS: u64 = 48 * 3_600_000;
/// The same for the first pass of a daemon that has recorded nothing yet and found files on disk.
pub(super) const START_AHEAD_MS: u64 = 14 * 86_400_000;

#[derive(Debug, Default)]
pub(super) struct Trust {
    /// The newest moment data stands at: the end of the newest day file found at open, then the
    /// end of the newest tick.
    newest_ms: Option<u64>,
    /// Whether this run has recorded a tick.
    ticked: bool,
    /// Whether the skipped pass was told already.
    told: bool,
}

impl Trust {
    /// The state of a ledger that opened with data up to `newest_ms` on disk.
    pub(super) fn found(newest_ms: Option<u64>) -> Self {
        Self {
            newest_ms,
            ..Self::default()
        }
    }

    /// Whether a clock that reads `at_ms` is close enough to the newest data to drive retention.
    pub(super) fn trusts(&self, at_ms: u64) -> bool {
        let Some(newest) = self.newest_ms else {
            return true;
        };
        let allowance = if self.ticked {
            AHEAD_MS
        } else {
            START_AHEAD_MS
        };
        at_ms <= newest.saturating_add(allowance)
    }

    /// The clock is taken as right from `now_ms` on: the data it has written since counts.
    pub(super) fn reanchor(&mut self, now_ms: u64) {
        self.ticked = true;
        self.newest_ms = Some(now_ms);
    }

    /// A tick that ended at `at_ms` was recorded while the clock agreed with the boot clock.
    pub(super) fn saw(&mut self, at_ms: u64) {
        self.ticked = true;
        self.newest_ms = Some(self.newest_ms.map_or(at_ms, |newest| newest.max(at_ms)));
    }

    /// How far ahead of the newest data the clock reads, the first time a pass is skipped, and
    /// `None` for every later one.
    pub(super) fn tell_once(&mut self, now_ms: u64) -> Option<u64> {
        if self.told {
            return None;
        }
        self.told = true;
        Some(now_ms.saturating_sub(self.newest_ms.unwrap_or(now_ms)))
    }
}

/// The days a daemon may have been off and still start with a trusted clock, and so the files that
/// its first pass may roll up or delete, of each kind.
pub(super) const START_DAYS: u64 = 14;
const DAY: Duration = Duration::from_secs(86_400);

/// What a pass of retention may consume: so many files rolled up and so many deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Room {
    pub rolled: u64,
    pub deleted: u64,
}

/// The most one pass after the start may consume: a day's roll and a day of slack. The daily need
/// is one of each; the cap keeps days a run banked while it had nothing to do from being spent at
/// once.
const ROLL_CAP: u64 = 2;

/// The most history one run of the daemon may consume, whatever the wall clock says. Each day that
/// passes puts one file past the 35-day line and one past the ten-year line, so a run may roll up
/// and delete as many files as whole days of the boot clock have passed since its first pass,
/// plus one; its first pass, when it finds the files of a pause, may take [`START_DAYS`] of each. A
/// wall clock that is wrong can therefore cost a day of history per day that really passed, not
/// ten years in a second. Per run: nothing is persisted.
#[derive(Debug, Default)]
pub(super) struct Budget {
    first: Option<Duration>,
    used: Room,
}

impl Budget {
    /// The run has made a pass at `boot`: the first one is where the days of the run are counted
    /// from, whether its clock was trusted or not.
    pub(super) fn begin(&mut self, boot: Duration) {
        self.first.get_or_insert(boot);
    }

    /// What the first pass of the run may consume.
    pub(super) fn start(&mut self, boot: Duration) -> Room {
        self.begin(boot);
        Room {
            rolled: START_DAYS,
            deleted: START_DAYS,
        }
    }

    /// What a pass at `boot` may consume: the days that have passed since the first pass, and one,
    /// less what the passes of the run consumed already, and never more than [`ROLL_CAP`] at once,
    /// so that a run that had nothing to delete for months cannot spend its banked days in one pass
    /// after a jump of the clock was confirmed.
    pub(super) fn roll(&mut self, boot: Duration) -> Room {
        self.begin(boot);
        let first = self.first.unwrap_or(boot);
        let days = boot.saturating_sub(first).as_secs() / DAY.as_secs();
        let allowed = days.saturating_add(1);
        Room {
            rolled: allowed.saturating_sub(self.used.rolled).min(ROLL_CAP),
            deleted: allowed.saturating_sub(self.used.deleted).min(ROLL_CAP),
        }
    }

    /// What a pass consumed.
    pub(super) fn spend(&mut self, used: Room) {
        self.used.rolled = self.used.rolled.saturating_add(used.rolled);
        self.used.deleted = self.used.deleted.saturating_add(used.deleted);
    }
}
