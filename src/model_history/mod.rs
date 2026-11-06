//! The measured speed of each launch profile, kept across restarts: tokens and seconds, sessions,
//! peak VRAM and request electricity per (model, profile id). `lookup` and `all_profiles` give
//! `/models` (each row's `performance_history`) and `/stats` their tokens per second.
//!
//! A reader that only looks — the product's pair recommendation, which shows this PC's own figures —
//! asks `look::read_profiles`: the same loader and the same checks, without the writer lock and
//! without a directory made. `open` is for the one who writes.
//!
//! A session is one model process of one lifecycle generation. `observe` and `observe_electricity`
//! add only the growth of a snapshot's cumulative counters since the last look, so a repeated poll,
//! a stale session or a restarted counter cannot add work twice or take it away. They work on
//! copies (`update_active`) and leave the history as it was when an update fails.
//!
//! The document is `telemetry/model-speeds.json`, written only by the daemon that holds the writer
//! lock (retried briefly); another one reports `ReadOnly`. `flush` writes when something is unsaved
//! and `FLUSH_DEBOUNCE_MS` has passed, or at once after a session that contributed ends.
//!
//! Locks: `writer` is taken before `state`; the write holds `writer` only, and `state` is never
//! held across file I/O.

use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::model_profile::ProfileDescriptor;
use crate::performance::{PerformanceSessionIdentity, PerformanceSnapshot, finite_rate};
use crate::sync::LockExt;
use crate::units::{Generation, Pid};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::{self, Formatter};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod error;
mod import;
mod import_files;
mod look;
mod paths;
mod wire;
pub(crate) use error::{Counter, HistoryError};
pub(crate) use import::{Counters, CurrentLaunch, ImportReport};
pub(crate) use import_files::{Claim, ImportFileError, claim_writer, prepare, require_absent};
pub(crate) use look::read_profiles;
pub(crate) use paths::history_path;

const DOCUMENT_VERSION: u32 = 1;
const MAX_DOCUMENT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PROFILES: usize = 1024;
const MAX_MODEL_BYTES: usize = 1024;
const MAX_PROFILE_LABEL_BYTES: usize = 1024;
const FLUSH_DEBOUNCE_MS: u64 = 30_000;
/// How long a contended writer lock is retried before the history opens read-only. A child that
/// another thread of this process is starting holds a copy of every descriptor until it execs, so
/// a lock this process has just released can look taken for that moment.
const WRITER_LOCK_ATTEMPTS: u32 = 20;
const WRITER_LOCK_RETRY: std::time::Duration = std::time::Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PersistenceStatus {
    Writable,
    ReadOnly,
    MemoryOnly,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PersistenceView {
    pub status: PersistenceStatus,
    pub path: Option<PathBuf>,
    pub last_saved_ms: Option<u64>,
    pub dirty: bool,
    pub error: Option<HistoryError>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct HistoryView {
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
    pub prompt_tokens: u64,
    pub decode_tokens: u64,
    pub prompt_seconds: f64,
    pub decode_seconds: f64,
    pub sessions: u64,
    pub last_used_ms: Option<u64>,
    /// Raw request electricity and its matched output; apply the current tariff when displayed.
    pub electricity: ElectricityTotals,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ModelProfileHistory {
    pub model: String,
    pub profile_id: String,
    pub label: String,
    #[serde(flatten)]
    pub history: HistoryView,
    /// The most VRAM the model process was seen holding; `None` when unrecorded.
    pub peak_vram_mib: Option<u64>,
}

#[derive(Clone)]
pub(crate) struct ModelHistory {
    inner: Arc<Inner>,
}

impl fmt::Debug for ModelHistory {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModelHistory")
            .field("persistence", &self.persistence())
            .finish_non_exhaustive()
    }
}

struct Inner {
    state: Mutex<HistoryState>,
    writer: Mutex<WriterState>,
    #[cfg(test)]
    flush_hook: Mutex<Option<(Arc<std::sync::Barrier>, Arc<std::sync::Barrier>)>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ProfileKey {
    model: String,
    profile_id: String,
}

impl ProfileKey {
    /// The profile an active session runs.
    fn of(session: &ActiveSession) -> Self {
        Self {
            model: session.identity.model.clone(),
            profile_id: session.profile.id.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Aggregate {
    label: String,
    prompt_tokens: u64,
    decode_tokens: u64,
    prompt_seconds: f64,
    decode_seconds: f64,
    sessions: u64,
    last_used_ms: Option<u64>,
    peak_vram_mib: u64,
    #[serde(default)]
    electricity: ElectricityTotals,
}

#[derive(Clone, Debug, Default)]
struct PhaseCursor {
    tokens: u64,
    seconds: f64,
}

#[derive(Clone, Debug)]
struct ActiveSession {
    identity: SessionKey,
    profile: ProfileDescriptor,
    prompt: PhaseCursor,
    decode: PhaseCursor,
    electricity: ElectricityTotals,
    contributed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SessionKey {
    model: String,
    pid: Pid,
    lifecycle_generation: Generation,
}

impl From<&PerformanceSessionIdentity> for SessionKey {
    fn from(identity: &PerformanceSessionIdentity) -> Self {
        Self {
            model: identity.model.clone(),
            pid: identity.pid,
            lifecycle_generation: identity.lifecycle_generation,
        }
    }
}

/// What an update of the active session did, as far as the history is concerned.
enum Applied {
    /// Only the session's cursors moved (a backend restarted its counters): they are kept, and
    /// nothing is recorded.
    CursorsOnly,
    /// The profile's aggregate and the session changed: both are kept, under a new revision.
    Recorded,
}

/// The copies one update works on: the active session, and the aggregate of its profile. They
/// are dropped, not written back, when the update fails.
///
/// The aggregate is loaded when the update first asks for it, not when the record is made, and
/// that keeps the order of the errors. Loading is where a profile stored under another label is
/// refused (`profile_identity_conflict`). An update that only moves the session's cursors
/// (`Applied::CursorsOnly`), or that fails on its own values before it needs the aggregate,
/// has to report that, not a label conflict it never touched. Loading eagerly would change
/// which error a caller sees.
struct ActiveRecord<'a> {
    session: ActiveSession,
    key: ProfileKey,
    profiles: &'a BTreeMap<ProfileKey, Aggregate>,
    aggregate: Option<Aggregate>,
}

impl<'a> ActiveRecord<'a> {
    fn new(session: ActiveSession, profiles: &'a BTreeMap<ProfileKey, Aggregate>) -> Self {
        Self {
            key: ProfileKey::of(&session),
            session,
            profiles,
            aggregate: None,
        }
    }

    /// A copy of the profile's aggregate: the stored one, or an empty one for a profile with no
    /// record yet. One stored under another label than the session's is a conflict.
    fn load_aggregate(&self) -> Result<Aggregate, HistoryError> {
        let aggregate = self
            .profiles
            .get(&self.key)
            .cloned()
            .unwrap_or_else(|| Aggregate {
                label: self.session.profile.label.clone(),
                ..Aggregate::default()
            });
        if aggregate.label != self.session.profile.label {
            return Err(HistoryError::ProfileLabelChanged {
                profile: self.session.profile.id.clone(),
            });
        }
        Ok(aggregate)
    }

    /// The aggregate taken out of the record, loaded if the update has not asked for it.
    fn take_aggregate(&mut self) -> Result<Aggregate, HistoryError> {
        match self.aggregate.take() {
            Some(aggregate) => Ok(aggregate),
            None => self.load_aggregate(),
        }
    }

    fn aggregate(&mut self) -> Result<&mut Aggregate, HistoryError> {
        let aggregate = self.take_aggregate()?;
        Ok(self.aggregate.insert(aggregate))
    }

    /// Counts the session once, on its first contribution to the profile. `counter` is the one
    /// the error names when the profile has counted `u64::MAX` sessions already.
    fn count_session(&mut self, counter: Counter) -> Result<(), HistoryError> {
        if self.session.contributed {
            return Ok(());
        }
        let aggregate = self.aggregate()?;
        aggregate.sessions = aggregate
            .sessions
            .checked_add(1)
            .ok_or(HistoryError::CounterOverflow(counter))?;
        self.session.contributed = true;
        Ok(())
    }

    fn into_parts(mut self) -> Result<(ActiveSession, ProfileKey, Aggregate), HistoryError> {
        let aggregate = self.take_aggregate()?;
        Ok((self.session, self.key, aggregate))
    }
}

struct HistoryState {
    profiles: BTreeMap<ProfileKey, Aggregate>,
    active: Option<ActiveSession>,
    revision: u64,
    saved_revision: u64,
    dirty_since_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
    force_flush: bool,
    persistence: PersistenceView,
}

enum WriterMode {
    MemoryOnly,
    Writable { path: PathBuf, _lock: File },
    ReadOnly,
    Invalid,
}

struct WriterState {
    mode: WriterMode,
}

#[derive(Serialize, Deserialize)]
struct StoredDocument {
    schema_version: u32,
    saved_at_ms: u64,
    profiles: Vec<StoredProfile>,
}

#[derive(Serialize, Deserialize)]
struct StoredProfile {
    model: String,
    profile_id: String,
    label: String,
    prompt_tokens: u64,
    decode_tokens: u64,
    prompt_seconds: f64,
    decode_seconds: f64,
    sessions: u64,
    last_used_ms: Option<u64>,
    /// Absent in documents written before peaks were recorded.
    #[serde(default)]
    peak_vram_mib: u64,
    /// Absent in documents written before request electricity was recorded.
    #[serde(default)]
    electricity: ElectricityTotals,
}

impl ModelHistory {
    pub(crate) fn open(path: Option<PathBuf>) -> Self {
        let (profiles, persistence, mode) = match path {
            None => (
                BTreeMap::new(),
                PersistenceView {
                    status: PersistenceStatus::MemoryOnly,
                    path: None,
                    last_saved_ms: None,
                    dirty: false,
                    error: None,
                },
                WriterMode::MemoryOnly,
            ),
            Some(path) => open_persistent(&path),
        };
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(HistoryState {
                    profiles,
                    active: None,
                    revision: 0,
                    saved_revision: 0,
                    dirty_since_ms: None,
                    last_attempt_ms: None,
                    force_flush: false,
                    persistence,
                }),
                writer: Mutex::new(WriterState { mode }),
                #[cfg(test)]
                flush_hook: Mutex::new(None),
            }),
        }
    }

    pub(crate) fn start_session(
        &self,
        identity: &PerformanceSessionIdentity,
        profile: ProfileDescriptor,
    ) -> Result<(), HistoryError> {
        validate_text("model", &identity.model, MAX_MODEL_BYTES)?;
        validate_profile_id(&profile.id)?;
        validate_text("profile label", &profile.label, MAX_PROFILE_LABEL_BYTES)?;
        let key = ProfileKey {
            model: identity.model.clone(),
            profile_id: profile.id.clone(),
        };
        let mut state = self.inner.state.lock_recover();
        if let Some(existing) = state.profiles.get(&key)
            && existing.label != profile.label
        {
            return Err(HistoryError::ProfileLabelConflict {
                model: identity.model.clone(),
                profile: profile.id.clone(),
                existing: existing.label.clone(),
                requested: profile.label,
            });
        }
        let session_key = SessionKey::from(identity);
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.identity == session_key && active.profile == profile)
        {
            return Ok(());
        }
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.contributed)
        {
            state.force_flush = state.revision != state.saved_revision;
        }
        state.active = Some(ActiveSession {
            identity: session_key,
            profile,
            prompt: PhaseCursor::default(),
            decode: PhaseCursor::default(),
            electricity: ElectricityTotals::default(),
            contributed: false,
        });
        Ok(())
    }

    pub(crate) fn observe(
        &self,
        snapshot: &PerformanceSnapshot,
        now_ms: u64,
    ) -> Result<bool, HistoryError> {
        if !snapshot.available || snapshot.stale {
            return Ok(false);
        }
        let Some(snapshot_key) = snapshot_session_key(snapshot) else {
            return Ok(false);
        };
        self.update_active(
            now_ms,
            |session| Ok(session.identity == snapshot_key),
            |record| {
                let prompt = phase_delta(
                    &mut record.session.prompt,
                    snapshot.totals.evaluated_prompt_tokens,
                    snapshot.totals.prompt_seconds,
                )?;
                let decode = phase_delta(
                    &mut record.session.decode,
                    snapshot.totals.decode_work_tokens,
                    snapshot.totals.decode_seconds,
                )?;
                if prompt.is_none() && decode.is_none() {
                    return Ok(Applied::CursorsOnly);
                }
                let aggregate = record.aggregate()?;
                add_work(
                    &mut aggregate.prompt_tokens,
                    &mut aggregate.prompt_seconds,
                    prompt,
                    Counter::PromptTokens,
                )?;
                add_work(
                    &mut aggregate.decode_tokens,
                    &mut aggregate.decode_seconds,
                    decode,
                    Counter::DecodeTokens,
                )?;
                record.count_session(Counter::Sessions)?;
                Ok(Applied::Recorded)
            },
        )
    }

    /// Adds only new cumulative request electricity from this model launch.
    /// Snapshots are idempotent; stale launches and backwards counters cannot
    /// subtract history or cause already counted work to be counted again.
    pub(crate) fn observe_electricity(
        &self,
        generation: Generation,
        totals: &ElectricityTotals,
        now_ms: u64,
    ) -> Result<bool, HistoryError> {
        self.update_active(
            now_ms,
            |session| {
                if session.identity.lifecycle_generation != generation {
                    return Ok(false);
                }
                validate_electricity(totals)?;
                let seen = &session.electricity;
                Ok(totals != seen && electricity_is_monotonic(seen, totals))
            },
            |record| {
                let previous = std::mem::replace(&mut record.session.electricity, totals.clone());
                let aggregate = record.aggregate()?;
                aggregate.electricity.add_delta(&previous, totals)?;
                validate_electricity(&aggregate.electricity)?;
                record.count_session(Counter::Electricity)?;
                Ok(Applied::Recorded)
            },
        )
    }

    /// Applies one update to the active session and to the aggregate of its profile, and
    /// reports whether it recorded anything. `applies` looks at the stored session and decides,
    /// without copying it, whether there is anything to update: an idle tick stops there. `update`
    /// works on copies; an error from it, or from the steps that follow, leaves the history as it
    /// was. `Ok(false)` without an active session.
    fn update_active(
        &self,
        now_ms: u64,
        applies: impl FnOnce(&ActiveSession) -> Result<bool, HistoryError>,
        update: impl FnOnce(&mut ActiveRecord<'_>) -> Result<Applied, HistoryError>,
    ) -> Result<bool, HistoryError> {
        let mut state = self.inner.state.lock_recover();
        let Some(active) = state.active.as_ref() else {
            return Ok(false);
        };
        if !applies(active)? {
            return Ok(false);
        }
        let mut record = ActiveRecord::new(active.clone(), &state.profiles);
        match update(&mut record)? {
            Applied::CursorsOnly => {
                state.active = Some(record.session);
                Ok(false)
            }
            Applied::Recorded => {
                let (session, key, mut aggregate) = record.into_parts()?;
                aggregate.last_used_ms = Some(
                    aggregate
                        .last_used_ms
                        .map_or(now_ms, |last_used| last_used.max(now_ms)),
                );
                let next_revision = state
                    .revision
                    .checked_add(1)
                    .ok_or(HistoryError::CounterOverflow(Counter::Revision))?;

                ensure_profile_capacity(&mut state, &key)?;
                state.profiles.insert(key, aggregate);
                state.active = Some(session);
                state.revision = next_revision;
                state.dirty_since_ms.get_or_insert(now_ms);
                state.persistence.dirty = true;
                Ok(true)
            }
        }
    }

    pub(crate) fn finish_session(&self, identity: &PerformanceSessionIdentity) -> bool {
        let mut state = self.inner.state.lock_recover();
        let expected = SessionKey::from(identity);
        if state
            .active
            .as_ref()
            .is_none_or(|active| active.identity != expected)
        {
            return false;
        }
        let contributed = state
            .active
            .as_ref()
            .is_some_and(|active| active.contributed);
        state.active = None;
        if contributed && state.revision != state.saved_revision {
            state.force_flush = true;
        }
        true
    }

    /// Keeps the most VRAM the active session's model process has held, for the
    /// session's profile. Only a higher reading changes anything (and moves
    /// `revision`); without an active session nothing is recorded.
    ///
    /// A profile that has no record yet is created by its first peak, which
    /// counts the session (a loaded profile must load back with `sessions >=
    /// 1`). On an existing profile `sessions` and `last_used_ms` stay with
    /// `observe`: a peak ticking up is not a session that served tokens.
    pub(crate) fn record_peak_vram(&self, mib: u64) {
        let mut state = self.inner.state.lock_recover();
        let Some(mut session) = state.active.clone() else {
            return;
        };
        let key = ProfileKey::of(&session);
        let existing = state.profiles.get(&key);
        if mib <= existing.map_or(0, |aggregate| aggregate.peak_vram_mib) {
            return;
        }
        let now_ms = crate::clock::unix_ms();
        let mut aggregate = match existing.cloned() {
            Some(existing) => existing,
            None => {
                session.contributed = true;
                Aggregate {
                    label: session.profile.label.clone(),
                    sessions: 1,
                    last_used_ms: Some(now_ms),
                    ..Aggregate::default()
                }
            }
        };
        aggregate.peak_vram_mib = mib;
        let Some(next_revision) = state.revision.checked_add(1) else {
            return;
        };
        if ensure_profile_capacity(&mut state, &key).is_err() {
            return;
        }
        state.profiles.insert(key, aggregate);
        state.active = Some(session);
        state.revision = next_revision;
        state.dirty_since_ms.get_or_insert(now_ms);
        state.persistence.dirty = true;
    }

    /// Reads one stored entry while the history is locked; `read` says what to take from it.
    fn with_entry<R>(
        &self,
        model: &str,
        profile_id: &str,
        read: impl FnOnce(&Aggregate) -> Option<R>,
    ) -> Option<R> {
        let key = ProfileKey {
            model: model.to_owned(),
            profile_id: profile_id.to_owned(),
        };
        self.inner
            .state
            .lock_recover()
            .profiles
            .get(&key)
            .and_then(read)
    }

    /// Reads the stored entry of the profile the active session runs, if there is both a session
    /// and an entry.
    fn with_active<R>(&self, read: impl FnOnce(&Aggregate) -> Option<R>) -> Option<R> {
        let state = self.inner.state.lock_recover();
        let key = ProfileKey::of(state.active.as_ref()?);
        state.profiles.get(&key).and_then(read)
    }

    /// The speed history of one profile. A profile with only a recorded peak
    /// has no speed to show and reads as absent.
    pub(crate) fn lookup(&self, model: &str, profile_id: &str) -> Option<HistoryView> {
        self.with_entry(model, profile_id, |entry| {
            has_speed_evidence(entry).then(|| history_view(entry))
        })
    }

    /// The most VRAM, in MiB, the profile's model process has been seen holding.
    pub(crate) fn peak_vram_mib(&self, model: &str, profile_id: &str) -> Option<u64> {
        self.with_entry(model, profile_id, |entry| {
            recorded_peak(entry.peak_vram_mib)
        })
    }

    /// The stored peak of the profile the active session runs: what a model
    /// that is still loading is expected to hold. `None` without an active
    /// session or a stored peak.
    pub(crate) fn active_peak_vram_mib(&self) -> Option<u64> {
        self.with_active(|entry| recorded_peak(entry.peak_vram_mib))
    }

    /// Historical request electricity for the selected active profile, including this launch.
    pub(crate) fn active_electricity(&self) -> Option<ElectricityTotals> {
        self.with_active(recorded_electricity)
    }

    pub(crate) fn lookup_electricity(
        &self,
        model: &str,
        profile_id: &str,
    ) -> Option<ElectricityTotals> {
        self.with_entry(model, profile_id, recorded_electricity)
    }

    pub(crate) fn count_other_profiles(&self, model: &str, profile_id: &str) -> usize {
        self.inner
            .state
            .lock_recover()
            .profiles
            .iter()
            .filter(|(key, aggregate)| {
                key.model == model && key.profile_id != profile_id && has_speed_evidence(aggregate)
            })
            .count()
    }

    pub(crate) fn all_profiles(&self) -> Vec<ModelProfileHistory> {
        look::profiles(&self.inner.state.lock_recover().profiles)
    }

    pub(crate) fn persistence(&self) -> PersistenceView {
        let state = self.inner.state.lock_recover();
        let mut view = state.persistence.clone();
        view.dirty = state.revision != state.saved_revision;
        view
    }

    /// Moves whenever the recorded aggregates do. A cache of anything derived
    /// from them is stale once this differs from the value it was built at.
    pub(crate) fn revision(&self) -> u64 {
        self.inner.state.lock_recover().revision
    }

    /// Moves `revision` as a recorded sample would, without changing any
    /// aggregate or the persistence view (`saved_revision` moves with it).
    #[cfg(all(test, unix))]
    pub(crate) fn bump_revision_for_test(&self) {
        let mut state = self.inner.state.lock_recover();
        state.revision += 1;
        state.saved_revision += 1;
    }

    pub(crate) fn flush_if_due(&self, now_ms: u64) -> Result<bool, HistoryError> {
        self.flush(false, now_ms)
    }

    pub(crate) fn flush(&self, force: bool, now_ms: u64) -> Result<bool, HistoryError> {
        // Serialize the complete snapshot/write/ack transaction. If two
        // flushes captured revisions before acquiring this mutex, an older
        // document could otherwise replace a newer one after its ack.
        let writer = self.inner.writer.lock_recover();
        let Some(pending) = self.begin_flush(force, now_ms) else {
            return Ok(false);
        };

        #[cfg(test)]
        {
            let hook = self.inner.flush_hook.lock_recover().take();
            if let Some((captured, proceed)) = hook {
                captured.wait();
                proceed.wait();
            }
        }

        let Some(result) = write_for_mode(&writer.mode, &pending) else {
            return Ok(false);
        };
        self.finish_flush(result, pending.revision, now_ms)
    }

    /// Takes the snapshot a flush would write, when there is something unsaved and the debounce
    /// (or `force`) says it is time. Notes the attempt.
    fn begin_flush(&self, force: bool, now_ms: u64) -> Option<PendingFlush> {
        let mut state = self.inner.state.lock_recover();
        if state.revision == state.saved_revision {
            state.persistence.dirty = false;
            state.force_flush = false;
            return None;
        }
        let due = force
            || state.force_flush
            || state
                .last_attempt_ms
                .or(state.dirty_since_ms)
                .is_some_and(|then| {
                    now_ms < then || now_ms.saturating_sub(then) >= FLUSH_DEBOUNCE_MS
                });
        if !due {
            return None;
        }
        state.last_attempt_ms = Some(now_ms);
        state.force_flush = false;
        Some(PendingFlush {
            document: stored_document(&state, now_ms),
            revision: state.revision,
            permanent_error: state.persistence.error.clone(),
        })
    }

    /// Records the outcome of a write in the persistence status and, when it succeeded, which
    /// revision is now on disk.
    fn finish_flush(
        &self,
        result: Result<(), HistoryError>,
        revision: u64,
        now_ms: u64,
    ) -> Result<bool, HistoryError> {
        let mut state = self.inner.state.lock_recover();
        match result {
            Ok(()) => {
                state.saved_revision = state.saved_revision.max(revision);
                state.persistence.status = PersistenceStatus::Writable;
                state.persistence.last_saved_ms = Some(now_ms);
                state.persistence.error = None;
                if state.saved_revision == state.revision {
                    state.dirty_since_ms = None;
                }
                state.persistence.dirty = state.saved_revision != state.revision;
                Ok(true)
            }
            Err(error) => {
                state.persistence.status = if error.is_writer_locked() {
                    PersistenceStatus::ReadOnly
                } else {
                    PersistenceStatus::Error
                };
                state.persistence.error = Some(error.clone());
                state.persistence.dirty = true;
                Err(error)
            }
        }
    }
}

/// A snapshot of the history, taken to be written.
struct PendingFlush {
    document: StoredDocument,
    revision: u64,
    /// The error the history was already in, reported again when the writer is `Invalid`.
    permanent_error: Option<HistoryError>,
}

/// Writes the snapshot the way the writer allows; `None` for a history that lives in memory only.
fn write_for_mode(mode: &WriterMode, pending: &PendingFlush) -> Option<Result<(), HistoryError>> {
    Some(match mode {
        WriterMode::MemoryOnly => return None,
        WriterMode::ReadOnly => Err(HistoryError::ReadOnly),
        WriterMode::Invalid => Err(pending
            .permanent_error
            .clone()
            .unwrap_or(HistoryError::Unavailable)),
        WriterMode::Writable { path, .. } => write_document(path, &pending.document),
    })
}

fn phase_delta(
    cursor: &mut PhaseCursor,
    tokens: Option<u64>,
    seconds: Option<f64>,
) -> Result<Option<(u64, f64)>, HistoryError> {
    let (Some(tokens), Some(seconds)) = (tokens, seconds) else {
        return Ok(None);
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(HistoryError::InvalidSeconds);
    }
    if tokens < cursor.tokens || seconds < cursor.seconds {
        cursor.tokens = tokens;
        cursor.seconds = seconds;
        return Ok(None);
    }
    let delta_tokens = tokens - cursor.tokens;
    let delta_seconds = seconds - cursor.seconds;
    if delta_tokens == 0 || delta_seconds <= 0.0 {
        return Ok(None);
    }
    cursor.tokens = tokens;
    cursor.seconds = seconds;
    Ok(Some((delta_tokens, delta_seconds)))
}

/// Adds the work of one phase to the aggregate's counters. `counter` is the one the error names
/// when the token count cannot take it.
fn add_work(
    tokens: &mut u64,
    seconds: &mut f64,
    delta: Option<(u64, f64)>,
    counter: Counter,
) -> Result<(), HistoryError> {
    let Some((added_tokens, added_seconds)) = delta else {
        return Ok(());
    };
    *tokens = tokens
        .checked_add(added_tokens)
        .ok_or(HistoryError::CounterOverflow(counter))?;
    *seconds = checked_seconds_add(*seconds, added_seconds)?;
    Ok(())
}

fn checked_seconds_add(total: f64, delta: f64) -> Result<f64, HistoryError> {
    let result = total + delta;
    if result.is_finite() && result >= 0.0 {
        Ok(result)
    } else {
        Err(HistoryError::CounterOverflow(Counter::Seconds))
    }
}

fn validate_electricity(totals: &ElectricityTotals) -> Result<(), HistoryError> {
    if totals.is_valid() {
        Ok(())
    } else {
        Err(HistoryError::InvalidElectricity)
    }
}

fn electricity_is_monotonic(previous: &ElectricityTotals, next: &ElectricityTotals) -> bool {
    fn ledger_is_monotonic(previous: &EnergyLedger, next: &EnergyLedger) -> bool {
        next.energy_j >= previous.energy_j
            && next.output_tokens >= previous.output_tokens
            && next.requests >= previous.requests
            && next.approximate_requests >= previous.approximate_requests
    }
    ledger_is_monotonic(&previous.gpu, &next.gpu)
        && ledger_is_monotonic(&previous.system, &next.system)
        && next.reported_output_tokens >= previous.reported_output_tokens
        && next.observed_requests >= previous.observed_requests
}

/// A running total that takes in the growth of a cumulative reading between two moments. A
/// reading never runs backwards (`electricity_is_monotonic` has said so), so `next` is at least
/// `previous`.
///
/// A counter (`u64`, `f64`) that cannot take the growth is left as it was. `EnergyLedger` and
/// `ElectricityTotals` add field by field and stop at the first failure, so the fields before it
/// have already taken theirs: a caller that needs the total whole after an error adds into a
/// copy, as `update_active` does (it works on copies and drops them when the update fails).
trait AddDelta {
    fn add_delta(&mut self, previous: &Self, next: &Self) -> Result<(), HistoryError>;
}

impl AddDelta for u64 {
    fn add_delta(&mut self, previous: &Self, next: &Self) -> Result<(), HistoryError> {
        *self = self
            .checked_add(next - previous)
            .ok_or(HistoryError::CounterOverflow(Counter::Electricity))?;
        Ok(())
    }
}

impl AddDelta for f64 {
    fn add_delta(&mut self, previous: &Self, next: &Self) -> Result<(), HistoryError> {
        let joules = *self + (next - previous);
        if !joules.is_finite() || joules < 0.0 {
            return Err(HistoryError::CounterOverflow(Counter::RequestEnergy));
        }
        *self = joules;
        Ok(())
    }
}

impl AddDelta for EnergyLedger {
    fn add_delta(&mut self, previous: &Self, next: &Self) -> Result<(), HistoryError> {
        self.energy_j
            .add_delta(&previous.energy_j, &next.energy_j)?;
        self.output_tokens
            .add_delta(&previous.output_tokens, &next.output_tokens)?;
        self.requests
            .add_delta(&previous.requests, &next.requests)?;
        self.approximate_requests
            .add_delta(&previous.approximate_requests, &next.approximate_requests)
    }
}

impl AddDelta for ElectricityTotals {
    fn add_delta(&mut self, previous: &Self, next: &Self) -> Result<(), HistoryError> {
        self.gpu.add_delta(&previous.gpu, &next.gpu)?;
        self.system.add_delta(&previous.system, &next.system)?;
        self.reported_output_tokens.add_delta(
            &previous.reported_output_tokens,
            &next.reported_output_tokens,
        )?;
        self.observed_requests
            .add_delta(&previous.observed_requests, &next.observed_requests)
    }
}

fn has_electricity_evidence(totals: &ElectricityTotals) -> bool {
    totals.observed_requests > 0 || totals.reported_output_tokens > 0
}

fn snapshot_session_key(snapshot: &PerformanceSnapshot) -> Option<SessionKey> {
    Some(SessionKey {
        model: snapshot.model.clone()?,
        pid: snapshot.pid?,
        lifecycle_generation: snapshot.lifecycle_generation?,
    })
}

fn history_view(aggregate: &Aggregate) -> HistoryView {
    HistoryView {
        prompt_tps: speed(aggregate.prompt_tokens, aggregate.prompt_seconds),
        decode_tps: speed(aggregate.decode_tokens, aggregate.decode_seconds),
        prompt_tokens: aggregate.prompt_tokens,
        decode_tokens: aggregate.decode_tokens,
        prompt_seconds: aggregate.prompt_seconds,
        decode_seconds: aggregate.decode_seconds,
        sessions: aggregate.sessions,
        last_used_ms: aggregate.last_used_ms,
        electricity: aggregate.electricity.clone(),
    }
}

fn has_speed_evidence(aggregate: &Aggregate) -> bool {
    aggregate.prompt_tokens > 0 || aggregate.decode_tokens > 0
}

fn recorded_peak(peak_vram_mib: u64) -> Option<u64> {
    (peak_vram_mib > 0).then_some(peak_vram_mib)
}

/// Tokens per second over everything recorded. Without any tokens, or over seconds that are not
/// a finite span, there is no speed to report (the shared `finite_rate` alone reports 0 for no
/// tokens).
fn speed(tokens: u64, seconds: f64) -> Option<f64> {
    finite_rate(
        (tokens > 0).then_some(tokens),
        seconds.is_finite().then_some(seconds),
    )
}

/// The electricity of an entry, once it has recorded any.
fn recorded_electricity(entry: &Aggregate) -> Option<ElectricityTotals> {
    has_electricity_evidence(&entry.electricity).then(|| entry.electricity.clone())
}

fn ensure_profile_capacity(
    state: &mut HistoryState,
    inserting: &ProfileKey,
) -> Result<(), HistoryError> {
    if state.profiles.contains_key(inserting) || state.profiles.len() < MAX_PROFILES {
        return Ok(());
    }
    let active_key = state.active.as_ref().map(ProfileKey::of);
    let eviction = state
        .profiles
        .iter()
        .filter(|(key, _)| Some(*key) != active_key.as_ref())
        .min_by_key(|(key, aggregate)| {
            (
                aggregate.last_used_ms.unwrap_or(0),
                key.model.as_str(),
                key.profile_id.as_str(),
            )
        })
        .map(|(key, _)| key.clone())
        .ok_or(HistoryError::ProfileLimit)?;
    state.profiles.remove(&eviction);
    Ok(())
}

fn validate_text(field: &'static str, value: &str, max_bytes: usize) -> Result<(), HistoryError> {
    if value.is_empty() || value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err(HistoryError::InvalidText { field });
    }
    Ok(())
}

fn validate_profile_id(value: &str) -> Result<(), HistoryError> {
    if value.len() != 32
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(HistoryError::InvalidProfileId);
    }
    Ok(())
}

fn stored_document(state: &HistoryState, saved_at_ms: u64) -> StoredDocument {
    StoredDocument {
        schema_version: DOCUMENT_VERSION,
        saved_at_ms,
        profiles: state
            .profiles
            .iter()
            .map(|(key, aggregate)| StoredProfile {
                model: key.model.clone(),
                profile_id: key.profile_id.clone(),
                label: aggregate.label.clone(),
                prompt_tokens: aggregate.prompt_tokens,
                decode_tokens: aggregate.decode_tokens,
                prompt_seconds: aggregate.prompt_seconds,
                decode_seconds: aggregate.decode_seconds,
                sessions: aggregate.sessions,
                last_used_ms: aggregate.last_used_ms,
                peak_vram_mib: aggregate.peak_vram_mib,
                electricity: aggregate.electricity.clone(),
            })
            .collect(),
    }
}

/// What opening a history leaves: the profiles it holds, its persistence status, and how it may
/// write.
type Opened = (BTreeMap<ProfileKey, Aggregate>, PersistenceView, WriterMode);

/// A history that could not be opened: empty, in the error state, never written.
fn unusable(mut view: PersistenceView, error: HistoryError) -> Opened {
    view.status = PersistenceStatus::Error;
    view.error = Some(error);
    (BTreeMap::new(), view, WriterMode::Invalid)
}

fn open_persistent(path: &Path) -> Opened {
    let mut view = PersistenceView {
        status: PersistenceStatus::Writable,
        path: Some(path.to_path_buf()),
        last_saved_ms: None,
        dirty: false,
        error: None,
    };
    let Some(parent) = path.parent() else {
        return unusable(view, HistoryError::PathHasNoParent);
    };
    if let Err(error) = fs::create_dir_all(parent) {
        return unusable(
            view,
            HistoryError::io("create history directory", parent, error),
        );
    }
    let lock_path = paths::writer_lock_in(parent);
    let lock = match crate::platform::fs::private_file(
        &lock_path,
        crate::platform::fs::PrivateOpen::OpenOrCreate,
    ) {
        Ok(lock) => lock,
        Err(error) => {
            let error = HistoryError::io("open history writer lock", &lock_path, error);
            return unusable(view, error);
        }
    };
    let lock_error = lock_writer(&lock).err();
    let (profiles, saved_at_ms) = match load_profiles(path) {
        Ok(loaded) => loaded,
        Err(error) => return unusable(view, error),
    };
    view.last_saved_ms = saved_at_ms;
    let mode = match lock_error {
        Some(error) => writer_mode_without_lock(&mut view, error, &lock_path),
        None => WriterMode::Writable {
            path: path.to_path_buf(),
            _lock: lock,
        },
    };
    (profiles, view, mode)
}

/// The profiles stored at `path` and when they were saved; none for a history not written yet.
fn load_profiles(
    path: &Path,
) -> Result<(BTreeMap<ProfileKey, Aggregate>, Option<u64>), HistoryError> {
    match read_document(path)? {
        Some(document) => validated_profiles(document),
        None => Ok((BTreeMap::new(), None)),
    }
}

/// Takes the writer lock, retrying a contended one for `WRITER_LOCK_ATTEMPTS` tries; any other
/// failure ends the attempt at once.
fn lock_writer(lock: &File) -> std::io::Result<()> {
    let mut attempt = 1;
    loop {
        match crate::platform::fs::lock_exclusive(lock) {
            Err(error)
                if attempt < WRITER_LOCK_ATTEMPTS
                    && crate::platform::fs::lock_contended(&error) =>
            {
                attempt += 1;
                std::thread::sleep(WRITER_LOCK_RETRY);
            }
            result => return result,
        }
    }
}

/// The mode of a history whose writer lock could not be taken, and the status that says why:
/// another daemon holding it makes the history read-only, any other failure makes it unusable.
fn writer_mode_without_lock(
    view: &mut PersistenceView,
    error: std::io::Error,
    lock_path: &Path,
) -> WriterMode {
    let contention = crate::platform::fs::lock_contended(&error);
    let history_error = if contention {
        HistoryError::WriterLocked
    } else {
        HistoryError::io("lock history writer", lock_path, error)
    };
    view.error = Some(history_error);
    if contention {
        view.status = PersistenceStatus::ReadOnly;
        WriterMode::ReadOnly
    } else {
        view.status = PersistenceStatus::Error;
        WriterMode::Invalid
    }
}

fn read_document(path: &Path) -> Result<Option<StoredDocument>, HistoryError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(HistoryError::NotRegularFile {
                path: path.to_path_buf(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(HistoryError::io("inspect history", path, error)),
    }
    let file = match crate::platform::fs::read_regular(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(HistoryError::io("open history", path, error)),
    };
    let length = file
        .metadata()
        .map_err(|error| HistoryError::io("inspect history", path, error))?
        .len();
    if length > MAX_DOCUMENT_BYTES {
        return Err(HistoryError::FileTooLarge);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
    file.take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| HistoryError::io("read history", path, error))?;
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(HistoryError::FileTooLarge);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| HistoryError::Unparseable {
            path: path.to_path_buf(),
            source: Arc::new(error),
        })
}

/// Checks one stored profile: bounded text, finite non-negative seconds, valid electricity, and
/// counters that come with the work that explains them.
fn validate_stored_profile(profile: &StoredProfile) -> Result<(), HistoryError> {
    validate_text("model", &profile.model, MAX_MODEL_BYTES)?;
    validate_profile_id(&profile.profile_id)?;
    validate_text("profile label", &profile.label, MAX_PROFILE_LABEL_BYTES)?;
    if !profile.prompt_seconds.is_finite()
        || profile.prompt_seconds < 0.0
        || !profile.decode_seconds.is_finite()
        || profile.decode_seconds < 0.0
    {
        return Err(HistoryError::StoredSeconds);
    }
    validate_electricity(&profile.electricity).map_err(|_| HistoryError::StoredElectricity)?;
    if (profile.prompt_tokens == 0) != (profile.prompt_seconds == 0.0)
        || (profile.decode_tokens == 0) != (profile.decode_seconds == 0.0)
        || (profile.prompt_tokens == 0
            && profile.decode_tokens == 0
            && profile.peak_vram_mib == 0
            && !has_electricity_evidence(&profile.electricity))
        || profile.sessions == 0
        || profile.last_used_ms.is_none()
    {
        return Err(HistoryError::UnpairedCounters);
    }
    Ok(())
}

fn validated_profiles(
    document: StoredDocument,
) -> Result<(BTreeMap<ProfileKey, Aggregate>, Option<u64>), HistoryError> {
    if document.schema_version != DOCUMENT_VERSION {
        return Err(HistoryError::UnsupportedVersion {
            version: document.schema_version,
        });
    }
    if document.profiles.len() > MAX_PROFILES {
        return Err(HistoryError::StoredProfileLimit);
    }
    let mut profiles = BTreeMap::new();
    for profile in document.profiles {
        validate_stored_profile(&profile)?;
        let key = ProfileKey {
            model: profile.model,
            profile_id: profile.profile_id,
        };
        let aggregate = Aggregate {
            label: profile.label,
            prompt_tokens: profile.prompt_tokens,
            decode_tokens: profile.decode_tokens,
            prompt_seconds: profile.prompt_seconds,
            decode_seconds: profile.decode_seconds,
            sessions: profile.sessions,
            last_used_ms: profile.last_used_ms,
            peak_vram_mib: profile.peak_vram_mib,
            electricity: profile.electricity,
        };
        if profiles.insert(key, aggregate).is_some() {
            return Err(HistoryError::DuplicateRecord);
        }
    }
    Ok((profiles, Some(document.saved_at_ms)))
}

/// The bytes a history file holds for `document`, within the size the reader accepts.
fn serialize_document(document: &StoredDocument) -> Result<Vec<u8>, HistoryError> {
    let bytes = serde_json::to_vec_pretty(document).map_err(|error| HistoryError::Serialize {
        source: Arc::new(error),
    })?;
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(HistoryError::SerializedTooLarge);
    }
    Ok(bytes)
}

fn write_document(path: &Path, document: &StoredDocument) -> Result<(), HistoryError> {
    let parent = path.parent().ok_or(HistoryError::PathHasNoParent)?;
    let bytes = serialize_document(document)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(HistoryError::NotRegularFile {
                path: path.to_path_buf(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(HistoryError::io("inspect history", path, error)),
    }
    // The history never makes its own directory: a missing one is a failure to report, and the
    // flush is retried when the directory is back.
    if let Err(error) = fs::metadata(parent) {
        return Err(HistoryError::io("inspect history directory", parent, error));
    }
    crate::platform::fs::write_atomic(path, &bytes, crate::platform::fs::Mode::Private)
        .map_err(|error| HistoryError::io("write history", path, error))
}

#[cfg(test)]
mod electricity_tests;
#[cfg(test)]
mod entry_tests;
#[cfg(test)]
mod error_tests;
#[cfg(test)]
mod import_files_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::performance::{
        PerformanceAverages, PerformanceCurrent, PerformanceSessionIdentity, PerformanceSnapshot,
        PerformanceTotals,
    };
    use crate::testkit::TempDir;
    use crate::units::Port;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    pub(super) const PROFILE_ID: &str = "11111111111111111111111111111111";
    const OTHER_PROFILE_ID: &str = "22222222222222222222222222222222";

    pub(super) fn identity(
        model: &str,
        pid: u32,
        lifecycle_generation: u64,
    ) -> PerformanceSessionIdentity {
        PerformanceSessionIdentity {
            model: model.to_owned(),
            pid: Pid::from(pid),
            port: Port::from(8080),
            lifecycle_generation: Generation::from(lifecycle_generation),
            started_at: Instant::now(),
        }
    }

    pub(super) fn snapshot(
        identity: &PerformanceSessionIdentity,
        prompt_tokens: Option<u64>,
        prompt_seconds: Option<f64>,
        decode_tokens: Option<u64>,
        decode_seconds: Option<f64>,
    ) -> PerformanceSnapshot {
        PerformanceSnapshot {
            available: true,
            stale: false,
            source: "test".to_owned(),
            model: Some(identity.model.clone()),
            pid: Some(identity.pid),
            lifecycle_generation: Some(identity.lifecycle_generation),
            uptime_ms: Some(1),
            current: PerformanceCurrent::default(),
            totals: PerformanceTotals {
                evaluated_prompt_tokens: prompt_tokens,
                decode_work_tokens: decode_tokens,
                prompt_seconds,
                decode_seconds,
                ..PerformanceTotals::default()
            },
            averages: PerformanceAverages::default(),
            recent_requests: Vec::new(),
            energy_requests: Vec::new(),
            finished_requests: None,
            error: None,
        }
    }

    #[test]
    fn freetoken_prefill_history_pairs_work_when_poll_crosses_two_requests() {
        let history = ModelHistory::open(None);
        let active = identity("freetoken", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "freetoken".to_owned(),
                },
            )
            .unwrap();
        // Request 1 finishes between polls. Request 2 admits 900 tokens before
        // the first poll but has not produced output yet. Only request 1's
        // 100 tokens and 1 second belong in history at that point.
        for (now, admitted, prefilled, seconds, expected_tokens, expected_seconds) in [
            (1, 1000, 100, 1.0, 100, 1.0),
            (2, 1000, 1000, 10.0, 1000, 10.0),
            (3, 1000, 1000, 10.0, 1000, 10.0),
            // A third request is admitted, then aborted before output. Neither
            // that admission nor an idle poll may enter the completed work.
            (4, 1500, 1000, 10.0, 1000, 10.0),
            (5, 1500, 1000, 10.0, 1000, 10.0),
            // A later successful request must not inherit the aborted tokens.
            (6, 1600, 1100, 11.0, 1100, 11.0),
        ] {
            let body = serde_json::json!({
                "throughput": {"decode_tps": 0.0, "prefill_tps": 0.0},
                "requests": {
                    "prompt_tokens_total": admitted,
                    "cached_prompt_tokens_total": 0,
                    "prefill_tokens_total": prefilled,
                    "prefill_cached_tokens_total": 0,
                    "prefill_seconds_total": seconds,
                }
            });
            let mut snapshot =
                crate::performance::parse_freetoken_stats(&body.to_string()).unwrap();
            snapshot.model = Some(active.model.clone());
            snapshot.pid = Some(active.pid);
            snapshot.lifecycle_generation = Some(active.lifecycle_generation);
            history.observe(&snapshot, now).unwrap();
            let view = history.lookup("freetoken", PROFILE_ID).unwrap();
            assert_eq!(view.prompt_tokens, expected_tokens, "poll {now}");
            assert_eq!(view.prompt_seconds, expected_seconds, "poll {now}");
            assert_eq!(view.prompt_tps, Some(100.0), "poll {now}");
        }
    }

    #[test]
    fn weights_work_across_sessions_and_reload_without_duplicate_snapshots() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let profile = ProfileDescriptor {
            id: PROFILE_ID.to_owned(),
            label: "balanced 200k".to_owned(),
        };
        let first = identity("qwen", 101, 1);

        let history = ModelHistory::open(Some(path.clone()));
        history.start_session(&first, profile.clone()).unwrap();
        assert!(
            history
                .observe(
                    &snapshot(&first, Some(100), Some(1.0), Some(10), Some(1.0)),
                    10
                )
                .unwrap()
        );
        assert!(
            !history
                .observe(
                    &snapshot(&first, Some(100), Some(1.0), Some(10), Some(1.0)),
                    11
                )
                .unwrap()
        );
        assert!(
            history
                .observe(
                    &snapshot(&first, Some(300), Some(3.0), Some(30), Some(3.0)),
                    12
                )
                .unwrap()
        );
        assert!(history.finish_session(&first));
        assert!(history.flush(true, 13).unwrap());
        drop(history);

        let history = ModelHistory::open(Some(path));
        let second = identity("qwen", 202, 2);
        history.start_session(&second, profile).unwrap();
        assert!(
            history
                .observe(
                    &snapshot(&second, Some(100), Some(3.0), Some(30), Some(1.0)),
                    20
                )
                .unwrap()
        );

        let view = history.lookup("qwen", PROFILE_ID).unwrap();
        assert_eq!(view.prompt_tokens, 400);
        assert_eq!(view.prompt_seconds, 6.0);
        assert_eq!(view.prompt_tps, Some(400.0 / 6.0));
        assert_eq!(view.decode_tokens, 60);
        assert_eq!(view.decode_seconds, 4.0);
        assert_eq!(view.decode_tps, Some(15.0));
        assert_eq!(view.sessions, 2);
        assert_eq!(view.last_used_ms, Some(20));
    }

    #[test]
    fn partial_pairs_idle_polls_and_counter_resets_do_not_invent_work() {
        let history = ModelHistory::open(None);
        let profile = ProfileDescriptor {
            id: PROFILE_ID.to_owned(),
            label: "profile".to_owned(),
        };
        let active = identity("model", 10, 3);
        history.start_session(&active, profile).unwrap();

        assert!(
            !history
                .observe(&snapshot(&active, Some(100), None, Some(20), None), 1)
                .unwrap()
        );
        assert!(
            history
                .observe(
                    &snapshot(&active, Some(100), Some(2.0), Some(20), Some(1.0)),
                    2,
                )
                .unwrap()
        );
        assert!(
            !history
                .observe(
                    &snapshot(&active, Some(150), Some(2.0), Some(25), Some(1.0)),
                    3,
                )
                .unwrap()
        );
        assert!(
            history
                .observe(
                    &snapshot(&active, Some(150), Some(3.0), Some(25), Some(1.5)),
                    4,
                )
                .unwrap()
        );

        // Both phases reset within the same process. Rebase without counting
        // the reset totals, then accept only subsequent monotonic work.
        assert!(
            !history
                .observe(
                    &snapshot(&active, Some(5), Some(0.1), Some(2), Some(0.1)),
                    5,
                )
                .unwrap()
        );
        assert!(
            history
                .observe(
                    &snapshot(&active, Some(15), Some(0.3), Some(5), Some(0.4)),
                    6,
                )
                .unwrap()
        );

        let view = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!(view.prompt_tokens, 160);
        assert_eq!(view.prompt_seconds, 3.2);
        assert_eq!(view.decode_tokens, 28);
        assert_eq!(view.decode_seconds, 1.8);
        assert_eq!(view.sessions, 1);
        assert_eq!(view.last_used_ms, Some(6));
        assert!(history.persistence().dirty);
    }

    #[test]
    fn replaced_or_stale_session_identity_cannot_contribute() {
        let history = ModelHistory::open(None);
        let profile = ProfileDescriptor {
            id: PROFILE_ID.to_owned(),
            label: "profile".to_owned(),
        };
        let old = identity("model", 10, 1);
        let replacement = identity("model", 11, 2);
        history.start_session(&old, profile.clone()).unwrap();
        history.start_session(&replacement, profile).unwrap();

        assert!(
            !history
                .observe(
                    &snapshot(&old, Some(100), Some(1.0), Some(10), Some(1.0)),
                    1
                )
                .unwrap()
        );
        let mut stale = snapshot(&replacement, Some(100), Some(1.0), Some(10), Some(1.0));
        stale.stale = true;
        assert!(!history.observe(&stale, 2).unwrap());
        assert!(history.lookup("model", PROFILE_ID).is_none());
        assert!(!history.finish_session(&old));
        assert!(history.finish_session(&replacement));
    }

    #[test]
    fn dirty_save_recovers_immediately_when_wall_clock_moves_backward() {
        let directory = TempDir::new("model-history");
        let history = ModelHistory::open(Some(directory.path().join("speeds.json")));
        let identity = identity("clock", 50, 1);
        history
            .start_session(
                &identity,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "clock test".to_owned(),
                },
            )
            .unwrap();
        history
            .observe(
                &snapshot(&identity, Some(100), Some(1.0), Some(20), Some(1.0)),
                100_000,
            )
            .unwrap();
        assert!(!history.flush_if_due(100_001).unwrap());
        assert!(
            history.flush_if_due(0).unwrap(),
            "clock rollback must not defer unattended saves"
        );
        assert!(!history.persistence().dirty);
    }

    #[test]
    fn dirty_save_is_debounced_and_retirement_forces_the_next_flush() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path));
        let profile = ProfileDescriptor {
            id: PROFILE_ID.to_owned(),
            label: "profile".to_owned(),
        };
        let active = identity("model", 10, 1);
        history.start_session(&active, profile).unwrap();

        assert!(!history.flush_if_due(100).unwrap());
        assert!(
            history
                .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 100)
                .unwrap()
        );
        assert!(!history.flush_if_due(30_099).unwrap());
        assert!(history.flush_if_due(30_100).unwrap());
        assert!(!history.flush_if_due(60_100).unwrap());

        assert!(
            history
                .observe(&snapshot(&active, Some(20), Some(2.0), None, None), 60_101)
                .unwrap()
        );
        assert!(history.finish_session(&active));
        assert!(history.flush_if_due(60_102).unwrap());
        let persistence = history.persistence();
        assert_eq!(persistence.status, PersistenceStatus::Writable);
        assert_eq!(persistence.last_saved_ms, Some(60_102));
        assert!(!persistence.dirty);
    }

    #[test]
    fn corrupt_and_unsupported_documents_are_preserved() {
        for (contents, expected_code) in [
            (b"not json".as_slice(), "history_corrupt"),
            (
                br#"{"schema_version":99,"saved_at_ms":1,"profiles":[]}"#.as_slice(),
                "history_version_unsupported",
            ),
        ] {
            let directory = TempDir::new("model-history");
            let path = directory.path().join("model-speeds.json");
            fs::write(&path, contents).unwrap();
            let history = ModelHistory::open(Some(path.clone()));
            let persistence = history.persistence();
            assert_eq!(persistence.status, PersistenceStatus::Error);
            assert_eq!(persistence.error.unwrap().code(), expected_code);

            let active = identity("model", 10, 1);
            history
                .start_session(
                    &active,
                    ProfileDescriptor {
                        id: PROFILE_ID.to_owned(),
                        label: "profile".to_owned(),
                    },
                )
                .unwrap();
            history
                .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 2)
                .unwrap();
            assert!(history.flush(true, 3).is_err());
            assert_eq!(fs::read(&path).unwrap(), contents);
        }
    }

    #[test]
    fn unpaired_persisted_work_is_rejected_without_distorting_new_averages() {
        for (prompt_tokens, prompt_seconds, decode_tokens, decode_seconds) in [
            (0, 5.0, 0, 0.0),
            (10, 0.0, 0, 0.0),
            (0, 0.0, 0, 5.0),
            (0, 0.0, 10, 0.0),
            (0, 0.0, 0, 0.0),
        ] {
            let directory = TempDir::new("model-history");
            let path = directory.path().join("model-speeds.json");
            let contents = serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "saved_at_ms": 1,
                "profiles": [{
                    "model": "model",
                    "profile_id": PROFILE_ID,
                    "label": "profile",
                    "prompt_tokens": prompt_tokens,
                    "prompt_seconds": prompt_seconds,
                    "decode_tokens": decode_tokens,
                    "decode_seconds": decode_seconds,
                    "sessions": 1,
                    "last_used_ms": 1,
                }],
            }))
            .unwrap();
            fs::write(&path, &contents).unwrap();
            let history = ModelHistory::open(Some(path.clone()));
            assert_eq!(
                history.persistence().error.unwrap().code(),
                "history_corrupt"
            );
            assert!(history.lookup("model", PROFILE_ID).is_none());

            let active = identity("model", 10, 1);
            history
                .start_session(
                    &active,
                    ProfileDescriptor {
                        id: PROFILE_ID.to_owned(),
                        label: "profile".to_owned(),
                    },
                )
                .unwrap();
            history
                .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 2)
                .unwrap();
            assert_eq!(
                history.lookup("model", PROFILE_ID).unwrap().prompt_tps,
                Some(10.0)
            );
            assert!(history.flush(true, 3).is_err());
            assert_eq!(fs::read(&path).unwrap(), contents);
        }
    }

    #[test]
    fn competing_writer_loads_history_but_remains_read_only() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let writer = ModelHistory::open(Some(path.clone()));
        let active = identity("model", 10, 1);
        writer
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "profile".to_owned(),
                },
            )
            .unwrap();
        writer
            .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 1)
            .unwrap();
        writer.flush(true, 2).unwrap();

        let reader = ModelHistory::open(Some(path));
        assert_eq!(reader.persistence().status, PersistenceStatus::ReadOnly);
        assert_eq!(
            reader.lookup("model", PROFILE_ID).unwrap().prompt_tokens,
            10
        );
        let reader_session = identity("other", 20, 1);
        reader
            .start_session(
                &reader_session,
                ProfileDescriptor {
                    id: OTHER_PROFILE_ID.to_owned(),
                    label: "other profile".to_owned(),
                },
            )
            .unwrap();
        reader
            .observe(
                &snapshot(&reader_session, Some(5), Some(1.0), None, None),
                3,
            )
            .unwrap();
        let error = reader.flush(true, 4).unwrap_err();
        assert_eq!(error.code(), "history_writer_locked");
        assert_eq!(reader.persistence().status, PersistenceStatus::ReadOnly);
    }

    #[test]
    fn transient_write_failure_keeps_counters_and_recovers_on_later_flush() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path));
        let active = identity("model", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "profile".to_owned(),
                },
            )
            .unwrap();
        history
            .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 1)
            .unwrap();

        let moved = directory.path().with_extension("moved");
        crate::platform::fs::replace(directory.path(), &moved).unwrap();
        let failure = history.flush(true, 2).unwrap_err();
        assert_eq!(failure.code(), "history_io");
        assert!(
            std::error::Error::source(&failure).is_some(),
            "an I/O failure keeps the operating-system error as its source"
        );
        assert!(history.persistence().dirty);
        crate::platform::fs::replace(&moved, directory.path()).unwrap();

        assert!(history.flush(true, 3).unwrap());
        assert!(!history.persistence().dirty);
        drop(history);
        let reloaded = ModelHistory::open(Some(directory.path().join("model-speeds.json")));
        assert_eq!(
            reloaded.lookup("model", PROFILE_ID).unwrap().prompt_tokens,
            10
        );
    }

    #[test]
    fn invalid_finite_values_and_profile_identity_conflicts_are_rejected() {
        let history = ModelHistory::open(None);
        let active = identity("model", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "first".to_owned(),
                },
            )
            .unwrap();
        let error = history
            .observe(
                &snapshot(&active, Some(1), Some(f64::INFINITY), None, None),
                1,
            )
            .unwrap_err();
        assert_eq!(error.code(), "invalid_history_value");
        history
            .observe(&snapshot(&active, Some(1), Some(1.0), None, None), 2)
            .unwrap();
        history.finish_session(&active);

        let replacement = identity("model", 11, 2);
        let error = history
            .start_session(
                &replacement,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "different".to_owned(),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "profile_identity_conflict");
    }

    #[test]
    fn profile_ids_must_be_exact_lowercase_128_bit_fingerprints() {
        let history = ModelHistory::open(None);
        let active = identity("model", 10, 1);
        for invalid in [
            "",
            "1111111111111111111111111111111",
            "111111111111111111111111111111111",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "gggggggggggggggggggggggggggggggg",
        ] {
            let error = history
                .start_session(
                    &active,
                    ProfileDescriptor {
                        id: invalid.to_owned(),
                        label: "profile".to_owned(),
                    },
                )
                .unwrap_err();
            assert_eq!(error.code(), "invalid_history_profile", "{invalid:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn persisted_contract_is_versioned_bounded_and_private() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path.clone()));
        let active = identity("model", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "safe label".to_owned(),
                },
            )
            .unwrap();
        history
            .observe(
                &snapshot(&active, Some(10), Some(1.0), Some(5), Some(1.0)),
                1,
            )
            .unwrap();
        history.flush(true, 2).unwrap();

        let bytes = fs::read(&path).unwrap();
        let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(document["schema_version"], 1);
        assert_eq!(document["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(document["profiles"][0]["model"], "model");
        assert_eq!(document["profiles"][0]["profile_id"], PROFILE_ID);
        assert!(document.get("requests").is_none());
        assert!(document["profiles"][0].get("prompts").is_none());
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_oversized_history_inputs_are_rejected_without_following() {
        use std::os::unix::fs::symlink;

        let directory = TempDir::new("model-history");
        let target = directory.path().join("outside.json");
        fs::write(&target, b"private outside bytes").unwrap();
        let link = directory.path().join("model-speeds.json");
        symlink(&target, &link).unwrap();
        let linked = ModelHistory::open(Some(link));
        let linked_error = linked.persistence().error.unwrap();
        assert_eq!(linked_error.code(), "history_file_unsafe");
        assert_eq!(fs::read(&target).unwrap(), b"private outside bytes");

        let oversized_dir = TempDir::new("model-history");
        let oversized = oversized_dir.path().join("model-speeds.json");
        let file = File::create(&oversized).unwrap();
        file.set_len(MAX_DOCUMENT_BYTES + 1).unwrap();
        let history = ModelHistory::open(Some(oversized));
        assert_eq!(
            history.persistence().error.unwrap().code(),
            "history_too_large"
        );
    }

    #[test]
    fn concurrent_flushes_cannot_replace_a_newer_document_with_an_older_snapshot() {
        use std::sync::Barrier;
        use std::thread;

        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path.clone()));
        let active = identity("model", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "profile".to_owned(),
                },
            )
            .unwrap();
        history
            .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 1)
            .unwrap();

        let captured = Arc::new(Barrier::new(2));
        let proceed = Arc::new(Barrier::new(2));
        *history.inner.flush_hook.lock_recover() =
            Some((Arc::clone(&captured), Arc::clone(&proceed)));
        let first_history = history.clone();
        let first = thread::spawn(move || first_history.flush(true, 2).unwrap());
        captured.wait();

        history
            .observe(&snapshot(&active, Some(20), Some(2.0), None, None), 3)
            .unwrap();
        let second_history = history.clone();
        let second = thread::spawn(move || second_history.flush(true, 4).unwrap());
        proceed.wait();
        assert!(first.join().unwrap());
        assert!(second.join().unwrap());
        assert!(!history.persistence().dirty);
        drop(history);

        let reloaded = ModelHistory::open(Some(path));
        assert_eq!(
            reloaded.lookup("model", PROFILE_ID).unwrap().prompt_tokens,
            20
        );
    }

    #[test]
    fn retention_evicts_the_oldest_inactive_profile_at_the_global_limit() {
        let history = ModelHistory::open(None);
        for index in 0..=MAX_PROFILES {
            let active = identity(
                "model",
                100 + u32::try_from(index).unwrap(),
                index as u64 + 1,
            );
            let profile_id = format!("{index:032x}");
            history
                .start_session(
                    &active,
                    ProfileDescriptor {
                        id: profile_id,
                        label: format!("profile {index}"),
                    },
                )
                .unwrap();
            history
                .observe(
                    &snapshot(&active, Some(1), Some(1.0), None, None),
                    index as u64 + 1,
                )
                .unwrap();
        }

        assert_eq!(history.all_profiles().len(), MAX_PROFILES);
        assert!(
            history
                .lookup("model", "00000000000000000000000000000000")
                .is_none()
        );
        assert!(
            history
                .lookup("model", &format!("{MAX_PROFILES:032x}"))
                .is_some()
        );
    }

    #[test]
    fn loaded_counter_overflow_returns_an_error_without_changing_history() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "saved_at_ms": 1,
                "profiles": [{
                    "model": "model",
                    "profile_id": PROFILE_ID,
                    "label": "profile",
                    "prompt_tokens": u64::MAX,
                    "decode_tokens": 0,
                    "prompt_seconds": 1.0,
                    "decode_seconds": 0.0,
                    "sessions": 1,
                    "last_used_ms": 1
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let history = ModelHistory::open(Some(path));
        let active = identity("model", 10, 2);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "profile".to_owned(),
                },
            )
            .unwrap();
        let error = history
            .observe(&snapshot(&active, Some(1), Some(1.0), None, None), 2)
            .unwrap_err();
        assert_eq!(error.code(), "history_counter_overflow");
        let unchanged = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!(unchanged.prompt_tokens, u64::MAX);
        assert_eq!(unchanged.prompt_seconds, 1.0);
        assert_eq!(unchanged.sessions, 1);
        assert_eq!(unchanged.last_used_ms, Some(1));
    }

    #[test]
    fn wall_clock_regression_cannot_move_last_used_backwards() {
        let history = ModelHistory::open(None);
        let active = identity("model", 10, 1);
        history
            .start_session(
                &active,
                ProfileDescriptor {
                    id: PROFILE_ID.to_owned(),
                    label: "profile".to_owned(),
                },
            )
            .unwrap();
        history
            .observe(&snapshot(&active, Some(10), Some(1.0), None, None), 100)
            .unwrap();
        history
            .observe(&snapshot(&active, Some(20), Some(2.0), None, None), 90)
            .unwrap();

        assert_eq!(
            history.lookup("model", PROFILE_ID).unwrap().last_used_ms,
            Some(100)
        );
    }
}

#[cfg(test)]
mod peak_vram_tests {
    use super::tests::{PROFILE_ID, identity, snapshot};
    use super::*;
    use crate::testkit::TempDir;

    fn profile() -> ProfileDescriptor {
        ProfileDescriptor {
            id: PROFILE_ID.to_owned(),
            label: "profile".to_owned(),
        }
    }

    fn with_active_session(history: &ModelHistory) -> PerformanceSessionIdentity {
        let active = identity("model", 10, 1);
        history.start_session(&active, profile()).unwrap();
        active
    }

    /// A version 1 document as the daemon wrote it before peaks existed, with
    /// the fields of one profile overridable.
    fn document(overrides: serde_json::Value) -> Vec<u8> {
        let mut base = serde_json::json!({
            "model": "model",
            "profile_id": PROFILE_ID,
            "label": "profile",
            "prompt_tokens": 10,
            "prompt_seconds": 1.0,
            "decode_tokens": 5,
            "decode_seconds": 1.0,
            "sessions": 1,
            "last_used_ms": 1,
        });
        let serde_json::Value::Object(overrides) = overrides else {
            panic!("the overrides are an object");
        };
        base.as_object_mut().unwrap().extend(overrides);
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "saved_at_ms": 1,
            "profiles": [base],
        }))
        .unwrap()
    }

    #[test]
    fn peak_only_increases_and_survives_flush_and_restore() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path.clone()));
        with_active_session(&history);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), None);

        let mut revision = history.revision();
        history.record_peak_vram(20_000);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(20_000));
        assert!(
            history.revision() > revision,
            "a new peak moves the revision"
        );
        assert!(history.persistence().dirty);

        revision = history.revision();
        history.record_peak_vram(27_900);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(27_900));
        assert!(history.revision() > revision);

        revision = history.revision();
        history.record_peak_vram(25_000);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(27_900));
        assert_eq!(
            history.revision(),
            revision,
            "a lower reading changes nothing"
        );

        assert!(history.flush(true, 5).unwrap());
        drop(history);

        let restored = ModelHistory::open(Some(path));
        assert!(restored.persistence().error.is_none());
        assert_eq!(restored.peak_vram_mib("model", PROFILE_ID), Some(27_900));
    }

    #[test]
    fn nothing_is_recorded_without_an_active_session_or_a_reading() {
        let history = ModelHistory::open(None);
        history.record_peak_vram(27_900);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), None);
        assert!(history.all_profiles().is_empty());
        assert_eq!(history.revision(), 0);

        let active = with_active_session(&history);
        history.record_peak_vram(0);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), None);
        assert_eq!(history.revision(), 0);

        history.record_peak_vram(27_900);
        assert!(history.finish_session(&active));
        history.record_peak_vram(30_000);
        assert_eq!(
            history.peak_vram_mib("model", PROFILE_ID),
            Some(27_900),
            "a finished session no longer records"
        );
    }

    #[test]
    fn a_peak_belongs_to_the_profile_of_the_active_session() {
        let history = ModelHistory::open(None);
        let first = with_active_session(&history);
        history.record_peak_vram(20_000);
        let other = ProfileDescriptor {
            id: "22222222222222222222222222222222".to_owned(),
            label: "other".to_owned(),
        };
        history
            .start_session(&identity("model", 11, 2), other)
            .unwrap();
        assert!(!history.finish_session(&first), "the first session is gone");
        history.record_peak_vram(27_900);

        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(20_000));
        assert_eq!(
            history.peak_vram_mib("model", "22222222222222222222222222222222"),
            Some(27_900)
        );
        let peaks: Vec<_> = history
            .all_profiles()
            .into_iter()
            .map(|profile| (profile.profile_id, profile.peak_vram_mib))
            .collect();
        assert_eq!(
            peaks,
            [
                (PROFILE_ID.to_owned(), Some(20_000)),
                ("22222222222222222222222222222222".to_owned(), Some(27_900)),
            ]
        );
    }

    #[test]
    fn a_peak_keeps_the_speed_history_and_counts_the_session_once() {
        let history = ModelHistory::open(None);
        let active = with_active_session(&history);
        history.record_peak_vram(27_900);
        assert_eq!(
            history.all_profiles()[0].history.sessions,
            1,
            "the session that loaded the model is counted"
        );
        history
            .observe(
                &snapshot(&active, Some(10), Some(1.0), Some(5), Some(1.0)),
                7,
            )
            .unwrap();
        history.record_peak_vram(28_000);

        let view = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!(
            view.sessions, 1,
            "tokens in the same session add no second one"
        );
        assert_eq!(view.decode_tokens, 5);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(28_000));
    }

    #[test]
    fn a_higher_peak_does_not_count_a_session_on_a_profile_with_history() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path.clone()));
        let first = with_active_session(&history);
        history
            .observe(
                &snapshot(&first, Some(10), Some(1.0), Some(5), Some(1.0)),
                7,
            )
            .unwrap();
        history.record_peak_vram(20_000);
        assert!(history.finish_session(&first));
        assert!(history.flush(true, 8).unwrap());
        let before = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!((before.sessions, before.last_used_ms), (1, Some(7)));

        // A second session serves no tokens, but its peak reads higher.
        history
            .start_session(&identity("model", 11, 2), profile())
            .unwrap();
        history.record_peak_vram(27_900);
        let after = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!(after.sessions, 1, "no tokens, no session");
        assert_eq!(after.last_used_ms, Some(7), "only served tokens move it");
        assert_eq!(after.decode_tokens, 5);
        assert!(history.flush(true, 9).unwrap());
        drop(history);

        let restored = ModelHistory::open(Some(path));
        assert!(restored.persistence().error.is_none());
        assert_eq!(restored.peak_vram_mib("model", PROFILE_ID), Some(27_900));
        assert_eq!(restored.lookup("model", PROFILE_ID).unwrap().sessions, 1);
    }

    #[test]
    fn v1_file_without_peak_field_still_loads() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        fs::write(&path, document(serde_json::json!({}))).unwrap();

        let history = ModelHistory::open(Some(path));
        assert!(history.persistence().error.is_none());
        let view = history.lookup("model", PROFILE_ID).unwrap();
        assert_eq!(view.decode_tokens, 5);
        assert_eq!(history.peak_vram_mib("model", PROFILE_ID), None);
        assert_eq!(history.all_profiles()[0].peak_vram_mib, None);
    }

    #[test]
    fn peak_without_token_samples_is_not_corrupt() {
        let directory = TempDir::new("model-history");
        let path = directory.path().join("model-speeds.json");
        let history = ModelHistory::open(Some(path.clone()));
        with_active_session(&history);
        history.record_peak_vram(27_900);
        assert!(history.flush(true, 5).unwrap());
        drop(history);

        let restored = ModelHistory::open(Some(path));
        assert!(restored.persistence().error.is_none());
        assert_eq!(restored.peak_vram_mib("model", PROFILE_ID), Some(27_900));
        assert!(
            restored.lookup("model", PROFILE_ID).is_none(),
            "a peak alone is not a speed measurement"
        );
        assert_eq!(restored.count_other_profiles("model", "other"), 0);

        let zero_tokens = serde_json::json!({
            "prompt_tokens": 0, "prompt_seconds": 0.0,
            "decode_tokens": 0, "decode_seconds": 0.0,
        });
        for (fields, corrupt) in [
            (serde_json::json!({"peak_vram_mib": 27_900}), false),
            (serde_json::json!({"peak_vram_mib": 0}), true),
            (
                serde_json::json!({"peak_vram_mib": 27_900, "sessions": 0}),
                true,
            ),
            (
                serde_json::json!({"peak_vram_mib": 27_900, "last_used_ms": null}),
                true,
            ),
            (
                serde_json::json!({"peak_vram_mib": 27_900, "prompt_seconds": 5.0}),
                true,
            ),
        ] {
            let mut merged = zero_tokens.clone();
            merged
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let directory = TempDir::new("model-history");
            let path = directory.path().join("model-speeds.json");
            fs::write(&path, document(merged.clone())).unwrap();
            let loaded = ModelHistory::open(Some(path));
            assert_eq!(
                loaded.persistence().error.map(|error| error.code()),
                corrupt.then_some("history_corrupt"),
                "{merged}"
            );
        }
    }
}

#[cfg(test)]
mod active_peak_tests {
    use super::tests::{PROFILE_ID, identity};
    use super::*;

    fn profile(id: &str) -> ProfileDescriptor {
        ProfileDescriptor {
            id: id.to_owned(),
            label: "profile".to_owned(),
        }
    }

    #[test]
    fn the_active_profile_peak_is_absent_until_one_is_recorded() {
        let history = ModelHistory::open(None);
        assert_eq!(history.active_peak_vram_mib(), None, "no session");

        let active = identity("model", 10, 1);
        history.start_session(&active, profile(PROFILE_ID)).unwrap();
        assert_eq!(history.active_peak_vram_mib(), None, "no peak yet");

        history.record_peak_vram(27_900);
        assert_eq!(history.active_peak_vram_mib(), Some(27_900));

        assert!(history.finish_session(&active));
        assert_eq!(history.active_peak_vram_mib(), None, "session finished");
    }

    #[test]
    fn a_new_session_reads_the_peak_stored_for_its_own_profile() {
        let history = ModelHistory::open(None);
        let first = identity("model", 10, 1);
        history.start_session(&first, profile(PROFILE_ID)).unwrap();
        history.record_peak_vram(27_900);

        // The same model with another launch profile has not been seen yet.
        let other = identity("model", 11, 2);
        let other_id = "22222222222222222222222222222222";
        history.start_session(&other, profile(other_id)).unwrap();
        assert_eq!(history.active_peak_vram_mib(), None);

        // Loading the first profile again finds what it held before.
        let again = identity("model", 12, 3);
        history.start_session(&again, profile(PROFILE_ID)).unwrap();
        assert_eq!(history.active_peak_vram_mib(), Some(27_900));
    }

    #[test]
    fn error_text_and_shape_are_unchanged() {
        let io = HistoryError::io(
            "open history",
            Path::new("/h/model-speeds.json"),
            std::io::Error::other("denied"),
        );
        assert_eq!(
            io.to_string(),
            "failed to open history /h/model-speeds.json: denied"
        );
        assert_eq!(
            serde_json::to_value(&io).unwrap(),
            serde_json::json!({
                "code": "history_io",
                "message": "failed to open history /h/model-speeds.json: denied"
            }),
            "the cause is not part of the status document"
        );
        let plain = HistoryError::CounterOverflow(Counter::Sessions);
        assert_eq!(plain.to_string(), "history session count overflow");
        assert!(std::error::Error::source(&plain).is_none());
        assert_eq!(plain, HistoryError::CounterOverflow(Counter::Sessions));
    }
}
