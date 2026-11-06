//! When the clock may drive retention: the allowances, the first pass of a daemon, and a clock that
//! stays where it is.

use super::trust::*;
use std::time::Duration;

const DAY: u64 = 86_400_000;
const HOUR: u64 = 3_600_000;

#[test]
fn with_no_data_at_all_the_clock_is_trusted() {
    let trust = Trust::found(None);
    assert!(trust.trusts(0));
    assert!(trust.trusts(u64::MAX));
}

#[test]
fn a_clock_is_trusted_up_to_48_hours_after_the_newest_tick() {
    let mut trust = Trust::found(None);
    trust.saw(1_000_000_000_000);
    assert!(trust.trusts(1_000_000_000_000));
    assert!(trust.trusts(1_000_000_000_000 + 48 * HOUR));
    assert!(!trust.trusts(1_000_000_000_000 + 48 * HOUR + 1));
    // A clock that went back is not ahead of anything.
    assert!(trust.trusts(0));
}

#[test]
fn before_its_first_tick_a_daemon_allows_14_days_after_the_files_it_found() {
    assert_eq!((AHEAD_MS, START_AHEAD_MS), (48 * HOUR, 14 * DAY));
    let trust = Trust::found(Some(1_000_000_000_000));
    assert!(trust.trusts(1_000_000_000_000 + 14 * DAY));
    assert!(!trust.trusts(1_000_000_000_000 + 14 * DAY + 1));
}

#[test]
fn after_its_first_tick_the_allowance_is_48_hours_from_the_newest() {
    let mut trust = Trust::found(Some(1_000_000_000_000));
    trust.saw(1_000_000_000_000 + 10 * DAY);
    assert!(trust.trusts(1_000_000_000_000 + 10 * DAY + 48 * HOUR));
    assert!(!trust.trusts(1_000_000_000_000 + 10 * DAY + 49 * HOUR));
}

#[test]
fn the_newest_only_moves_forward() {
    let mut trust = Trust::found(None);
    trust.saw(5_000 * HOUR);
    trust.saw(1_000 * HOUR);
    assert!(trust.trusts(5_000 * HOUR + 48 * HOUR));
}

#[test]
fn a_skipped_pass_is_told_once_with_how_far_ahead_the_clock_reads() {
    let mut trust = Trust::found(None);
    trust.saw(1_000 * HOUR);
    assert_eq!(trust.tell_once(1_000 * HOUR + 100 * HOUR), Some(100 * HOUR));
    assert_eq!(trust.tell_once(1_000 * HOUR + 200 * HOUR), None);
}

#[test]
fn a_reanchored_clock_is_the_newest_data() {
    let mut trust = Trust::found(None);
    trust.saw(1_000 * HOUR);
    assert!(!trust.trusts(1_000 * HOUR + 400 * HOUR));
    trust.reanchor(1_000 * HOUR + 400 * HOUR);
    assert!(trust.trusts(1_000 * HOUR + 400 * HOUR + 48 * HOUR));
}

#[test]
fn the_first_pass_of_a_run_may_consume_a_fortnight_of_each_kind() {
    let mut budget = Budget::default();
    let now = Duration::from_secs(1_000);
    assert_eq!(
        budget.start(now),
        Room {
            rolled: 14,
            deleted: 14
        }
    );
}

#[test]
fn a_run_may_consume_the_days_that_passed_since_its_first_pass_and_one() {
    let mut budget = Budget::default();
    let start = Duration::from_secs(1_000);
    // Without a start pass, the first roll sets the day count's origin.
    assert_eq!(
        budget.roll(start),
        Room {
            rolled: 1,
            deleted: 1
        }
    );
    budget.spend(Room {
        rolled: 1,
        deleted: 1,
    });
    assert_eq!(
        budget.roll(start + Duration::from_secs(3_600)),
        Room {
            rolled: 0,
            deleted: 0
        }
    );
    // Three whole days later: four in all, one spent, three left, but never more than two at once.
    let later = start + Duration::from_secs(3 * 86_400 + 5);
    assert_eq!(
        budget.roll(later),
        Room {
            rolled: 2,
            deleted: 2
        }
    );
    budget.spend(Room {
        rolled: 2,
        deleted: 0,
    });
    // Rolls left: one. Deletions: three left, two at once.
    assert_eq!(
        budget.roll(later),
        Room {
            rolled: 1,
            deleted: 2
        }
    );
}

#[test]
fn the_start_pass_does_not_count_against_the_days_of_the_run() {
    let mut budget = Budget::default();
    let start = Duration::from_secs(1_000);
    // The start pass has its own allowance and spends none of the run's.
    assert_eq!(
        budget.start(start),
        Room {
            rolled: 14,
            deleted: 14
        }
    );
    assert_eq!(
        budget.roll(start),
        Room {
            rolled: 1,
            deleted: 1
        }
    );
}

#[test]
fn a_run_that_banked_months_spends_at_most_two_days_in_one_pass() {
    let mut budget = Budget::default();
    let start = Duration::from_secs(1_000);
    budget.begin(start);
    // Ninety days with nothing to delete, then one pass: the bank holds ninety-one, the pass gets two.
    let later = start + Duration::from_secs(90 * 86_400 + 5);
    assert_eq!(
        budget.roll(later),
        Room {
            rolled: 2,
            deleted: 2
        }
    );
}
