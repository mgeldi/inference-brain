//! The downloads that ended with a verified file and without the row they were asked to add
//! (T-09Q), and the one notice each of them becomes.
//!
//! A Hugging Face download that was sent with the row to add (`add`) can end as a job that
//! succeeded — the file is in the models folder — whose result says `add_error` and not `added`
//! (`product::service::hf::register`). Nothing else in the window lists a file that is in the
//! models folder and in no catalog, so the person has to be told. The panel that follows the job
//! tells it in place; a download that ends while no panel follows it is the case for a
//! [`Notice::DownloadNotAdded`].
//!
//! **The core tells, once per job.** The webview is rebuilt whenever it is reloaded or shown again,
//! and a page forgets what it said; this watch lives as long as the core, so it is the one that
//! knows which jobs it already told. The notice carries the job and the file's name and nothing
//! else: the library's words can hold the path of the catalog, and a notice goes to the
//! operating system's notifications too.

use super::events::Notice;
use crate::product::{JobSnapshot, JobStatus, ProductSnapshot};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

/// The keys of a download's result that say whether its row was written. A result of any other
/// shape (a search, an install) does not read as one: it has no `file`.
#[derive(Deserialize)]
struct DownloadEnd {
    file: String,
    #[serde(default)]
    added: Option<Value>,
    #[serde(default)]
    add_error: Option<String>,
}

/// The file's name and the job, when `job` is a download that left a file and no row.
fn unadded(job: &JobSnapshot) -> Option<(String, String)> {
    if job.status != JobStatus::Succeeded {
        return None;
    }
    let end = serde_json::from_value::<DownloadEnd>(job.result.clone()?).ok()?;
    // A download that was not asked to add a row states neither `added` nor `add_error`.
    if end.added.is_some() || end.add_error.is_none() {
        return None;
    }
    let name = end.file.rsplit('/').next().unwrap_or(&end.file);
    Some((job.id.clone(), name.to_owned()))
}

/// The notices of the downloads in `snapshot` that `told` has not named yet, in the
/// snapshot's order; each job is named in `told` as it is told. A job that left the
/// snapshot is forgotten (the store drops the oldest finished jobs, and an id is never reused).
pub(super) fn untold(told: &mut HashSet<String>, snapshot: &ProductSnapshot) -> Vec<Notice> {
    told.retain(|id| snapshot.jobs.iter().any(|job| &job.id == id));
    snapshot
        .jobs
        .iter()
        .filter_map(unadded)
        .filter(|(job, _)| told.insert(job.clone()))
        .map(|(job, file)| Notice::DownloadNotAdded { job, file })
        .collect()
}
