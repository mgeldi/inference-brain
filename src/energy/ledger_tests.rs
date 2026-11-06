//! The ledger itself: what it keeps, when it writes, what survives a restart, and what it says of
//! itself when it cannot write.

use super::buckets::Tier;
use super::buckets_tests::{DAY_MS, tick};
use super::claim::ScriptedClaimWaiter;
use super::query::Env;
use super::store::{DayFiles, Loaded, Writer};
use super::tariff::{Applies, Currency, PricePerKwh, TariffChange};
use super::{EnergyLedger, Force, Owner, Pass, TariffApplyError};
use crate::protocol::energy::{CpuSourceKind, GpuSource, HistoryQuery, PersistenceStatus, Step};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::fs;
use std::fs::File;
use std::sync::Mutex;

const DAY: i64 = 20_758;
const DAY_S: u64 = 86_400_000;

fn model(key: &str) -> Owner {
    Owner::Model(key.into())
}

fn open(dir: &TempDir) -> EnergyLedger {
    EnergyLedger::open(Some(dir.path()), DAY_MS + 1_000)
}

fn set(amount: f64) -> TariffChange {
    TariffChange::Set {
        per_kwh: PricePerKwh::new(amount).unwrap(),
        currency: Currency::default(),
        applies: Applies::FromNow,
        if_absent: false,
    }
}

/// The cpu and gpu Wh and the recorded seconds of the whole first day, as the history route
/// would serve them.
fn day_totals(ledger: &EnergyLedger, now_ms: u64) -> (Option<f64>, Option<f64>, u64) {
    let none = |_: &str| None;
    let env = Env {
        now_ms,
        offset: &|_| 0,
        names: &none,
    };
    let query = HistoryQuery {
        from_ms: DAY_MS,
        to_ms: DAY_MS + DAY_S,
        step: Step::Hour,
    };
    let answer = ledger.history(query, &env).unwrap();
    let figures = answer.totals.figures;
    (figures.cpu_wh, figures.gpu_wh, figures.recorded_s)
}

fn files(dir: &TempDir) -> DayFiles {
    DayFiles::under(dir.path())
}

fn round4(value: f64) -> f64 {
    super::round_to(value, 4)
}

#[test]
fn a_ledger_without_a_directory_keeps_to_memory_and_says_so() {
    let ledger = EnergyLedger::open(None, DAY_MS);
    ledger.add(&tick(1_000, model("a"), Some(50.0), Some(100.0)));
    let facts = ledger.facts();
    assert_eq!(facts.dto.persistence.status, PersistenceStatus::MemoryOnly);
    assert_eq!(facts.dto.persistence.error, None);
    assert_eq!(facts.dto.tariff, None);
    assert_eq!(facts.price, None);
    assert_eq!(facts.dto.recorded_since_ms, Some(DAY_MS));
    ledger.flush(Force::Yes).unwrap();
    assert_eq!(day_totals(&ledger, DAY_MS + 5_000).2, 1);
}

#[test]
fn the_sources_are_what_the_sampler_reported() {
    let ledger = EnergyLedger::open(None, DAY_MS);
    assert_eq!(ledger.facts().dto.sources.cpu, None);
    ledger.set_cpu_source(Some("hwmon"));
    ledger.add(&tick(1_000, Owner::None, None, Some(10.0)));
    let sources = ledger.facts().dto.sources;
    assert_eq!(sources.cpu, Some(CpuSourceKind::Hwmon));
    assert_eq!(sources.gpu, Some(GpuSource::Counter));
    ledger.set_cpu_source(None);
    assert_eq!(ledger.facts().dto.sources.cpu, None);
}

#[test]
fn rows_reach_the_disk_on_a_forced_flush_and_survive_a_restart() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    assert_eq!(
        ledger.facts().dto.persistence.status,
        PersistenceStatus::Writable
    );
    for second in 1..=30 {
        ledger.add(&tick(second * 1_000, model("a"), Some(50.0), Some(100.0)));
    }
    assert!(files(&dir).days().is_empty(), "nothing is written yet");
    ledger.flush(Force::Yes).unwrap();
    assert_eq!(files(&dir).days(), [DAY]);
    drop(ledger);

    let again = open(&dir);
    let (cpu, gpu, recorded) = day_totals(&again, DAY_MS + 40_000);
    assert_eq!(recorded, 30);
    assert_eq!(cpu, Some(round4(50.0 * 30.0 / 3_600.0)));
    assert_eq!(gpu, Some(round4(100.0 * 30.0 / 3_600.0)));
    assert_eq!(
        again.facts().dto.recorded_since_ms,
        Some(DAY_MS),
        "the first row, found at open"
    );
}

#[test]
fn a_restart_in_the_same_minute_merges_by_bucket_and_owner() {
    let dir = TempDir::new("energy-ledger");
    let first = open(&dir);
    first.add(&tick(10_000, model("a"), Some(60.0), Some(60.0)));
    first.flush(Force::Yes).unwrap();
    drop(first);
    let second = open(&dir);
    second.add(&tick(20_000, model("a"), Some(60.0), Some(60.0)));
    second.flush(Force::Yes).unwrap();
    drop(second);
    let Loaded::Day { tier, .. } = files(&dir).load_day(DAY) else {
        panic!("the day is on disk");
    };
    assert_eq!(tier.rows().len(), 1, "one row for the minute and the owner");
    assert_eq!(tier.rows()[0].recorded_ms, 2_000);
}

#[test]
fn a_flush_that_is_not_forced_waits_for_a_minute_of_the_ledgers_own_time() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.add(&tick(5_000, Owner::None, Some(10.0), Some(10.0)));
    ledger.flush(Force::No).unwrap();
    assert!(files(&dir).days().is_empty(), "4 s after the open");
    ledger.add(&tick(61_000, Owner::None, Some(10.0), Some(10.0)));
    ledger.flush(Force::No).unwrap();
    assert_eq!(files(&dir).days(), [DAY]);
    // Nothing changed since: nothing to write, and the file is not touched again.
    let path = files(&dir).path_of(DAY);
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    ledger.flush(Force::Yes).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
}

#[test]
fn a_new_utc_day_ends_the_old_one_and_both_are_written() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    assert_eq!(
        ledger.add(&tick(86_398_000, model("a"), Some(10.0), Some(10.0))),
        None
    );
    assert_eq!(
        ledger
            .add(&tick(86_401_000, model("a"), Some(10.0), Some(10.0)))
            .map(|roll| roll.day),
        Some(DAY + 1),
        "the tick that began a day says so"
    );
    // The roll makes a flush due without waiting for the minute: the day that ended and the one
    // that began are both written.
    ledger.flush(Force::No).unwrap();
    assert_eq!(files(&dir).days(), [DAY, DAY + 1]);
    let (_, _, recorded) = day_totals(&ledger, DAY_MS + 86_402_000);
    assert_eq!(recorded, 1, "the first day's second");
}

#[test]
fn a_clock_that_went_back_continues_the_earlier_day_from_its_file() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.add(&tick(1_000, model("a"), Some(10.0), Some(10.0)));
    ledger.add(&tick(86_401_000, model("a"), Some(10.0), Some(10.0)));
    ledger.flush(Force::Yes).unwrap();
    // Back into the first day: its rows are loaded, not replaced.
    assert_eq!(
        ledger
            .add(&tick(2_000, model("a"), Some(10.0), Some(10.0)))
            .map(|roll| roll.day),
        Some(DAY)
    );
    ledger.flush(Force::Yes).unwrap();
    let Loaded::Day { tier, .. } = files(&dir).load_day(DAY) else {
        panic!("the day is on disk");
    };
    assert_eq!(
        tier.rows().iter().map(|row| row.recorded_ms).sum::<u32>(),
        2_000
    );
    assert!(files(&dir).days().contains(&(DAY + 1)));
}

#[test]
fn a_second_ledger_on_the_directory_is_memory_only_and_locked() {
    let dir = TempDir::new("energy-ledger");
    let first = open(&dir);
    // The second run opens while the first holds the lock and gives up waiting right away (the
    // production policy would wait the whole five seconds).
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Locked
    );
    second.add(&tick(1_000, Owner::None, Some(10.0), Some(10.0)));
    second.flush(Force::Yes).unwrap();
    assert!(
        files(&dir).days().is_empty(),
        "the locked ledger writes nothing"
    );
    // It still serves what it recorded itself.
    assert_eq!(day_totals(&second, DAY_MS + 5_000).2, 1);
    first.add(&tick(1_000, Owner::None, Some(10.0), Some(10.0)));
    first.flush(Force::Yes).unwrap();
    assert_eq!(files(&dir).days(), [DAY]);
}

/// The state of a first run that flushed and is still shutting down: one row for `owner` in the
/// minute, on disk, with the writer lock held. The lock is returned so the test may release it.
fn first_run_flushed_and_holding(dir: &TempDir, at_ms: u64, owner: Owner) -> Mutex<Option<File>> {
    let files = DayFiles::under(dir.path());
    let mut tier = Tier::new(DAY_MS / 1_000, 60);
    tier.add(&tick(at_ms, owner, Some(60.0), Some(60.0)));
    files.save_day(DAY, &tier).unwrap();
    claim_and_hold(dir)
}

/// The day's rows on disk, as a forced read-back: the one row of the minute and its owner.
fn the_day_on_disk(dir: &TempDir) -> Tier {
    let Loaded::Day { tier, .. } = DayFiles::under(dir.path()).load_day(DAY) else {
        panic!("the day is on disk");
    };
    tier
}

/// The writer lock held by the test, as the first run's shutdown would hold it. The claim is
/// retried until it wins: a forked child of a concurrent test may still hold the lock (it shares
/// the open file description until its exec) a moment after the previous holder let go.
fn claim_and_hold(dir: &TempDir) -> Mutex<Option<File>> {
    let files = DayFiles::under(dir.path());
    let mut lock = None;
    wait_until(
        "the claim to win the writer lock",
        PATIENCE,
        || match files.claim_writer() {
            Ok(Writer::Held(file)) => {
                lock = Some(file);
                true
            }
            Ok(Writer::Locked) => false,
            Err(error) => panic!("the writer lock could not be claimed: {error}"),
        },
    );
    Mutex::new(lock)
}

/// The first run's shutdown ends and a later flush of `second` takes the writer lock over. The
/// release is polled, not assumed: a forked child may still hold the lock (it shares the open
/// file description until its exec), so the claim is retried until it wins.
fn take_over(second: &EnergyLedger, held: &Mutex<Option<File>>) {
    held.lock_recover().take();
    wait_until("the flush to take the writer lock over", PATIENCE, || {
        second.flush(Force::Yes).is_ok()
            && second.facts().dto.persistence.status == PersistenceStatus::Writable
    });
}

#[test]
fn a_lock_freed_during_the_open_wait_becomes_writer_and_merges() {
    let dir = TempDir::new("energy-ledger");
    // The first run flushed a row and is still shutting down, holding the writer lock. The second
    // run opens in that window: the FLAKE-2 scenario.
    let held = first_run_flushed_and_holding(&dir, 10_000, model("a"));
    let waiter = ScriptedClaimWaiter::released_by(move |attempt| {
        if attempt == 2 {
            held.lock_recover().take();
        }
    });
    let second = EnergyLedger::open_with(Some(dir.path()), DAY_MS + 1_000, &waiter);
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Writable,
        "the wait ends with the lock, not with a memory-only run"
    );
    second.add(&tick(20_000, model("a"), Some(60.0), Some(60.0)));
    second.flush(Force::Yes).unwrap();
    let tier = the_day_on_disk(&dir);
    assert_eq!(tier.rows().len(), 1, "one row for the minute and the owner");
    assert_eq!(tier.rows()[0].recorded_ms, 2_000, "both runs' second");
}

#[test]
fn a_takeover_after_overlapping_runs_keeps_one_copy_of_the_shared_minute() {
    let dir = TempDir::new("energy-ledger");
    // The first run (the writer) meters two seconds of the minute and flushes them to disk, and
    // is still shutting down, holding the writer lock. The second run opens in that window and
    // meters the same two seconds of the same machine: the two runs overlap.
    let files = DayFiles::under(dir.path());
    let mut first = Tier::new(DAY_MS / 1_000, 60);
    first.add(&tick(10_000, model("a"), Some(60.0), Some(60.0)));
    first.add(&tick(20_000, model("a"), Some(60.0), Some(60.0)));
    files.save_day(DAY, &first).unwrap();
    let held = claim_and_hold(&dir);

    // The second run is locked for the whole wait and meters the same two seconds.
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Locked,
        "the second run is locked while the first holds the lock"
    );
    second.add(&tick(10_000, model("a"), Some(60.0), Some(60.0)));
    second.add(&tick(20_000, model("a"), Some(60.0), Some(60.0)));
    // The first run's shutdown ends; the second run's flush takes the writer lock over.
    take_over(&second, &held);
    // The minute both measured is counted once: the disk keeps the first run's two seconds, not
    // the sum of both runs' (which would be four).
    let tier = the_day_on_disk(&dir);
    assert_eq!(tier.rows().len(), 1, "one row for the minute and the owner");
    assert_eq!(
        tier.rows()[0].recorded_ms,
        2_000,
        "the first run's two seconds, not four"
    );
}

#[test]
fn a_lock_held_the_whole_wait_stays_locked_and_a_later_flush_takes_over() {
    let dir = TempDir::new("energy-ledger");
    let held = first_run_flushed_and_holding(&dir, 10_000, model("a"));
    // The second run waits the whole bounded time and settles for `Locked`.
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Locked,
        "the whole wait ends still locked"
    );
    second.add(&tick(20_000, model("a"), Some(60.0), Some(60.0)));
    // Still locked: the flush records nothing on disk.
    second.flush(Force::Yes).unwrap();
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Locked
    );
    assert_eq!(
        the_day_on_disk(&dir).rows()[0].recorded_ms,
        1_000,
        "only the first run's row, still"
    );
    // The first run's shutdown ends: the lock is freed. A later flush takes it over.
    take_over(&second, &held);
    let tier = the_day_on_disk(&dir);
    assert_eq!(tier.rows().len(), 1, "one row for the minute and the owner");
    // The second run's row for the minute the first already wrote is dropped: taking it would
    // count that minute twice. The disk keeps the first run's row.
    assert_eq!(
        tier.rows()[0].recorded_ms,
        1_000,
        "the first run's second, not the sum of both runs'"
    );
}

// Unix only: the test replaces the lock file the writer still holds open with a directory, which
// Windows refuses while a handle is open (the delete stays pending).
#[cfg(unix)]
#[test]
fn a_ledger_whose_claim_failed_writes_nothing_and_leaves_the_writers_rows() {
    let dir = TempDir::new("energy-ledger");
    let held = first_run_flushed_and_holding(&dir, 10_000, model("a"));
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Locked
    );
    // The lock file becomes a directory while the writer keeps its descriptor: the next claim
    // fails with an error, not with contention.
    let lock = dir.path().join("telemetry/energy").join("energy.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    second.add(&tick(70_000, model("a"), Some(60.0), Some(60.0)));
    second.flush(Force::Yes).unwrap();
    assert_eq!(
        second.facts().dto.persistence.status,
        PersistenceStatus::Failed,
        "a failed claim is told"
    );
    // A later flush must not act as the writer: it holds no lock.
    second.add(&tick(130_000, model("a"), Some(60.0), Some(60.0)));
    second.flush(Force::Yes).unwrap();
    let tier = the_day_on_disk(&dir);
    assert_eq!(
        tier.rows().len(),
        1,
        "only the writer's row: {:?}",
        tier.rows()
    );
    assert_eq!(
        tier.rows()[0].recorded_ms,
        1_000,
        "the writer's row, untouched"
    );
    assert!(
        second.apply_tariff(&set(0.30), DAY_MS + 140_000).is_err(),
        "no price is saved without the lock"
    );
    drop(held);
}

#[test]
fn a_takeover_reaches_back_to_the_oldest_row_on_disk() {
    let dir = TempDir::new("energy-ledger");
    // The first run (the writer) meters minute 10 and flushes it, still holding the lock.
    let held = first_run_flushed_and_holding(&dir, 10 * 60_000, model("a"));
    // The second run opens in that window and meters a later minute (minute 20) of the same
    // machine: it has no record of the disk's older data.
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    second.add(&tick(20 * 60_000, model("a"), Some(60.0), Some(60.0)));
    take_over(&second, &held);
    // The takeover merges the disk's older minute in, so the recorded history reaches back to the
    // disk's oldest row (minute 10), not just the second run's own (minute 20).
    assert_eq!(
        second.facts().dto.recorded_since_ms,
        Some(DAY_MS + 10 * 60_000),
        "the disk's oldest row, not the second run's"
    );
    // And both minutes are on disk: the first run's and the second run's.
    assert_eq!(
        the_day_on_disk(&dir).rows().len(),
        2,
        "the disk's minute and the second run's"
    );
}

#[test]
fn a_takeover_adopts_the_tariff_on_disk_and_bumps_the_revision() {
    let dir = TempDir::new("energy-ledger");
    // The first run (the writer) sets a price (written to disk) and meters a minute, then ends.
    {
        let first = open(&dir);
        first.apply_tariff(&set(0.30), DAY_MS).unwrap();
        first.add(&tick(10_000, model("a"), Some(60.0), Some(60.0)));
        first.flush(Force::Yes).unwrap();
    }
    // The first run's shutdown holds the writer lock.
    let held = claim_and_hold(&dir);
    // The second run opens in that window; a locked ledger keeps no price in memory.
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    assert_eq!(
        second.facts().price,
        None,
        "a locked ledger keeps no price in memory"
    );
    take_over(&second, &held);
    // The takeover adopts the on-disk price; the timeline changed (from none), so the revision
    // grows.
    let facts = second.facts();
    assert_eq!(facts.price.map(|price| price.per_kwh), Some(0.30));
    assert_eq!(
        facts.tariff_revision, 1,
        "the adopted price is a change of the timeline"
    );
}

#[test]
fn a_day_rolled_while_locked_is_merged_with_the_disk_at_the_takeover() {
    let dir = TempDir::new("energy-ledger");
    // The first run (the writer) meters minute 10 of DAY and flushes it, still holding the lock.
    let held = first_run_flushed_and_holding(&dir, 10 * 60_000, model("a"));
    // The second run opens in that window, meters a later minute of DAY (minute 20), then the day
    // rolls.
    let second = EnergyLedger::open_with(
        Some(dir.path()),
        DAY_MS + 1_000,
        &ScriptedClaimWaiter::held_all(),
    );
    second.add(&tick(20 * 60_000, model("a"), Some(60.0), Some(60.0)));
    // A tick on the next day rolls: DAY finishes (into the pending) and DAY+1 opens.
    let next_day_tick = tick(DAY_S + 30_000, model("a"), Some(60.0), Some(60.0));
    assert!(second.add(&next_day_tick).is_some(), "the day rolled");
    take_over(&second, &held);
    // The finished day is merged with the disk: the first run's minute 10 and the second run's
    // minute 20 are both on disk.
    assert_eq!(
        the_day_on_disk(&dir).rows().len(),
        2,
        "the disk's minute and the second run's"
    );
}

#[test]
fn a_failed_write_is_told_stays_dirty_and_clears_when_a_write_works() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.add(&tick(1_000, Owner::None, Some(10.0), Some(10.0)));
    // A file where the year directory belongs.
    let year = dir.join("telemetry/energy/2026");
    fs::write(&year, "in the way").unwrap();
    let error = ledger.flush(Force::Yes).unwrap_err();
    let facts = ledger.facts();
    assert_eq!(facts.dto.persistence.status, PersistenceStatus::Failed);
    let told = facts.dto.persistence.error.unwrap();
    assert_eq!(told.code, "energy_not_saved");
    assert_eq!(told.message, error.to_string());

    fs::remove_file(&year).unwrap();
    ledger.flush(Force::Yes).unwrap();
    let facts = ledger.facts();
    assert_eq!(facts.dto.persistence.status, PersistenceStatus::Writable);
    assert_eq!(facts.dto.persistence.error, None);
    assert_eq!(
        files(&dir).days(),
        [DAY],
        "the rows stayed dirty and went out"
    );
}

#[test]
fn a_corrupt_file_of_today_is_set_aside_before_a_new_one_starts() {
    let dir = TempDir::new("energy-ledger");
    let path = files(&dir).path_of(DAY);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{\"schema\":1,").unwrap();
    let ledger = open(&dir);
    assert!(!path.exists());
    let kept: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        kept,
        [format!("2026-11-01.json.corrupt-{}", DAY_MS + 1_000)]
    );
    ledger.add(&tick(2_000, Owner::None, Some(10.0), Some(10.0)));
    ledger.flush(Force::Yes).unwrap();
    assert!(path.exists());
}

#[test]
fn the_tariff_is_written_before_it_is_swapped_and_survives_a_restart() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    let first = ledger.apply_tariff(&set(0.30), DAY_MS).unwrap();
    assert!(first.applied);
    assert_eq!(first.tariff.revision, 1);
    assert_eq!(first.tariff.steps.len(), 1);
    let facts = ledger.facts();
    assert_eq!(facts.price.map(|price| price.per_kwh), Some(0.30));
    assert_eq!(facts.dto.tariff.map(|tariff| tariff.since_ms), Some(0));
    assert_eq!(facts.tariff_revision, 1);

    let same = ledger.apply_tariff(&set(0.30), DAY_MS + 5).unwrap();
    assert!(!same.applied);
    assert_eq!(
        same.tariff.revision, 1,
        "an unchanged timeline keeps its revision"
    );
    ledger.apply_tariff(&set(0.32), DAY_MS + 9_000).unwrap();
    drop(ledger);

    let again = open(&dir);
    let tariff = again.tariff();
    assert_eq!(tariff.currency.as_deref(), Some("EUR"));
    assert_eq!(tariff.steps.len(), 2);
    assert_eq!(
        tariff
            .current
            .map(|current| (current.per_kwh, current.since_ms)),
        Some((0.32, DAY_MS + 9_000))
    );
}

#[test]
fn clearing_the_tariff_deletes_its_file() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.apply_tariff(&set(0.30), DAY_MS).unwrap();
    let path = files(&dir).tariff_path();
    assert!(path.exists());
    let cleared = ledger
        .apply_tariff(&TariffChange::Clear, DAY_MS + 1)
        .unwrap();
    assert!(cleared.applied);
    assert_eq!(cleared.tariff.currency, None);
    assert!(cleared.tariff.steps.is_empty() && cleared.tariff.current.is_none());
    assert!(!path.exists());
    assert_eq!(ledger.facts().price, None);
}

#[test]
fn a_tariff_that_cannot_be_written_leaves_the_one_in_memory_as_it_was() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.apply_tariff(&set(0.30), DAY_MS).unwrap();
    // A directory where the file belongs: the rename over it fails.
    let path = files(&dir).tariff_path();
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(path.join("keep")).unwrap();
    let refused = ledger.apply_tariff(&set(0.40), DAY_MS + 1_000);
    assert!(
        matches!(refused, Err(TariffApplyError::NotSaved(_))),
        "{refused:?}"
    );
    let facts = ledger.facts();
    assert_eq!(
        facts.price.map(|price| price.per_kwh),
        Some(0.30),
        "the swap did not happen"
    );
    assert_eq!(facts.tariff_revision, 1);
}

#[test]
fn a_refused_change_is_reported_with_its_reason() {
    let dir = TempDir::new("energy-ledger");
    let ledger = open(&dir);
    ledger.apply_tariff(&set(0.30), DAY_MS).unwrap();
    let swiss = TariffChange::Set {
        per_kwh: PricePerKwh::new(0.4).unwrap(),
        currency: "CHF".parse().unwrap(),
        applies: Applies::FromNow,
        if_absent: false,
    };
    let refused = ledger.apply_tariff(&swiss, DAY_MS + 1);
    assert!(matches!(refused, Err(TariffApplyError::Refused(_))));
    assert_eq!(ledger.facts().tariff_revision, 1);
}

#[test]
fn a_tariff_file_that_cannot_be_read_is_no_tariff_and_is_told_until_a_post_rewrites_it() {
    let dir = TempDir::new("energy-ledger");
    fs::create_dir_all(dir.join("telemetry/energy")).unwrap();
    let path = files(&dir).tariff_path();
    fs::write(&path, "{\"schema\":1").unwrap();
    let ledger = open(&dir);
    let facts = ledger.facts();
    assert_eq!(facts.price, None);
    assert_eq!(facts.dto.persistence.status, PersistenceStatus::Writable);
    assert_eq!(
        facts.dto.persistence.error.unwrap().code,
        "tariff_unreadable"
    );

    ledger.apply_tariff(&set(0.30), DAY_MS).unwrap();
    assert_eq!(ledger.facts().dto.persistence.error, None);
    assert!(path.exists());
}

#[test]
fn the_oldest_row_on_disk_is_found_at_open() {
    let dir = TempDir::new("energy-ledger");
    let early_ms = DAY_MS - 3 * DAY_S + 7_200_000;
    {
        let ledger = EnergyLedger::open(Some(dir.path()), early_ms);
        let mut early = tick(0, Owner::None, Some(10.0), Some(10.0));
        early.at_ms = early_ms;
        ledger.add(&early);
        ledger.flush(Force::Yes).unwrap();
    }
    let ledger = open(&dir);
    assert_eq!(
        ledger.facts().dto.recorded_since_ms,
        Some(early_ms),
        "the start of the oldest row"
    );
}

#[test]
fn compaction_goes_through_the_ledgers_writer() {
    let dir = TempDir::new("energy-ledger");
    let long_ago_ms = DAY_MS - 60 * DAY_S;
    {
        let old = EnergyLedger::open(Some(dir.path()), long_ago_ms);
        let mut early = tick(0, Owner::None, Some(10.0), Some(10.0));
        early.at_ms = long_ago_ms + 1_000;
        old.add(&early);
        old.flush(Force::Yes).unwrap();
    }
    {
        // The daemon ran yesterday, so its clock is not strange today.
        let recent = EnergyLedger::open(Some(dir.path()), DAY_MS - DAY_S);
        let mut late = tick(0, Owner::None, Some(10.0), Some(10.0));
        late.at_ms = DAY_MS - DAY_S + 1_000;
        recent.add(&late);
        recent.flush(Force::Yes).unwrap();
    }
    let ledger = open(&dir);
    ledger
        .compact(Pass::Start {
            now_ms: DAY_MS,
            boot: std::time::Duration::from_secs(1),
        })
        .unwrap();
    match files(&dir).load_day(DAY - 60) {
        Loaded::Day { tier, .. } => assert_eq!(tier.resolution_s(), 3_600),
        other => panic!("{other:?}"),
    }
}
