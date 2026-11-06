//! The recipes directory read as evidence: each `*.toml` file is read and validated on its own, so
//! that one file that cannot be read is left out and named (`Loaded::skipped`) while the others
//! still count, and the result is kept until the directory changes (a file added, removed, or
//! rewritten with another size or time), because the window's watch asks for it several times a
//! second.
//!
//! The measurements the build ships (`pairs::MEASURED`, the tuning recipes of `pairs/measured/`) are
//! evidence on every PC: `Library` parses them once and puts them in front of the directory's own.
//!
//! Lock: `Library::slot` is taken to compare and to store, never across a read of the disk.

use super::evidence::{self, Evidence};
use crate::product::pairs::MEASURED;
use crate::product::recipes::tuning;
use crate::sync::LockExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// What one look at the directory found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Loaded {
    pub(crate) evidence: Vec<Evidence>,
    /// The files that could not be read or did not validate, by name.
    pub(crate) skipped: Vec<String>,
    /// The directory itself could not be read (a missing one is no evidence, not a failure).
    pub(crate) unreadable: bool,
}

/// A file as the cache tells it apart: name, size, time of the last write.
type Stamp = Vec<(String, u64, Option<SystemTime>)>;

struct Cached {
    stamp: Stamp,
    loaded: Loaded,
}

/// The cache of the last look at the recipes directory, and the evidence the build ships.
pub(crate) struct Library {
    slot: Mutex<Option<Cached>>,
    shipped: Vec<Evidence>,
}

impl Default for Library {
    fn default() -> Self {
        Self::shipping(&MEASURED)
    }
}

impl Library {
    /// A library whose shipped evidence is the measured recipes in `texts`; a text that does not
    /// parse is left out (`shipped_tests` fails on the build's own list first).
    pub(crate) fn shipping(texts: &[&str]) -> Self {
        let recipes = texts
            .iter()
            .filter_map(|text| tuning::parse(text).ok())
            .collect::<Vec<_>>();
        Self {
            slot: Mutex::new(None),
            shipped: evidence::from_recipes(&recipes),
        }
    }

    /// What the shipped measurements and the recipes of `dir` say, the directory read now or kept
    /// from the last look when nothing changed.
    pub(crate) fn read(&self, dir: &Path) -> Loaded {
        let mut loaded = self.look(dir);
        let mut evidence = self.shipped.clone();
        evidence.append(&mut loaded.evidence);
        loaded.evidence = evidence;
        loaded
    }

    /// What the recipes of `dir` say alone.
    fn look(&self, dir: &Path) -> Loaded {
        let Some(stamp) = stamp_of(dir) else {
            return Loaded {
                unreadable: true,
                ..Loaded::default()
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
        let loaded = load(dir, &stamp);
        *self.slot.lock_recover() = Some(Cached {
            stamp,
            loaded: loaded.clone(),
        });
        loaded
    }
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

fn load(dir: &Path, stamp: &Stamp) -> Loaded {
    let mut recipes = Vec::new();
    let mut skipped = Vec::new();
    for (name, _, _) in stamp {
        let parsed = std::fs::read_to_string(dir.join(name))
            .ok()
            .and_then(|text| tuning::parse(&text).ok());
        match parsed {
            Some(recipe) => recipes.push(recipe),
            None => skipped.push(name.clone()),
        }
    }
    Loaded {
        evidence: evidence::from_recipes(&recipes),
        skipped,
        unreadable: false,
    }
}
