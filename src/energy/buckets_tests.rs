//! The rows and tiers: where a tick lands, the clamps, the cap on owners, and compaction.

use super::Owner;
use super::buckets::*;
use super::meter::{Part, Tick};
use crate::protocol::energy::GpuSource;

/// 2026-11-01T00:00:00Z in Unix milliseconds.
pub(super) const DAY_MS: u64 = 1_793_491_200_000;

pub(super) fn part(watts: f64, seconds: f64) -> Part {
    Part {
        joules: watts * seconds,
        seconds,
        watts,
    }
}

/// A tick of one second that ended `at_ms` after midnight UTC of 2026-11-01.
pub(super) fn tick(at_ms: u64, owner: Owner, cpu_w: Option<f64>, gpu_w: Option<f64>) -> Tick {
    Tick {
        at_ms: DAY_MS + at_ms,
        seconds: 1.0,
        cpu: cpu_w.map(|watts| part(watts, 1.0)),
        gpu: gpu_w.map(|watts| part(watts, 1.0)),
        gpu_source: gpu_w.map(|_| GpuSource::Counter),
        owner,
    }
}

fn model(key: &str) -> Owner {
    Owner::Model(key.into())
}

fn day() -> Tier {
    Tier::new(DAY_MS / 1_000, 60)
}

#[test]
fn a_tick_lands_in_the_row_of_its_end_time_and_owner() {
    let mut tier = day();
    tier.add(&tick(61_000, model("a"), Some(50.0), Some(200.0)));
    tier.add(&tick(62_000, model("a"), Some(60.0), Some(250.0)));
    let [row] = tier.rows() else {
        panic!("one row: {:?}", tier.rows());
    };
    assert_eq!(row.start_s, 60);
    assert_eq!(tier.owner_of(row), Some(&model("a")));
    assert_eq!((row.cpu_mj, row.gpu_mj), (110_000, 450_000));
    assert_eq!(
        (row.recorded_ms, row.cpu_ms, row.gpu_ms),
        (2_000, 2_000, 2_000)
    );
    assert_eq!(
        (row.cpu_peak_dw, row.gpu_peak_dw, row.total_peak_dw),
        (600, 2_500, 3_100)
    );
    assert_eq!(tier.start_ms(row), DAY_MS + 60_000);
}

#[test]
fn a_part_that_was_not_measured_adds_no_time_and_the_total_peak_is_the_one_part() {
    let mut tier = day();
    tier.add(&tick(1_000, Owner::None, None, Some(120.0)));
    tier.add(&tick(2_000, Owner::None, Some(30.0), None));
    let row = tier.rows()[0];
    assert_eq!(
        (row.recorded_ms, row.cpu_ms, row.gpu_ms),
        (2_000, 1_000, 1_000)
    );
    assert_eq!((row.cpu_mj, row.gpu_mj), (30_000, 120_000));
    assert_eq!(
        row.total_peak_dw, 1_200,
        "the one part's peak, not a sum with a missing one"
    );
}

#[test]
fn the_owners_of_one_minute_get_a_row_each_and_a_fifth_folds_into_the_last() {
    let mut tier = day();
    for (index, owner) in [model("a"), model("b"), Owner::Lent, Owner::None]
        .into_iter()
        .enumerate()
    {
        tier.add(&tick(
            1_000 * (index as u64 + 1),
            owner,
            Some(10.0),
            Some(10.0),
        ));
    }
    assert_eq!(tier.rows().len(), 4);
    tier.add(&tick(9_000, model("fifth"), Some(10.0), Some(10.0)));
    assert_eq!(
        tier.rows().len(),
        4,
        "the fifth owner has no row of its own"
    );
    let last = *tier.rows().last().unwrap();
    assert_eq!(
        tier.owner_of(&last),
        Some(&Owner::None),
        "the last row's owner stays"
    );
    assert_eq!(last.recorded_ms, 2_000, "and it gained the fifth's time");
    // The next minute starts again with four free rows.
    tier.add(&tick(61_000, model("fifth"), Some(10.0), Some(10.0)));
    assert_eq!(tier.rows().len(), 5);
}

#[test]
fn a_row_never_holds_more_time_than_its_bucket_nor_a_part_more_than_was_recorded() {
    let mut tier = Tier::new(DAY_MS / 1_000, 10);
    for second in 1..=12 {
        tier.add(&tick(second * 100, Owner::None, Some(10.0), Some(10.0)));
    }
    let row = tier.rows()[0];
    assert_eq!(row.recorded_ms, 10_000, "the bucket is 10 s wide");
    assert!(row.cpu_ms <= row.recorded_ms && row.gpu_ms <= row.recorded_ms);

    let mut minute = day();
    let mut long = tick(1_000, Owner::None, Some(1.0), Some(1.0));
    long.seconds = 5.0;
    long.cpu = Some(part(1.0, 5.0));
    for _ in 0..13 {
        minute.add(&long);
    }
    assert_eq!(minute.rows()[0].recorded_ms, 60_000);
    assert_eq!(minute.rows()[0].cpu_ms, 60_000);
}

#[test]
fn rows_stay_sorted_when_a_tick_arrives_for_an_earlier_bucket() {
    let mut tier = day();
    tier.add(&tick(121_000, Owner::None, Some(1.0), None));
    tier.add(&tick(1_000, Owner::None, Some(1.0), None));
    tier.add(&tick(61_000, Owner::None, Some(1.0), None));
    tier.add(&tick(62_000, Owner::Lent, Some(1.0), None));
    let starts: Vec<u32> = tier.rows().iter().map(|row| row.start_s).collect();
    assert_eq!(starts, [0, 60, 60, 120]);
}

#[test]
fn the_fine_tier_keeps_absolute_seconds_and_drops_what_is_older_than_the_cutoff() {
    let mut fine = Tier::new(0, 10);
    for minute in 0..4u64 {
        fine.add(&tick(
            minute * 60_000 + 5_000,
            model(&format!("m{minute}")),
            Some(1.0),
            Some(1.0),
        ));
    }
    assert_eq!(fine.rows().len(), 4);
    let first = fine.rows()[0];
    assert_eq!(fine.start_ms(&first), DAY_MS);
    // Drop everything before the third minute.
    fine.drop_before(DAY_MS / 1_000 + 120);
    assert_eq!(fine.rows().len(), 2);
    assert_eq!(
        fine.owners(),
        [model("m2"), model("m3")],
        "owners nothing names are gone"
    );
    let rows: Vec<_> = fine
        .rows()
        .iter()
        .map(|row| fine.owner_of(row).unwrap().clone())
        .collect();
    assert_eq!(rows, [model("m2"), model("m3")]);
}

#[test]
fn compaction_sums_the_minutes_of_an_hour_and_keeps_the_energy_and_the_time() {
    let mut tier = day();
    for minute in 0..150u64 {
        let owner = if minute % 3 == 0 {
            model("a")
        } else {
            Owner::None
        };
        tier.add(&tick(
            minute * 60_000 + 1_000,
            owner,
            Some(10.0 + minute as f64),
            Some(100.0),
        ));
    }
    let hours = tier.compacted();
    assert_eq!(hours.resolution_s(), 3_600);
    assert_eq!(hours.owners(), tier.owners());
    assert_eq!(hours.rows().len(), 6, "three hours, two owners each");
    let total = |tier: &Tier| {
        tier.rows().iter().fold([0u64; 5], |mut sum, row| {
            sum[0] += row.cpu_mj;
            sum[1] += row.gpu_mj;
            sum[2] += u64::from(row.recorded_ms);
            sum[3] += u64::from(row.cpu_ms);
            sum[4] += u64::from(row.gpu_ms);
            sum
        })
    };
    assert_eq!(total(&hours), total(&tier), "the sums do not change");
    let peak = hours.rows().iter().map(|row| row.cpu_peak_dw).max();
    assert_eq!(peak, Some(1_590), "the peaks are kept: 10 + 149 W");
    assert!(hours.rows().iter().all(|row| row.start_s % 3_600 == 0));
    assert_eq!(hours.compacted(), hours, "an hour tier compacts to itself");
}
