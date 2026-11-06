//! The calendar the ledger needs: UTC day numbers and their file names, and the local-time
//! boundaries (hours, days, months) a history answer is bucketed by.
//!
//! The local zone is injected as an [`Offset`]: seconds east of UTC at a Unix second, so a test
//! states a fixed offset or a daylight-saving shift and production passes
//! `platform::local_offset`. Boundaries are found by walking local midnights and month starts,
//! never by adding 86 400 seconds, so a day of 23 or 25 hours has 23 or 25 hourly buckets.
//! Start at [`align_down`] and [`next_boundary`]. Pure; no clock is read.

/// The offset of the local time from UTC, in seconds, at a Unix second.
pub(crate) type Offset<'a> = &'a dyn Fn(i64) -> i64;

const DAY_S: i64 = 86_400;
const HOUR_S: i64 = 3_600;

/// A bucket width that follows the local wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Hour,
    Day,
    Month,
}

/// Proleptic Gregorian `(year, month 1..=12, day 1..=31)` of a day count since 1970-01-01.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    // The algorithm yields a day in 1..=31 and a month in 1..=12; the fallbacks are never read.
    let day = u32::try_from(day_of_year - (153 * shifted_month + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    })
    .unwrap_or(1);
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day count since 1970-01-01 of a proleptic Gregorian date.
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = i64::from((month + 9) % 12);
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// `2026-11-01`: the name of a UTC day.
pub(crate) fn day_name(day: i64) -> String {
    let (year, month, date) = civil_from_days(day);
    format!("{year:04}-{month:02}-{date:02}")
}

/// The UTC day a name like `2026-11-01` stands for; `None` for any other text.
pub(crate) fn parse_day_name(name: &str) -> Option<i64> {
    let mut parts = name.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let date: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let day = days_from_civil(year, month, date);
    (day_name(day) == name).then_some(day)
}

/// The UTC day a Unix millisecond stands in.
pub(crate) fn utc_day(ms: u64) -> i64 {
    crate::units::to_i64_saturating(ms / 86_400_000)
}

/// The Unix second a UTC day starts at.
pub(crate) fn day_start_s(day: i64) -> i64 {
    day.saturating_mul(DAY_S)
}

/// The first local instant of the unit `local` (seconds of local wall time) stands in.
fn floor_local(local: i64, unit: Unit) -> i64 {
    match unit {
        Unit::Hour => local.div_euclid(HOUR_S) * HOUR_S,
        Unit::Day => local.div_euclid(DAY_S) * DAY_S,
        Unit::Month => {
            let (year, month, _) = civil_from_days(local.div_euclid(DAY_S));
            days_from_civil(year, month, 1) * DAY_S
        }
    }
}

/// The first local instant of the unit after the one `local` stands in.
fn next_local(local: i64, unit: Unit) -> i64 {
    match unit {
        Unit::Hour => floor_local(local, unit) + HOUR_S,
        Unit::Day => floor_local(local, unit) + DAY_S,
        Unit::Month => {
            let (year, month, _) = civil_from_days(local.div_euclid(DAY_S));
            let (year, month) = if month == 12 {
                (year + 1, 1)
            } else {
                (year, month + 1)
            };
            days_from_civil(year, month, 1) * DAY_S
        }
    }
}

/// The Unix second at which the local wall clock reads `target`, given a first guess. A day or a
/// month starts at the local midnight, so the offset in force there decides; when the guess and
/// its refinement disagree (the midnight does not exist or happens twice) the guess stands.
fn settle(target: i64, guess: i64, offset: Offset<'_>) -> i64 {
    let refined = target.saturating_sub(offset(guess));
    if refined.saturating_add(offset(refined)) == target {
        refined
    } else {
        guess
    }
}

/// The start of the unit that holds Unix second `t`, in the local wall clock.
pub(crate) fn align_down(t: i64, unit: Unit, offset: Offset<'_>) -> i64 {
    let local = t.saturating_add(offset(t));
    let target = floor_local(local, unit);
    let guess = target.saturating_sub(offset(t));
    let start = match unit {
        Unit::Hour => guess,
        Unit::Day | Unit::Month => settle(target, guess, offset),
    };
    start.min(t)
}

/// The start of the unit after the one that holds Unix second `t`; always after `t`.
///
/// Hours are walked in the offset in force at `t`: a daylight-saving shift lands on an hour mark,
/// so the hour that ends at the shift is a boundary of its own (25 buckets on the day the clock
/// goes back, 23 on the day it goes forward). Days and months settle on the midnight the
/// offset at the midnight itself gives.
pub(crate) fn next_boundary(t: i64, unit: Unit, offset: Offset<'_>) -> i64 {
    let local = t.saturating_add(offset(t));
    let target = next_local(local, unit);
    let guess = target.saturating_sub(offset(t));
    let next = match unit {
        Unit::Hour => guess,
        Unit::Day | Unit::Month => settle(target, guess, offset),
    };
    next.max(t.saturating_add(1))
}
