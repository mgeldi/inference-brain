//! The tensor-level facts of a model file, read once per version of it.
//!
//! The model page asks for the price of every option of a row each time a setting is staged
//! (`preview_costs::profile_costs`), and each ask needs the deepest read of the model's file
//! (`Want::TensorWeights`: the key/value table and the tensor-info table, several milliseconds for a
//! 27B file). What the read says depends on the file alone, so it is kept: [`tensor_facts`] answers
//! the facts of a path from memory while the file's length and modification time are the ones they
//! were read at, and reads the file again when either has moved. This is the key the daemon's own
//! memo of the same figures keeps (`supervisor::kv_shapes`).
//!
//! Start at [`tensor_facts`]; [`HeaderMemo`] is the memory behind it, with the read passed in so a
//! test counts the reads.
//!
//! What a reader must not break: the memo's lock is held for a lookup and for an insert, never across
//! the read of the file (rule 2), and the stamp is taken **before** the read, so a file replaced
//! during it is read again by the next ask instead of being kept under the stamp it no longer has.
//! A file that is not there, or whose system gives no modification time, is read every time and
//! kept for nothing. A file that is there and does not parse is kept as "no facts" under its stamp,
//! so a page that asks again does not read it again either. The memo holds [`KEPT`] files and
//! forgets the one used longest ago. Platform neutral: `std::fs::metadata` and a map.

use crate::launcher::plan::file_facts;
use crate::model_file::gguf::{GgufFacts, Want};
use crate::sync::LockExt;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// How many files the memo holds: a model page asks about one row at a time.
pub(crate) const KEPT: usize = 16;

/// What identifies one version of a file: replacing it moves one of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    /// The stamp of the file at `path`; `None` for a path that is not a file there, and for a system
    /// that states no modification time.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

/// What was read at one stamp.
struct Kept {
    stamp: Stamp,
    facts: Option<Arc<GgufFacts>>,
    /// The ask that used it last, for the choice of the one to forget.
    used: u64,
}

struct Book {
    files: BTreeMap<PathBuf, Kept>,
    /// How many asks have been answered: the clock of `Kept::used`.
    asks: u64,
}

/// The facts of model files, by path, at the stamp they were read at.
pub(crate) struct HeaderMemo {
    book: Mutex<Book>,
}

impl HeaderMemo {
    pub(crate) const fn new() -> Self {
        Self {
            book: Mutex::new(Book {
                files: BTreeMap::new(),
                asks: 0,
            }),
        }
    }

    /// The facts of the file at `path`: from memory when it is the version that was read, else
    /// `read` reads it, with no lock held. `None` is the answer for a file that is not there and for
    /// one `read` cannot read.
    pub(crate) fn facts_of(
        &self,
        path: &Path,
        read: impl FnOnce(&Path) -> Option<GgufFacts>,
    ) -> Option<Arc<GgufFacts>> {
        let Some(stamp) = Stamp::of(path) else {
            return read(path).map(Arc::new);
        };
        if let Some(kept) = self.recall(path, stamp) {
            return kept;
        }
        let facts = read(path).map(Arc::new);
        self.keep(path, stamp, facts.clone());
        facts
    }

    /// What is kept for `path` at `stamp`: `Some(facts)` when that version was read (the facts may
    /// be none), `None` when it was not.
    fn recall(&self, path: &Path, stamp: Stamp) -> Option<Option<Arc<GgufFacts>>> {
        let mut book = self.book.lock_recover();
        book.asks = book.asks.saturating_add(1);
        let asks = book.asks;
        let kept = book
            .files
            .get_mut(path)
            .filter(|kept| kept.stamp == stamp)?;
        kept.used = asks;
        Some(kept.facts.clone())
    }

    fn keep(&self, path: &Path, stamp: Stamp, facts: Option<Arc<GgufFacts>>) {
        let mut book = self.book.lock_recover();
        let used = book.asks;
        book.files
            .insert(path.to_path_buf(), Kept { stamp, facts, used });
        while book.files.len() > KEPT {
            let Some(oldest) = book
                .files
                .iter()
                .min_by_key(|(_, kept)| kept.used)
                .map(|(path, _)| path.clone())
            else {
                return;
            };
            book.files.remove(&oldest);
        }
    }

    /// How many files are held, for a test of the bound.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.book.lock_recover().files.len()
    }
}

/// The process's memory of the files the model page asked about.
static MEMO: HeaderMemo = HeaderMemo::new();

/// The facts of the GGUF at `path` at the depth the option prices need (`Want::TensorWeights`),
/// read once per version of the file. `None` when the file is not there or does not parse.
pub(crate) fn tensor_facts(path: &Path) -> Option<Arc<GgufFacts>> {
    MEMO.facts_of(path, |path| {
        file_facts::read_artifact_at(path, Want::TensorWeights)
    })
}

/// Native Basalt packs carry metadata. For Strata's three published Qwen4 packs, the
/// 524,288-token limit comes from the dedicated host. Both preview paths use the same cap.
pub(super) fn native_facts(plan: &crate::launch::plan::LaunchPlan) -> Option<Arc<GgufFacts>> {
    let path = Path::new(plan.facts().model_artifact.as_deref()?);
    if plan.built().backend == crate::backend_kind::BackendKind::Strata
        && crate::backends::strata_qwen4::local_pack(path)
    {
        return Some(Arc::new(GgufFacts {
            context_length: Some(u64::from(crate::backends::strata_qwen4::MAX_CONTEXT)),
            name: path.file_stem()?.to_str().map(str::to_owned),
            ..GgufFacts::default()
        }));
    }
    basalt_facts(plan)
}

/// Context metadata of a native Basalt pack, shared by the main preview and option prices.
fn basalt_facts(plan: &crate::launch::plan::LaunchPlan) -> Option<Arc<GgufFacts>> {
    if plan.built().backend != crate::backend_kind::BackendKind::Basalt {
        return None;
    }
    let path = Path::new(plan.facts().model_artifact.as_deref()?);
    if !path.extension()?.eq_ignore_ascii_case("basalt") || !path.is_file() {
        return None;
    }
    MEMO.facts_of(path, crate::model_file::basalt::facts_of)
}
