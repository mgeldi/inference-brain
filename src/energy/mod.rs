//! CPU-package and GPU-board energy over time, while the daemon runs, priced from the tariff.
//!
//! [`EnergyLedger`] is the shared handle. A sampler thread (`control_plane::energy`) reads the
//! sensors once a second, [`meter::Meter`] turns two readings into a [`meter::Tick`], and
//! [`EnergyLedger::add`] puts it into the tiers: ten-second rows for the last two hours (memory
//! only) and one-minute rows for the UTC day, which [`store`] keeps in one file per day (minutes
//! for 35 days, then hours for ten years). Every row carries who had the machine ([`Owner`]).
//! [`query`] turns rows into a history answer, priced at the price in force when each row began
//! ([`tariff`]); [`rate`] turns a model's request evidence into a cost per million tokens. Time
//! the daemon did not run is not recorded and is never filled in. Retention and roll-up follow the
//! clock only while it agrees with the data and with the boot clock ([`trust`], [`watch`]).
//!
//! Start at [`EnergyLedger::add`], [`EnergyLedger::flush`] and [`EnergyLedger::history`].
//!
//! Locks: `writer` is taken before `state`; it serializes the writes of files (a flush, a
//! compaction, the tariff) and is held across them, as `model_history`'s writer is. `state` is a
//! leaf: nothing else is locked while it is held and no file is touched under it, so a file is
//! read, set aside or loaded before `state` is taken and written after it is let go. Every lock
//! is taken with `*_recover()`.

pub(crate) mod buckets;
pub(crate) mod calendar;
pub(crate) mod claim;
pub(crate) mod meter;
pub(crate) mod query;
pub(crate) mod rate;
pub(crate) mod store;
pub(crate) mod tariff;
mod trust;
pub(crate) mod watch;

#[cfg(test)]
mod buckets_tests;
#[cfg(test)]
mod calendar_tests;
#[cfg(test)]
mod ledger_tests;
#[cfg(test)]
mod meter_tests;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod rate_tests;
#[cfg(test)]
mod retention_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tariff_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod watch_tests;

use crate::platform::stdio::error_line;
use crate::protocol::energy::{
    CpuSourceKind, EnergyDto, EnergyErrorDto, EnergyHistoryDto, EnergyPersistenceDto, HistoryQuery,
    PersistenceStatus, SourcesDto, TariffAppliedDto, TariffDto,
};
use crate::sync::LockExt;
use buckets::Tier;
use claim::{ClaimWaiter, RealClaimWaiter};
use meter::Tick;
use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use store::{Damaged, DayFiles, Loaded, Scope, Writer};
use tariff::{Currency, Tariff, TariffChange, TariffError, TariffFileError};
use trust::{Budget, Trust};
use watch::ClockState;

/// How long the fine tier is kept, in seconds.
const FINE_KEEP_S: u64 = 2 * 3_600;
/// The width of a fine row and of a day row, in seconds.
const FINE_S: u32 = 10;
const MINUTE_S: u32 = 60;
/// How often dirty rows are written, in milliseconds of the ledger's own clock (its last tick).
const FLUSH_EVERY_MS: u64 = 60_000;
/// The most finished days that wait for a write that keeps failing.
const MAX_PENDING_DAYS: usize = 40;

/// `value` rounded to `decimals` places: the precision the documents state their figures in.
pub(crate) fn round_to(value: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    (value * scale).round() / scale
}

/// Who had the machine for the time a row covers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Owner {
    /// No model process ran: nothing loaded, or a model asleep.
    None,
    /// The card was lent to another program.
    Lent,
    /// A model, by its catalog key. The approval sidecar is counted with its primary model.
    Model(String),
}

/// What the ledger could not do.
#[derive(Debug, thiserror::Error)]
pub(crate) enum EnergyError {
    #[error("the range would need {count} buckets; at most {max} are served")]
    TooManyBuckets { count: usize, max: usize },
    #[error("cannot create {}: {source}", .path.display())]
    CreateDir { path: PathBuf, source: io::Error },
    #[error("cannot lock {}: {source}", .path.display())]
    Lock { path: PathBuf, source: io::Error },
    #[error("cannot write {}: {source}", .path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("cannot remove {}: {source}", .path.display())]
    Remove { path: PathBuf, source: io::Error },
    #[error("cannot move {} to {}: {source}", .from.display(), .to.display())]
    Rename {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
}

/// Whether a flush writes what is dirty now, or only what is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Force {
    Yes,
    No,
}

/// Why a tariff change did not happen.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TariffApplyError {
    #[error(transparent)]
    Refused(#[from] TariffError),
    #[error(transparent)]
    NotSaved(#[from] TariffFileError),
    /// The ledger settled for `Locked`: it is not the writer, so a price applied now would be
    /// replaced when it takes the lock over. The change is refused until the ledger is `writable`.
    #[error("the energy ledger is not the writer; the price cannot be kept until it is writable")]
    Locked,
}

/// The price in force now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Price {
    pub per_kwh: f64,
    pub currency: Currency,
}

/// A UTC day that began, and whether the clock that began it may drive retention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DayRoll {
    pub day: i64,
    pub trusted: bool,
}

/// A pass of retention and roll-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// When the sampler starts: every day with a file.
    Start { now_ms: u64, boot: Duration },
    /// At a day roll: the days that just crossed the 35-day line.
    Roll {
        now_ms: u64,
        boot: Duration,
        trusted: bool,
    },
}

/// Something the ledger has to say once: the plane records it as an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// The clock reads `ahead_ms` after the newest data, too far to drive retention.
    ClockAhead { ahead_ms: u64 },
    /// A past day's file cannot be used, or has rows that failed their checks.
    DayDamaged { day: i64, what: String },
    /// A day file is dated more than a day after the clock now: left where it is, and not counted
    /// as data the clock is measured against.
    DayAhead { day: i64 },
}

/// What the plane publishes of the ledger, copied under one lock.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Facts {
    /// The dashboard's `energy` component.
    pub dto: EnergyDto,
    pub price: Option<Price>,
    /// Grows on every change of the timeline.
    pub tariff_revision: u64,
}

/// A failure the ledger reports, with its stable code.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Failure {
    code: &'static str,
    message: String,
}

impl Failure {
    fn dto(&self) -> EnergyErrorDto {
        EnergyErrorDto {
            code: self.code.to_owned(),
            message: self.message.clone(),
        }
    }
}

/// The UTC day the rows are being added to.
struct Today {
    day: i64,
    tier: Tier,
    /// Rows changed since the last write, and which change the last write covered.
    dirty: bool,
    revision: u64,
}

impl Today {
    fn empty(day: i64) -> Self {
        Self::of(day, Tier::new(day_base(day), MINUTE_S))
    }

    fn of(day: i64, tier: Tier) -> Self {
        Self {
            day,
            tier,
            dirty: false,
            revision: 0,
        }
    }
}

fn day_base(day: i64) -> u64 {
    u64::try_from(calendar::day_start_s(day)).unwrap_or(0)
}

/// What a ledger that just took the writer lock over carries into its state: the lock it now
/// holds and the merged rows of the days it has, with the time and its oldest own row.
struct Takeover {
    lock: File,
    now_ms: u64,
    today: (i64, Tier),
    pending: Vec<(i64, Tier)>,
    first_ms: Option<u64>,
}

struct State {
    fine: Tier,
    today: Today,
    /// Days that are not today's and are not on disk yet.
    pending: Vec<(i64, Tier)>,
    tariff: Option<Tariff>,
    tariff_revision: u64,
    tariff_error: Option<Failure>,
    status: PersistenceStatus,
    /// The writer lock of the directory, held while this ledger writes; `None` for a ledger that
    /// settled for `Locked` and takes the lock over at a flush.
    writer_lock: Option<File>,
    store_error: Option<Failure>,
    sources: SourcesDto,
    first_ms: Option<u64>,
    last_tick_ms: u64,
    last_attempt_ms: u64,
    /// Whether the clock may drive retention, how much history this run may consume, and whether
    /// the wall clock is jumped now (its ticks are then recorded but teach `trust` nothing).
    trust: Trust,
    budget: Budget,
    clock_jumped: bool,
    /// What waits to be told, and the damaged days already told.
    notices: Vec<Notice>,
    damaged_told: BTreeSet<i64>,
}

/// What a flush writes.
struct FlushJob {
    days: Vec<(i64, Tier)>,
    today_revision: u64,
    today: i64,
}

/// The shared energy ledger.
pub(crate) struct EnergyLedger {
    files: Option<DayFiles>,
    writer: Mutex<()>,
    state: Mutex<State>,
}

impl EnergyLedger {
    /// A ledger that keeps nothing past the daemon: no directory.
    pub(crate) fn memory_only(now_ms: u64) -> Self {
        Self::build(None, None, PersistenceStatus::MemoryOnly, now_ms)
    }

    /// The ledger of the log directory `log_dir`, or a memory-only one without it.
    ///
    /// The writer lock decides: held by another daemon the ledger waits for it as long as the
    /// claim policy allows (a quick `ib restart` releases it within that), then is memory-only and
    /// says `locked`, keeping the directory so a later flush can take the lock over; a directory
    /// that cannot be made says `failed`. With the lock, the tariff and today's file are read, and
    /// the oldest day is found by the files' names.
    pub(crate) fn open(log_dir: Option<&Path>, now_ms: u64) -> Self {
        Self::open_with(log_dir, now_ms, &RealClaimWaiter)
    }

    /// [`open`](Self::open) with the claim policy of `waiter` stated: the production policy is
    /// [`RealClaimWaiter`], a test installs one that sleeps no real time.
    pub(crate) fn open_with(log_dir: Option<&Path>, now_ms: u64, waiter: &dyn ClaimWaiter) -> Self {
        let Some(log_dir) = log_dir else {
            return Self::memory_only(now_ms);
        };
        let files = DayFiles::under(log_dir);
        match waiter.await_claim(&files) {
            Ok(Writer::Held(lock)) => Self::open_writer(files, lock, now_ms),
            Ok(Writer::Locked) => Self::build(Some(files), None, PersistenceStatus::Locked, now_ms),
            Err(error) => {
                error_line!("[inference-brain] energy history is not kept: {error}");
                let ledger = Self::build(None, None, PersistenceStatus::Failed, now_ms);
                ledger.state.lock_recover().store_error = Some(Failure {
                    code: "energy_not_saved",
                    message: error.to_string(),
                });
                ledger
            }
        }
    }

    fn build(
        files: Option<DayFiles>,
        lock: Option<File>,
        status: PersistenceStatus,
        now_ms: u64,
    ) -> Self {
        let day = calendar::utc_day(now_ms);
        Self {
            files,
            writer: Mutex::new(()),
            state: Mutex::new(State {
                fine: Tier::new(0, FINE_S),
                today: Today::empty(day),
                pending: Vec::new(),
                tariff: None,
                tariff_revision: 0,
                tariff_error: None,
                status,
                writer_lock: lock,
                store_error: None,
                sources: SourcesDto::default(),
                first_ms: None,
                last_tick_ms: now_ms,
                last_attempt_ms: now_ms,
                trust: Trust::default(),
                budget: Budget::default(),
                clock_jumped: false,
                notices: Vec::new(),
                damaged_told: BTreeSet::new(),
            }),
        }
    }

    fn open_writer(files: DayFiles, lock: File, now_ms: u64) -> Self {
        let tariff = load_tariff(&files);
        let day = calendar::utc_day(now_ms);
        let today = settle_day(&files, day, now_ms);
        let first_ms = oldest_ms(&files);
        let (newest_ms, ahead) = newest_data(&files, now_ms);
        let ledger = Self::build(Some(files), Some(lock), PersistenceStatus::Writable, now_ms);
        {
            let mut state = ledger.state.lock_recover();
            state.today = today;
            state.first_ms = first_ms;
            state.trust = Trust::found(newest_ms);
            state
                .notices
                .extend(ahead.into_iter().map(|day| Notice::DayAhead { day }));
            apply_tariff_result(&mut state, tariff);
        }
        ledger
    }

    /// Notes where the CPU's energy comes from (`rapl`, `hwmon`); `None` for a PC without a
    /// reading.
    pub(crate) fn set_cpu_source(&self, word: Option<&str>) {
        self.state.lock_recover().sources.cpu = word.and_then(CpuSourceKind::from_word);
    }

    /// Puts a tick into the tiers. Returns the day the tick began, when it began one, and whether
    /// the clock was close enough to the newest data (before this tick) to drive retention.
    pub(crate) fn add(&self, tick: &Tick) -> Option<DayRoll> {
        let day = calendar::utc_day(tick.at_ms);
        let loaded = self.load_if_new_day(day, tick.at_ms);
        let mut state = self.state.lock_recover();
        let roll = loaded.map(|loaded| {
            let trusted = state.trust.trusts(tick.at_ms);
            if !trusted {
                // Said here, while the newest data is still what it was before this tick.
                state.note_clock_ahead(tick.at_ms);
            }
            state.roll(day, loaded, self.files.is_some());
            DayRoll { day, trusted }
        });
        state.record(tick);
        roll
    }

    /// When the tick belongs to another UTC day than today's: what its file holds, read here,
    /// before the lock (`Some(None)` without files); `None` when the day is today. A ledger that
    /// settled for `Locked` starts a fresh in-memory day; it reads the file only when it takes
    /// the writer lock.
    fn load_if_new_day(&self, day: i64, now_ms: u64) -> Option<Option<Today>> {
        if self.state.lock_recover().today.day == day {
            return None;
        }
        Some(self.day_files().map(|files| settle_day(files, day, now_ms)))
    }

    /// Writes what is due, or with [`Force::Yes`] everything dirty: the days that finished and
    /// today's rows. A ledger that settled for `Locked` first tries to take the writer lock over
    /// (cheap, non-blocking) and, when it does, writes from then on as a writer. On success the
    /// ledger is `writable`; on a failure the rows stay dirty and the next flush tries again.
    /// Only the sampler thread calls this (and the daemon at stop).
    pub(crate) fn flush(&self, force: Force) -> Result<(), EnergyError> {
        let Some(files) = &self.files else {
            return Ok(());
        };
        let _writer = self.writer.lock_recover();
        if !self.writer_after_attempt(files) {
            return Ok(());
        }
        let Some(job) = self.state.lock_recover().begin_flush(force) else {
            return Ok(());
        };
        let mut written = Vec::new();
        let mut failure = None;
        for (day, tier) in &job.days {
            match files.save_day(*day, tier) {
                Ok(()) => written.push(*day),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        self.state
            .lock_recover()
            .finish_flush(&job, &written, failure.as_ref());
        failure.map_or(Ok(()), Err)
    }

    /// The ledger's day files, when it holds the writer lock: a ledger without the lock (one that
    /// settled for `Locked`, or whose claim failed) neither reads nor writes them until it takes
    /// the lock over. Ownership decides, not the published status: a writer whose save failed is
    /// `Failed` and still holds the lock, and a ledger whose claim failed is `Failed` and holds none.
    fn day_files(&self) -> Option<&DayFiles> {
        let files = self.files.as_ref()?;
        self.holds_lock().then_some(files)
    }

    /// Whether this ledger holds the writer lock of its directory.
    fn holds_lock(&self) -> bool {
        self.state.lock_recover().writer_lock.is_some()
    }

    /// Whether the ledger holds the writer lock after this attempt: a writer already does; a
    /// ledger that settled for `Locked` tries the claim once (cheap, non-blocking) and, when the
    /// other daemon has let go, takes it over.
    fn writer_after_attempt(&self, files: &DayFiles) -> bool {
        if self.holds_lock() {
            return true;
        }
        match files.claim_writer() {
            Ok(Writer::Held(lock)) => {
                self.take_over(files, lock);
                true
            }
            Ok(Writer::Locked) => false,
            Err(error) => {
                self.store_claim_failure(&error);
                false
            }
        }
    }

    /// The claim of the writer lock failed (it was not held): the store itself is broken. The
    /// ledger goes to `Failed` with the error told, and says so once (not on every flush).
    fn store_claim_failure(&self, error: &EnergyError) {
        let mut state = self.state.lock_recover();
        let first = state.store_error.is_none();
        state.store_error = Some(Failure {
            code: "energy_store_failed",
            message: error.to_string(),
        });
        state.status = PersistenceStatus::Failed;
        drop(state);
        if first {
            error_line!(
                "[inference-brain] energy history: the writer could not be claimed: {error}"
            );
        }
    }

    /// A ledger that just took the writer lock becomes a writer: it loads what the writer before
    /// left on disk for the days it has rows for, merges its own rows in (never overwriting them),
    /// and keeps the lock. Called from [`flush`](Self::flush), on the sampler thread.
    fn take_over(&self, files: &DayFiles, lock: File) {
        let (now_ms, today, pending, first_ms) = {
            let state = self.state.lock_recover();
            (
                state.last_tick_ms,
                (state.today.day, state.today.tier.clone()),
                state.pending.clone(),
                state.first_ms,
            )
        };
        let (today, pending) = settle_merged(files, now_ms, today, pending);
        self.adopt(
            files,
            Takeover {
                lock,
                now_ms,
                today,
                pending,
                first_ms,
            },
        );
    }

    /// What a ledger that took the lock over adopts from the disk, into its state: the merged open
    /// day and pending days, the oldest and newest data, the tariff, and the `writable` status.
    fn adopt(&self, files: &DayFiles, takeover: Takeover) {
        let oldest = oldest_ms(files);
        // Only the days ahead are taken (as notices); the newest data does not teach the trust.
        let (_, ahead) = newest_data(files, takeover.now_ms);
        let tariff = load_tariff(files);
        let mut state = self.state.lock_recover();
        state.writer_lock = Some(takeover.lock);
        state.status = PersistenceStatus::Writable;
        state.today.tier = takeover.today.1;
        state.pending = takeover.pending;
        state.first_ms = merged_first(takeover.first_ms, oldest);
        // The trust learns nothing from the takeover: the run's own ticks taught it, under the
        // clock watch, and data the writer before left is not taken as proof the clock is right.
        state
            .notices
            .extend(ahead.into_iter().map(|day| Notice::DayAhead { day }));
        // The adopted on-disk timeline may differ from the one in memory (a locked ledger kept
        // none): the docs promise the revision grows on every change of the timeline.
        if let Ok(adopted) = &tariff
            && state.tariff.as_ref() != adopted.as_ref()
        {
            state.tariff_revision = state.tariff_revision.saturating_add(1);
        }
        apply_tariff_result(&mut state, tariff);
    }

    /// Rewrites minute days more than 35 days old as hour days and deletes the days more than ten
    /// years old, by the date of `pass`, and only when that clock is trusted (see `trust`): an
    /// untrusted pass touches no file, and says so once. However trusted, a run consumes no more
    /// files than the boot clock says days have passed (`trust::Budget`). Files only.
    pub(crate) fn compact(&self, pass: Pass) -> Result<(), EnergyError> {
        let Some(files) = self.day_files() else {
            return Ok(());
        };
        // Real time is counted from the first pass of the run, whether or not the clock is trusted.
        let (Pass::Start { boot, .. } | Pass::Roll { boot, .. }) = pass;
        self.state.lock_recover().budget.begin(boot);
        let (now_ms, scope, room) = match pass {
            Pass::Start { now_ms, boot } => {
                let mut state = self.state.lock_recover();
                let trusted = state.trust.trusts(now_ms);
                if !trusted {
                    state.note_clock_ahead(now_ms);
                }
                (
                    now_ms,
                    Scope::All,
                    trusted.then(|| state.budget.start(boot)),
                )
            }
            // The roll said so already, when it was told to be untrusted.
            Pass::Roll {
                now_ms,
                boot,
                trusted,
            } => (
                now_ms,
                Scope::Recent,
                trusted.then(|| self.state.lock_recover().budget.roll(boot)),
            ),
        };
        let Some(room) = room else {
            return Ok(());
        };
        let done = {
            let _writer = self.writer.lock_recover();
            files.compact(calendar::utc_day(now_ms), scope, room)
        };
        if matches!(pass, Pass::Roll { .. }) {
            // The start pass has an allowance of its own.
            self.state.lock_recover().budget.spend(done.used);
        }
        done.error.map_or(Ok(()), Err)
    }

    /// What the wall clock does, as the sampler's watch sees it at a sample. A jumped clock still
    /// records, but what it writes teaches the ledger nothing about what the clock should read; a
    /// clock the watch re-anchors is taken as right from `wall_ms` on.
    pub(crate) fn note_clock(&self, state: ClockState, wall_ms: u64) {
        let mut ledger = self.state.lock_recover();
        match state {
            // A clock that agrees with the boot clock has reached `wall_ms` in real time, a
            // suspend included: that is how far the ledger knows the data may reach.
            ClockState::Steady => {
                ledger.clock_jumped = false;
                ledger.trust.saw(wall_ms);
            }
            ClockState::Jumped => ledger.clock_jumped = true,
            ClockState::Reanchored => {
                ledger.clock_jumped = false;
                ledger.trust.reanchor(wall_ms);
            }
        }
    }

    /// Reads every past day's file once and notes the ones that cannot be used. Files only; a
    /// ledger that settled for `Locked` reads nothing until it takes the writer lock.
    pub(crate) fn audit(&self, now_ms: u64) {
        let Some(files) = self.day_files() else {
            return;
        };
        let found = files.audit(calendar::utc_day(now_ms));
        let mut state = self.state.lock_recover();
        for damaged in found {
            state.note_damaged(damaged);
        }
    }

    /// What the ledger has to say, once each, since the last call.
    pub(crate) fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut self.state.lock_recover().notices)
    }

    /// The price in force and what the dashboard says of the ledger.
    pub(crate) fn facts(&self) -> Facts {
        self.state.lock_recover().facts()
    }

    /// The price timeline as `GET /energy/tariff` states it.
    pub(crate) fn tariff(&self) -> TariffDto {
        self.state.lock_recover().tariff_dto()
    }

    /// Applies a change to the price timeline. The file is written first and the timeline
    /// swapped only when that worked, so a failed write leaves the tariff as it was.
    pub(crate) fn apply_tariff(
        &self,
        change: &TariffChange,
        now_ms: u64,
    ) -> Result<TariffAppliedDto, TariffApplyError> {
        let _writer = self.writer.lock_recover();
        // A ledger with files and without the writer lock is not the writer: a price applied now
        // would be replaced by the on-disk timeline when it takes the lock over, so the change is
        // refused until it holds the lock. A ledger kept in memory alone has no files to own.
        if self.files.is_some() && !self.holds_lock() {
            return Err(TariffApplyError::Locked);
        }
        let current = self.state.lock_recover().tariff.clone();
        let (next, applied) = tariff::apply(current, change, now_ms)?;
        let changed = applied == tariff::Applied::Changed;
        // Only the writer persists the price.
        if changed && let Some(files) = self.day_files() {
            tariff::save(&files.tariff_path(), next.as_ref())?;
        }
        let mut state = self.state.lock_recover();
        if changed {
            state.tariff = next;
            state.tariff_revision = state.tariff_revision.saturating_add(1);
            state.tariff_error = None;
        }
        Ok(TariffAppliedDto {
            tariff: state.tariff_dto(),
            applied: changed,
        })
    }

    /// The answer of `GET /energy/history`.
    pub(crate) fn history(
        &self,
        query: HistoryQuery,
        env: &query::Env<'_>,
    ) -> Result<EnergyHistoryDto, EnergyError> {
        let step = query::served_step(&query, env.now_ms);
        let snapshot = self.state.lock_recover().snapshot(step);
        // The past days are read from disk only while this ledger holds the writer lock.
        let answer = query::history(&snapshot, self.day_files(), query, env)?;
        if !answer.damaged.is_empty() {
            let mut state = self.state.lock_recover();
            for damaged in answer.damaged {
                state.note_damaged(damaged);
            }
        }
        Ok(answer.dto)
    }
}

/// Today's tier from its file: the rows it holds, or a new day. A file that cannot be used is
/// moved aside; rows that failed their checks are told once.
fn settle_day(files: &DayFiles, day: i64, now_ms: u64) -> Today {
    match files.load_day(day) {
        Loaded::Missing => Today::empty(day),
        Loaded::Day { tier, dropped } => {
            if dropped > 0 {
                error_line!(
                    "[inference-brain] energy history: {dropped} rows of {} failed their checks and were dropped",
                    files.path_of(day).display()
                );
            }
            Today::of(day, tier)
        }
        Loaded::Refused(reason) => {
            let path = files.path_of(day);
            match files.set_aside(day, now_ms) {
                Ok(to) => error_line!(
                    "[inference-brain] energy history: {} {reason}; kept as {}",
                    path.display(),
                    to.display()
                ),
                Err(error) => error_line!("[inference-brain] energy history: {error}"),
            }
            Today::empty(day)
        }
    }
}

/// The open day and the pending days, each loaded from disk and merged with the rows the run
/// recorded while it waited for the lock: the figures are summed, so the writer before's rows are
/// never overwritten. Only the rows strictly after the newest row on disk are taken: the rows the
/// other writer already covered (the same minutes it wrote) would count that energy twice.
fn settle_merged(
    files: &DayFiles,
    now_ms: u64,
    today: (i64, Tier),
    pending: Vec<(i64, Tier)>,
) -> ((i64, Tier), Vec<(i64, Tier)>) {
    let merge = |(day, rows): (i64, Tier)| {
        let settled = settle_day(files, day, now_ms);
        let mut tier = settled.tier;
        let newest_on_disk = tier.rows().last().map(|row| row.start_s);
        tier.merge_after(&rows, newest_on_disk);
        (day, tier)
    };
    (merge(today), pending.into_iter().map(merge).collect())
}

/// The tariff from its file, with a failure told on the standard error and returned.
fn load_tariff(files: &DayFiles) -> Result<Option<Tariff>, TariffFileError> {
    match tariff::load(&files.tariff_path()) {
        Ok(tariff) => Ok(tariff),
        Err(error) => {
            error_line!("[inference-brain] electricity price not used: {error}");
            Err(error)
        }
    }
}

/// The tariff, or why it could not be read, into the state.
fn apply_tariff_result(state: &mut State, tariff: Result<Option<Tariff>, TariffFileError>) {
    match tariff {
        Ok(tariff) => state.tariff = tariff,
        Err(error) => {
            state.tariff_error = Some(Failure {
                code: "tariff_unreadable",
                message: error.to_string(),
            });
        }
    }
}

/// The start of the oldest row the ledger knows of: its own rows and the files' whichever is
/// earlier.
fn merged_first(own: Option<u64>, oldest: Option<u64>) -> Option<u64> {
    match (own, oldest) {
        (Some(own), Some(oldest)) => Some(own.min(oldest)),
        (own, oldest) => own.or(oldest),
    }
}

/// The start of the oldest row on disk, found by the files' names and the first file's rows; the
/// start of its day when the file cannot be read.
fn oldest_ms(files: &DayFiles) -> Option<u64> {
    let day = *files.days().first()?;
    let start_ms = u64::try_from(calendar::day_start_s(day)).unwrap_or(0) * 1_000;
    match files.load_day(day) {
        Loaded::Day { tier, .. } => tier.rows().first().map(|row| tier.start_ms(row)),
        Loaded::Missing | Loaded::Refused(_) => Some(start_ms),
    }
}

/// The end of the newest day file that is not from the future, and the days of the files that are
/// (dated more than a day after `now_ms`): those stay where they are and are not data the clock
/// is measured against.
fn newest_data(files: &DayFiles, now_ms: u64) -> (Option<u64>, Vec<i64>) {
    let limit = calendar::utc_day(now_ms.saturating_add(86_400_000));
    let (past, ahead): (Vec<i64>, Vec<i64>) =
        files.days().into_iter().partition(|day| *day <= limit);
    (past.last().map(|day| day_end_ms(*day)), ahead)
}

/// The end of a UTC day in Unix milliseconds.
fn day_end_ms(day: i64) -> u64 {
    day_base(day.saturating_add(1)).saturating_mul(1_000)
}

impl State {
    fn record(&mut self, tick: &Tick) {
        self.fine.add(tick);
        self.fine
            .drop_before((tick.at_ms / 1_000).saturating_sub(FINE_KEEP_S));
        self.today.tier.add(tick);
        self.last_tick_ms = tick.at_ms;
        if !self.clock_jumped {
            self.trust.saw(tick.at_ms);
        }
        self.sources.gpu = tick.gpu_source.or(self.sources.gpu);
        // A tick with neither part (a PC with no sensor, a sensor that could not be read) is coverage
        // and nothing else: it is kept in memory and goes out with the next tick that measured
        // something, but it neither makes a file to write nor says that anything was recorded.
        if tick.cpu.is_none() && tick.gpu.is_none() {
            return;
        }
        self.today.dirty = true;
        self.today.revision = self.today.revision.saturating_add(1);
        let began_ms = tick
            .at_ms
            .saturating_sub(crate::units::f64_to_u64_saturating(tick.seconds * 1_000.0));
        self.first_ms = Some(self.first_ms.map_or(began_ms, |first| first.min(began_ms)));
    }

    /// Notes that the clock is too far ahead of the data for a pass of retention, the first time.
    fn note_clock_ahead(&mut self, now_ms: u64) {
        if let Some(ahead_ms) = self.trust.tell_once(now_ms) {
            self.notices.push(Notice::ClockAhead { ahead_ms });
        }
    }

    /// Notes a damaged day, the first time it is seen.
    fn note_damaged(&mut self, damaged: Damaged) {
        if self.damaged_told.insert(damaged.day) {
            self.notices.push(Notice::DayDamaged {
                day: damaged.day,
                what: damaged.what,
            });
        }
    }

    /// Makes `day` today. The day that ends goes on the list of days to write, when there is
    /// anywhere to write it; the new day is the one the caller read, unless it is still waiting
    /// on that list.
    fn roll(&mut self, day: i64, loaded: Option<Today>, writes: bool) {
        let next = match self.pending.iter().position(|(pending, _)| *pending == day) {
            Some(index) => {
                let (day, tier) = self.pending.remove(index);
                let mut today = Today::of(day, tier);
                today.dirty = true;
                today
            }
            None => loaded.unwrap_or_else(|| Today::empty(day)),
        };
        let ended = std::mem::replace(&mut self.today, next);
        if writes && ended.dirty {
            self.pending.retain(|(pending, _)| *pending != ended.day);
            self.pending.push((ended.day, ended.tier));
            let over = self.pending.len().saturating_sub(MAX_PENDING_DAYS);
            self.pending.drain(..over);
        }
    }

    /// What a flush writes, when one is due. Everything dirty goes at a forced flush; otherwise a
    /// finished day goes at once, unless the last write failed (then it waits for the minute, like
    /// today's rows), and today's rows go every minute.
    fn begin_flush(&mut self, force: Force) -> Option<FlushJob> {
        let minute = self.last_tick_ms.saturating_sub(self.last_attempt_ms) >= FLUSH_EVERY_MS
            || self.last_tick_ms < self.last_attempt_ms;
        let finished_due = !self.pending.is_empty()
            && (force == Force::Yes || minute || self.status != PersistenceStatus::Failed);
        let today_due = self.today.dirty && (force == Force::Yes || minute);
        if !(finished_due || today_due) {
            return None;
        }
        self.last_attempt_ms = self.last_tick_ms;
        let mut days = self.pending.clone();
        if self.today.dirty {
            days.push((self.today.day, self.today.tier.clone()));
        }
        Some(FlushJob {
            days,
            today_revision: self.today.revision,
            today: self.today.day,
        })
    }

    fn finish_flush(&mut self, job: &FlushJob, written: &[i64], failure: Option<&EnergyError>) {
        self.pending.retain(|(day, _)| !written.contains(day));
        if written.contains(&job.today) && self.today.revision == job.today_revision {
            self.today.dirty = false;
        }
        match failure {
            None => {
                self.status = PersistenceStatus::Writable;
                self.store_error = None;
            }
            Some(error) => {
                self.status = PersistenceStatus::Failed;
                self.store_error = Some(Failure {
                    code: "energy_not_saved",
                    message: error.to_string(),
                });
            }
        }
    }

    fn price(&self) -> Option<Price> {
        let tariff = self.tariff.as_ref()?;
        Some(Price {
            per_kwh: tariff.current().per_kwh.get(),
            currency: tariff.currency(),
        })
    }

    fn facts(&self) -> Facts {
        let tariff = self.tariff.as_ref().map(|tariff| {
            let current = tariff.current();
            crate::protocol::energy::DashboardTariffDto {
                per_kwh: current.per_kwh.get(),
                currency: tariff.currency().to_string(),
                since_ms: current.from_ms,
            }
        });
        Facts {
            dto: EnergyDto {
                tariff,
                sources: self.sources,
                persistence: EnergyPersistenceDto {
                    status: self.status,
                    error: self
                        .store_error
                        .as_ref()
                        .or(self.tariff_error.as_ref())
                        .map(Failure::dto),
                },
                recorded_since_ms: self.first_ms,
            },
            price: self.price(),
            tariff_revision: self.tariff_revision,
        }
    }

    fn tariff_dto(&self) -> TariffDto {
        match &self.tariff {
            Some(tariff) => tariff.dto(self.tariff_revision),
            None => tariff::empty_dto(self.tariff_revision),
        }
    }

    fn snapshot(&self, step: crate::protocol::energy::Step) -> query::Snapshot {
        let fine_only = step == crate::protocol::energy::Step::TenSeconds;
        let days = if fine_only {
            Vec::new()
        } else {
            let mut days = self.pending.clone();
            days.push((self.today.day, self.today.tier.clone()));
            days
        };
        query::Snapshot {
            fine: fine_only.then(|| self.fine.clone()),
            days,
            tariff: self.tariff.clone(),
            sources: self.sources,
        }
    }
}
