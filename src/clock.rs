//! The wall clock as Unix milliseconds: the crate's one Unix-millisecond clock, the one
//! conversion of a millisecond count to the `u64` the wire carries, and the one read of whole
//! Unix seconds. Also the one place that steps an [`Instant`] back in time, which the standard
//! library does by panicking when the monotonic clock is younger than the step.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A millisecond count as the status and the telemetry carry it: whole, and saturating where
/// a `u64` runs out.
pub(crate) fn saturating_ms(ms: u128) -> u64 {
    u64::try_from(ms).unwrap_or(u64::MAX)
}

/// Milliseconds since the Unix epoch. A clock set before the epoch reads 0 and a value that
/// does not fit in `u64` saturates, so callers never see an error for a clock they cannot fix.
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since_epoch| saturating_ms(since_epoch.as_millis()))
}

/// Whole seconds since the Unix epoch: the clock for a wall-clock fact the wire carries as an
/// integer, where a millisecond would name a precision the fact does not have. A clock set
/// before the epoch reads 0.
pub(crate) fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since_epoch| since_epoch.as_secs())
}

/// The instant `age` ago, for a deadline or a poll that should already be due. The monotonic
/// clock starts near boot, so a step back further than the clock has run has no such instant:
/// it reads as now, which only a machine whose monotonic clock has run for less than `age` can
/// see.
pub(crate) fn instant_ago(age: Duration) -> Instant {
    Instant::now().checked_sub(age).unwrap_or_else(Instant::now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_millis() -> u64 {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the test host clock is after the Unix epoch");
        u64::try_from(since_epoch.as_millis()).expect("milliseconds since the epoch fit in u64")
    }

    #[test]
    fn saturating_ms_keeps_what_fits_and_saturates_the_rest() {
        assert_eq!(saturating_ms(0), 0);
        assert_eq!(saturating_ms(1_500), 1_500);
        assert_eq!(saturating_ms(u128::from(u64::MAX)), u64::MAX);
        assert_eq!(saturating_ms(u128::from(u64::MAX) + 1), u64::MAX);
        assert_eq!(saturating_ms(u128::MAX), u64::MAX);
    }

    #[test]
    fn unix_ms_tracks_system_time() {
        let before = system_millis();
        let value = unix_ms();
        let after = system_millis();
        assert!(
            (before..=after).contains(&value),
            "unix_ms() = {value} is outside the system clock window {before}..={after}"
        );
    }

    #[test]
    fn unix_seconds_tracks_system_time() {
        let before = system_millis() / 1_000;
        let value = unix_seconds();
        let after = system_millis() / 1_000;
        assert!(
            (before..=after).contains(&value),
            "unix_seconds() = {value} is outside the system clock window {before}..={after}"
        );
    }

    #[test]
    fn unix_ms_is_monotonic_enough() {
        // The wall clock may be stepped; two reads in a row never differ by more than a
        // second backwards in a healthy test run.
        let first = unix_ms();
        let second = unix_ms();
        assert!(
            second.saturating_add(1_000) >= first,
            "second read {second} is far behind the first {first}"
        );
        assert!(
            first > 1_577_836_800_000,
            "unix_ms() is later than 2020-01-01"
        );
    }

    #[test]
    fn instant_ago_steps_back_and_never_panics_for_an_age_beyond_the_clock() {
        let ago = instant_ago(Duration::from_millis(40));
        assert!(ago.elapsed() >= Duration::from_millis(40));
        // An age no monotonic clock has run for: the instant is now, not a panic.
        let beyond = instant_ago(Duration::MAX);
        assert!(beyond.elapsed() < Duration::from_secs(5));
    }
}
