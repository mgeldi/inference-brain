//! The daemon this core started died: it is started again, a few times and no more (WIN-229).
//!
//! A daemon the shell owns that exits with a failure — killed, crashed — left the window on
//! "not answering" until the person pressed "Start again", while an engine that crashed is brought
//! back on its own. The poller now tells [`Revival`] of such an exit and asks it on every turn
//! whether to try a start: at once the first time, then no sooner than [`SPACING`] after the last
//! try, and at most [`ATTEMPTS`] times within [`WINDOW`]. A daemon that keeps dying is left down,
//! and the window's "Start again" stays the way back.
//!
//! What is never started again: a daemon this core did not start (an attached one is the owner's
//! business; the poller only reports an exit of an owned child), and a daemon that ended with
//! success — a shutdown someone asked for, from this window ("Stop the service"), the tray or a
//! terminal — which exits cleanly and is a stop, not a death. The start itself is the core's own
//! idle start, under its gate, so it cannot interleave with "Start again" or a restart, and it
//! starts nothing once a quit has begun. The daemon it starts parks the model that served last
//! (`daemon::start_first`), so the first request loads it again.

use std::time::{Duration, Instant};

/// How many starts the window of [`WINDOW`] may hold.
pub(crate) const ATTEMPTS: usize = 3;
/// The span the attempts are counted over.
pub(crate) const WINDOW: Duration = Duration::from_secs(5 * 60);
/// The least time between two attempts: a daemon that dies at its start is not started in a loop.
pub(crate) const SPACING: Duration = Duration::from_secs(5);

/// What the poller does on this turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    /// Nothing to start, or not yet.
    Wait,
    /// Start the daemon now; the attempt is counted.
    Try,
    /// The daemon died too often: it is left down, and the window says so once.
    GiveUp,
}

/// The starts of a daemon that died, counted over [`WINDOW`].
#[derive(Debug, Default)]
pub(crate) struct Revival {
    /// A death was seen and no start has brought a daemon back since.
    pending: bool,
    /// The attempts of the window, oldest first.
    attempts: Vec<Instant>,
}

impl Revival {
    /// An owned daemon exited with a failure.
    pub(crate) fn died(&mut self) {
        self.pending = true;
    }

    /// A start brought a daemon back (or one is held already): nothing is pending.
    pub(crate) fn done(&mut self) {
        self.pending = false;
    }

    /// Whether to start the daemon on this turn, at `now`.
    pub(crate) fn turn(&mut self, now: Instant) -> Turn {
        if !self.pending {
            return Turn::Wait;
        }
        self.attempts
            .retain(|at| now.saturating_duration_since(*at) < WINDOW);
        if self.attempts.len() >= ATTEMPTS {
            self.pending = false;
            return Turn::GiveUp;
        }
        if self
            .attempts
            .last()
            .is_some_and(|last| now.saturating_duration_since(*last) < SPACING)
        {
            return Turn::Wait;
        }
        self.attempts.push(now);
        Turn::Try
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing died: nothing is started.
    #[test]
    fn a_daemon_that_did_not_die_is_not_started() {
        let mut revival = Revival::default();
        assert_eq!(revival.turn(Instant::now()), Turn::Wait);
    }

    /// The first start is at once, the next ones are spaced, and the fourth death within the
    /// window is left down, said once.
    #[test]
    fn the_starts_are_spaced_and_bounded() {
        let start = Instant::now();
        let mut revival = Revival::default();
        revival.died();
        assert_eq!(revival.turn(start), Turn::Try, "at once");
        assert_eq!(revival.turn(start + Duration::from_secs(1)), Turn::Wait);
        assert_eq!(revival.turn(start + SPACING), Turn::Try);
        assert_eq!(revival.turn(start + SPACING * 2), Turn::Try);
        assert_eq!(revival.turn(start + SPACING * 3), Turn::GiveUp);
        assert_eq!(
            revival.turn(start + SPACING * 4),
            Turn::Wait,
            "given up once, not again"
        );
    }

    /// A start that brought the daemon back ends the pending death; a later death is counted in
    /// the same window, and the window forgets attempts older than it.
    #[test]
    fn a_start_that_worked_ends_it_and_old_attempts_are_forgotten() {
        let start = Instant::now();
        let mut revival = Revival::default();
        revival.died();
        assert_eq!(revival.turn(start), Turn::Try);
        revival.done();
        assert_eq!(revival.turn(start + SPACING), Turn::Wait);
        for minute in 1..=3 {
            revival.died();
            let at = start + Duration::from_secs(60 * minute);
            let turn = revival.turn(at);
            revival.done();
            assert_eq!(
                turn,
                if minute < 3 { Turn::Try } else { Turn::GiveUp },
                "minute {minute}"
            );
        }
        revival.died();
        assert_eq!(revival.turn(start + WINDOW * 2), Turn::Try, "a new window");
    }
}
