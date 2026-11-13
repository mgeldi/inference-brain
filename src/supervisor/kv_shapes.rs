//! The figures of the artifacts the `/models` rows are sized from, read once per version of each.
//!
//! The memory estimate of a row (`launcher::fit`) sizes the KV cache from the model's own layers,
//! heads and head sizes (`launch::kv_shape`), the same as the OOM preflight of a switch and the
//! desktop's profile preview do, so that the three state one figure for one launch. The fit of a
//! Strata, PolyStrata, vLLM or FreeToken row needs **two** more figures of the same artifact
//! (T-09G3): the bytes of its weights split into the dense part and the routed experts
//! (`model_file::gguf_weights`, from the GGUF's tensor-info table), and the size of the artifact
//! on disk, which is what the row publishes as `artifact_bytes`.
//!
//! A fourth figure rides the same read: the total parameters the header states
//! (`model_file::parameters`), which the `/models` row serves as `total_parameters_b`.
//!
//! All of them are in the artifact, and the artifact may be big: a model with a large vocabulary
//! has a key/value table of several MiB, its tensor-info table is a walk of every tensor record,
//! and a directory artifact (a vLLM model, a FreeToken model) is a walk of its files two levels
//! down. The row build runs per availability window under the Supervisor lock (it already stats
//! every weights file there), so the read is **memoised by the artifact's identity**: its path,
//! the total size and the newest modification time of **every file the read touches** (all the
//! shards of a split GGUF; every file of a directory artifact, down to the depth the walk goes,
//! and the directories on the way, so a file rewritten in place and a change one level down both
//! move the stamp). An artifact that is not touched is read once for the life of the daemon, a
//! replaced one is read again, and one that is not there, is not a GGUF, or cannot be parsed is
//! remembered with the figures it does not give — the row is then sized by the calibration and
//! states no size.
//!
//! The key is the **row's artifact path** (`model_dir` joined with the row's `file`), not a test
//! of the name: a FreeToken artifact is a directory and its size is published too. A directory's
//! cache dimensions are the ones its `config.json` states (`model_file::hf_config`). The cache
//! dimensions and the weight split of a file are read only for a file named like a GGUF;
//! a split GGUF (`name-00001-of-00004.gguf`) is read in **every shard**
//! (`backend_kind::artifacts::artifact_files`, the same list `artifact_bytes` weighs) and the
//! parts are added by `gguf::weights_of_shards` — a shard that is not there or does not parse, a
//! tensor whose cost is no figure (a quantisation type the table lacks), and a file that states
//! `<arch>.expert_count` experts and holds no routed-expert tensor (a ready-made pack keeps its
//! experts in a file of its own) leave the whole split unknown, never a partial sum and never a
//! dense file.
//!
//! **The first read is not made under the Supervisor lock.** The publisher that rebuilds the list
//! asks the supervisor, under the lock, which artifacts the rebuild would read
//! ([`Supervisor::kv_shape_reads`](super::Supervisor): the artifact of every row, as the build
//! names it), reads them with the lock released ([`KvShapeReads::run`], which reads each one as
//! `ShapeMemo::figures_of` does: every shard, the weight split, the walk of a directory) and
//! takes the lock again to build: the build then finds every artifact in the memo.
//! [`ShapeMemo::figures_of`] still reads an artifact the memo does not know (one replaced between
//! the two locks, a list built by a caller that did not warm it), but a daemon at rest does not
//! stall its control routes on a slow disk for a cold catalog of large GGUFs.
//!
//! The memo's own lock is never held across the read (rule 2): the entry is looked up, the
//! artifact is read with no lock held, and the answer is stored.
//!
//! Start at `ShapeMemo::figures_of` and [`KvShapeReads`].

use crate::backend_kind::artifacts;
use crate::launch::kv_shape::KvShape;
use crate::model_file::directory_weights;
use crate::model_file::gguf;
use crate::model_file::gguf::Want;
use crate::model_file::gguf_weights::WeightBytes;
use crate::model_file::hf_config;
use crate::model_file::parameters::{self, ParameterCount};
use crate::sync::LockExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// What identifies one version of an artifact: replacing it changes one of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// The stamp of the path, `None` when it is not there.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    /// The stamp of an **artifact**, which is the version of every file the read of it touches: a
    /// split GGUF is all of its shards, so a shard replaced under an unchanged name moves the
    /// stamp and the figures are read again. A directory is every file the walk of it weighs
    /// (`model_profile::artifact_bytes`: two levels down) and the directories on the way: a file
    /// rewritten in place moves its own modification time and not its directory's, and a change
    /// one level down moves the directory it is in and not the top one. A part that is not there
    /// is no stamp: the artifact has no figures, as `artifact_bytes` says.
    fn of_artifact(path: &Path) -> Option<Self> {
        if path.is_dir() {
            return Self::of_directory(path, 0);
        }
        artifacts::artifact_files(path)
            .iter()
            .try_fold(Self::EMPTY, |seen, shard| Some(seen.with(Self::of(shard)?)))
    }

    /// The stamp of the directory at `path`: itself and everything the walk reaches below it, to
    /// the depth `model_profile::artifact_bytes` goes. A link is followed, as the size walk does.
    fn of_directory(path: &Path, depth: u32) -> Option<Self> {
        let mut stamp = Self::of(path)?;
        for entry in std::fs::read_dir(path).ok()? {
            let entry_path = entry.ok()?.path();
            let metadata = std::fs::metadata(&entry_path).ok()?;
            stamp = if metadata.is_dir() && depth < 2 {
                stamp.with(Self::of_directory(&entry_path, depth + 1)?)
            } else if metadata.is_file() {
                stamp.with(Self::of(&entry_path)?)
            } else {
                stamp
            };
        }
        Some(stamp)
    }

    /// No file seen yet: the identity of [`Self::with`].
    const EMPTY: Self = Self {
        len: 0,
        modified: None,
    };

    /// This stamp and `other` as one: the sizes added, the newer of the two times.
    fn with(self, other: Self) -> Self {
        Self {
            len: self.len.saturating_add(other.len),
            modified: match (self.modified, other.modified) {
                (Some(seen), Some(now)) => Some(seen.max(now)),
                (seen, None) => seen,
                (None, now) => now,
            },
        }
    }
}

/// What one artifact says about a row: the cache dimensions of its model file, the split of its
/// weights, and its size on disk. A figure the artifact does not give is `None`, and every rule
/// that needs it says nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ArtifactFigures {
    /// The dimensions of the model's KV cache: `None` for an artifact that is no GGUF, is not
    /// there, states too little, or cannot be parsed.
    pub(super) shape: Option<KvShape>,
    /// The bytes of the model's weights, split into the dense part and the routed experts:
    /// `None` where the tensor-info table was not read (the same cases) and where any tensor of
    /// it costs no figure.
    pub(super) weights: Option<WeightBytes>,
    /// The bytes of the artifact: every shard of a split GGUF, or the files of a directory
    /// artifact. `None` when a part is missing or unreadable.
    pub(super) bytes: Option<u64>,
    /// The total parameters the header states (`model_file::parameters`): `None` for an artifact
    /// that is no GGUF, is not there, cannot be parsed, or states no size.
    pub(super) total_parameters: Option<ParameterCount>,
}

impl ArtifactFigures {
    /// The total parameters in billions, the `/models` row's `total_parameters_b`.
    pub(super) fn total_parameters_b(&self) -> Option<f64> {
        self.total_parameters.map(ParameterCount::billions)
    }
}

/// The artifacts read so far, by path.
#[derive(Debug, Default)]
pub(super) struct ShapeMemo {
    entries: Mutex<HashMap<PathBuf, (Stamp, ArtifactFigures)>>,
    /// The artifact reads performed, for a test that proves an artifact is read once. One read
    /// per version: the walk of a split GGUF's shards and the weigh of a directory belong to
    /// that one read.
    #[cfg(all(test, unix))]
    reads: std::sync::atomic::AtomicUsize,
    /// Of those, the reads made by [`KvShapeReads::run`], with no lock held.
    #[cfg(all(test, unix))]
    warmed: std::sync::atomic::AtomicUsize,
}

impl ShapeMemo {
    /// The figures of the version of the artifact at `path` that `stamp` names: `Some` while the
    /// artifact is the version that was read (the figures may themselves be `None`s: a file may
    /// have no shape).
    fn known(&self, path: &Path, stamp: Stamp) -> Option<ArtifactFigures> {
        self.entries
            .lock_recover()
            .get(path)
            .filter(|(seen, _)| *seen == stamp)
            .map(|(_, figures)| *figures)
    }

    /// Reads the artifact at `path` and remembers the answer for `stamp`. No lock of the memo is
    /// held across the read.
    fn read_and_remember(&self, path: &Path, stamp: Stamp) -> ArtifactFigures {
        #[cfg(all(test, unix))]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let figures = read(path);
        self.entries
            .lock_recover()
            .insert(path.to_path_buf(), (stamp, figures));
        figures
    }

    /// The figures of the artifact at `path`: its size, and, for a file named like a GGUF, the
    /// cache dimensions of its metadata and the split of its tensors. The memoised answer while
    /// the artifact is the version that was read, else one read of it. `path` is the row's
    /// artifact — the catalog's `model_dir` joined with the row's `file` — and a path that is
    /// not there gives nothing.
    pub(super) fn figures_of(&self, path: &Path) -> ArtifactFigures {
        let Some(stamp) = Stamp::of_artifact(path) else {
            return ArtifactFigures::default();
        };
        match self.known(path, stamp) {
            Some(figures) => figures,
            None => self.read_and_remember(path, stamp),
        }
    }

    /// Whether the memo lacks the present version of the artifact at `path`: the artifact the
    /// next [`ShapeMemo::figures_of`] of it would read. `false` for one that is not there.
    fn unread(&self, path: &Path) -> bool {
        Stamp::of_artifact(path).is_some_and(|stamp| self.known(path, stamp).is_none())
    }

    /// Reads the artifact at `path` into the memo, as the first [`ShapeMemo::figures_of`] of it
    /// would: the version it has now, nothing when it is gone or already known.
    fn warm(&self, path: &Path) {
        let Some(stamp) = Stamp::of_artifact(path) else {
            return;
        };
        if self.known(path, stamp).is_none() {
            #[cfg(all(test, unix))]
            self.warmed
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.read_and_remember(path, stamp);
        }
    }

    /// The artifacts read so far.
    #[cfg(all(test, unix))]
    pub(super) fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The artifacts read ahead of a build, by [`KvShapeReads::run`].
    #[cfg(all(test, unix))]
    pub(super) fn warmed(&self) -> usize {
        self.warmed.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The artifacts the next rebuild of the model list would read (a model file with every shard of
/// it, or a directory), and the memo that keeps the answers: what the supervisor hands out under
/// its lock so that the reads are made without it ([`KvShapeReads::run`]).
#[derive(Debug)]
pub(crate) struct KvShapeReads {
    memo: Arc<ShapeMemo>,
    artifacts: Vec<PathBuf>,
}

impl KvShapeReads {
    /// The reads the row artifacts call for: one per distinct artifact the memo does not hold in
    /// its present version. `artifacts` are the paths the build looks up with
    /// `ShapeMemo::figures_of`, so what is read here is what the build would read.
    pub(super) fn of_artifacts(
        memo: &Arc<ShapeMemo>,
        artifacts: impl Iterator<Item = PathBuf>,
    ) -> Self {
        let mut artifacts: Vec<PathBuf> = artifacts.filter(|path| memo.unread(path)).collect();
        artifacts.sort();
        artifacts.dedup();
        Self {
            memo: Arc::clone(memo),
            artifacts,
        }
    }

    /// Nothing to read: the list is current, or every artifact is known.
    pub(super) fn none(memo: &Arc<ShapeMemo>) -> Self {
        Self {
            memo: Arc::clone(memo),
            artifacts: Vec::new(),
        }
    }

    /// Reads the artifacts and remembers their figures. An artifact that changed since the
    /// supervisor looked is read at the version it has now; one that is gone is skipped (the
    /// build finds none). Holds no lock of the supervisor: the caller released it.
    pub(crate) fn run(self) {
        for path in &self.artifacts {
            self.memo.warm(path);
        }
    }

    /// The artifacts to read.
    #[cfg(all(test, unix))]
    pub(super) fn files(&self) -> &[PathBuf] {
        &self.artifacts
    }
}

/// One read of `path`: its bytes, and for a file named like a GGUF the metadata and the tensor
/// tables of every shard; for a directory its weight files and the cache dimensions its
/// `config.json` states. **This reads files**, and the caller holds no lock across it.
fn read(path: &Path) -> ArtifactFigures {
    let bytes = crate::model_profile::artifact_bytes(path);
    if path.is_dir() {
        return ArtifactFigures {
            shape: hf_config::facts_of(path).as_ref().and_then(KvShape::of),
            weights: directory_weights::of(path),
            bytes,
            ..ArtifactFigures::default()
        };
    }
    if !gguf::named_gguf(path) || !path.is_file() {
        return ArtifactFigures {
            bytes,
            ..ArtifactFigures::default()
        };
    }
    let reads: Vec<Option<gguf::GgufFacts>> = artifacts::artifact_files(path)
        .iter()
        .map(|shard| gguf::read(shard, Want::TensorWeights).ok())
        .collect();
    let total_parameters = parameters::total_of(&reads);
    // The dimensions are the first shard's: a split GGUF states one metadata table, and the
    // tensors are in every shard. The weights are the split of **every** shard or nothing: a
    // shard the reader could not parse is a part of the model that was not weighed, and the sum
    // of the others is a model that is too small.
    let shape = reads.first().and_then(Option::as_ref).and_then(KvShape::of);
    let weights = reads
        .into_iter()
        .collect::<Option<Vec<gguf::GgufFacts>>>()
        .and_then(|shards| gguf::weights_of_shards(&shards));
    ArtifactFigures {
        shape,
        weights,
        bytes,
        total_parameters,
    }
}
