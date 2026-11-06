//! What the energy ledger reads of the CPU meter: the observer's reading while it is young, the
//! source itself only when the observer has stalled.

use super::host_cpu::{HostCpu, LEDGER_FRESH};
use crate::host_power::{CpuMeter, CpuSource};
use crate::testkit::TempDir;
use std::fs;
use std::time::{Duration, Instant};

fn set(path: &std::path::Path, microwatts: u64) {
    fs::write(path, format!("{microwatts}\n")).unwrap();
}

/// A host over a hwmon source that reads 50 W, and the file the source is.
fn host(dir: &TempDir) -> (HostCpu, std::path::PathBuf) {
    let input = dir.write("power1_input", "50000000\n");
    let meter = CpuMeter::new(CpuSource::Hwmon {
        path: input.clone(),
    });
    (HostCpu::new(Some(meter)), input)
}

#[test]
fn a_young_observer_reading_is_handed_on_and_the_source_is_not_read() {
    let dir = TempDir::new("host-cpu");
    let (mut host, input) = host(&dir);
    let start = Instant::now();
    host.observe(None, start);
    host.observe(None, start + Duration::from_secs(1));
    let observed = host.ledger_reading(start + Duration::from_secs(1)).unwrap();
    assert_eq!((observed.joules, observed.seconds), (50.0, 1.0));

    // The file changed, but the reading is half a second old: it is the one that comes back.
    set(&input, 90_000_000);
    let young = host
        .ledger_reading(start + Duration::from_millis(1_500))
        .unwrap();
    assert_eq!(young, observed, "the source was not read");
}

#[test]
fn a_stalled_observer_leaves_the_ledger_to_read_the_source_itself() {
    let dir = TempDir::new("host-cpu");
    let (mut host, input) = host(&dir);
    let start = Instant::now();
    host.observe(None, start);
    host.observe(None, start + Duration::from_secs(1));
    set(&input, 90_000_000);

    // Two seconds after the observer's reading: the meter is sampled here, 90 W over the second
    // since the last read.
    let late = start + Duration::from_secs(1) + LEDGER_FRESH + Duration::from_millis(500);
    let read = host.ledger_reading(late).unwrap();
    assert!(read.joules > 50.0, "{read:?}");
    assert_eq!(read.power_w, Some(90.0));
    // The kept reading is the new one, so the next call within the window reuses it.
    set(&input, 10_000_000);
    let again = host
        .ledger_reading(late + Duration::from_millis(100))
        .unwrap();
    assert_eq!(again, read);
}

#[test]
fn a_self_sample_moves_no_launch_and_keeps_the_energy_since_load() {
    let dir = TempDir::new("host-cpu");
    let (mut host, _input) = host(&dir);
    let start = Instant::now();
    let launch = Some(crate::units::Generation::from(3));
    host.observe(launch, start);
    host.observe(launch, start + Duration::from_secs(1));
    let before = host.energy_since_load_j(crate::units::Generation::from(3));
    assert_eq!(before, Some(50.0));

    host.ledger_reading(start + Duration::from_secs(4)).unwrap();
    let after = host.energy_since_load_j(crate::units::Generation::from(3));
    assert!(
        after > before,
        "the energy of the launch includes the interval"
    );
    assert_eq!(host.generation, launch);
}

#[test]
fn without_a_source_there_is_nothing_to_read_and_no_name() {
    let mut host = HostCpu::default();
    assert_eq!(host.ledger_reading(Instant::now()), None);
    assert_eq!(host.source_name(), None);
}

#[test]
fn the_source_is_named() {
    let dir = TempDir::new("host-cpu");
    let (host, _input) = host(&dir);
    assert_eq!(host.source_name(), Some("hwmon"));
}
