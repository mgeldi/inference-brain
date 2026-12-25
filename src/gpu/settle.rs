//! The release wait of a stopped model whose holding the board does not report.
//!
//! `nvidia-smi` under the Windows display driver model (WDDM) names a process that uses the card
//! and lists no memory for it, so a stop has no figure of what the model held and the release
//! gate of `wait_for_memory_return` has nothing to wait for. That is a fact of the platform, not a
//! failure: the card's own free memory is still read, and it is what this wait watches. While it
//! rises the memory is coming back; once it has been still for `quiet` (a model that held nothing
//! on the card, a llama.cpp run on the CPU, is still from the start) the start goes ahead. Where the
//! daemon measured what the model took while it loaded (`gpu::model_share`), the wait ends as soon as
//! that much is back and one more reading shows no rise: the quiet time is for the case in which
//! nobody knows how much is still to come. The measured figure only ever ends the wait early, so one
//! that is too large costs nothing over the wait without it. The wait
//! is bounded by `deadline`, which is the blind wait it replaces, so it is never longer than that.
//!
//! Start at [`wait_for_memory_settle`]. Pure over the sampler, the sleep and the clock it is
//! handed; every platform.

use super::GpuRelease;
use crate::platform::host::GpuError;
use crate::units::Mib;
use std::time::Duration;

/// A rise of the card's free memory smaller than this is the desktop's jitter, not a release.
const RISE_MIB: u64 = 64;

/// What a settle wait waits for: free memory still for `quiet`, read every `poll`, at most
/// `deadline` in all.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SettleWait {
    pub(crate) quiet: Duration,
    pub(crate) poll: Duration,
    pub(crate) deadline: Duration,
    /// The free memory at which the model's measured share is back, when it was measured.
    pub(crate) enough: Option<Mib>,
}

/// Block until the card's free memory has stopped rising for `quiet`, or `deadline` elapses:
/// `Returned` with the wait when it settled, `TimedOut` at the bound, `Unavailable` when the card
/// cannot be read (the caller then holds its blind wait, as before).
pub(crate) fn wait_for_memory_settle(
    wait: SettleWait,
    mut sample_free: impl FnMut() -> Result<Mib, GpuError>,
    mut sleep: impl FnMut(Duration),
    mut now: impl FnMut() -> Duration,
) -> GpuRelease {
    let started = now();
    let Ok(mut best) = sample_free().map(Mib::get) else {
        return GpuRelease::Unavailable;
    };
    let mut still_since = started;
    loop {
        let at = now();
        if at.saturating_sub(still_since) >= wait.quiet {
            return GpuRelease::Returned(at.saturating_sub(started));
        }
        if at.saturating_sub(started) >= wait.deadline {
            return GpuRelease::TimedOut(at.saturating_sub(started));
        }
        sleep(wait.poll);
        match sample_free().map(Mib::get) {
            Err(_) => return GpuRelease::Unavailable,
            Ok(free) if free > best.saturating_add(RISE_MIB) => {
                best = free;
                still_since = now();
            }
            Ok(_) if wait.enough.is_some_and(|enough| best >= enough.get()) => {
                return GpuRelease::Returned(now().saturating_sub(started));
            }
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const WAIT: SettleWait = SettleWait {
        quiet: Duration::from_millis(1500),
        poll: Duration::from_millis(100),
        deadline: Duration::from_secs(5),
        enough: None,
    };

    fn settle(frees: &[u64]) -> GpuRelease {
        settle_with(WAIT, frees)
    }

    /// Runs the wait over `frees`, one per poll (the last repeats), on a clock the sleep moves.
    fn settle_with(wait: SettleWait, frees: &[u64]) -> GpuRelease {
        let clock = Cell::new(Duration::ZERO);
        let read = Cell::new(0_usize);
        wait_for_memory_settle(
            wait,
            || {
                let at = read.get().min(frees.len() - 1);
                read.set(read.get() + 1);
                Ok(Mib::from(frees[at]))
            },
            |pause| clock.set(clock.get() + pause),
            || clock.get(),
        )
    }

    /// A model that held nothing on the card (a CPU run) settles after the quiet time, well
    /// inside the blind wait it replaces.
    #[test]
    fn a_card_that_does_not_move_settles_after_the_quiet_time() {
        assert_eq!(
            settle(&[20_000]),
            GpuRelease::Returned(Duration::from_millis(1500))
        );
    }

    /// Memory that comes back is waited for: the quiet time counts from the last rise, and the
    /// desktop's jitter is no rise.
    #[test]
    fn a_rising_card_is_waited_for_until_it_is_still() {
        let frees = [20_000, 20_010, 22_000, 25_000, 25_020, 25_000];
        assert_eq!(
            settle(&frees),
            GpuRelease::Returned(Duration::from_millis(300 + 1500))
        );
    }

    /// The measured share ends the wait once it is back and the card is still, not on the way up; a
    /// share that never comes back leaves the quiet time as it was.
    #[test]
    fn a_measured_share_that_is_back_ends_the_wait() {
        let measured = |enough| SettleWait {
            enough: Some(Mib::from(enough)),
            ..WAIT
        };
        let frees = [2_000, 9_000, 21_000, 24_000, 24_010];
        assert_eq!(
            settle_with(measured(20_000), &frees),
            GpuRelease::Returned(Duration::from_millis(400))
        );
        assert_eq!(
            settle_with(measured(30_000), &frees),
            GpuRelease::Returned(Duration::from_millis(300 + 1500))
        );
    }

    /// The wait is never longer than its bound, and an unreadable card is the caller's blind wait.
    #[test]
    fn the_wait_is_bounded_and_an_unreadable_card_is_unavailable() {
        let climbing: Vec<u64> = (0..100).map(|step| 1_000 + step * 1_000).collect();
        assert_eq!(
            settle(&climbing),
            GpuRelease::TimedOut(Duration::from_secs(5))
        );
        let unread = wait_for_memory_settle(
            WAIT,
            || Err(GpuError::Failed("no card".into())),
            |_| {},
            || Duration::ZERO,
        );
        assert_eq!(unread, GpuRelease::Unavailable);
    }
}
