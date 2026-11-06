//! The lifetime totals of the meter: the energy and the time the energy ledger differences. They
//! grow exactly where `energy_j` grows and no reset takes them back.

use super::*;
use crate::testkit::TempDir;

fn set(path: &Path, value: u64) {
    fs::write(path, format!("{value}\n")).unwrap();
}

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

/// A hwmon meter over a file in `dir`, and the file.
fn hwmon(dir: &TempDir) -> (CpuMeter, PathBuf) {
    let input = dir.write("power1_input", "50000000\n");
    (
        CpuMeter::new(CpuSource::Hwmon {
            path: input.clone(),
        }),
        input,
    )
}

/// A RAPL meter over a counter in `dir` that wraps at `range` µJ, and the file.
fn rapl(dir: &TempDir, range: u64) -> (CpuMeter, PathBuf) {
    let counter = dir.write("energy_uj", "0\n");
    let meter = CpuMeter::new(CpuSource::Rapl {
        path: counter.clone(),
        max_range_uj: range,
    });
    (meter, counter)
}

fn lifetime(meter: &mut CpuMeter, now: Instant) -> Option<(f64, f64)> {
    meter
        .sample(now)
        .map(|reading| (reading.lifetime_j, reading.lifetime_s))
}

#[test]
fn the_lifetime_totals_survive_a_reset_and_the_energy_since_reset_does_not() {
    let dir = TempDir::new("lifetime");
    let (mut meter, input) = hwmon(&dir);
    let start = Instant::now();
    assert_eq!(lifetime(&mut meter, start), Some((0.0, 0.0)));
    assert_eq!(lifetime(&mut meter, after(start, 1_000)), Some((50.0, 1.0)));

    meter.reset();
    set(&input, 70_000_000);
    // The first reading after a reset is a baseline again: nothing is counted for it.
    let baseline = meter.sample(after(start, 2_000)).unwrap();
    assert_eq!((baseline.energy_j, baseline.lifetime_j), (0.0, 50.0));
    let next = meter.sample(after(start, 3_000)).unwrap();
    assert_eq!((next.energy_j, next.lifetime_j), (70.0, 120.0));
    assert_eq!(next.lifetime_s, 2.0);
    assert_eq!(
        next.lifetime(),
        CpuLifetime {
            joules: 120.0,
            seconds: 2.0,
            power_w: Some(70.0)
        }
    );
}

#[test]
fn a_gap_over_the_longest_interval_counts_neither_energy_nor_time() {
    let dir = TempDir::new("lifetime");
    let (mut meter, _input) = hwmon(&dir);
    let start = Instant::now();
    meter.sample(start);
    assert_eq!(
        lifetime(&mut meter, after(start, 5_000)),
        Some((250.0, 5.0))
    );
    // 5 001 ms is a gap: the reading is a new baseline.
    assert_eq!(
        lifetime(&mut meter, after(start, 10_001)),
        Some((250.0, 5.0))
    );
    assert_eq!(
        lifetime(&mut meter, after(start, 11_001)),
        Some((300.0, 6.0))
    );

    let (mut meter, counter) = rapl(&dir, 1_000_000_000);
    set(&counter, 1_000_000);
    meter.sample(start);
    set(&counter, 900_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 5_001)), Some((0.0, 0.0)));
}

#[test]
fn an_interval_no_package_could_draw_counts_neither_energy_nor_time() {
    let dir = TempDir::new("lifetime");
    let (mut meter, input) = hwmon(&dir);
    let start = Instant::now();
    meter.sample(start);
    set(&input, 100_000_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 250)), Some((0.0, 0.0)));
    set(&input, 50_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 500)), Some((12.5, 0.25)));

    let (mut meter, counter) = rapl(&dir, 262_143_328_850);
    set(&counter, 5_000_000_000);
    meter.sample(start);
    // Read as a wrap this is 257 kJ in 250 ms: a restart, not energy.
    set(&counter, 1_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 250)), Some((0.0, 0.0)));
}

#[test]
fn an_unreadable_read_counts_neither_energy_nor_time() {
    let dir = TempDir::new("lifetime");
    for rapl_source in [false, true] {
        let (mut meter, path) = if rapl_source {
            rapl(&dir, 1_000_000_000)
        } else {
            hwmon(&dir)
        };
        let start = Instant::now();
        set(&path, 50_000_000);
        meter.sample(start);
        set(&path, 60_000_000);
        let before = lifetime(&mut meter, after(start, 1_000)).unwrap();
        fs::write(&path, "not a reading\n").unwrap();
        assert_eq!(meter.sample(after(start, 2_000)), None);
        set(&path, 70_000_000);
        // The first read after the failure is a baseline: no interval is bridged.
        assert_eq!(lifetime(&mut meter, after(start, 3_000)), Some(before));
        assert!(lifetime(&mut meter, after(start, 4_000)).unwrap().1 > before.1);
    }
}

#[test]
fn rapl_counts_across_a_wrap_of_its_counter_and_hwmon_counts_its_power() {
    let dir = TempDir::new("lifetime");
    let (mut meter, counter) = rapl(&dir, 1_000_000_000);
    let start = Instant::now();
    set(&counter, 990_000_000);
    meter.sample(start);
    set(&counter, 999_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 1_000)), Some((9.0, 1.0)));
    // 1 kJ - 999 J + 1 J = 2 J in the second.
    set(&counter, 1_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 2_000)), Some((11.0, 2.0)));

    let (mut meter, input) = hwmon(&dir);
    meter.sample(start);
    set(&input, 70_000_000);
    assert_eq!(lifetime(&mut meter, after(start, 1_000)), Some((70.0, 1.0)));
    set(&input, 60_000_000);
    assert_eq!(
        lifetime(&mut meter, after(start, 1_500)),
        Some((100.0, 1.5))
    );
}
