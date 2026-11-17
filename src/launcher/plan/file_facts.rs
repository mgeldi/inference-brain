//! Reading the model file a launch names, for the rules that need a fact of it (R-02, R-10).
//!
//! `LaunchPlan::judge_model_file` is the whole of it: it asks `launch::file_rules::wants` how far
//! into the file the engine's rules could look, reads that much of the GGUF artifact the plan
//! names through the bounded `model_file::gguf` reader, and records the findings on the plan
//! (`LaunchPlan::record_file_rule_findings`). A launch no rule can fire on reads nothing.
//! `planned_read` is that read as a value — the artifact, and how far into it — and `reads` (test
//! builds) is the tally of the reads really performed: a test of "the file is not read when no
//! rule can fire", or of how far the read goes, has both the plan and the fact in front of it.
//!
//! **This reads a file**, which `LaunchPlan::resolve` never does, so it is for the callers that
//! hold no lock: `ib doctor`, `ib dry-run`, `ib launch` and the desktop's profile preview. The
//! daemon's start paths resolve plans under the Supervisor lock and never call it, so the rules
//! are not evaluated there. (Its `/models` rows read the same table for their cache sizes, once
//! per version of a file: `supervisor::kv_shapes`.)
//!
//! What cannot be read makes no finding. A launch whose artifact is not named like a GGUF, does
//! not exist, or is not a file the reader can parse is an unknown, never a "missing", and a
//! finding is a warning only: the launch is untouched.

use crate::backend_kind::fit_rules::FitRule;
use crate::launch::file_rules;
use crate::launch::knobs::Finding;
use crate::launch::plan::LaunchPlan;
use crate::model_file::gguf;
use crate::model_file::gguf::{GgufFacts, Want};
use crate::model_file::hf_config;
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// The reads `judge_model_file` performed on this thread: the artifact, and how far into it.
    static READS: std::cell::RefCell<Vec<(PathBuf, Want)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl LaunchPlan {
    /// The findings of the rules that need a fact of the model file, for the launch this plan
    /// describes: the file is read as far as those rules could look, the findings are kept on the
    /// plan beside the findings of its arguments, and handed back for the caller to report.
    /// Judging again adds no finding twice.
    pub(crate) fn judge_model_file(&mut self) -> Vec<Finding> {
        let Some((path, want)) = planned_read(self) else {
            return Vec::new();
        };
        #[cfg(test)]
        READS.with(|reads| reads.borrow_mut().push((path.clone(), want)));
        let Ok(facts) = gguf::read(&path, want) else {
            return Vec::new();
        };
        self.record_file_rule_findings(&facts)
    }

    /// [`Self::judge_model_file`] and the file's metadata in **one** read: the file is read once,
    /// as far as the rules could look (the key/value table at least, which is what the caller
    /// wants of it), the findings are kept on the plan and the facts handed back. `None` when the
    /// launch names no GGUF, or the file is not there or cannot be parsed.
    pub(crate) fn judge_and_read_model_file(&mut self) -> Option<GgufFacts> {
        let path = gguf_artifact(self)?;
        let want = file_rules::wants(self).unwrap_or(Want::Metadata);
        #[cfg(test)]
        READS.with(|reads| reads.borrow_mut().push((path.clone(), want)));
        let facts = gguf::read(&path, want).ok()?;
        self.record_file_rule_findings(&facts);
        Some(facts)
    }
}

/// The reads of model files on this thread (a plan judged, a plan's metadata read), oldest first,
/// with the tally emptied: a test names the read it expects, judges the plan, and reads off what
/// was opened. A launch
/// no rule can fire on leaves the tally as it found it, because there is nothing to open.
#[cfg(test)]
pub(crate) fn reads() -> Vec<(PathBuf, Want)> {
    READS.with(std::cell::RefCell::take)
}

/// The metadata of the GGUF artifact `plan` names: the context the model was trained at and the
/// attention dimensions, read no further than the key/value table; for a model folder the same
/// figures from its `config.json` (`model_file::hf_config`), or from the GGUF header its engine keeps
/// in the folder (Edge0's skeleton, `FolderRule::header_file`). `None` when the launch names no file
/// that reads as a GGUF and no folder that states them, when the file is not there, and when the
/// reader cannot parse it — an unknown, never a zero.
///
/// **This reads a file**, like [`LaunchPlan::judge_model_file`], and for the same callers. A
/// caller that wants the findings of the file rules **and** the metadata reads once, with
/// [`LaunchPlan::judge_and_read_model_file`]; this is for one that wants the metadata alone (the
/// switch's preflight, `ib doctor`).
pub(crate) fn read_metadata(plan: &LaunchPlan) -> Option<GgufFacts> {
    // A model folder (vLLM, FreeToken) states the same dimensions in its `config.json`, which the
    // `/models` row reads too (`supervisor::kv_shapes`): the switch's preflight sizes it alike.
    let folder = PathBuf::from(plan.facts().model_artifact.as_deref()?);
    if folder.is_dir() {
        return hf_config::facts_of(&folder).or_else(|| folder_header(plan, &folder));
    }
    read_artifact(&gguf_artifact(plan)?)
}

/// The key/value table of the GGUF a released model folder keeps its header in (Edge0's
/// `model-skeleton.gguf`, `FolderRule::header_file`), `None` for an engine whose folders keep no
/// such file, and when the file is not there or cannot be parsed.
fn folder_header(plan: &LaunchPlan, folder: &Path) -> Option<GgufFacts> {
    let FitRule::Folder(rule) = plan.spec().caps.fit else {
        return None;
    };
    read_artifact(&folder.join(rule.header_file)).filter(|facts| facts.context_length.is_some())
}

/// The GGUF at `path`, read as far as `want` asks, `None` when it cannot be read. A caller that
/// judges **several** launches of one row (the desktop's per-option costs,
/// `desktop::preview_costs`) opens the file once, at the depth the deepest of them needs, and
/// shares what it read: the artifact of the row is the same file for every candidate.
pub(crate) fn read_artifact_at(path: &Path, want: Want) -> Option<GgufFacts> {
    #[cfg(test)]
    READS.with(|reads| reads.borrow_mut().push((path.to_path_buf(), want)));
    gguf::read(path, want).ok()
}

/// The key/value table of the GGUF at `path`, `None` when it cannot be read.
pub(crate) fn read_artifact(path: &Path) -> Option<GgufFacts> {
    #[cfg(test)]
    READS.with(|reads| {
        reads
            .borrow_mut()
            .push((path.to_path_buf(), Want::Metadata))
    });
    gguf::read(path, Want::Metadata).ok()
}

/// The read of the model file the file rules plan for `plan`: how far into it a rule could look,
/// and the GGUF artifact it would look in. `None` when no rule can fire on this launch, or the
/// launch names no file to read. [`LaunchPlan::judge_model_file`] opens this read and no other,
/// and `reads` is the tally of what it opened: a launch no rule can fire on is planned `None` and
/// performs no read, even when its file would offend a rule the launch does not turn on.
pub(crate) fn planned_read(plan: &LaunchPlan) -> Option<(PathBuf, Want)> {
    let want = file_rules::wants(plan)?;
    let path = gguf_artifact(plan)?;
    Some((path, want))
}

/// The artifact the launch names as its model, when it is named like a GGUF (the one name test
/// of `model_file::gguf`, shared with the desktop scan) and is a file that exists on this machine.
pub(crate) fn gguf_artifact(plan: &LaunchPlan) -> Option<PathBuf> {
    let path = PathBuf::from(plan.facts().model_artifact.as_deref()?);
    gguf::named_gguf(&path)
        .then_some(path)
        .filter(|path| path.is_file())
}
