//! The candidates of this machine: the `*.toml` files of `<data root>/pairs`, each read and
//! validated on its own, so that one file that cannot be used is left out and named
//! (`Loaded::skipped`) while the others still count. The result is kept until the directory changes
//! (a file added, removed, or rewritten with another size or time), because the window's watch asks
//! for it several times a second. The shape is that of `engine_recommendation::Library`.
//!
//! A file is skipped when it does not parse, breaks a rule of `check`, or lists an id, or a model on
//! an engine, that the shipped list or an earlier file (in name order) already has: the shipped
//! list stays authoritative. The reading is bounded: a file of more than `MAX_FILE_BYTES` is not
//! read, and a file that would take the machine's own candidates past `MAX_OFFERS` is skipped. A
//! directory that is not there lists nothing; one that cannot be read is named in `skipped` by its
//! own name.
//!
//! `skipped` carries names only, so the reason of each refusal is written once to the standard
//! error stream when the directory changes (`PairsError::words`: the field, never a private value).
//!
//! The library is also where the **figures of this PC's own use** are kept (`usage::Cache`): the
//! same rule, a stamp of what they were read from — the speed history, the catalog file, the version
//! registered on each engine, the candidates and this PC's rig — and a recompute only when it moves.
//!
//! Lock: `Library::slot` is taken to compare and to store, never across a read of the disk; the
//! usage cache's own slot likewise (`usage::Cache`).

use super::check;
use super::error::PairsError;
use super::offer::Offer;
use super::shipped;
use super::usage;
use crate::model_history::ModelProfileHistory;
use crate::product::engine_recommendation::Evidence;
use crate::sync::LockExt;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// The most bytes of one candidates file that are read: a candidate is a few hundred bytes, so a
/// file of this size is not a list of candidates.
pub(crate) const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// The most candidates a machine's own files may add together.
pub(crate) const MAX_OFFERS: usize = 64;

/// What one look at the directory found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Loaded {
    /// The candidates of the usable files, in file-name order.
    pub(crate) offers: Vec<Offer>,
    /// The files that could not be used, by name.
    pub(crate) skipped: Vec<String>,
}

/// A file as the cache tells it apart: name, size, time of the last write.
type Stamp = Vec<(String, u64, Option<SystemTime>)>;

struct Cached {
    stamp: Stamp,
    loaded: Loaded,
}

/// The cache of the last look at the directory, and of the figures of this PC's own use.
#[derive(Default)]
pub(crate) struct Library {
    slot: Mutex<Option<Cached>>,
    usage: usage::Cache,
}

impl Library {
    /// The measured figures of the models the person ran on this PC: kept while every stamp of
    /// `source` is the one they were read at, else read now (`read` loads the history) and kept.
    pub(crate) fn usage_figures(
        &self,
        source: &usage::Source<'_>,
        read: &dyn Fn(&Path) -> Vec<ModelProfileHistory>,
    ) -> Vec<Evidence> {
        self.usage.figures(source, read)
    }

    /// What the files of `dir` say, read now or kept from the last look when nothing changed.
    pub(crate) fn read(&self, dir: &Path) -> Loaded {
        let Some(stamp) = stamp_of(dir) else {
            return Loaded {
                offers: Vec::new(),
                skipped: vec![dir_name(dir)],
            };
        };
        if let Some(kept) = self
            .slot
            .lock_recover()
            .as_ref()
            .filter(|cached| cached.stamp == stamp)
        {
            return kept.loaded.clone();
        }
        let loaded = load(dir, &stamp, shipped::candidates());
        *self.slot.lock_recover() = Some(Cached {
            stamp,
            loaded: loaded.clone(),
        });
        loaded
    }
}

/// The directory's own name, for a directory that cannot be read.
fn dir_name(dir: &Path) -> String {
    dir.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// The `*.toml` files of `dir`, by name; `None` when the directory cannot be listed. A directory
/// that is not there lists nothing.
fn stamp_of(dir: &Path) -> Option<Stamp> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_unreadable) => return None,
    };
    let mut stamp = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("toml"))
        .filter_map(|entry| {
            let metadata = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((name, metadata.len(), metadata.modified().ok()))
        })
        .collect::<Stamp>();
    stamp.sort_by(|left, right| left.0.cmp(&right.0));
    Some(stamp)
}

fn load(dir: &Path, stamp: &Stamp, shipped: &[Offer]) -> Loaded {
    let mut known = shipped.to_vec();
    let mut skipped = Vec::new();
    let mut offers = Vec::new();
    for (name, _, _) in stamp {
        match read_file(dir, name, &known, offers.len()) {
            Ok(file) => {
                known.extend(file.iter().cloned());
                offers.extend(file);
            }
            Err(refusal) => {
                eprintln!(
                    "[inference-brain] the candidates file {name} is left out: {}",
                    refusal.words()
                );
                skipped.push(name.clone());
            }
        }
    }
    Loaded { offers, skipped }
}

/// The candidates of one file, none of which clashes with `known`, and which together with the
/// `taken` candidates already read stay within `MAX_OFFERS`.
fn read_file(
    dir: &Path,
    name: &str,
    known: &[Offer],
    taken: usize,
) -> Result<Vec<Offer>, PairsError> {
    let text = read_bounded(&dir.join(name), name)?;
    let file = check::parse(name, &text)?;
    if taken + file.len() > MAX_OFFERS {
        return Err(PairsError::TooManyCandidates {
            name: name.to_owned(),
            max: MAX_OFFERS,
        });
    }
    for offer in &file {
        check::conflict(name, known, offer)?;
    }
    Ok(file)
}

/// The text of `path`, read up to one byte past `MAX_FILE_BYTES` so that a larger file is refused
/// without being read whole.
fn read_bounded(path: &Path, name: &str) -> Result<String, PairsError> {
    let read = |source| PairsError::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(read)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(read)?;
    if u64::try_from(text.len()).is_ok_and(|len| len > MAX_FILE_BYTES) {
        return Err(PairsError::FileTooLarge {
            name: name.to_owned(),
            max: MAX_FILE_BYTES,
        });
    }
    Ok(text)
}
