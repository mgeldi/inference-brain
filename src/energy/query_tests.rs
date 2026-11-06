//! A history answer over synthetic rows: every step, the coarsening, the local calendar, the price
//! timeline, the nulls, the owners and the limits.

use super::buckets::Tier;
use super::buckets_tests::{DAY_MS, tick};
use super::calendar::{day_start_s, days_from_civil};
use super::query::*;
use super::store::DayFiles;
use super::tariff::{Applies, Currency, PricePerKwh, Tariff, TariffChange, apply};
use super::{EnergyError, Owner};
use crate::protocol::energy::{
    CpuSourceKind, EnergyHistoryDto, GpuSource, HistoryQuery, SourcesDto, Step,
};
use crate::testkit::TempDir;

const DAY: i64 = 20_758;
const HOUR_MS: u64 = 3_600_000;
const DAY_LEN_MS: u64 = 86_400_000;

fn model(key: &str) -> Owner {
    Owner::Model(key.into())
}

/// One tick per second ending in `[from_ms, to_ms)` (milliseconds after the midnight of the
/// tier's day), at the stated watts: `(to - from) / 1000` seconds, none of them in the bucket
/// after.
fn fill(tier: &mut Tier, range: (u64, u64), owner: &Owner, watts: (Option<f64>, Option<f64>)) {
    let (from_ms, to_ms) = range;
    let mut at = from_ms;
    while at < to_ms {
        let mut tick = tick(at, owner.clone(), watts.0, watts.1);
        tick.at_ms = tier.base_s() * 1_000 + at;
        tier.add(&tick);
        at += 1_000;
    }
}

fn day_tier(day: i64) -> Tier {
    Tier::new(u64::try_from(day_start_s(day)).unwrap(), 60)
}

fn snapshot(days: Vec<(i64, Tier)>, tariff: Option<Tariff>) -> Snapshot {
    Snapshot {
        fine: None,
        days,
        tariff,
        sources: SourcesDto {
            cpu: Some(CpuSourceKind::Hwmon),
            gpu: Some(GpuSource::Counter),
        },
    }
}

fn eur_tariff(amount: f64) -> Tariff {
    Tariff::flat("EUR".parse().unwrap(), PricePerKwh::new(amount).unwrap())
}

fn names(key: &str) -> Option<String> {
    (key == "example-27b").then(|| "Example 27B".to_owned())
}

fn ask_with(
    snapshot: &Snapshot,
    query: HistoryQuery,
    now_ms: u64,
    offset: &dyn Fn(i64) -> i64,
) -> Result<EnergyHistoryDto, EnergyError> {
    let env = Env {
        now_ms,
        offset,
        names: &names,
    };
    history(snapshot, None, query, &env).map(|answer| answer.dto)
}

fn ask(snapshot: &Snapshot, from_ms: u64, to_ms: u64, step: Step, now_ms: u64) -> EnergyHistoryDto {
    let query = HistoryQuery {
        from_ms,
        to_ms,
        step,
    };
    ask_with(snapshot, query, now_ms, &|_| 0).unwrap()
}

/// A day with `minutes` minutes of 50 W CPU and 100 W GPU under one model.
fn steady_day(minutes: u64) -> Snapshot {
    let mut tier = day_tier(DAY);
    fill(
        &mut tier,
        (0, minutes * 60_000),
        &model("example-27b"),
        (Some(50.0), Some(100.0)),
    );
    snapshot(vec![(DAY, tier)], None)
}

#[test]
fn a_range_is_served_in_buckets_of_the_step_with_the_totals_of_the_sums() {
    let snapshot = steady_day(180);
    let now = DAY_MS + 3 * HOUR_MS;
    let answer = ask(&snapshot, DAY_MS, DAY_MS + 3 * HOUR_MS, Step::Hour, now);
    assert_eq!(
        (answer.from_ms, answer.to_ms, answer.step),
        (DAY_MS, DAY_MS + 3 * HOUR_MS, Step::Hour)
    );
    assert_eq!(answer.now_ms, now);
    assert_eq!(answer.buckets.len(), 3);
    for (index, bucket) in answer.buckets.iter().enumerate() {
        let start = DAY_MS + u64::try_from(index).unwrap() * HOUR_MS;
        assert_eq!((bucket.start_ms, bucket.end_ms), (start, start + HOUR_MS));
        let figures = &bucket.figures;
        assert_eq!(
            (figures.cpu_wh, figures.gpu_wh, figures.total_wh),
            (Some(50.0), Some(100.0), Some(150.0))
        );
        assert_eq!(
            (figures.cpu_mean_w, figures.gpu_mean_w, figures.total_mean_w),
            (Some(50.0), Some(100.0), Some(150.0))
        );
        assert_eq!(
            (figures.cpu_peak_w, figures.gpu_peak_w, figures.total_peak_w),
            (Some(50.0), Some(100.0), Some(150.0))
        );
        assert_eq!(
            (figures.recorded_s, figures.cpu_s, figures.gpu_s),
            (3_600, 3_600, 3_600)
        );
        assert_eq!(figures.total_cost, None, "no price");
    }
    let totals = &answer.totals;
    assert_eq!(totals.figures.total_wh, Some(450.0));
    assert_eq!(totals.span_s, 10_800);
    assert_eq!(totals.figures.recorded_s, 10_800);
    assert_eq!(answer.sources.cpu, Some(CpuSourceKind::Hwmon));
}

#[test]
fn every_step_buckets_the_same_energy() {
    let snapshot = steady_day(180);
    let now = DAY_MS + 3 * HOUR_MS;
    for (step, width_ms, count) in [
        (Step::Minute, 60_000, 180),
        (Step::FiveMinutes, 300_000, 36),
        (Step::Hour, HOUR_MS, 3),
        (Step::Day, DAY_LEN_MS, 1),
        (Step::Month, 30 * DAY_LEN_MS, 1),
    ] {
        let answer = ask(&snapshot, DAY_MS, DAY_MS + 3 * HOUR_MS, step, now);
        assert_eq!(answer.step, step);
        assert_eq!(answer.buckets.len(), count, "{step}");
        assert_eq!(answer.totals.figures.total_wh, Some(450.0), "{step}");
        let widths: Vec<u64> = answer
            .buckets
            .iter()
            .map(|bucket| bucket.end_ms - bucket.start_ms)
            .collect();
        if width_ms < DAY_LEN_MS {
            assert!(
                widths.iter().all(|width| *width == width_ms),
                "{step}: {widths:?}"
            );
        }
        let summed: f64 = answer
            .buckets
            .iter()
            .filter_map(|bucket| bucket.figures.total_wh)
            .sum();
        assert!((summed - 450.0).abs() < 1e-6, "{step}");
    }
    // The day starts at midnight and the month at the first of November.
    let day = ask(
        &snapshot,
        DAY_MS + HOUR_MS,
        DAY_MS + 2 * HOUR_MS,
        Step::Day,
        now,
    );
    assert_eq!((day.from_ms, day.to_ms), (DAY_MS, DAY_MS + DAY_LEN_MS));
    let month = ask(
        &snapshot,
        DAY_MS + HOUR_MS,
        DAY_MS + 2 * HOUR_MS,
        Step::Month,
        now,
    );
    assert_eq!(month.from_ms, DAY_MS);
    assert_eq!(month.to_ms, DAY_MS + 30 * DAY_LEN_MS);
}

#[test]
fn fixed_steps_align_down_and_the_range_up_to_the_epoch() {
    let snapshot = steady_day(10);
    let answer = ask(
        &snapshot,
        DAY_MS + 61_000,
        DAY_MS + 119_000,
        Step::Minute,
        DAY_MS + HOUR_MS,
    );
    assert_eq!(
        (answer.from_ms, answer.to_ms),
        (DAY_MS + 60_000, DAY_MS + 120_000)
    );
    assert_eq!(answer.buckets.len(), 1);
    assert_eq!(answer.buckets[0].figures.recorded_s, 60);
}

#[test]
fn ten_second_steps_read_the_fine_tier() {
    let mut fine = Tier::new(0, 10);
    for second in 0..60u64 {
        fine.add(&tick(
            second * 1_000,
            model("example-27b"),
            Some(50.0),
            Some(100.0),
        ));
    }
    let snapshot = Snapshot {
        fine: Some(fine),
        days: Vec::new(),
        tariff: None,
        sources: SourcesDto::default(),
    };
    let now = DAY_MS + 70_000;
    let answer = ask(&snapshot, DAY_MS, DAY_MS + 60_000, Step::TenSeconds, now);
    assert_eq!(answer.step, Step::TenSeconds);
    assert_eq!(answer.buckets.len(), 6);
    assert!(
        answer
            .buckets
            .iter()
            .all(|bucket| bucket.figures.recorded_s == 10)
    );
    assert_eq!(answer.totals.figures.recorded_s, 60);
}

#[test]
fn a_step_finer_than_the_data_is_served_coarser_and_says_so() {
    let step = |from_ms, step, now_ms| {
        served_step(
            &HistoryQuery {
                from_ms,
                to_ms: from_ms + 1,
                step,
            },
            now_ms,
        )
    };
    let now = DAY_MS + 10 * DAY_LEN_MS;
    assert_eq!(
        step(now - 2 * HOUR_MS, Step::TenSeconds, now),
        Step::TenSeconds
    );
    assert_eq!(
        step(now - 2 * HOUR_MS - 1, Step::TenSeconds, now),
        Step::Minute
    );
    // Minutes exist for the UTC days from today minus 35.
    let first = DAY_MS + 10 * DAY_LEN_MS - 35 * DAY_LEN_MS;
    assert_eq!(step(first, Step::Minute, now), Step::Minute);
    assert_eq!(step(first, Step::FiveMinutes, now), Step::FiveMinutes);
    assert_eq!(step(first - 1, Step::Minute, now), Step::Hour);
    assert_eq!(step(first - 1, Step::FiveMinutes, now), Step::Hour);
    assert_eq!(
        step(first - 1, Step::TenSeconds, now),
        Step::Hour,
        "both rules apply in turn"
    );
    assert_eq!(step(0, Step::Day, now), Step::Day);

    // And the answer states the step it served.
    let snapshot = steady_day(10);
    let answer = ask(&snapshot, now - 3 * HOUR_MS, now, Step::TenSeconds, now);
    assert_eq!(answer.step, Step::Minute);
}

/// Local midnights at UTC+1 (so a local day is 23:00Z to 23:00Z).
#[test]
fn local_days_follow_the_offset_and_a_row_goes_to_the_day_it_began_in() {
    let mut tier = day_tier(DAY);
    // 22:59:00Z to 23:01:00Z at 80 W: the first minute is local Nov 1, the second local Nov 2.
    let from = 22 * HOUR_MS + 59 * 60_000;
    fill(
        &mut tier,
        (from, from + 120_000),
        &model("example-27b"),
        (None, Some(80.0)),
    );
    let snapshot = snapshot(vec![(DAY, tier)], None);
    let query = HistoryQuery {
        from_ms: DAY_MS,
        to_ms: DAY_MS + DAY_LEN_MS,
        step: Step::Day,
    };
    let answer = ask_with(&snapshot, query, DAY_MS + 3 * DAY_LEN_MS, &|_| 3_600).unwrap();
    // Local Nov 1 starts at 23:00Z on Oct 31; the range ends inside local Nov 2, which is whole.
    assert_eq!(answer.from_ms, DAY_MS - HOUR_MS);
    assert_eq!(answer.to_ms, DAY_MS + 2 * DAY_LEN_MS - HOUR_MS);
    let recorded: Vec<u64> = answer
        .buckets
        .iter()
        .map(|bucket| bucket.figures.recorded_s)
        .collect();
    assert_eq!(
        recorded,
        [60, 60],
        "the minute that began before 23:00Z is Nov 1's"
    );
    let edges: Vec<u64> = answer
        .buckets
        .iter()
        .map(|bucket| bucket.start_ms)
        .collect();
    assert_eq!(edges, [DAY_MS - HOUR_MS, DAY_MS + DAY_LEN_MS - HOUR_MS]);
}

fn shift(at: i64, before: i64, after: i64) -> impl Fn(i64) -> i64 {
    move |t| if t < at { before } else { after }
}

#[test]
fn a_day_the_clock_goes_forward_has_23_hours_and_23_hourly_buckets() {
    // Local midnight at UTC+1; at 00:00Z the clock goes to UTC+2.
    let offset = shift(i64::try_from(DAY_MS / 1_000).unwrap(), 3_600, 7_200);
    let snapshot = steady_day(0);
    let from = DAY_MS - HOUR_MS;
    let query = |step| HistoryQuery {
        from_ms: from,
        to_ms: from + 22 * HOUR_MS,
        step,
    };
    let day = ask_with(
        &snapshot,
        query(Step::Day),
        DAY_MS + 3 * DAY_LEN_MS,
        &offset,
    )
    .unwrap();
    assert_eq!(day.buckets.len(), 1);
    assert_eq!(
        day.buckets[0].end_ms - day.buckets[0].start_ms,
        23 * HOUR_MS
    );
    let hours = ask_with(
        &snapshot,
        query(Step::Hour),
        DAY_MS + 3 * DAY_LEN_MS,
        &offset,
    )
    .unwrap();
    assert_eq!(hours.buckets.len(), 22);
    let whole = HistoryQuery {
        from_ms: from,
        to_ms: from + 23 * HOUR_MS,
        step: Step::Hour,
    };
    let hours = ask_with(&snapshot, whole, DAY_MS + 3 * DAY_LEN_MS, &offset).unwrap();
    assert_eq!(hours.buckets.len(), 23);
}

#[test]
fn a_day_the_clock_goes_back_has_25_hours_and_25_hourly_buckets() {
    // Local midnight at UTC+2; at 00:00Z the clock goes back to UTC+1.
    let offset = shift(i64::try_from(DAY_MS / 1_000).unwrap(), 7_200, 3_600);
    let snapshot = steady_day(0);
    let from = DAY_MS - 2 * HOUR_MS;
    let query = |step| HistoryQuery {
        from_ms: from,
        to_ms: from + 25 * HOUR_MS,
        step,
    };
    let day = ask_with(
        &snapshot,
        query(Step::Day),
        DAY_MS + 3 * DAY_LEN_MS,
        &offset,
    )
    .unwrap();
    assert_eq!(day.buckets.len(), 1);
    assert_eq!(
        day.buckets[0].end_ms - day.buckets[0].start_ms,
        25 * HOUR_MS
    );
    let hours = ask_with(
        &snapshot,
        query(Step::Hour),
        DAY_MS + 3 * DAY_LEN_MS,
        &offset,
    )
    .unwrap();
    assert_eq!(hours.buckets.len(), 25);
    assert!(
        hours
            .buckets
            .iter()
            .all(|bucket| bucket.end_ms - bucket.start_ms == HOUR_MS)
    );
}

#[test]
fn month_buckets_across_a_year_follow_the_calendar() {
    // A day of 10 minutes in the middle of every month of 2025 (no files: one tier per day).
    let mut days = Vec::new();
    for month in 1..=12 {
        let day = days_from_civil(2025, month, 15);
        let mut tier = day_tier(day);
        fill(&mut tier, (0, 600_000), &Owner::None, (Some(60.0), None));
        days.push((day, tier));
    }
    let snapshot = snapshot(days, None);
    let from = u64::try_from(days_from_civil(2025, 1, 1)).unwrap() * DAY_LEN_MS;
    let to = u64::try_from(days_from_civil(2026, 1, 1)).unwrap() * DAY_LEN_MS;
    let query = HistoryQuery {
        from_ms: from,
        to_ms: to,
        step: Step::Month,
    };
    let answer = ask_with(&snapshot, query, to + DAY_LEN_MS, &|_| 0).unwrap();
    assert_eq!(answer.buckets.len(), 12);
    let lengths: Vec<u64> = answer
        .buckets
        .iter()
        .map(|bucket| (bucket.end_ms - bucket.start_ms) / DAY_LEN_MS)
        .collect();
    assert_eq!(lengths, [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]);
    assert!(
        answer
            .buckets
            .iter()
            .all(|bucket| bucket.figures.cpu_s == 600)
    );
    assert_eq!(answer.totals.figures.cpu_s, 7_200);
    assert_eq!((answer.from_ms, answer.to_ms), (from, to));
}

#[test]
fn a_price_change_in_the_middle_of_a_range_splits_the_cost_at_the_minute() {
    let mut tier = day_tier(DAY);
    // Two hours of 1 kW GPU only.
    fill(
        &mut tier,
        (0, 2 * HOUR_MS),
        &Owner::None,
        (None, Some(1_000.0)),
    );
    // 0.30 until minute 30 of the first hour, then 0.60 from there on.
    let change_ms = DAY_MS + 30 * 60_000;
    let (tariff, _) = apply(
        Some(eur_tariff(0.30)),
        &TariffChange::Set {
            per_kwh: PricePerKwh::new(0.60).unwrap(),
            currency: Currency::default(),
            applies: Applies::FromNow,
            if_absent: false,
        },
        change_ms,
    )
    .unwrap();
    let snapshot = snapshot(vec![(DAY, tier)], tariff);
    let answer = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + 2 * HOUR_MS,
        Step::Hour,
        DAY_MS + 2 * HOUR_MS,
    );
    // 1 kWh an hour: the first hour is half at 0.30 and half at 0.60.
    assert_eq!(answer.buckets[0].figures.gpu_cost, Some(0.45));
    assert_eq!(answer.buckets[1].figures.gpu_cost, Some(0.60));
    assert_eq!(answer.totals.figures.total_cost, Some(1.05));
    assert_eq!(answer.currency.as_deref(), Some("EUR"));
    let prices: Vec<(u64, f64)> = answer
        .prices
        .iter()
        .map(|step| (step.from_ms, step.per_kwh))
        .collect();
    assert_eq!(prices, [(0, 0.30), (change_ms, 0.60)]);

    // Minute rows split exactly at the minute of the change.
    let minutes = ask(
        &snapshot,
        DAY_MS + 29 * 60_000,
        DAY_MS + 31 * 60_000,
        Step::Minute,
        DAY_MS + 2 * HOUR_MS,
    );
    let costs: Vec<Option<f64>> = minutes
        .buckets
        .iter()
        .map(|bucket| bucket.figures.gpu_cost)
        .collect();
    assert_eq!(costs, [Some(0.005), Some(0.01)]);
    let prices: Vec<f64> = minutes.prices.iter().map(|step| step.per_kwh).collect();
    assert_eq!(prices, [0.30, 0.60]);
}

#[test]
fn without_a_tariff_every_cost_is_null() {
    let answer = ask(
        &steady_day(60),
        DAY_MS,
        DAY_MS + HOUR_MS,
        Step::Hour,
        DAY_MS + HOUR_MS,
    );
    assert_eq!((answer.currency, answer.prices.len()), (None, 0));
    let figures = &answer.totals.figures;
    assert_eq!(
        (figures.cpu_cost, figures.gpu_cost, figures.total_cost),
        (None, None, None)
    );
    assert_eq!(figures.total_wh, Some(150.0), "the energy is there");
    assert!(answer.owners.iter().all(|owner| owner.total_cost.is_none()));
}

#[test]
fn a_part_nobody_measured_is_null_and_the_total_is_the_other_part() {
    let mut tier = day_tier(DAY);
    fill(&mut tier, (0, HOUR_MS), &Owner::None, (None, Some(100.0)));
    let snapshot = snapshot(vec![(DAY, tier)], Some(eur_tariff(0.50)));
    let answer = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + HOUR_MS,
        Step::Hour,
        DAY_MS + HOUR_MS,
    );
    let figures = &answer.totals.figures;
    assert_eq!(
        (
            figures.cpu_wh,
            figures.cpu_cost,
            figures.cpu_mean_w,
            figures.cpu_peak_w
        ),
        (None, None, None, None)
    );
    assert_eq!(figures.cpu_s, 0);
    assert_eq!(figures.gpu_wh, Some(100.0));
    assert_eq!(figures.total_wh, figures.gpu_wh);
    assert_eq!(figures.total_cost, Some(0.05));
    assert_eq!(figures.total_mean_w, Some(100.0));
    assert_eq!(figures.total_peak_w, Some(100.0));
    assert_eq!(answer.owners[0].cpu_wh, None);
}

#[test]
fn the_total_peak_is_the_highest_sum_at_one_tick_where_both_were_measured() {
    let mut tier = day_tier(DAY);
    tier.add(&tick(1_000, Owner::None, Some(90.0), Some(100.0)));
    tier.add(&tick(2_000, Owner::None, Some(10.0), Some(300.0)));
    tier.add(&tick(3_000, Owner::None, Some(95.5), None));
    let snapshot = snapshot(vec![(DAY, tier)], None);
    let figures = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + 60_000,
        Step::Minute,
        DAY_MS + 60_000,
    )
    .totals
    .figures;
    assert_eq!(figures.cpu_peak_w, Some(95.5));
    assert_eq!(figures.gpu_peak_w, Some(300.0));
    assert_eq!(
        figures.total_peak_w,
        Some(310.0),
        "10 + 300, not 95.5 + 300"
    );
}

#[test]
fn a_range_with_nothing_in_it_has_buckets_of_nulls_and_no_recorded_time() {
    let answer = ask(
        &snapshot(Vec::new(), None),
        DAY_MS,
        DAY_MS + 3 * HOUR_MS,
        Step::Hour,
        DAY_MS + 3 * HOUR_MS,
    );
    assert_eq!(answer.buckets.len(), 3);
    for figures in answer
        .buckets
        .iter()
        .map(|bucket| &bucket.figures)
        .chain([&answer.totals.figures])
    {
        assert_eq!(figures.recorded_s, 0);
        assert_eq!(
            [
                figures.cpu_wh,
                figures.gpu_wh,
                figures.total_wh,
                figures.cpu_cost,
                figures.total_cost,
                figures.cpu_mean_w,
                figures.total_mean_w,
                figures.cpu_peak_w,
                figures.total_peak_w
            ],
            [None; 9]
        );
    }
    assert!(answer.owners.is_empty());
    assert_eq!(answer.totals.span_s, 3 * 3_600);
}

#[test]
fn the_part_of_a_range_that_has_not_happened_yet_is_left_out() {
    let snapshot = steady_day(120);
    let now = DAY_MS + HOUR_MS + 30 * 60_000;
    let answer = ask(&snapshot, DAY_MS, DAY_MS + 4 * HOUR_MS, Step::Hour, now);
    assert_eq!(
        answer.buckets.len(),
        2,
        "the hour that holds now is the last"
    );
    assert_eq!(answer.to_ms, DAY_MS + 4 * HOUR_MS);
    assert_eq!(answer.totals.span_s, 5_400);
    let later = ask(&snapshot, now + HOUR_MS, now + 2 * HOUR_MS, Step::Hour, now);
    assert!(later.buckets.is_empty());
    assert_eq!(later.totals.span_s, 0);
}

#[test]
fn owners_are_sorted_by_energy_named_and_a_gone_model_is_named_by_its_key() {
    let mut tier = day_tier(DAY);
    fill(
        &mut tier,
        (0, 600_000),
        &model("example-27b"),
        (Some(50.0), Some(300.0)),
    );
    fill(
        &mut tier,
        (600_000, 1_200_000),
        &model("retired-7b"),
        (Some(50.0), Some(100.0)),
    );
    fill(
        &mut tier,
        (1_200_000, 1_500_000),
        &Owner::Lent,
        (None, Some(200.0)),
    );
    fill(
        &mut tier,
        (1_500_000, 2_100_000),
        &Owner::None,
        (Some(20.0), Some(30.0)),
    );
    let snapshot = snapshot(vec![(DAY, tier)], Some(eur_tariff(0.30)));
    let answer = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + HOUR_MS,
        Step::Hour,
        DAY_MS + HOUR_MS,
    );
    let owners: Vec<(String, Option<&str>, Option<&str>)> = answer
        .owners
        .iter()
        .map(|owner| {
            (
                format!("{:?}", owner.kind),
                owner.model.as_deref(),
                owner.name.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        owners,
        [
            ("Model".to_owned(), Some("example-27b"), Some("Example 27B")),
            ("Model".to_owned(), Some("retired-7b"), Some("retired-7b")),
            ("Lent".to_owned(), None, None),
            ("None".to_owned(), None, None),
        ]
    );
    let first = &answer.owners[0];
    assert_eq!(
        (first.cpu_wh, first.gpu_wh, first.total_wh, first.recorded_s),
        (Some(8.3333), Some(50.0), Some(58.3333), 600)
    );
    assert_eq!(first.total_cost, Some(0.0175));
    let by_energy: Vec<f64> = answer
        .owners
        .iter()
        .filter_map(|owner| owner.total_wh)
        .collect();
    assert!(
        by_energy.windows(2).all(|pair| pair[0] >= pair[1]),
        "{by_energy:?}"
    );
}

#[test]
fn an_owner_that_recorded_nothing_in_the_range_is_left_out() {
    let mut tier = day_tier(DAY);
    fill(
        &mut tier,
        (0, 600_000),
        &model("example-27b"),
        (Some(50.0), Some(100.0)),
    );
    fill(
        &mut tier,
        (2 * HOUR_MS, 2 * HOUR_MS + 600_000),
        &model("other"),
        (Some(50.0), Some(100.0)),
    );
    let snapshot = snapshot(vec![(DAY, tier)], None);
    let answer = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + HOUR_MS,
        Step::Hour,
        DAY_MS + 3 * HOUR_MS,
    );
    assert_eq!(answer.owners.len(), 1);
    assert_eq!(answer.owners[0].model.as_deref(), Some("example-27b"));
}

#[test]
fn a_range_of_too_many_buckets_is_an_error() {
    let snapshot = steady_day(10);
    let now = DAY_MS + 40 * HOUR_MS;
    for (step, from, to) in [
        (Step::Minute, DAY_MS, DAY_MS + 2_001 * 60_000),
        (Step::Hour, DAY_MS, DAY_MS + 2_001 * HOUR_MS),
        (Step::Day, DAY_MS, DAY_MS + 2_001 * DAY_LEN_MS),
    ] {
        let query = HistoryQuery {
            from_ms: from,
            to_ms: to,
            step,
        };
        let error = ask_with(&snapshot, query, to + DAY_LEN_MS, &|_| 0).unwrap_err();
        assert!(
            matches!(error, EnergyError::TooManyBuckets { max: 2_000, .. }),
            "{step}: {error}"
        );
    }
    // 2 000 is allowed, and the future part does not count.
    let query = HistoryQuery {
        from_ms: DAY_MS,
        to_ms: DAY_MS + 2_000 * 60_000,
        step: Step::Minute,
    };
    assert_eq!(
        ask_with(&snapshot, query, now, &|_| 0)
            .unwrap()
            .buckets
            .len(),
        2_000
    );
    let query = HistoryQuery {
        from_ms: DAY_MS,
        to_ms: DAY_MS + 100 * DAY_LEN_MS,
        step: Step::Minute,
    };
    let near = DAY_MS + 60_000;
    assert_eq!(
        ask_with(&snapshot, query, near, &|_| 0)
            .unwrap()
            .buckets
            .len(),
        1
    );
}

#[test]
fn days_that_are_only_on_disk_are_read_from_their_files() {
    let dir = TempDir::new("energy-query");
    let files = DayFiles::under(dir.path());
    let yesterday = DAY - 1;
    let mut tier = day_tier(yesterday);
    fill(
        &mut tier,
        (0, 600_000),
        &model("example-27b"),
        (Some(50.0), Some(100.0)),
    );
    files.save_day(yesterday, &tier).unwrap();
    // A stale file of today: the snapshot's rows win.
    let mut stale = day_tier(DAY);
    fill(
        &mut stale,
        (0, 60_000),
        &Owner::None,
        (Some(1.0), Some(1.0)),
    );
    files.save_day(DAY, &stale).unwrap();
    let mut today = day_tier(DAY);
    fill(
        &mut today,
        (0, 1_200_000),
        &model("example-27b"),
        (Some(50.0), Some(100.0)),
    );
    let snapshot = snapshot(vec![(DAY, today)], None);

    let env = Env {
        now_ms: DAY_MS + HOUR_MS,
        offset: &|_| 0,
        names: &names,
    };
    let query = HistoryQuery {
        from_ms: DAY_MS - DAY_LEN_MS,
        to_ms: DAY_MS + HOUR_MS,
        step: Step::Day,
    };
    let answer = history(&snapshot, Some(&files), query, &env).unwrap().dto;
    assert_eq!(answer.buckets.len(), 2);
    assert_eq!(
        answer.buckets[0].figures.recorded_s, 600,
        "yesterday, from its file"
    );
    assert_eq!(
        answer.buckets[1].figures.recorded_s, 1_200,
        "today, from memory"
    );
}

#[test]
fn the_span_reaches_the_aligned_end_so_the_time_recorded_never_exceeds_it() {
    let snapshot = steady_day(120);
    let now = DAY_MS + 2 * HOUR_MS;
    // Half an hour asked for, an hour served: the bucket is the whole hour.
    let answer = ask(&snapshot, DAY_MS, DAY_MS + 30 * 60_000, Step::Hour, now);
    assert_eq!(answer.to_ms, DAY_MS + HOUR_MS);
    assert_eq!(answer.totals.figures.recorded_s, 3_600);
    assert_eq!(answer.totals.span_s, 3_600);
    // The hour that holds now is cut at now, which is where the recording stops.
    let live = ask(
        &snapshot,
        DAY_MS,
        DAY_MS + 2 * HOUR_MS,
        Step::Hour,
        DAY_MS + HOUR_MS + 30 * 60_000,
    );
    assert_eq!(live.totals.span_s, 5_400);
    assert!(
        live.totals.figures.recorded_s <= live.totals.span_s,
        "{live:?}"
    );
}
