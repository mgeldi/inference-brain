//! The watch of the wall clock: what agrees, what jumps, what comes back, what is confirmed.

use super::watch::*;
use std::time::Duration;

const WALL: u64 = 1_800_000_000_000;
const HOUR: u64 = 3_600_000;

/// A sample `boot_s` seconds after `start` on the boot clock, on a wall clock that reads
/// `WALL + wall_ms`.
fn at(start: Duration, boot_s: u64, wall_ms: u64) -> (Duration, u64) {
    (start + Duration::from_secs(boot_s), WALL + wall_ms)
}

fn observe(watch: &mut ClockWatch, sample: (Duration, u64)) -> ClockState {
    watch.observe(sample.0, sample.1)
}

#[test]
fn a_clock_that_follows_the_monotonic_one_is_steady() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    for second in 0..120 {
        assert_eq!(
            observe(&mut watch, at(start, second, second * 1_000)),
            ClockState::Steady
        );
    }
}

#[test]
fn a_drift_under_ten_minutes_is_not_a_jump_and_more_is() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    assert_eq!(
        observe(&mut watch, at(start, 1, 1_000 + 600_000)),
        ClockState::Steady
    );
    // Measured against the last sample that agreed: ten minutes again.
    assert_eq!(
        observe(&mut watch, at(start, 2, 2_000 + 1_200_000)),
        ClockState::Steady
    );
    assert_eq!(
        observe(&mut watch, at(start, 3, 3_000 + 1_800_001)),
        ClockState::Jumped
    );
}

#[test]
fn a_step_forward_is_a_jump_and_stays_one_while_the_clock_stays_there() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    observe(&mut watch, at(start, 1, 1_000));
    let ten_years = 3_650 * 24 * HOUR;
    for second in 2..40 {
        assert_eq!(
            observe(&mut watch, at(start, second, second * 1_000 + ten_years)),
            ClockState::Jumped,
            "{second}"
        );
    }
}

#[test]
fn a_step_back_to_the_old_timeline_is_steady_again() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    assert_eq!(
        observe(&mut watch, at(start, 1, 1_000 + 40 * 24 * HOUR)),
        ClockState::Jumped
    );
    assert_eq!(
        observe(&mut watch, at(start, 2, 2_000 + 40 * 24 * HOUR)),
        ClockState::Jumped
    );
    // Back where the monotonic clock says it should be, a few seconds later.
    assert_eq!(observe(&mut watch, at(start, 5, 5_000)), ClockState::Steady);
    assert_eq!(observe(&mut watch, at(start, 6, 6_000)), ClockState::Steady);
}

#[test]
fn a_clock_that_stays_for_more_than_48_hours_of_monotonic_time_is_reanchored() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    let shift = 40 * 24 * HOUR;
    assert_eq!(
        observe(&mut watch, at(start, 1, 1_000 + shift)),
        ClockState::Jumped
    );
    // 48 hours later, to the second: still a jump; one second more: confirmed.
    let day = 24 * 3_600;
    assert_eq!(
        observe(
            &mut watch,
            at(start, 1 + 2 * day, (1 + 2 * day) * 1_000 + shift)
        ),
        ClockState::Jumped
    );
    assert_eq!(
        observe(
            &mut watch,
            at(start, 2 + 2 * day, (2 + 2 * day) * 1_000 + shift)
        ),
        ClockState::Reanchored
    );
    // And from then on the new time is the timeline.
    assert_eq!(
        observe(
            &mut watch,
            at(start, 3 + 2 * day, (3 + 2 * day) * 1_000 + shift)
        ),
        ClockState::Steady
    );
}

#[test]
fn a_suspend_is_not_a_jump_when_the_boot_clock_counts_it() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    // Eight hours asleep: the wall clock advanced, and so did the boot clock (a fake source that
    // counts the nap, as CLOCK_BOOTTIME does).
    let nap = 8 * 3_600;
    assert_eq!(
        observe(&mut watch, at(start, 1 + nap, 1_000 + 8 * HOUR)),
        ClockState::Steady
    );
    assert_eq!(
        observe(&mut watch, at(start, 2 + nap, 2_000 + 8 * HOUR)),
        ClockState::Steady
    );
    // A suspend of three days is no different.
    let long = 3 * 24 * 3_600;
    assert_eq!(
        observe(
            &mut watch,
            at(start, 3 + nap + long, 3_000 + 8 * HOUR + 72 * HOUR)
        ),
        ClockState::Steady
    );
}

#[test]
fn a_wall_step_with_no_boot_clock_advance_is_still_a_jump() {
    let start = Duration::from_secs(5_000);
    let mut watch = ClockWatch::default();
    observe(&mut watch, at(start, 0, 0));
    // The wall clock stepped eight hours; the boot clock ran one second.
    assert_eq!(
        observe(&mut watch, at(start, 1, 1_000 + 8 * HOUR)),
        ClockState::Jumped
    );
    // The same on a boot clock that stands still (a source that cannot count): the step is seen.
    let mut frozen = ClockWatch::default();
    observe(&mut frozen, at(start, 0, 0));
    assert_eq!(
        observe(&mut frozen, at(start, 0, 8 * HOUR)),
        ClockState::Jumped
    );
}
