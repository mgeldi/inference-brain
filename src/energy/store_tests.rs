//! The day files: what is written, what is checked on load, the writer lock, retention.

use super::Owner;
use super::buckets::Tier;
use super::buckets_tests::{DAY_MS, tick};
use super::calendar::{day_name, day_start_s};
use super::store::*;
use super::trust::Room;
use crate::testkit::TempDir;
use std::fs;

const DAY: i64 = 20_758;

/// A compaction with room for everything, which must not fail.
fn compact(files: &DayFiles, today: i64, scope: Scope) -> Room {
    let done = files.compact(
        today,
        scope,
        Room {
            rolled: u64::MAX,
            deleted: u64::MAX,
        },
    );
    assert!(done.error.is_none(), "{:?}", done.error);
    done.used
}

fn files(dir: &TempDir) -> DayFiles {
    DayFiles::under(dir.path())
}

/// The tier of a day with a few ticks of two owners.
fn busy_day(day: i64) -> Tier {
    let base = u64::try_from(day_start_s(day)).unwrap();
    let mut tier = Tier::new(base, 60);
    for second in 0..5u64 {
        let mut tick = tick(
            second * 1_000 + 1_000,
            Owner::Model("example-27b".into()),
            Some(40.0),
            Some(150.0),
        );
        tick.at_ms = base * 1_000 + second * 1_000 + 1_000;
        tier.add(&tick);
    }
    let mut tick = tick(65_000, Owner::Lent, None, Some(90.0));
    tick.at_ms = base * 1_000 + 65_000;
    tier.add(&tick);
    tier
}

fn loaded(files: &DayFiles, day: i64) -> (Tier, usize) {
    match files.load_day(day) {
        Loaded::Day { tier, dropped } => (tier, dropped),
        other => panic!("expected a day: {other:?}"),
    }
}

#[test]
fn a_day_is_saved_under_its_year_and_read_back_whole() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let tier = busy_day(DAY);
    files.save_day(DAY, &tier).unwrap();
    let path = files.path_of(DAY);
    assert!(
        path.ends_with("telemetry/energy/2026/2026-11-01.json"),
        "{}",
        path.display()
    );
    let (back, dropped) = loaded(&files, DAY);
    assert_eq!(dropped, 0);
    assert_eq!(back, tier);
    assert_eq!(files.days(), [DAY]);
}

#[test]
fn the_file_has_the_documented_shape() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    files.save_day(DAY, &busy_day(DAY)).unwrap();
    let text = fs::read_to_string(files.path_of(DAY)).unwrap();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["schema"], 1);
    assert_eq!(document["day"], day_name(DAY));
    assert_eq!(document["resolution_s"], 60);
    assert_eq!(
        document["columns"],
        serde_json::json!([
            "start_s",
            "owner",
            "cpu_mj",
            "gpu_mj",
            "recorded_ms",
            "cpu_ms",
            "gpu_ms",
            "cpu_peak_dw",
            "gpu_peak_dw",
            "total_peak_dw"
        ])
    );
    assert_eq!(
        document["owners"],
        serde_json::json!([{"kind": "model", "model": "example-27b"}, {"kind": "lent"}])
    );
    assert_eq!(
        document["rows"][0],
        serde_json::json!([
            0, 0, 200_000, 750_000, 5_000, 5_000, 5_000, 400, 1_500, 1_900
        ])
    );
}

#[test]
fn a_saved_day_is_private() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    files.save_day(DAY, &busy_day(DAY)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&files.path_of(DAY)), 0o600);
        assert_eq!(mode(files.path_of(DAY).parent().unwrap()), 0o700);
    }
}

/// A day file with `rows` as the text of the rows array and `owners` of the file.
fn write_day(files: &DayFiles, day: i64, resolution_s: u32, rows: &str) {
    let text = format!(
        r#"{{"schema":1,"day":"{}","resolution_s":{resolution_s},"columns":["start_s","owner","cpu_mj","gpu_mj","recorded_ms","cpu_ms","gpu_ms","cpu_peak_dw","gpu_peak_dw","total_peak_dw"],"owners":[{{"kind":"none"}},{{"kind":"lent"}}],"rows":[{rows}]}}"#,
        day_name(day)
    );
    let path = files.path_of(day);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn a_row_that_fails_a_check_is_dropped_and_counted() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let good = "[0,0,100000,200000,60000,60000,60000,10,20,30]";
    for (what, bad) in [
        ("start past the day", "[86400,0,0,0,1000,1000,1000,0,0,0]"),
        ("start off the grid", "[30,0,0,0,1000,1000,1000,0,0,0]"),
        ("owner out of range", "[60,5,0,0,1000,1000,1000,0,0,0]"),
        ("more time than the bucket", "[60,0,0,0,60001,0,0,0,0,0]"),
        ("cpu time past the recorded", "[60,0,0,0,1000,1001,0,0,0,0]"),
        ("gpu time past the recorded", "[60,0,0,0,1000,0,1001,0,0,0]"),
        ("cpu over 2 kW", "[60,0,2001,0,1,1,0,0,0,0]"),
        ("gpu over 3 kW", "[60,0,0,3001,1,0,1,0,0,0]"),
        ("too short", "[60,0,0,0,1000]"),
        ("negative", "[60,0,0,-1,1000,0,1,0,0,0]"),
    ] {
        write_day(&files, DAY, 60, &format!("{good},{bad}"));
        let (tier, dropped) = match files.load_day(DAY) {
            Loaded::Day { tier, dropped } => (tier, dropped),
            // a negative number is not a row of integers at all: the file does not parse
            Loaded::Refused(_) if what == "negative" => continue,
            other => panic!("{what}: {other:?}"),
        };
        assert_eq!((tier.rows().len(), dropped), (1, 1), "{what}");
    }
    // The limits themselves are rows.
    write_day(
        &files,
        DAY,
        60,
        "[0,0,2000,3000,1,1,1,0,0,0],[60,0,0,0,60000,0,0,0,0,0]",
    );
    assert_eq!(loaded(&files, DAY).1, 0);
}

#[test]
fn a_file_that_cannot_be_used_is_refused_with_the_reason() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    write_day(&files, DAY, 60, "");
    let path = files.path_of(DAY);
    let valid = fs::read_to_string(&path).unwrap();
    for (what, text) in [
        ("garbage", "not json".to_owned()),
        ("schema", valid.replace(r#""schema":1"#, r#""schema":2"#)),
        ("columns", valid.replace("start_s", "begin_s")),
        (
            "resolution",
            valid.replace(r#""resolution_s":60"#, r#""resolution_s":30"#),
        ),
        ("day", valid.replace(&day_name(DAY), "2026-11-02")),
        (
            "owner",
            valid.replace(r#"{"kind":"lent"}"#, r#"{"kind":"model","model":""}"#),
        ),
    ] {
        fs::write(&path, text).unwrap();
        assert!(matches!(files.load_day(DAY), Loaded::Refused(_)), "{what}");
    }
    fs::write(&path, &valid).unwrap();
    assert!(matches!(files.load_day(DAY), Loaded::Day { .. }));
    fs::remove_file(&path).unwrap();
    assert!(matches!(files.load_day(DAY), Loaded::Missing));
}

#[test]
fn a_file_set_aside_keeps_its_bytes_under_a_new_name() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let path = files.path_of(DAY);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "half a fi").unwrap();
    let to = files.set_aside(DAY, 1_762_000_000_000).unwrap();
    assert!(
        to.ends_with("2026-11-01.json.corrupt-1762000000000"),
        "{}",
        to.display()
    );
    assert_eq!(fs::read_to_string(&to).unwrap(), "half a fi");
    assert!(matches!(files.load_day(DAY), Loaded::Missing));
    assert!(files.days().is_empty(), "a set-aside file is no day");
}

#[test]
fn days_are_found_by_name_oldest_first() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    for day in [DAY + 70, DAY - 400, DAY] {
        files.save_day(day, &busy_day(day)).unwrap();
    }
    fs::write(files.tariff_path(), "{}").unwrap();
    fs::write(dir.join("telemetry/energy/2026/notes.txt"), "x").unwrap();
    assert_eq!(files.days(), [DAY - 400, DAY, DAY + 70]);
}

#[test]
fn the_writer_lock_is_exclusive_and_the_second_claim_is_told_so() {
    let dir = TempDir::new("energy-store");
    let first = files(&dir).claim_writer().unwrap();
    assert!(matches!(first, Writer::Held(_)));
    let second = files(&dir).claim_writer().unwrap();
    assert!(matches!(second, Writer::Locked));
    drop(first);
    assert!(matches!(
        files(&dir).claim_writer().unwrap(),
        Writer::Held(_)
    ));
    assert!(dir.join("telemetry/energy/energy.lock").exists());
}

#[test]
fn a_day_older_than_35_days_becomes_hours_with_the_same_sums() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let today = DAY;
    let old = today - MINUTE_DAYS - 1;
    let recent = today - MINUTE_DAYS;
    let mut minutes = busy_day(old);
    for minute in 0..120u64 {
        let mut tick = tick(0, Owner::None, Some(20.0), Some(100.0));
        tick.at_ms = u64::try_from(day_start_s(old)).unwrap() * 1_000 + minute * 60_000 + 500;
        minutes.add(&tick);
    }
    files.save_day(old, &minutes).unwrap();
    files.save_day(recent, &busy_day(recent)).unwrap();

    compact(&files, today, Scope::All);
    let (hours, _) = loaded(&files, old);
    assert_eq!(hours.resolution_s(), 3_600);
    let sum = |tier: &Tier| {
        tier.rows().iter().fold((0, 0, 0), |sum, row| {
            (
                sum.0 + row.cpu_mj,
                sum.1 + row.gpu_mj,
                sum.2 + u64::from(row.recorded_ms),
            )
        })
    };
    assert_eq!(sum(&hours), sum(&minutes), "the sums are unchanged");
    assert_eq!(
        loaded(&files, recent).0.resolution_s(),
        60,
        "35 days are still minutes"
    );
    // Again: an hour file is left alone.
    let before = fs::read(files.path_of(old)).unwrap();
    compact(&files, today, Scope::All);
    assert_eq!(fs::read(files.path_of(old)).unwrap(), before);
}

#[test]
fn a_recent_compaction_looks_only_at_the_days_that_just_crossed_the_line() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let today = DAY;
    let crossed = today - MINUTE_DAYS - 1;
    let long_ago = today - 400;
    files.save_day(crossed, &busy_day(crossed)).unwrap();
    files.save_day(long_ago, &busy_day(long_ago)).unwrap();
    compact(&files, today, Scope::Recent);
    assert_eq!(loaded(&files, crossed).0.resolution_s(), 3_600);
    assert_eq!(
        loaded(&files, long_ago).0.resolution_s(),
        60,
        "left for the next start"
    );
    compact(&files, today, Scope::All);
    assert_eq!(loaded(&files, long_ago).0.resolution_s(), 3_600);
}

#[test]
fn a_day_older_than_ten_years_is_deleted() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    let ancient = DAY - 3_654;
    let kept = DAY - 3_653;
    files.save_day(ancient, &busy_day(ancient)).unwrap();
    files.save_day(kept, &busy_day(kept)).unwrap();
    compact(&files, DAY, Scope::Recent);
    assert_eq!(files.days(), [kept]);
}

#[test]
fn a_day_that_stays_in_the_year_keeps_its_name() {
    // A guard for the file name arithmetic: DAY is 2026-11-01 and its midnight is DAY_MS.
    assert_eq!(day_name(DAY), "2026-11-01");
    assert_eq!(u64::try_from(day_start_s(DAY)).unwrap() * 1_000, DAY_MS);
}

#[test]
fn a_compaction_consumes_no_more_than_its_room_oldest_first() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    for age in [4_000, 3_900, 3_800, 100, 90, 80] {
        files.save_day(DAY - age, &busy_day(DAY - age)).unwrap();
    }
    let done = files.compact(
        DAY,
        Scope::All,
        Room {
            rolled: 2,
            deleted: 2,
        },
    );
    assert!(done.error.is_none());
    assert_eq!(
        done.used,
        Room {
            rolled: 2,
            deleted: 2
        }
    );
    assert_eq!(
        files.days(),
        [DAY - 3_800, DAY - 100, DAY - 90, DAY - 80],
        "the two oldest went"
    );
    assert_eq!(
        loaded(&files, DAY - 100).0.resolution_s(),
        3_600,
        "the two oldest minute days rolled"
    );
    assert_eq!(loaded(&files, DAY - 90).0.resolution_s(), 3_600);
    assert_eq!(
        loaded(&files, DAY - 80).0.resolution_s(),
        60,
        "and the third waits"
    );
    // What an hour day costs of the room: nothing.
    let again = files.compact(
        DAY,
        Scope::All,
        Room {
            rolled: 1,
            deleted: 1,
        },
    );
    assert_eq!(
        again.used,
        Room {
            rolled: 1,
            deleted: 1
        }
    );
    assert_eq!(files.days(), [DAY - 100, DAY - 90, DAY - 80]);
}

#[test]
fn a_day_after_today_is_never_touched() {
    let dir = TempDir::new("energy-store");
    let files = files(&dir);
    for day in [DAY + 2, DAY + 4_000] {
        files.save_day(day, &busy_day(day)).unwrap();
    }
    // Whatever the room, and wherever `today` is taken to be.
    let done = files.compact(
        DAY,
        Scope::All,
        Room {
            rolled: u64::MAX,
            deleted: u64::MAX,
        },
    );
    assert_eq!(done.used, Room::default());
    assert_eq!(files.days(), [DAY + 2, DAY + 4_000]);
    assert_eq!(loaded(&files, DAY + 2).0.resolution_s(), 60);
}
