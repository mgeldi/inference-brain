//! The rules of `Meter::tick`, one test each: what two samples make of an interval.

use super::Owner;
use super::meter::*;
use crate::host_power::CpuLifetime;
use crate::protocol::energy::GpuSource;
use std::time::{Duration, Instant};

/// A sample `at_s` seconds after `start`, on a wall clock that agrees with the monotonic one.
fn sample(start: Instant, at_s: f64) -> Sample {
    Sample {
        mono: start + Duration::from_secs_f64(at_s),
        wall_ms: 1_762_000_000_000 + crate::units::f64_to_u64_saturating(at_s * 1_000.0),
        cpu: None,
        gpu_counter_mj: None,
        gpu_power_w: None,
        owner: Owner::None,
    }
}

fn cpu(joules: f64, seconds: f64) -> Option<CpuLifetime> {
    Some(CpuLifetime {
        joules,
        seconds,
        power_w: None,
    })
}

#[test]
fn the_first_sample_has_no_tick() {
    let mut meter = Meter::default();
    assert_eq!(meter.tick(sample(Instant::now(), 0.0)), None);
}

#[test]
fn a_tick_is_the_interval_and_the_owner_of_the_new_sample() {
    let start = Instant::now();
    let mut meter = Meter::default();
    meter.tick(sample(start, 0.0));
    let mut now = sample(start, 1.0);
    now.owner = Owner::Model("example-27b".into());
    let tick = meter.tick(now.clone()).unwrap();
    assert_eq!(tick.at_ms, now.wall_ms);
    assert_eq!(tick.seconds, 1.0);
    assert_eq!(tick.owner, Owner::Model("example-27b".into()));
    assert_eq!((tick.cpu, tick.gpu, tick.gpu_source), (None, None, None));
}

#[test]
fn the_new_sample_is_the_previous_one_whatever_the_answer() {
    let start = Instant::now();
    let mut meter = Meter::default();
    meter.tick(sample(start, 0.0));
    // 6 s later: too long, no tick, but the sample is kept ...
    assert_eq!(meter.tick(sample(start, 6.0)), None);
    // ... so one second after it there is a tick again.
    assert!(meter.tick(sample(start, 7.0)).is_some());
}

#[test]
fn an_interval_that_is_zero_or_over_five_seconds_is_dropped() {
    let start = Instant::now();
    for (gap, kept) in [(0.0, false), (5.0, true), (5.001, false), (30.0, false)] {
        let mut meter = Meter::default();
        meter.tick(sample(start, 10.0));
        let mut now = sample(start, 10.0 + gap);
        // The wall clock follows, so only the length decides.
        now.wall_ms =
            sample(start, 10.0).wall_ms + crate::units::f64_to_u64_saturating(gap * 1_000.0);
        assert_eq!(meter.tick(now).is_some(), kept, "{gap}");
    }
}

#[test]
fn a_wall_clock_that_went_back_or_left_the_monotonic_one_drops_the_interval() {
    let start = Instant::now();
    let case = |wall_shift_ms: i64| {
        let mut meter = Meter::default();
        let before = sample(start, 0.0);
        meter.tick(before.clone());
        let mut now = sample(start, 1.0);
        now.wall_ms = before
            .wall_ms
            .checked_add_signed(1_000 + wall_shift_ms)
            .unwrap();
        meter.tick(now).is_some()
    };
    assert!(case(0));
    assert!(case(2_000), "2 s of disagreement still counts");
    assert!(!case(2_001), "a resume or a clock step");
    assert!(!case(-2_001));
    // Behind the previous sample: the wall clock went back.
    let mut meter = Meter::default();
    let before = sample(start, 0.0);
    meter.tick(before.clone());
    let mut back = sample(start, 1.0);
    back.wall_ms = before.wall_ms - 1;
    assert_eq!(meter.tick(back), None);
}

#[test]
fn the_cpu_part_is_the_difference_of_the_lifetime_totals() {
    let start = Instant::now();
    let mut meter = Meter::default();
    let mut before = sample(start, 0.0);
    before.cpu = cpu(100.0, 50.0);
    meter.tick(before);
    let mut now = sample(start, 1.0);
    now.cpu = cpu(160.0, 51.0);
    let part = meter.tick(now).unwrap().cpu.unwrap();
    assert_eq!((part.joules, part.seconds, part.watts), (60.0, 1.0, 60.0));
}

#[test]
fn the_cpu_part_needs_both_samples_a_positive_covered_time_and_a_plausible_power() {
    let start = Instant::now();
    let part = |before: Option<CpuLifetime>, now: Option<CpuLifetime>| {
        let mut meter = Meter::default();
        let mut first = sample(start, 0.0);
        first.cpu = before;
        meter.tick(first);
        let mut second = sample(start, 1.0);
        second.cpu = now;
        meter.tick(second).unwrap().cpu
    };
    assert!(part(None, cpu(10.0, 1.0)).is_none(), "no previous reading");
    assert!(part(cpu(0.0, 0.0), None).is_none(), "no new reading");
    assert!(
        part(cpu(10.0, 5.0), cpu(10.0, 5.0)).is_none(),
        "the meter covered no time"
    );
    assert!(
        part(cpu(10.0, 5.0), cpu(5.0, 6.0)).is_none(),
        "the energy went down"
    );
    assert!(
        part(cpu(0.0, 0.0), cpu(10.0, 1.6)).is_none(),
        "more time than the interval and half a second"
    );
    assert!(
        part(cpu(0.0, 0.0), cpu(2_001.0, 1.0)).is_none(),
        "more than 2 kW"
    );
    assert!(part(cpu(0.0, 0.0), cpu(f64::NAN, 1.0)).is_none());

    let edge = part(cpu(0.0, 0.0), cpu(2_000.0, 1.0)).unwrap();
    assert_eq!(edge.watts, 2_000.0);
    // The meter covered 1.4 s of a 1 s interval (the observer stalled): the time is the interval's.
    let long = part(cpu(0.0, 0.0), cpu(70.0, 1.4)).unwrap();
    assert_eq!((long.joules, long.seconds, long.watts), (70.0, 1.0, 50.0));
}

#[test]
fn the_gpu_counter_is_the_difference_of_the_two_counters() {
    let start = Instant::now();
    let mut meter = Meter::default();
    let mut before = sample(start, 0.0);
    before.gpu_counter_mj = Some(1_000_000);
    meter.tick(before);
    let mut now = sample(start, 2.0);
    now.gpu_counter_mj = Some(1_300_000);
    now.gpu_power_w = Some(1.0);
    let tick = meter.tick(now).unwrap();
    let part = tick.gpu.unwrap();
    assert_eq!((part.joules, part.seconds, part.watts), (300.0, 2.0, 150.0));
    assert_eq!(tick.gpu_source, Some(GpuSource::Counter));
}

#[test]
fn a_counter_that_went_down_or_implies_over_three_kilowatts_is_no_gpu_part() {
    let start = Instant::now();
    let tick = |before: Option<u64>, now: Option<u64>, power: Option<f64>| {
        let mut meter = Meter::default();
        let mut first = sample(start, 0.0);
        first.gpu_counter_mj = before;
        meter.tick(first);
        let mut second = sample(start, 1.0);
        second.gpu_counter_mj = now;
        second.gpu_power_w = power;
        meter.tick(second).unwrap()
    };
    assert!(
        tick(Some(9), Some(8), Some(100.0)).gpu.is_none(),
        "went down, no fallback"
    );
    assert!(
        tick(Some(0), Some(3_000_001), None).gpu.is_none(),
        "over 3 kW"
    );
    assert!(
        tick(Some(0), Some(3_000_000), None).gpu.is_some(),
        "3 kW itself is a board"
    );
    assert!(
        tick(None, Some(500), Some(100.0)).gpu.is_none(),
        "the counter just appeared"
    );
}

#[test]
fn without_a_counter_the_power_over_the_interval_is_the_energy() {
    let start = Instant::now();
    let mut meter = Meter::default();
    meter.tick(sample(start, 0.0));
    let mut now = sample(start, 2.0);
    now.gpu_power_w = Some(120.0);
    let tick = meter.tick(now).unwrap();
    let part = tick.gpu.unwrap();
    assert_eq!((part.joules, part.seconds, part.watts), (240.0, 2.0, 120.0));
    assert_eq!(tick.gpu_source, Some(GpuSource::Power));
}

#[test]
fn a_power_that_is_not_a_board_is_no_gpu_part() {
    let start = Instant::now();
    for power in [-1.0, 3_000.1, f64::NAN, f64::INFINITY] {
        let mut meter = Meter::default();
        meter.tick(sample(start, 0.0));
        let mut now = sample(start, 1.0);
        now.gpu_power_w = Some(power);
        let tick = meter.tick(now).unwrap();
        assert_eq!((tick.gpu, tick.gpu_source), (None, None), "{power}");
    }
    let mut meter = Meter::default();
    meter.tick(sample(start, 0.0));
    let mut now = sample(start, 1.0);
    now.gpu_power_w = Some(0.0);
    assert_eq!(meter.tick(now).unwrap().gpu.unwrap().joules, 0.0);
}
