//! The store of background jobs (install, download, validate) that `ProductService` starts and
//! the desktop and the command line watch by snapshot.
//!
//! `JobStore` is a shared map of records behind one mutex that guards memory only. `create` makes a
//! queued job and returns a `JobHandle`: the worker reports through it (`running`, `progress`,
//! `succeed`, `fail`) and polls it for cancellation (`check_cancelled`). `cancel` only sets the
//! job's flag, so the worker stops at its next check, and it refuses a job that has finished.
//! `snapshots` lists the newest job first by creation order, not by id, because ids begin with a
//! millisecond clock and tie within one millisecond.
//!
//! A job that is the driver of the one-button setup carries `setup` (`JobHandle::set_setup`), and
//! mirrors the stage, the progress, the bytes and the words of the sub-job that runs now
//! (`JobHandle::mirror`), so that the window follows one job through the three parts.
//!
//! The store is bounded: at most `MAX_FINISHED_JOBS` finished jobs are kept, the ones that finished
//! longest ago going first, and queued or running jobs are never dropped. A job that ends because
//! it was cancelled is `Cancelled`; any other error is `Failed`, and the error text is both its
//! message and its error.

use super::pairs::SetupProgress;
use super::types::{JobId, JobSnapshot, JobStage, JobStatus};
use super::{Cancelled, ProductError};
use crate::sync::LockExt;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Moves the shared job sequence up to at least `floor`, so that a test can create jobs on both
/// sides of a boundary of the sequence wherever it stands, instead of creating thousands. The
/// counter is process-wide, so a test in the same binary must not assert absolute ids.
#[cfg(test)]
pub(crate) fn raise_sequence_to(floor: u64) {
    NEXT_ID.fetch_max(floor, Ordering::Relaxed);
}

/// How many finished jobs the store keeps; the ones that finished longest ago go first. Queued and
/// running jobs are never dropped. The desktop shows the newest 8 and refreshes every 2 seconds,
/// each refresh being a job, so without a limit the store grows for as long as the window is open.
pub(crate) const MAX_FINISHED_JOBS: usize = 32;

#[derive(Clone, Default)]
pub(super) struct JobStore(Arc<Mutex<HashMap<JobId, Record>>>);

#[derive(Clone)]
struct Record {
    snapshot: JobSnapshot,
    cancel: Arc<AtomicBool>,
    /// Creation order. Ids start with a millisecond clock and compare as text, so they do not
    /// order jobs created in the same millisecond.
    created: u64,
    /// When the job reached a final status, on the same counter as `created`.
    finished: Option<u64>,
}

#[derive(Clone)]
pub(super) struct JobHandle {
    id: JobId,
    store: JobStore,
    cancel: Arc<AtomicBool>,
    /// `(before, whole)` of a download that is one of several ([`JobHandle::within`]).
    span: Option<(u64, u64)>,
}

impl JobStore {
    pub(super) fn create(&self, label: impl Into<String>, log_path: PathBuf) -> JobHandle {
        let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let timestamp = crate::clock::unix_ms();
        let id = format!("{timestamp}-{}-{sequence}", std::process::id());
        let label = label.into();
        let cancel = Arc::new(AtomicBool::new(false));
        let snapshot = JobSnapshot {
            id: id.clone(),
            label,
            stage: JobStage::Queued,
            status: JobStatus::Queued,
            progress: None,
            downloaded_bytes: 0,
            total_bytes: None,
            message: "Waiting to start".into(),
            log_path,
            error: None,
            result: None,
            setup: None,
        };
        self.0.lock_recover().insert(
            id.clone(),
            Record {
                snapshot,
                cancel: Arc::clone(&cancel),
                created: sequence,
                finished: None,
            },
        );
        JobHandle {
            id,
            store: self.clone(),
            cancel,
            span: None,
        }
    }

    pub(super) fn snapshots(&self) -> Vec<JobSnapshot> {
        let mut rows = self
            .0
            .lock_recover()
            .values()
            .map(|record| (record.created, record.snapshot.clone()))
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| std::cmp::Reverse(row.0));
        rows.into_iter().map(|(_, snapshot)| snapshot).collect()
    }

    /// The job `id` as it stands now; a clone of that one job only, not of the whole store.
    pub(super) fn get(&self, id: &str) -> Option<JobSnapshot> {
        self.0
            .lock_recover()
            .get(id)
            .map(|record| record.snapshot.clone())
    }

    pub(super) fn cancel(&self, id: &str) -> Result<(), ProductError> {
        let rows = self.0.lock_recover();
        let record = rows
            .get(id)
            .ok_or_else(|| ProductError::JobNotFound { id: id.to_owned() })?;
        if !matches!(
            record.snapshot.status,
            JobStatus::Queued | JobStatus::Running
        ) {
            return Err(ProductError::JobFinished { id: id.to_owned() });
        }
        record.cancel.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl JobHandle {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// The file this job's tools write their output to (`JobSnapshot::log_path`); empty once the
    /// store has forgotten the job.
    pub(super) fn log_path(&self) -> PathBuf {
        let rows = self.store.0.lock_recover();
        rows.get(&self.id)
            .map(|record| record.snapshot.log_path.clone())
            .unwrap_or_default()
    }

    pub(super) fn check_cancelled(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// The same job for one download of several: its [`progress`](Self::progress) counts `before`
    /// bytes as done and `whole` as the total, so the bar of an install of many parts runs once
    /// from zero to the sum and its total stays put (WIN-168).
    pub(super) fn within(&self, before: u64, whole: u64) -> JobHandle {
        JobHandle {
            span: Some((before, whole)),
            ..self.clone()
        }
    }

    pub(super) fn running(&self, stage: JobStage, message: impl Into<String>) {
        self.update(|snapshot| {
            snapshot.stage = stage;
            snapshot.status = JobStatus::Running;
            snapshot.message = message.into();
        });
    }

    pub(super) fn progress(
        &self,
        stage: JobStage,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        message: impl Into<String>,
    ) {
        let (downloaded_bytes, total_bytes) = match self.span {
            Some((before, whole)) => (
                before.saturating_add(downloaded_bytes).min(whole),
                Some(whole),
            ),
            None => (downloaded_bytes, total_bytes),
        };
        self.update(|snapshot| {
            snapshot.stage = stage;
            snapshot.status = JobStatus::Running;
            snapshot.downloaded_bytes = downloaded_bytes;
            snapshot.total_bytes = total_bytes;
            snapshot.progress = total_bytes
                .filter(|total| *total > 0)
                .map(|total| (downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0));
            snapshot.message = message.into();
        });
    }

    /// Shows how far the one-button setup has got (`JobSnapshot::setup`).
    pub(super) fn set_setup(&self, progress: SetupProgress) {
        self.update(|snapshot| snapshot.setup = Some(progress));
    }

    /// Copies the stage, the progress, the bytes and the words of the sub-job `sub` that runs now;
    /// the status, the result and the setup stay the driver's own. `(base, total)` makes one bar of
    /// successive downloads: `base` bytes are done before `sub` begins, and `total` (when known) is
    /// the whole; `(0, None)` shows `sub` as it is.
    pub(super) fn mirror(&self, sub: &JobSnapshot, (base, total): (u64, Option<u64>)) {
        let downloaded = base.saturating_add(sub.downloaded_bytes);
        self.update(|snapshot| {
            snapshot.stage = sub.stage.clone();
            snapshot.progress = total
                .filter(|total| *total > 0)
                .map(|total| (downloaded as f32 / total as f32).clamp(0.0, 1.0))
                .or(sub.progress);
            snapshot.downloaded_bytes = downloaded;
            snapshot.total_bytes = total.or(sub.total_bytes);
            snapshot.message = sub.message.clone();
        });
    }

    pub(super) fn succeed(&self, result: serde_json::Value, message: impl Into<String>) {
        self.update(|snapshot| {
            snapshot.stage = JobStage::Complete;
            snapshot.status = JobStatus::Succeeded;
            snapshot.progress = Some(1.0);
            snapshot.message = message.into();
            snapshot.result = Some(result);
            snapshot.error = None;
        });
    }

    /// Ends the job with `error`: cancelled when the user cancelled it, failed otherwise. The
    /// text of the error is the job's message and its error. An error that carries a structured
    /// body (`ProductError::job_result`: the memory preflight's refusal) puts it in the job's
    /// `result`, beside the same words; every other failed job has no result.
    pub(super) fn fail(&self, error: &ProductError) {
        let text = error.to_string();
        let result = error.job_result();
        let status = if error.is_cancelled() {
            JobStatus::Cancelled
        } else {
            JobStatus::Failed
        };
        self.update(|snapshot| {
            snapshot.status = status;
            snapshot.message = text.clone();
            snapshot.error = Some(text);
            snapshot.result = result;
        });
    }

    fn update(&self, update: impl FnOnce(&mut JobSnapshot)) {
        let mut rows = self.store.0.lock_recover();
        let Some(record) = rows.get_mut(&self.id) else {
            return;
        };
        update(&mut record.snapshot);
        if !is_finished(&record.snapshot.status) {
            record.finished = None;
        } else if record.finished.is_none() {
            record.finished = Some(NEXT_ID.fetch_add(1, Ordering::Relaxed));
            trim_finished(&mut rows);
        }
    }
}

fn is_finished(status: &JobStatus) -> bool {
    !matches!(status, JobStatus::Queued | JobStatus::Running)
}

/// Drops the jobs that finished longest ago until `MAX_FINISHED_JOBS` finished jobs are left.
fn trim_finished(rows: &mut HashMap<JobId, Record>) {
    let mut finished = rows
        .iter()
        .filter_map(|(id, record)| Some((record.finished?, id.clone())))
        .collect::<Vec<_>>();
    let excess = finished.len().saturating_sub(MAX_FINISHED_JOBS);
    finished.sort_unstable();
    for (_, id) in finished.into_iter().take(excess) {
        rows.remove(&id);
    }
}
