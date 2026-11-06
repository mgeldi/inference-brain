//! The ledger's files: one file per UTC day, the year directories, retention and the writer lock.
//!
//! `<energy dir>/<YYYY>/<YYYY-MM-DD>.json` holds one day's rows (see [`DayFile`] for the shape);
//! `tariff.json` and `energy.lock` stand beside the year directories. A day file is written
//! atomically and private (`platform::fs::write_atomic`), checked when it is read, and rewritten
//! once at one hour per row when it is more than 35 days old; day files older than ten years
//! are deleted. Start at [`DayFiles`]. A file that does not parse is skipped, and today's is
//! moved aside (`<name>.corrupt-<unix_ms>`) so nothing is overwritten blind. No lock of the
//! ledger is held across a call here.

use super::buckets::{Row, Tier};
use super::calendar::{day_name, day_start_s, parse_day_name};
use super::trust::Room;
use super::{EnergyError, Owner};
use crate::platform::fs::{
    Mode, PrivateOpen, lock_contended, lock_exclusive, private_directory, private_file,
    write_atomic,
};
use crate::platform::stdio::error_line;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The directory of the ledger below the log directory.
const ENERGY_DIR: &str = "telemetry/energy";
const LOCK_FILE: &str = "energy.lock";
const TARIFF_FILE: &str = "tariff.json";

const SCHEMA: u32 = 1;
/// The columns of a stored row, in order.
const COLUMNS: [&str; 10] = [
    "start_s",
    "owner",
    "cpu_mj",
    "gpu_mj",
    "recorded_ms",
    "cpu_ms",
    "gpu_ms",
    "cpu_peak_dw",
    "gpu_peak_dw",
    "total_peak_dw",
];
const DAY_S: u32 = 86_400;
/// The most a CPU package or a board may have used per millisecond measured, in millijoules.
const MAX_CPU_MJ_PER_MS: u64 = 2_000;
const MAX_GPU_MJ_PER_MS: u64 = 3_000;
/// Minute files are kept for this many days before they become hour files.
pub(crate) const MINUTE_DAYS: i64 = 35;
/// Day files older than this are deleted.
const KEEP_DAYS: i64 = 3_653;
/// The longest model key a stored owner may name.
const MAX_MODEL_BYTES: usize = 256;

/// How an owner is written in a day file.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum OwnerRecord {
    None,
    Lent,
    Model { model: String },
}

impl OwnerRecord {
    fn of(owner: &Owner) -> Self {
        match owner {
            Owner::None => Self::None,
            Owner::Lent => Self::Lent,
            Owner::Model(model) => Self::Model {
                model: model.clone(),
            },
        }
    }

    fn owner(self) -> Option<Owner> {
        match self {
            Self::None => Some(Owner::None),
            Self::Lent => Some(Owner::Lent),
            Self::Model { model } => {
                (!model.is_empty() && model.len() <= MAX_MODEL_BYTES).then_some(Owner::Model(model))
            }
        }
    }
}

/// The document of one day. Rows are arrays under `columns` so that a minute day is small.
///
/// ```json
/// {"schema":1,"day":"2026-11-01","resolution_s":60,
///  "columns":["start_s","owner","cpu_mj","gpu_mj","recorded_ms","cpu_ms","gpu_ms",
///             "cpu_peak_dw","gpu_peak_dw","total_peak_dw"],
///  "owners":[{"kind":"none"},{"kind":"lent"},{"kind":"model","model":"example-27b"}],
///  "rows":[[0,2,812345,2412345,60000,60000,59000,812,3401,4012]]}
/// ```
#[derive(Serialize, Deserialize)]
struct DayFile {
    schema: u32,
    day: String,
    resolution_s: u32,
    columns: Vec<String>,
    owners: Vec<OwnerRecord>,
    rows: Vec<Vec<u64>>,
}

/// What reading a day found.
#[derive(Debug)]
pub(crate) enum Loaded {
    Missing,
    /// The day, and how many of its rows failed their checks and were dropped.
    Day {
        tier: Tier,
        dropped: usize,
    },
    /// The file exists and cannot be used; the words say why.
    Refused(String),
}

/// A row as the file states it, or `None` when it fails a check.
fn row_of(values: &[u64], owners: usize, resolution_s: u32) -> Option<Row> {
    let [
        start_s,
        owner,
        cpu_mj,
        gpu_mj,
        recorded_ms,
        cpu_ms,
        gpu_ms,
        cpu_peak,
        gpu_peak,
        total_peak,
    ] = <[u64; 10]>::try_from(values).ok()?;
    let narrow = |value: u64| -> Option<u32> { u32::try_from(value).ok() };
    let row = Row {
        start_s: narrow(start_s)?,
        owner: u16::try_from(owner).ok()?,
        cpu_mj,
        gpu_mj,
        recorded_ms: narrow(recorded_ms)?,
        cpu_ms: narrow(cpu_ms)?,
        gpu_ms: narrow(gpu_ms)?,
        cpu_peak_dw: narrow(cpu_peak)?,
        gpu_peak_dw: narrow(gpu_peak)?,
        total_peak_dw: narrow(total_peak)?,
    };
    let sound = row.start_s < DAY_S
        && row.start_s.is_multiple_of(resolution_s)
        && usize::from(row.owner) < owners
        && row.recorded_ms <= resolution_s.saturating_mul(1_000)
        && row.cpu_ms <= row.recorded_ms
        && row.gpu_ms <= row.recorded_ms
        && row.cpu_mj <= MAX_CPU_MJ_PER_MS * u64::from(row.cpu_ms)
        && row.gpu_mj <= MAX_GPU_MJ_PER_MS * u64::from(row.gpu_ms);
    sound.then_some(row)
}

/// The tier a day file states, checked, with the number of rows dropped; or why it is refused.
fn tier_of(file: DayFile, day: i64) -> Result<(Tier, usize), String> {
    if file.schema != SCHEMA {
        return Err("its schema is not 1".into());
    }
    if file.columns != COLUMNS {
        return Err("its columns are not the ones of this version".into());
    }
    if !matches!(file.resolution_s, 60 | 3_600) {
        return Err("its resolution is not 60 or 3600 seconds".into());
    }
    if file.day != day_name(day) {
        return Err("it is the file of another day".into());
    }
    let owners = file
        .owners
        .into_iter()
        .map(OwnerRecord::owner)
        .collect::<Option<Vec<_>>>()
        .ok_or("it names an owner it cannot use")?;
    let total = file.rows.len();
    let mut rows: Vec<Row> = file
        .rows
        .iter()
        .filter_map(|values| row_of(values, owners.len(), file.resolution_s))
        .collect();
    let dropped = total - rows.len();
    rows.sort_by_key(|row| row.start_s);
    let base_s = u64::try_from(day_start_s(day)).unwrap_or(0);
    Ok((
        Tier::from_parts(base_s, file.resolution_s, owners, rows),
        dropped,
    ))
}

/// The bytes of a day file for `tier`.
fn day_bytes(day: i64, tier: &Tier) -> Vec<u8> {
    let file = DayFile {
        schema: SCHEMA,
        day: day_name(day),
        resolution_s: tier.resolution_s(),
        columns: COLUMNS.iter().map(|column| (*column).to_owned()).collect(),
        owners: tier.owners().iter().map(OwnerRecord::of).collect(),
        rows: tier
            .rows()
            .iter()
            .map(|row| {
                vec![
                    u64::from(row.start_s),
                    u64::from(row.owner),
                    row.cpu_mj,
                    row.gpu_mj,
                    u64::from(row.recorded_ms),
                    u64::from(row.cpu_ms),
                    u64::from(row.gpu_ms),
                    u64::from(row.cpu_peak_dw),
                    u64::from(row.gpu_peak_dw),
                    u64::from(row.total_peak_dw),
                ]
            })
            .collect(),
    };
    let mut bytes = crate::protocol::to_json(&file).into_bytes();
    bytes.push(b'\n');
    bytes
}

/// The writer's claim on the directory, kept for as long as the ledger writes.
#[derive(Debug)]
pub(crate) enum Writer {
    /// This process holds the lock; the file stays open as long as the claim does.
    Held(File),
    /// Another process holds it.
    Locked,
}

/// The files of the ledger below one directory.
#[derive(Clone, Debug)]
pub(crate) struct DayFiles {
    dir: PathBuf,
}

impl DayFiles {
    /// The ledger's files below a log directory.
    pub(crate) fn under(log_dir: &Path) -> Self {
        Self {
            dir: log_dir.join(ENERGY_DIR),
        }
    }

    pub(crate) fn tariff_path(&self) -> PathBuf {
        self.dir.join(TARIFF_FILE)
    }

    /// `<dir>/<year>/<day>.json`.
    pub(crate) fn path_of(&self, day: i64) -> PathBuf {
        let name = day_name(day);
        let year = name.split('-').next().unwrap_or("0000").to_owned();
        self.dir.join(year).join(format!("{name}.json"))
    }

    /// Takes the exclusive writer lock of the directory, creating it private. `Locked` when
    /// another process holds the lock.
    pub(crate) fn claim_writer(&self) -> Result<Writer, EnergyError> {
        private_directory(&self.dir).map_err(|source| EnergyError::CreateDir {
            path: self.dir.clone(),
            source,
        })?;
        let path = self.dir.join(LOCK_FILE);
        let lock_error = |source| EnergyError::Lock {
            path: path.clone(),
            source,
        };
        let file = private_file(&path, PrivateOpen::OpenOrCreate).map_err(lock_error)?;
        match lock_exclusive(&file) {
            Ok(()) => Ok(Writer::Held(file)),
            Err(error) if lock_contended(&error) => Ok(Writer::Locked),
            Err(error) => Err(lock_error(error)),
        }
    }

    /// The day in its file, checked.
    pub(crate) fn load_day(&self, day: i64) -> Loaded {
        let path = self.path_of(day);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Loaded::Missing,
            Err(error) => return Loaded::Refused(format!("it cannot be read: {error}")),
        };
        let file: DayFile = match serde_json::from_str(&text) {
            Ok(file) => file,
            Err(error) => return Loaded::Refused(format!("it does not parse: {error}")),
        };
        match tier_of(file, day) {
            Ok((tier, dropped)) => Loaded::Day { tier, dropped },
            Err(reason) => Loaded::Refused(reason),
        }
    }

    /// Writes the day's file atomically.
    pub(crate) fn save_day(&self, day: i64, tier: &Tier) -> Result<(), EnergyError> {
        let path = self.path_of(day);
        write_atomic(&path, &day_bytes(day, tier), Mode::Private)
            .map_err(|source| EnergyError::Write { path, source })
    }

    /// Moves a day's file that cannot be used to `<name>.corrupt-<unix_ms>`, so a new file does
    /// not overwrite it blind. Returns where it went.
    pub(crate) fn set_aside(&self, day: i64, unix_ms: u64) -> Result<PathBuf, EnergyError> {
        let from = self.path_of(day);
        let to = from.with_extension(format!("json.corrupt-{unix_ms}"));
        std::fs::rename(&from, &to).map_err(|source| EnergyError::Rename {
            from,
            to: to.clone(),
            source,
        })?;
        Ok(to)
    }

    /// The days that have a file, oldest first, found by their names.
    pub(crate) fn days(&self) -> Vec<i64> {
        let mut days: Vec<i64> = read_names(&self.dir)
            .into_iter()
            .filter(|name| name.len() == 4 && name.bytes().all(|byte| byte.is_ascii_digit()))
            .flat_map(|year| read_names(&self.dir.join(year)))
            .filter_map(|name| parse_day_name(name.strip_suffix(".json")?))
            .collect();
        days.sort_unstable();
        days
    }

    /// The past days (before `today`) whose file cannot be used, or has rows that failed their
    /// checks, with the reason. Reads every such file; the ledger tells each once.
    pub(crate) fn audit(&self, today: i64) -> Vec<Damaged> {
        self.days()
            .into_iter()
            .filter(|day| *day < today)
            .filter_map(|day| {
                let what = match self.load_day(day) {
                    Loaded::Refused(reason) => format!("cannot be used: {reason}"),
                    Loaded::Day { dropped, .. } if dropped > 0 => {
                        format!("has {dropped} rows that failed their checks")
                    }
                    Loaded::Day { .. } | Loaded::Missing => return None,
                };
                Some(Damaged { day, what })
            })
            .collect()
    }

    /// Hour files for the minute days more than 35 days before `today`, and no files more than ten
    /// years before it: only those, whatever else is in the directory, oldest first, and no more of
    /// each kind than `room` (see `trust::Budget`). A day after `today` is never touched. `today`
    /// must be a day the caller trusts (see `EnergyLedger::compact`). `Scope::Recent` looks only
    /// at the days that just crossed the 35-day line. A day that fails is skipped, and the first
    /// failure is returned after the rest were tried. A file removed is told on the standard error.
    pub(crate) fn compact(&self, today: i64, scope: Scope, room: Room) -> Compacted {
        let mut done = Compacted {
            used: Room::default(),
            error: None,
        };
        let window_start = match scope {
            Scope::All => i64::MIN,
            Scope::Recent => today - MINUTE_DAYS - 5,
        };
        for day in self.days().into_iter().take_while(|day| *day <= today) {
            let age = today - day;
            if age > KEEP_DAYS {
                self.trim(day, room, &mut done);
            } else if age > MINUTE_DAYS && day >= window_start {
                self.roll_up(day, room, &mut done);
            }
        }
        done
    }

    /// Deletes a day past ten years, if `room` still has any for it.
    fn trim(&self, day: i64, room: Room, done: &mut Compacted) {
        if done.used.deleted >= room.deleted {
            return;
        }
        match self.remove_day(day) {
            Ok(()) => done.used.deleted += 1,
            Err(failure) => {
                done.error.get_or_insert(failure);
            }
        }
    }

    /// Rolls a minute day past 35 days up to hours, if `room` still has any for it.
    fn roll_up(&self, day: i64, room: Room, done: &mut Compacted) {
        if done.used.rolled >= room.rolled {
            return;
        }
        match self.compact_day(day) {
            Ok(true) => done.used.rolled += 1,
            Ok(false) => {}
            Err(failure) => {
                done.error.get_or_insert(failure);
            }
        }
    }

    /// Rewrites a minute day at one hour per row, and says so; an hour day or an unusable one is
    /// left alone.
    fn compact_day(&self, day: i64) -> Result<bool, EnergyError> {
        match self.load_day(day) {
            Loaded::Day { tier, .. } if tier.resolution_s() == 60 => {
                self.save_day(day, &tier.compacted()).map(|()| true)
            }
            _ => Ok(false),
        }
    }

    fn remove_day(&self, day: i64) -> Result<(), EnergyError> {
        let path = self.path_of(day);
        std::fs::remove_file(&path).map_err(|source| EnergyError::Remove {
            path: path.clone(),
            source,
        })?;
        error_line!(
            "[inference-brain] energy history: removed {}: more than ten years old",
            path.display()
        );
        Ok(())
    }
}

/// What a compaction did: the files it rolled up and deleted, and the first failure.
#[derive(Debug)]
pub(crate) struct Compacted {
    pub used: Room,
    pub error: Option<EnergyError>,
}

/// A past day's file that cannot be used, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Damaged {
    pub day: i64,
    pub what: String,
}

/// Which old days a compaction looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every day with a file: when the ledger opens.
    All,
    /// The days that just crossed the line: at a day roll.
    Recent,
}

/// The names in a directory; none for a directory that is not there.
fn read_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect()
}
