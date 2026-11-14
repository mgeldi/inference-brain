//! The draft head a Strata launch loads onto the card.
//!
//! Strata's MTP draft layer is a directory (`--mtp`, optional: a row without it runs no draft
//! layer) of
//! `dense.bin`, `experts.bin`, `draft_vocab.bin` and a text index. The engine puts the layer on
//! the card **before** it sizes the expert cache — its log reads "expert cache auto: %.2f GiB
//! free, %d MiB reserved (+%lld MiB for the draft head)" — and Strata's `docs/DETAILS.md` puts a
//! number on it: "the draft layer's ~0.7-1 GiB of VRAM goes to the expert cache" when a launch
//! runs without `--mtp`. On the workstation's pack the two weight files are 111 MB and 675 MB,
//! which is the same 0.77 GiB, so both stand on the card and the card's part of the Pack rule
//! counts them. The vocabulary subset (`draft_vocab.bin`, 415 KB) is below a MiB and is left
//! out.
//!
//! The weighing is a `stat` of each file, like the projector's: a launch whose `--mtp` is stated
//! as a relative path (the engine resolves it against **its** working directory, which this
//! module does not know) or whose files cannot be weighed says `Unknown`, and the Pack rule is then
//! `unknown` — never a draft head of zero. A launch that states no `--mtp` runs without a draft
//! layer: the engine's own words, "the server also runs without it". An absolute folder that is
//! not complete is left off the line by the launch itself (`backends::strata_mtp`), so the plan
//! weighed here names no `--mtp` for it.

use super::flags::stated_knob;
use crate::backend_kind::fit_rules::{FitRule, PackRule};
use crate::launch::plan::LaunchPlan;
use std::path::Path;

const BYTES_PER_MIB: u64 = 1_048_576;

/// The draft head as the Pack rule counts it: the files of the directory the launch names,
/// weighed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DraftHead {
    /// The launch loads none: the engine names no draft directory, or the row states none.
    #[default]
    Absent,
    /// The card holds a head of these bytes.
    Known(u64),
    /// The card holds one whose files the caller could not weigh: the rule says nothing.
    Unknown,
}

impl DraftHead {
    /// The head's MiB: `Some(0)` for a launch that loads none, the files' whole MiB otherwise,
    /// and `None` for a head that was not weighed.
    pub(crate) fn mib(self) -> Option<u64> {
        match self {
            Self::Absent => Some(0),
            Self::Known(bytes) => Some(bytes / BYTES_PER_MIB),
            Self::Unknown => None,
        }
    }
}

/// The draft head of `plan`'s launch, weighed. **This stats files**, so a caller that holds a
/// lock it must not keep across a slow disk does what it does for the projector: the row build
/// already stats the artifact's files there.
pub(crate) fn draft_head_bytes(plan: &LaunchPlan) -> DraftHead {
    let FitRule::Pack(PackRule {
        draft_head: Some(rule),
        ..
    }) = plan.spec().caps.fit
    else {
        return DraftHead::Absent;
    };
    let Some(directory) = stated_knob(plan, &rule.option) else {
        return DraftHead::Absent;
    };
    weigh(Path::new(directory), rule.files)
}

/// The sum of `files` in `directory`: `Unknown` for a relative directory and for a file that is
/// not there or cannot be read — a size that is only partly known is no size.
fn weigh(directory: &Path, files: &[&str]) -> DraftHead {
    if !directory.is_absolute() {
        return DraftHead::Unknown;
    }
    let total = files.iter().try_fold(0_u64, |total, file| {
        let metadata = std::fs::metadata(directory.join(file)).ok()?;
        metadata
            .is_file()
            .then(|| total.saturating_add(metadata.len()))
    });
    total.map_or(DraftHead::Unknown, DraftHead::Known)
}
