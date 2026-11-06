//! The periods of the ENERGY overlay: what the CPU and the GPU used, and what it cost, over
//! a day, a week, a month. A period is a range of local time and a step; the zone's offset is
//! supplied by the caller, which the tests do with a fixed number.

use super::derive::{civil_from_days, days_from_civil};
use crate::protocol::energy::{HistoryQuery, Step};

/// The Unix second of one day.
const DAY_S: i64 = 86_400;

/// The periods the ENERGY overlay shows: today, the last week and month, and the calendar
/// months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnergyPeriod {
    Today,
    Days7,
    Days30,
    ThisMonth,
    LastMonth,
}

impl EnergyPeriod {
    /// The word the tab row prints.
    pub(crate) fn label(self) -> &'static str {
        match self {
            EnergyPeriod::Today => "today",
            EnergyPeriod::Days7 => "7 days",
            EnergyPeriod::Days30 => "30 days",
            EnergyPeriod::ThisMonth => "this month",
            EnergyPeriod::LastMonth => "last month",
        }
    }

    /// The next period, cycling.
    pub(crate) fn next(self) -> EnergyPeriod {
        match self {
            EnergyPeriod::Today => EnergyPeriod::Days7,
            EnergyPeriod::Days7 => EnergyPeriod::Days30,
            EnergyPeriod::Days30 => EnergyPeriod::ThisMonth,
            EnergyPeriod::ThisMonth => EnergyPeriod::LastMonth,
            EnergyPeriod::LastMonth => EnergyPeriod::Today,
        }
    }

    /// The previous period, cycling.
    pub(crate) fn prev(self) -> EnergyPeriod {
        match self {
            EnergyPeriod::Today => EnergyPeriod::LastMonth,
            EnergyPeriod::Days7 => EnergyPeriod::Today,
            EnergyPeriod::Days30 => EnergyPeriod::Days7,
            EnergyPeriod::ThisMonth => EnergyPeriod::Days30,
            EnergyPeriod::LastMonth => EnergyPeriod::ThisMonth,
        }
    }

    /// The query of the period at `now_ms`: the local boundaries of the period, `now` cut to
    /// the minute while the period is still open, so a minute of polling asks the same thing.
    pub(crate) fn query(self, now_ms: u64, offset_s: impl Fn(i64) -> i64) -> HistoryQuery {
        let now_ms = minute(now_ms);
        let query = match self {
            EnergyPeriod::Today => HistoryQuery {
                from_ms: local_day_start_ms(now_ms, &offset_s),
                to_ms: now_ms,
                step: Step::Hour,
            },
            EnergyPeriod::Days7 | EnergyPeriod::Days30 => {
                let days: u64 = if self == EnergyPeriod::Days7 { 7 } else { 30 };
                let from_ms = local_day_start_ms(
                    now_ms.saturating_sub((days - 1) * DAY_S as u64 * 1_000),
                    &offset_s,
                );
                HistoryQuery {
                    from_ms,
                    to_ms: now_ms,
                    step: Step::Day,
                }
            }
            EnergyPeriod::ThisMonth => month_query(now_ms, 0, &offset_s),
            EnergyPeriod::LastMonth => month_query(now_ms, -1, &offset_s),
        };
        non_empty_range(query)
    }
}

/// The end the daemon's answer carries: the query's end at a local boundary of its step
/// stands there, otherwise the next one stands — the daemon aligns the end up, and never
/// answers an open period with the end it was asked for. The helper is the daemon's own
/// alignment (`energy::query` reaches it through `energy::calendar`), so it cannot drift
/// from it.
#[cfg(test)]
pub(crate) fn aligned_end(query: &HistoryQuery, offset_s: impl Fn(i64) -> i64) -> u64 {
    use crate::energy::calendar::{self, Unit};
    if let Some(seconds) = query.step.fixed_seconds() {
        // The fixed steps align to the epoch, the way the daemon's buckets do.
        let width = seconds * 1_000;
        return query.to_ms.div_ceil(width) * width;
    }
    let unit = match query.step {
        Step::Hour => Unit::Hour,
        Step::Day => Unit::Day,
        Step::Month => Unit::Month,
        _ => return query.to_ms,
    };
    let to_s = i64::try_from(query.to_ms / 1_000).unwrap_or(i64::MAX);
    let millis = |s: i64| u64::try_from(s).unwrap_or(0) * 1_000;
    let last = calendar::align_down(to_s, unit, &offset_s);
    if millis(last) == query.to_ms {
        millis(last)
    } else {
        millis(calendar::next_boundary(last, unit, &offset_s))
    }
}

/// The Unix milliseconds of the first instant whose local time has reached `target_local_s`.
fn first_local(target_local_s: i64, offset_s: impl Fn(i64) -> i64) -> u64 {
    // The local second grows with the Unix second (a folded-back hour is a flat part, never
    // a step back), so the first instant is a bisection away.
    let mut lo = target_local_s - 2 * DAY_S;
    let mut hi = target_local_s + DAY_S;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if mid + offset_s(mid) >= target_local_s {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo.max(0).cast_unsigned() * 1_000
}

/// The query of the first minute of a local day or month is empty (`from == to`), and the
/// daemon's `from < to` rule answers it with a 400: the range takes one step ahead of the
/// start instead, so the period opens with one unmeasured bucket at most.
fn non_empty_range(query: HistoryQuery) -> HistoryQuery {
    if query.to_ms > query.from_ms {
        query
    } else {
        HistoryQuery {
            to_ms: query.from_ms + step_ms(query.step),
            ..query
        }
    }
}

/// The span of one step in milliseconds.
const fn step_ms(step: Step) -> u64 {
    match step {
        Step::TenSeconds => 10_000,
        Step::Minute => 60_000,
        Step::FiveMinutes => 300_000,
        Step::Hour => 3_600_000,
        Step::Day => 86_400_000,
        Step::Month => 30 * 86_400_000,
    }
}

/// The `now` the open periods query: cut to the minute.
fn minute(ms: u64) -> u64 {
    ms - ms % 60_000
}

/// The query of the calendar month `months_back` back from `now` (`0` is this one): the first
/// of the month at local midnight, this month to `now`, the last to the first of this one.
fn month_query(now_ms: u64, months_back: i64, offset_s: &impl Fn(i64) -> i64) -> HistoryQuery {
    let (year, month, _) = local_civil(now_ms, offset_s);
    let (from_year, from_month) = shift_month(year, month, months_back);
    let from_ms = local_midnight_ms(from_year, from_month, 1, offset_s);
    let to_ms = if months_back < 0 {
        local_midnight_ms(year, month, 1, offset_s)
    } else {
        now_ms
    };
    HistoryQuery {
        from_ms,
        to_ms,
        step: Step::Day,
    }
}

/// The month `months_back` back, as a `(year, month 1..=12)` pair.
fn shift_month(year: i64, month: u32, months_back: i64) -> (i64, u32) {
    let zero = year * 12 + i64::from(month) - 1 + months_back;
    let month = u32::try_from(zero.rem_euclid(12)).map_or(1, |month| month + 1);
    (zero.div_euclid(12), month)
}

/// The Unix milliseconds of the local midnight that starts the local date of `ms`.
fn local_day_start_ms(ms: u64, offset_s: &impl Fn(i64) -> i64) -> u64 {
    let (year, month, day) = local_civil(ms, offset_s);
    local_midnight_ms(year, month, day, offset_s)
}

/// The `(year, month 1..=12, day 1..=31)` of the local date of `ms`.
fn local_civil(ms: u64, offset_s: &impl Fn(i64) -> i64) -> (i64, u32, u32) {
    let unix_s = i64::try_from(ms / 1_000).unwrap_or(0);
    let local_day = (unix_s + offset_s(unix_s)).div_euclid(DAY_S);
    civil_from_days(local_day)
}

/// The Unix milliseconds of the local midnight of the date: the first instant whose local
/// time is on that day.
fn local_midnight_ms(year: i64, month: u32, day: u32, offset_s: &impl Fn(i64) -> i64) -> u64 {
    let target = days_from_civil(year, month, day) * DAY_S;
    first_local(target, offset_s)
}
