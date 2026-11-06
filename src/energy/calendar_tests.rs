//! The calendar of the ledger: day names, local alignment, and the days of a daylight-saving shift.

use super::calendar::*;

/// 2026-11-01T00:00:00Z.
const NOV_1: i64 = 1_793_491_200;

fn fixed(seconds: i64) -> impl Fn(i64) -> i64 {
    move |_| seconds
}

#[test]
fn day_numbers_and_names_are_each_others_inverse() {
    for day in [-1, 0, 59, 60, 365, 11_000, 20_028, 30_000, 2_932_896] {
        let (year, month, date) = civil_from_days(day);
        assert_eq!(days_from_civil(year, month, date), day, "{day}");
        assert_eq!(parse_day_name(&day_name(day)), Some(day), "{day}");
    }
    assert_eq!(day_name(0), "1970-01-01");
    assert_eq!(day_name(NOV_1 / 86_400), "2026-11-01");
    assert_eq!(utc_day(NOV_1 as u64 * 1_000 + 86_399_999), NOV_1 / 86_400);
    assert_eq!(day_start_s(NOV_1 / 86_400), NOV_1);
}

#[test]
fn a_name_that_is_not_a_day_is_none() {
    for name in [
        "2026-13-01",
        "2026-02-30",
        "2026-1-01",
        "26-11-01",
        "2026-11-01.json",
        "2026-11",
        "",
        "2026-11-01-02",
    ] {
        assert_eq!(parse_day_name(name), None, "{name}");
    }
    assert!(parse_day_name("2024-02-29").is_some());
    assert_eq!(parse_day_name("2025-02-29"), None);
}

#[test]
fn local_days_start_at_the_local_midnight() {
    let offset = fixed(3_600);
    let noon = NOV_1 + 12 * 3_600;
    let start = align_down(noon, Unit::Day, &offset);
    assert_eq!(start, NOV_1 - 3_600);
    assert_eq!(
        next_boundary(start, Unit::Day, &offset),
        NOV_1 - 3_600 + 86_400
    );
    assert_eq!(align_down(start, Unit::Day, &offset), start);
}

#[test]
fn an_hour_in_a_half_hour_zone_starts_at_the_half_hour() {
    let offset = fixed(19_800);
    let start = align_down(NOV_1 + 3_600, Unit::Hour, &offset);
    assert_eq!(start, NOV_1 - 1_800 + 3_600);
    assert_eq!(next_boundary(start, Unit::Hour, &offset), start + 3_600);
}

#[test]
fn months_follow_the_calendar_and_leap_years() {
    let offset = fixed(0);
    let feb_2024 = days_from_civil(2024, 2, 10) * 86_400;
    let start = align_down(feb_2024, Unit::Month, &offset);
    assert_eq!(start, days_from_civil(2024, 2, 1) * 86_400);
    let next = next_boundary(start, Unit::Month, &offset);
    assert_eq!(next, days_from_civil(2024, 3, 1) * 86_400);
    assert_eq!((next - start) / 86_400, 29);
    let december = days_from_civil(2025, 12, 31) * 86_400;
    assert_eq!(
        next_boundary(december, Unit::Month, &offset),
        days_from_civil(2026, 1, 1) * 86_400
    );
}

/// A zone whose offset changes from `before` to `after` at Unix second `at`.
fn shift(at: i64, before: i64, after: i64) -> impl Fn(i64) -> i64 {
    move |t| if t < at { before } else { after }
}

#[test]
fn the_day_the_clock_goes_forward_has_23_hours() {
    // Local midnight at UTC+1; at 00:00 UTC (01:00 local) the clock jumps to 02:00 (UTC+2).
    let midnight = NOV_1 - 3_600;
    let offset = shift(NOV_1, 3_600, 7_200);
    let mut boundaries = vec![align_down(midnight + 5, Unit::Day, &offset)];
    assert_eq!(boundaries[0], midnight);
    boundaries.push(next_boundary(boundaries[0], Unit::Day, &offset));
    assert_eq!(boundaries[1] - boundaries[0], 23 * 3_600);

    let mut hours = 0;
    let mut t = midnight;
    while t < boundaries[1] {
        t = next_boundary(t, Unit::Hour, &offset);
        hours += 1;
    }
    assert_eq!((hours, t), (23, boundaries[1]));
}

#[test]
fn the_day_the_clock_goes_back_has_25_hours() {
    // Local midnight at UTC+2; at 00:00 UTC (02:00 local) the clock goes back to 01:00 (UTC+1).
    let midnight = NOV_1 - 7_200;
    let offset = shift(NOV_1, 7_200, 3_600);
    let end = next_boundary(midnight, Unit::Day, &offset);
    assert_eq!(end - midnight, 25 * 3_600);

    let mut hours = 0;
    let mut t = midnight;
    while t < end {
        t = next_boundary(t, Unit::Hour, &offset);
        hours += 1;
    }
    assert_eq!((hours, t), (25, end));
}

#[test]
fn a_boundary_is_always_after_the_instant_it_is_asked_from() {
    let offset = shift(NOV_1, 7_200, 3_600);
    for unit in [Unit::Hour, Unit::Day, Unit::Month] {
        let mut t = NOV_1 - 3 * 86_400;
        for _ in 0..200 {
            let next = next_boundary(t, unit, &offset);
            assert!(next > t, "{unit:?} at {t}");
            assert!(align_down(next, unit, &offset) <= next);
            t += 3_700;
        }
    }
}
