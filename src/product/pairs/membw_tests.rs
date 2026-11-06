//! The measurement of this PC's system memory: the small-buffer figure, a reservation that fails,
//! when the job starts a measurement (the cache, the fingerprint, a model that serves) and what it
//! keeps, and the estimate that uses the figure. No test measures 512 MiB: the runner is injected.

use super::judge::{self, Pools};
use super::membw::{self, Figure, Job, MembwError, Record};
use super::speed::{PER_TOKEN_SECONDS, estimated_tps};
use super::synthetic::{machine, shipped_offer};
use super::types::PlacementKind;
use crate::product::HardwareInventory;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::num::NonZeroUsize;
use std::sync::Arc;

const MIB: u64 = 1_048_576;

/// A PC of `threads` logical processors and `ram_mib` MiB of system memory, the facts a fingerprint
/// is taken of.
fn pc(threads: usize, ram_mib: u64) -> HardwareInventory {
    HardwareInventory {
        os: "linux".to_owned(),
        architecture: "x86_64".to_owned(),
        cpu_threads: threads,
        memory_bytes: Some(ram_mib * MIB),
        ..HardwareInventory::default()
    }
}

/// A job whose runner answers `gbps` in 42 ms and reads no memory: the measurement is the runner,
/// so a unit test never runs one.
fn job_answering(gbps: f64) -> Job {
    Job::with_runner(Arc::new(move || {
        Ok(Figure {
            gbps,
            measured_ms: 42,
        })
    }))
}

/// The answer of a PC that serves no model: the shell's answer in the shipped product.
fn idle() -> bool {
    false
}

/// The file the job caches the figure in, under `temp`.
fn cached(temp: &TempDir) -> std::path::PathBuf {
    membw::cache_file(temp.path())
}

#[test]
fn a_small_read_with_two_threads_answers_a_finite_bandwidth() {
    let threads = NonZeroUsize::new(2).expect("two threads");
    let gbps = membw::measure(threads, 8 * MIB).expect("a figure of the test's own buffer");
    assert!(
        gbps.is_finite() && gbps > 0.0,
        "a finite figure above 0: {gbps}"
    );
    assert!(
        gbps < 100_000.0,
        "a PC's memory does not read a hundred terabytes a second: {gbps}"
    );
}

#[test]
fn a_reservation_that_fails_is_the_error_of_the_measurement() {
    let threads = NonZeroUsize::new(2).expect("two threads");
    let words = usize::try_from(membw::DEFAULT_BYTES / 8).expect("the default fits a usize");
    let error = membw::measure_with(threads, membw::DEFAULT_BYTES, move |_words| {
        Err(MembwError::Allocation { words })
    })
    .expect_err("a reservation that cannot be made is an error, not an abort");
    assert!(
        matches!(error, MembwError::Allocation { .. }),
        "the reservation is what failed: {error}"
    );
}

#[test]
fn a_measurement_too_small_for_its_threads_is_refused() {
    let threads = NonZeroUsize::new(8).expect("eight threads");
    let error = membw::measure(threads, 8).expect_err("one word cannot be read by eight threads");
    assert!(
        matches!(error, MembwError::TooLittle { .. }),
        "the buffer is the too small part: {error}"
    );
}

#[test]
fn the_fingerprint_names_the_processor_count_and_the_memory_and_nothing_else() {
    let here = pc(16, 32 * 1024);
    assert_eq!(
        membw::fingerprint(&here),
        membw::fingerprint(&pc(16, 32 * 1024))
    );
    // Another system memory, another logical processor count: another PC's figure.
    assert_ne!(
        membw::fingerprint(&here),
        membw::fingerprint(&pc(16, 64 * 1024))
    );
    assert_ne!(
        membw::fingerprint(&here),
        membw::fingerprint(&pc(8, 32 * 1024))
    );
    // A memory the inventory never read: its own fingerprint, not this PC's.
    assert_ne!(
        membw::fingerprint(&here),
        membw::fingerprint(&HardwareInventory::default())
    );
    // A card is not system memory, and a tool is not a fact about it: neither moves the figure.
    let listed = HardwareInventory {
        tools: vec![crate::product::ToolAvailability {
            name: "git".to_owned(),
            path: None,
        }],
        ..here.clone()
    };
    assert_eq!(membw::fingerprint(&here), membw::fingerprint(&listed));
}

#[test]
fn a_record_of_this_fingerprint_starts_no_measurement() {
    let temp = TempDir::new("membw-cached");
    let path = cached(&temp);
    let here = pc(16, 32 * 1024);
    let stamp = membw::fingerprint(&here);
    let kept = Record::of(
        &stamp,
        Figure {
            gbps: 121.5,
            measured_ms: 33,
        },
    );
    membw::write_record(&path, &kept).expect("the record is written");
    assert_eq!(membw::read_record(&path).as_ref(), Some(&kept), "read back");
    let job = job_answering(99.0);
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), Some(121.5));
    assert_eq!(job.started(), 0, "this PC was measured once already");
    assert_eq!(job.finished(), 0);
}

#[test]
fn a_record_of_another_fingerprint_starts_one_and_its_figure_is_kept() {
    let temp = TempDir::new("membw-other");
    let path = cached(&temp);
    let here = pc(16, 32 * 1024);
    let stamp = membw::fingerprint(&here);
    membw::write_record(
        &path,
        &Record::of(
            "linux;x86_64;threads=4;ram_mib=8192",
            Figure {
                gbps: 21.0,
                measured_ms: 90,
            },
        ),
    )
    .expect("the other PC's record is written");
    let job = job_answering(121.5);
    // The first look answers the fallback, while the measurement of this PC runs.
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(job.started(), 1, "another PC's figure is no figure here");
    wait_until("this PC's record", PATIENCE, || {
        membw::read_record(&path).is_some_and(|record| {
            record.fingerprint == stamp
                && (record.gbps - 121.5).abs() < f64::EPSILON
                && record.measured_ms == 42
        })
    });
    // The next look has the figure, and no second measurement is started for the same hardware.
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), Some(121.5));
    assert_eq!(job.started(), 1, "at most once per hardware fingerprint");
}

#[test]
fn no_record_at_all_starts_one_measurement_for_two_looks() {
    let temp = TempDir::new("membw-none");
    let here = pc(16, 32 * 1024);
    let job = job_answering(64.0);
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(
        job.started(),
        1,
        "one thread at a time, one per fingerprint"
    );
    let path = cached(&temp);
    wait_until("the record of the measurement", PATIENCE, || {
        membw::read_record(&path).is_some_and(|record| record.measured_ms == 42)
    });
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), Some(64.0));
}

#[test]
fn a_model_that_serves_starts_no_measurement() {
    let temp = TempDir::new("membw-serving");
    let here = pc(16, 32 * 1024);
    let job = job_answering(64.0);
    assert_eq!(job.bandwidth(temp.path(), &here, &|| true), None);
    assert_eq!(
        job.started(),
        0,
        "nothing is measured beside a model that serves"
    );
    assert!(!cached(&temp).exists(), "and nothing is written");
}

#[test]
fn a_first_look_while_a_model_serves_still_measures_once_no_model_serves() {
    let temp = TempDir::new("membw-serving-then-idle");
    let here = pc(16, 32 * 1024);
    let job = job_answering(64.0);
    assert_eq!(job.bandwidth(temp.path(), &here, &|| true), None);
    assert_eq!(
        job.started(),
        0,
        "nothing is measured beside a model that serves"
    );
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(
        job.started(),
        1,
        "the look after the model stopped measures: the first look settled nothing"
    );
    wait_until("the measurement to end", PATIENCE, || job.finished() > 0);
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), Some(64.0));
}

#[test]
fn a_figure_outside_the_sane_bounds_is_discarded_and_never_written() {
    let temp = TempDir::new("membw-discarded");
    let here = pc(16, 32 * 1024);
    let job = Job::with_runner(Arc::new(|| {
        Ok(Figure {
            gbps: 0.4,
            measured_ms: 10,
        })
    }));
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(job.started(), 1);
    wait_until("the measurement to end", PATIENCE, || job.finished() > 0);
    assert!(
        !cached(&temp).exists(),
        "a quarter of a gigabyte a second is not a memory: discarded"
    );
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(job.started(), 1, "a discarded figure is not tried again");
}

#[test]
fn a_measurement_that_fails_is_kept_as_no_figure_of_this_pc() {
    let temp = TempDir::new("membw-failed");
    let here = pc(16, 32 * 1024);
    let job = Job::with_runner(Arc::new(|| Err(MembwError::Allocation { words: 1_000 })));
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(job.started(), 1);
    wait_until("the failed measurement to end", PATIENCE, || {
        job.finished() > 0
    });
    assert!(
        !cached(&temp).exists(),
        "a failed measurement writes no file"
    );
    assert_eq!(job.bandwidth(temp.path(), &here, &idle), None);
    assert_eq!(
        job.started(),
        1,
        "and it is not started again for the same hardware"
    );
}

#[test]
fn a_measured_figure_moves_the_memory_term_of_a_processor_placement() {
    let offer = shipped_offer("qwen3-8b");
    let pools = Pools::of(&machine(None, 32));
    assert_eq!(
        pools.system_gbps, None,
        "Pools::of knows no figure of this PC"
    );
    let placement = judge::place(offer, &pools).expect("on the processor");
    assert_eq!(placement.kind, PlacementKind::Processor);
    // The seconds a token waits for its bytes, read off the rate the estimate answered.
    let memory_term = |gbps: f64| {
        let with = Pools {
            system_gbps: Some(gbps),
            ..pools
        };
        let tps = estimated_tps(offer, &placement, &with).expect("an estimate");
        1.0 / tps - PER_TOKEN_SECONDS
    };
    let (at_60, at_120) = (memory_term(60.0), memory_term(120.0));
    assert!(at_60 > 0.0, "the token does wait for its bytes: {at_60}");
    let half = at_60 / 2.0;
    assert!(
        (at_120 - half).abs() < half * 1e-9,
        "twice the bandwidth is half the memory term: {at_120} against {half}"
    );
    // Without a figure of this PC, the assumed 60 GB/s is what the estimate uses.
    let assumed = estimated_tps(offer, &placement, &pools).expect("an estimate");
    assert!(
        (1.0 / assumed - PER_TOKEN_SECONDS - at_60).abs() < at_60 * 1e-9,
        "the fallback is the figure the estimate had before: {assumed}"
    );
}
