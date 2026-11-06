//! What each source makes of one interval, apart from the files they are read from.
use super::*;

fn meter(source: CpuSource) -> CpuMeter {
    CpuMeter::new(source)
}

fn rapl() -> CpuMeter {
    meter(CpuSource::Rapl {
        path: PathBuf::from("/unused"),
        max_range_uj: 1_000_000,
    })
}

fn hwmon() -> CpuMeter {
    meter(CpuSource::Hwmon {
        path: PathBuf::from("/unused"),
    })
}

#[test]
fn rapl_power_is_the_counters_step_over_the_interval_and_adds_its_energy() {
    let mut meter = rapl();
    let mut discontinuity = false;
    let power = meter.rapl_power(600_000, 1_000_000, Some((100_000, 2.0)), &mut discontinuity);
    assert_eq!(power, Some(0.25));
    assert_eq!(meter.energy_j, 0.5);
    assert!(!discontinuity);
}

#[test]
fn rapl_power_unwraps_a_counter_that_wrapped_at_its_range() {
    let mut meter = rapl();
    let mut discontinuity = false;
    // 900_000 up to the range of 1_000_000, then 50_000 more.
    let power = meter.rapl_power(50_000, 1_000_000, Some((900_000, 1.0)), &mut discontinuity);
    assert_eq!(power, Some(0.15));
    assert!(!discontinuity);
}

#[test]
fn rapl_power_without_an_interval_reports_nothing_and_flags_nothing() {
    let mut meter = rapl();
    let mut discontinuity = false;
    assert_eq!(
        meter.rapl_power(5, 1_000_000, None, &mut discontinuity),
        None
    );
    assert!(!discontinuity);
    assert_eq!(meter.energy_j, 0.0);
}

#[test]
fn rapl_power_that_no_package_could_draw_is_a_discontinuity_with_no_energy() {
    let mut meter = rapl();
    let mut discontinuity = false;
    // 5_000_000 µJ in a thousandth of a second is 5 kW.
    let power = meter.rapl_power(
        6_000_000,
        10_000_000,
        Some((1_000_000, 0.001)),
        &mut discontinuity,
    );
    assert_eq!(power, None);
    assert!(discontinuity);
    assert_eq!(meter.energy_j, 0.0);
}

#[test]
fn rapl_power_from_a_wrap_the_range_cannot_explain_is_a_discontinuity() {
    let mut meter = rapl();
    let mut discontinuity = false;
    // The counter went down and the range is smaller than the previous reading.
    let power = meter.rapl_power(5, 100, Some((200, 1.0)), &mut discontinuity);
    assert_eq!(power, None);
    assert!(discontinuity);
}

#[test]
fn hwmon_power_is_the_reading_and_its_energy_the_reading_times_the_interval() {
    let mut meter = hwmon();
    let mut discontinuity = false;
    let power = meter.hwmon_power(120_000_000, Some((0, 2.0)), &mut discontinuity);
    assert_eq!(power, Some(120.0));
    assert_eq!(meter.energy_j, 240.0);
    assert!(!discontinuity);
}

#[test]
fn hwmon_power_without_an_interval_has_a_power_and_no_energy_yet() {
    let mut meter = hwmon();
    let mut discontinuity = false;
    assert_eq!(
        meter.hwmon_power(80_000_000, None, &mut discontinuity),
        Some(80.0)
    );
    assert_eq!(meter.energy_j, 0.0);
}

#[test]
fn hwmon_power_above_what_a_package_draws_is_a_discontinuity_with_no_power() {
    let mut meter = hwmon();
    let mut discontinuity = false;
    assert_eq!(
        meter.hwmon_power(3_000_000_000, Some((0, 1.0)), &mut discontinuity),
        None
    );
    assert!(discontinuity);
    assert_eq!(meter.energy_j, 0.0);
}
