//! Retention and roll-up follow a clock the ledger trusts, and the ledger says what it cannot use:
//! a clock set ahead deletes and coarsens nothing, a normal day still applies the rules, a past
//! day's damaged file is told once, and the writes and the rows that carry no news stay quiet.

use super::buckets::Tier;
use super::buckets_tests::{DAY_MS, tick};
use super::calendar::day_start_s;
use super::store::{DayFiles, Loaded};
use super::watch::ClockState;
use super::{DayRoll, EnergyLedger, Force, Notice, Owner, Pass};
use crate::protocol::energy::PersistenceStatus;
use crate::testkit::TempDir;
use std::fs;
use std::time::Duration;

const DAY: i64 = 20_758;
const DAY_LEN_MS: u64 = 86_400_000;

fn files(dir: &TempDir) -> DayFiles {
    DayFiles::under(dir.path())
}

/// A minute day of three minutes of 50 W and 100 W, saved as `day`'s file.
fn save_old_day(files: &DayFiles, day: i64) {
    let base = u64::try_from(day_start_s(day)).unwrap();
    let mut tier = Tier::new(base, 60);
    for second in 0..180u64 {
        let mut tick = tick(0, Owner::None, Some(50.0), Some(100.0));
        tick.at_ms = base * 1_000 + second * 1_000;
        tier.add(&tick);
    }
    files.save_day(day, &tier).unwrap();
}

fn resolution(files: &DayFiles, day: i64) -> Option<u32> {
    match files.load_day(day) {
        Loaded::Day { tier, .. } => Some(tier.resolution_s()),
        Loaded::Missing | Loaded::Refused(_) => None,
    }
}

/// Every file of the directory and its bytes, in order.
fn snapshot(files: &DayFiles) -> Vec<(i64, Vec<u8>)> {
    files
        .days()
        .into_iter()
        .map(|day| (day, fs::read(files.path_of(day)).unwrap()))
        .collect()
}

/// A ledger over `dir` that has recorded a few trusted seconds of today.
fn running(dir: &TempDir) -> EnergyLedger {
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + 1_000);
    for second in 1..=3 {
        assert_eq!(
            ledger.add(&tick(second * 1_000, Owner::None, Some(10.0), Some(10.0))),
            None
        );
    }
    ledger
}

/// A tick `ahead_ms` after midnight of `DAY`.
fn later(ahead_ms: u64) -> super::meter::Tick {
    let mut later = tick(0, Owner::None, Some(10.0), Some(10.0));
    later.at_ms = DAY_MS + ahead_ms;
    later
}

fn tells(ledger: &EnergyLedger) -> Vec<Notice> {
    ledger.take_notices()
}

/// The pass a sampler makes at a day roll, `ahead_ms` after midnight of `DAY` on the wall clock and
/// `real` after the instant the test began on the boot clock.
fn roll_pass(ledger: &EnergyLedger, roll: DayRoll, ahead_ms: u64, real: Duration) {
    ledger
        .compact(Pass::Roll {
            now_ms: DAY_MS + ahead_ms,
            boot: epoch() + real,
            trusted: roll.trusted,
        })
        .unwrap();
}

/// The instant the tests count real time from.
fn epoch() -> Duration {
    Duration::from_secs(1_000)
}

fn start_pass(ledger: &EnergyLedger, ahead_ms: u64) {
    ledger
        .compact(Pass::Start {
            now_ms: DAY_MS + ahead_ms,
            boot: epoch(),
        })
        .unwrap();
}

const TEN_YEARS_MS: u64 = 3_658 * DAY_LEN_MS;

#[test]
fn a_clock_ten_years_ahead_for_a_few_seconds_leaves_every_file() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    for day in [DAY - 4_000, DAY - 100, DAY - 10] {
        save_old_day(&files, day);
    }
    let before = snapshot(&files);
    let ledger = running(&dir);

    // The watch sees the step and says so before the tick that lands on the new day.
    ledger.note_clock(ClockState::Jumped, DAY_MS + TEN_YEARS_MS);
    let roll = ledger.add(&later(TEN_YEARS_MS)).expect("a new day began");
    assert!(!roll.trusted, "{roll:?}");
    roll_pass(&ledger, roll, TEN_YEARS_MS, Duration::from_secs(1));
    let kept = |ledger: &EnergyLedger| {
        let _ = ledger;
        snapshot(&files)
            .into_iter()
            .filter(|(day, _)| before.iter().any(|(known, _)| known == day))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kept(&ledger),
        before,
        "the day files of before are the same, byte for byte"
    );

    // Said once, with how far ahead.
    let told = tells(&ledger);
    assert!(
        matches!(told.as_slice(), [Notice::ClockAhead { ahead_ms }] if *ahead_ms > 3_000 * DAY_LEN_MS),
        "{told:?}"
    );

    // The next midnights of the wrong frame, a day, a week and a month on, in boot-clock time too:
    // the data the wrong clock wrote taught the ledger nothing, so these are skipped as well.
    for (days, real_days) in [(1, 1), (7, 7), (30, 30)] {
        let ahead = TEN_YEARS_MS + days * DAY_LEN_MS;
        let roll = ledger.add(&later(ahead)).expect("a new day began");
        assert!(!roll.trusted, "{days}: {roll:?}");
        roll_pass(
            &ledger,
            roll,
            ahead,
            Duration::from_secs(real_days * 86_400),
        );
        assert_eq!(kept(&ledger), before, "after {days} days");
    }
    assert!(tells(&ledger).is_empty(), "not told again");
}

#[test]
fn the_files_a_jump_leaves_behind_stay_and_the_clock_coming_back_is_trusted() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY - 36);
    let ledger = running(&dir);
    ledger.note_clock(ClockState::Jumped, DAY_MS + TEN_YEARS_MS);
    let roll = ledger.add(&later(TEN_YEARS_MS)).unwrap();
    assert!(!roll.trusted);
    ledger.flush(Force::Yes).unwrap();
    assert!(
        files.days().contains(&(DAY + 3_658)),
        "the day of the jump is on disk, in the future"
    );

    // Back in the present, a day later: nothing the jump wrote moved the reference.
    ledger.note_clock(ClockState::Steady, DAY_MS + DAY_LEN_MS + 1_000);
    let back = ledger.add(&later(DAY_LEN_MS + 1_000)).expect("a day began");
    assert_eq!(
        back,
        DayRoll {
            day: DAY + 1,
            trusted: true
        }
    );
    roll_pass(
        &ledger,
        back,
        DAY_LEN_MS + 1_000,
        Duration::from_secs(3_600),
    );
    assert_eq!(
        resolution(&files, DAY - 36),
        Some(3_600),
        "retention follows the true clock again"
    );
    assert_eq!(
        resolution(&files, DAY + 3_658),
        Some(60),
        "the future day is left alone"
    );
}

#[test]
fn a_clock_confirmed_by_48_hours_is_taken_as_right_and_the_cap_still_holds() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    for age in 0..6 {
        save_old_day(&files, DAY - 3_700 - age);
    }
    for age in 0..6 {
        save_old_day(&files, DAY - 60 - age);
    }
    let ledger = running(&dir);
    ledger.note_clock(ClockState::Jumped, DAY_MS + 40 * DAY_LEN_MS);
    let roll = ledger.add(&later(40 * DAY_LEN_MS)).unwrap();
    assert!(!roll.trusted);
    // The watch confirms the new clock after more than 48 hours of boot-clock time.
    let confirmed = 40 * DAY_LEN_MS + 3 * DAY_LEN_MS;
    ledger.note_clock(ClockState::Reanchored, DAY_MS + confirmed);
    ledger.add(&later(confirmed - 1_000));
    let roll = ledger.add(&later(confirmed + DAY_LEN_MS)).unwrap();
    assert!(roll.trusted, "{roll:?}");
    // Three days of boot-clock time have passed: at most four of each kind may go, twelve files wait.
    roll_pass(
        &ledger,
        roll,
        confirmed + DAY_LEN_MS,
        Duration::from_secs(3 * 86_400),
    );
    let left = files.days().len();
    assert!(left >= 12 - 8, "{left}");
    let rolled = (0..6)
        .filter(|age| resolution(&files, DAY - 60 - age) == Some(3_600))
        .count();
    assert!(rolled <= 4, "{rolled} rolled up");
}

#[test]
fn the_cap_holds_even_when_the_watch_missed_the_jump() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    for age in 0..8 {
        save_old_day(&files, DAY - 4_000 - age);
    }
    let ledger = running(&dir);
    let deleted = |files: &DayFiles| {
        8 - (0..8)
            .filter(|age| files.days().contains(&(DAY - 4_000 - age)))
            .count()
    };

    // No signal from the watch: the first midnight is skipped by the gate, the second is trusted
    // (the wrong clock taught the ledger what the newest data is), and the cap is what is left.
    let first = ledger.add(&later(TEN_YEARS_MS)).unwrap();
    assert!(!first.trusted);
    roll_pass(&ledger, first, TEN_YEARS_MS, Duration::ZERO);
    assert_eq!(deleted(&files), 0);
    let second = ledger.add(&later(TEN_YEARS_MS + DAY_LEN_MS)).unwrap();
    assert!(second.trusted, "{second:?}");
    roll_pass(
        &ledger,
        second,
        TEN_YEARS_MS + DAY_LEN_MS,
        Duration::from_secs(2),
    );
    // Real time since the first pass: seconds. One file, no more.
    assert_eq!(deleted(&files), 1);

    // Three days of real time pass; the wall clock is on its way too.
    for real_days in 1..=3u64 {
        let ahead = TEN_YEARS_MS + (1 + real_days) * DAY_LEN_MS;
        let roll = ledger.add(&later(ahead)).unwrap();
        roll_pass(
            &ledger,
            roll,
            ahead,
            Duration::from_secs(real_days * 86_400),
        );
    }
    // One more for each day that passed: the three, and the one it began with.
    assert_eq!(deleted(&files), 4);
    // However many more midnights the wall clock shows, real time bounds what is consumed.
    for extra in 1..=5u64 {
        let ahead = TEN_YEARS_MS + (10 + extra) * DAY_LEN_MS;
        let roll = ledger.add(&later(ahead)).unwrap();
        roll_pass(
            &ledger,
            roll,
            ahead,
            Duration::from_secs(3 * 86_400 + extra),
        );
    }
    assert_eq!(deleted(&files), 4);
}

#[test]
fn a_clock_forty_days_ahead_leaves_the_minute_files_alone() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY - 3);
    save_old_day(&files, DAY - 20);
    let ledger = running(&dir);
    ledger.note_clock(ClockState::Jumped, DAY_MS + 40 * DAY_LEN_MS);
    let roll = ledger.add(&later(40 * DAY_LEN_MS)).unwrap();
    assert!(!roll.trusted);
    roll_pass(&ledger, roll, 40 * DAY_LEN_MS, Duration::from_secs(1));
    // 40 days on, these would both be more than 35 days old.
    assert_eq!(resolution(&files, DAY - 3), Some(60));
    assert_eq!(resolution(&files, DAY - 20), Some(60));
}

#[test]
fn a_normal_day_passing_still_applies_retention() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY - 4_000);
    save_old_day(&files, DAY - 3_000);
    save_old_day(&files, DAY - 36);
    save_old_day(&files, DAY - 30);
    let ledger = running(&dir);

    let roll = ledger
        .add(&later(DAY_LEN_MS + 1_000))
        .expect("a day passed");
    assert_eq!(
        roll,
        DayRoll {
            day: DAY + 1,
            trusted: true
        }
    );
    roll_pass(
        &ledger,
        roll,
        DAY_LEN_MS + 1_000,
        Duration::from_secs(DAY_LEN_MS / 1_000),
    );
    assert_eq!(
        resolution(&files, DAY - 36),
        Some(3_600),
        "36 days old: hours"
    );
    assert_eq!(
        resolution(&files, DAY - 30),
        Some(60),
        "30 days old: still minutes"
    );
    assert_eq!(
        files.days().first(),
        Some(&(DAY - 3_000)),
        "more than ten years old: gone"
    );
    assert_eq!(
        resolution(&files, DAY - 3_000),
        Some(60),
        "only the files the rule names"
    );
    assert!(tells(&ledger).is_empty());
}

#[test]
fn a_file_from_the_future_is_kept_told_once_and_does_not_disable_the_guard() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY - 36);
    // What a jump left behind: a day file ten years out.
    save_old_day(&files, DAY + 3_658);
    let ledger = running(&dir);
    assert_eq!(
        tells(&ledger),
        [Notice::DayAhead { day: DAY + 3_658 }],
        "told once, as the ledger opens"
    );

    // The next jump is still a jump: the future file is not data the clock is measured against.
    ledger.note_clock(ClockState::Jumped, DAY_MS + TEN_YEARS_MS);
    let roll = ledger.add(&later(TEN_YEARS_MS)).unwrap();
    assert!(!roll.trusted, "{roll:?}");
    drop(ledger);

    // A restart on the true clock finds the same file, tells it again, and is no less careful.
    let restarted = running(&dir);
    assert_eq!(tells(&restarted), [Notice::DayAhead { day: DAY + 3_658 }]);
    restarted.note_clock(ClockState::Jumped, DAY_MS + TEN_YEARS_MS);
    let roll = restarted.add(&later(TEN_YEARS_MS)).unwrap();
    assert!(!roll.trusted, "{roll:?}");
    assert_eq!(resolution(&files, DAY - 36), Some(60));
    assert!(files.days().contains(&(DAY + 3_658)), "kept");
}

#[test]
fn a_future_file_becomes_normal_when_real_time_reaches_it() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY + 40);
    // A day before it, it is ahead; on its day, it is data.
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + 38 * DAY_LEN_MS);
    assert_eq!(tells(&ledger), [Notice::DayAhead { day: DAY + 40 }]);
    drop(ledger);
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + 40 * DAY_LEN_MS + 1_000);
    assert!(tells(&ledger).is_empty());
}

#[test]
fn at_start_the_files_it_found_are_the_reference_with_a_fortnight_to_spare() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    save_old_day(&files, DAY - 36);
    save_old_day(&files, DAY - 1);
    // A clock ten years ahead at boot: nothing is rolled up or trimmed.
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + TEN_YEARS_MS);
    start_pass(&ledger, TEN_YEARS_MS);
    assert_eq!(resolution(&files, DAY - 36), Some(60));
    assert_eq!(files.days().len(), 2);
    assert!(matches!(
        tells(&ledger).as_slice(),
        [Notice::DayAhead { .. }, Notice::ClockAhead { .. }] | [Notice::ClockAhead { .. }]
    ));
    drop(ledger);

    // A PC that was off for ten days is not a wrong clock.
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + 10 * DAY_LEN_MS);
    start_pass(&ledger, 10 * DAY_LEN_MS);
    assert_eq!(resolution(&files, DAY - 36), Some(3_600));
    assert!(tells(&ledger).is_empty());
}

#[test]
fn the_start_pass_consumes_at_most_a_fortnight_of_each_kind() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    for age in 0..20 {
        save_old_day(&files, DAY - 4_000 - age);
    }
    save_old_day(&files, DAY - 1);
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS);
    start_pass(&ledger, 0);
    assert_eq!(
        files.days().len(),
        20 + 1 - 14,
        "fourteen of the twenty went"
    );
}

#[test]
fn a_daemon_with_no_files_trusts_its_clock() {
    let dir = TempDir::new("energy-retention");
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS);
    start_pass(&ledger, TEN_YEARS_MS);
    assert!(tells(&ledger).is_empty());
}

#[test]
fn a_failed_write_of_a_finished_day_is_retried_every_minute_and_not_every_pass() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    let ledger = running(&dir);
    let year = dir.join("telemetry/energy/2026");
    fs::write(&year, "in the way").unwrap();
    // The day ends: its write is attempted at once, and fails.
    ledger.add(&later(DAY_LEN_MS + 1_000));
    assert!(ledger.flush(Force::No).is_err());
    assert_eq!(
        ledger.facts().dto.persistence.status,
        PersistenceStatus::Failed
    );

    // The way is clear, but a pass a second later does not try.
    fs::remove_file(&year).unwrap();
    ledger.add(&later(DAY_LEN_MS + 2_000));
    ledger.flush(Force::No).unwrap();
    assert!(files.days().is_empty(), "not before the minute");
    // A minute of the ledger's own time later it does.
    ledger.add(&later(DAY_LEN_MS + 62_000));
    ledger.flush(Force::No).unwrap();
    assert_eq!(files.days(), [DAY, DAY + 1]);
    assert_eq!(
        ledger.facts().dto.persistence.status,
        PersistenceStatus::Writable
    );
}

#[test]
fn a_pc_with_no_sensor_writes_nothing_and_claims_nothing() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS);
    for second in 1..=180u64 {
        ledger.add(&tick(second * 1_000, Owner::None, None, None));
        ledger.flush(Force::No).unwrap();
    }
    ledger.flush(Force::Yes).unwrap();
    assert!(
        files.days().is_empty(),
        "no file for rows that say nothing was measured"
    );
    assert_eq!(ledger.facts().dto.recorded_since_ms, None);

    // The first tick that measured something takes the coverage rows along.
    ledger.add(&tick(181_000, Owner::None, Some(20.0), None));
    ledger.flush(Force::Yes).unwrap();
    assert_eq!(files.days(), [DAY]);
    let Loaded::Day { tier, .. } = files.load_day(DAY) else {
        panic!("a day");
    };
    assert_eq!(
        tier.rows().iter().map(|row| row.recorded_ms).sum::<u32>(),
        181_000
    );
    assert!(ledger.facts().dto.recorded_since_ms.is_some());
}

fn damage_day(files: &DayFiles, day: i64, text: &str) {
    fs::write(files.path_of(day), text).unwrap();
}

#[test]
fn a_damaged_past_day_is_told_once_whoever_finds_it() {
    let dir = TempDir::new("energy-retention");
    let files = files(&dir);
    for day in [DAY - 5, DAY - 4, DAY - 3, DAY - 2] {
        save_old_day(&files, day);
    }
    damage_day(&files, DAY - 5, "not json");
    // A row that fails its checks: 3 kJ in one millisecond.
    let text = fs::read_to_string(files.path_of(DAY - 4)).unwrap();
    damage_day(&files, DAY - 4, &text.replacen("[0,0,", "[0,0,9000000,", 1));

    let ledger = EnergyLedger::open(Some(dir.path()), DAY_MS + 1_000);
    ledger.audit(DAY_MS + 1_000);
    let told = tells(&ledger);
    let days: Vec<i64> = told
        .iter()
        .map(|notice| match notice {
            Notice::DayDamaged { day, .. } => *day,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(days, [DAY - 5, DAY - 4]);
    assert!(matches!(&told[0], Notice::DayDamaged { what, .. } if what.contains("cannot be used")));

    // Again: nothing new.
    ledger.audit(DAY_MS + 1_000);
    assert!(tells(&ledger).is_empty());

    // A file that went bad after the audit is found by the query that reads it, once.
    damage_day(&files, DAY - 3, "{");
    let ask = || {
        let none = |_: &str| None;
        let env = super::query::Env {
            now_ms: DAY_MS + 1_000,
            offset: &|_| 0,
            names: &none,
        };
        let query = crate::protocol::energy::HistoryQuery {
            from_ms: DAY_MS - 6 * DAY_LEN_MS,
            to_ms: DAY_MS,
            step: crate::protocol::energy::Step::Day,
        };
        ledger.history(query, &env).unwrap()
    };
    let answer = ask();
    assert!(
        matches!(tells(&ledger).as_slice(), [Notice::DayDamaged { day, .. }] if *day == DAY - 3)
    );
    ask();
    assert!(tells(&ledger).is_empty());
    // The good days are measured, an unusable one shows as not measured, and a day with one bad row
    // gives the rows that passed: that is the coverage.
    let recorded: Vec<u64> = answer
        .buckets
        .iter()
        .map(|bucket| bucket.figures.recorded_s)
        .collect();
    assert_eq!(recorded, [0, 0, 120, 0, 180, 0], "{recorded:?}");
}

#[test]
fn a_ledger_without_files_audits_nothing() {
    let ledger = EnergyLedger::memory_only(DAY_MS);
    ledger.audit(DAY_MS);
    assert!(tells(&ledger).is_empty());
    ledger
        .compact(Pass::Start {
            now_ms: DAY_MS,
            boot: epoch(),
        })
        .unwrap();
}
