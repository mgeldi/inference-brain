//! The runtime archives' download cache: the partial of an archive lives **below the data root**,
//! so a cancelled or failed install keeps its bytes and the next install of the same file continues
//! them.
//!
//! A job's staging folder belongs to the job: the service removes it, part and all, when an install
//! fails or is cancelled, and a runtime archive is of the order of a gigabyte. The cache is the
//! place that outlives the job: `<data root>/downloads/<digest>.download`, named by the SHA-256 the
//! plan pins — the
//! plan's own digest, so two plans of one file share the entry and a plan of a different file never
//! continues from it — with the record `product::fetch` keeps beside it (`<partial>.meta`). One
//! entry per file is the whole size bound: the cache never holds two partials of one archive.
//!
//! What an install does with an entry:
//!
//! - [`Cache::promote`] moves a **verified** file into the job's staging folder for extraction, and
//!   that is how a finished install deletes it: the record of it goes with the name.
//! - A cancelled install, and a transfer that stopped, keep what arrived: the next install of the
//!   same digest asks for the rest, and `If-Range` decides whether the server still has that
//!   version ([`Cache::part`]'s file is the file `product::fetch` resumes).
//! - [`Cache::discard`] throws away the bytes of a **complete** file whose digest did not match:
//!   those bytes are wrong, and nothing is continued from them.
//! - The packages of a Python engine are kept the same way in a folder of their own
//!   ([`Cache::packages`]), until its install succeeds.
//! - [`Cache::prepare`] runs at the start of an install and drops the entries no install has
//!   touched for [`KEEP_FOR`].
//!
//! Concurrency is the exclusive lock `product::fetch` takes on the partial (`fetch::Part`): this
//! module adds no lock of its own, so a second install of one file is refused in the download's own
//! words while a transfer holds it, and two jobs never write one partial. Start at [`Cache::part`].

use super::ArchiveError;
use crate::platform::fs::{PrivateOpen, private_directory, private_file, publish_new};
use crate::product::fetch;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long an entry of the cache may sit untouched: longer than anyone takes between two installs
/// of one file, and short enough that the abandoned downloads of a week are gone at the next
/// install. The age of an entry is the time since the last byte of a transfer arrived (its
/// modification time), so a partial that keeps being continued is never the one that goes.
pub(super) const KEEP_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What a cached partial is called after the digest of the file it holds. The record of its version
/// is the same name with `.meta`, the way `product::fetch` names it.
const PART_SUFFIX: &str = ".download";

/// What the folder of a Python engine's packages is called, before the lock they belong to.
const PACKAGES_PREFIX: &str = "packages-";

/// The record `product::fetch` keeps beside a partial.
const META_SUFFIX: &str = ".download.meta";

/// The cache folder of the runtime archives (`ProductPaths::downloads`) and what is in it.
#[derive(Clone, Debug)]
pub(in crate::product) struct Cache {
    dir: PathBuf,
}

impl Cache {
    /// The cache in `dir`, the folder of the data root (`ProductPaths::downloads`). It is created
    /// when an install starts ([`Cache::prepare`]).
    pub(in crate::product) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The cache of a test that has no data root: a folder of the job's own staging directory, out
    /// of the way of the payload. Production names the folder of the data root with [`Cache::new`].
    #[cfg(test)]
    pub(in crate::product) fn for_stage(stage: &Path) -> Self {
        Self {
            dir: stage.join(".downloads"),
        }
    }

    /// Where the partial of the file whose pinned SHA-256 is `digest` is kept, and where it is
    /// continued: this is the path `product::fetch` downloads into. `validate_plan` and
    /// `validate_part` judge the digest's shape (64 hex digits) before an install reaches this, so
    /// a name built here is hex digits alone and can never name a folder.
    pub(in crate::product) fn part(&self, digest: &str) -> PathBuf {
        self.dir
            .join(format!("{}{PART_SUFFIX}", digest.to_ascii_lowercase()))
    }

    /// Where the packages of the Python engine of lock `id` are kept between two tries of its
    /// install. pip makes the folder and fills it.
    pub(in crate::product) fn packages(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{PACKAGES_PREFIX}{id}"))
    }

    /// The engine is installed: its packages are not needed again.
    pub(in crate::product) fn drop_packages(&self, folder: &Path) {
        // best effort: what stays is swept a week later
        let _ = std::fs::remove_dir_all(folder);
    }

    /// The cache folder, for the tests that name an entry of it. Production reaches the entries only
    /// through [`Cache::part`], and only the Unix tests (the loopback servers of the install tests)
    /// ask for it.
    #[cfg(all(test, unix))]
    pub(in crate::product) fn directory(&self) -> &Path {
        &self.dir
    }

    /// The start of an install: the folder, created private, with the entries of an older week
    /// dropped. A plan that is refused never reaches this, so a refused install leaves no folder.
    pub(in crate::product) fn prepare(&self) -> Result<(), ArchiveError> {
        private_directory(&self.dir)?;
        self.sweep(SystemTime::now())
    }

    /// The verified partial `part` moves into the job's staging folder, at `staged`, which is how a
    /// finished install leaves the cache empty: one name for one file. The record of the partial
    /// belongs to bytes that are no longer here, and goes with the name.
    pub(in crate::product) fn promote(
        &self,
        part: &Path,
        staged: &Path,
    ) -> Result<(), ArchiveError> {
        if publish_new(part, staged).is_err() {
            // Two devices: no rename and no hard link reaches. The copy is the way, and the
            // cache's own name goes once the bytes are in the stage.
            copy(part, staged)?;
            std::fs::remove_file(part)?;
        }
        fetch::forget(part);
        Ok(())
    }

    /// The bytes of a file whose digest did not match, and the record beside them: nothing is
    /// continued from bytes that are wrong.
    pub(in crate::product) fn discard(&self, part: &Path) {
        // Bytes nobody can install: a name that stays is one no install continues from, its digest
        // being the wrong one, and the sweep of the next install takes an entry of a week.
        // best effort: the file is the cache's own, and the operating system will not give it back
        let _ = std::fs::remove_file(part);
        fetch::forget(part);
    }

    /// The entries no install has touched for [`KEEP_FOR`], and the records beside them, are
    /// removed. `now` is the clock, so a test names the age it means.
    pub(in crate::product) fn sweep(&self, now: SystemTime) -> Result<(), ArchiveError> {
        for entry in std::fs::read_dir(&self.dir)? {
            self.sweep_one(&entry?.path(), now);
        }
        Ok(())
    }

    /// One name of the cache folder: a partial that has aged out goes with its record, a record
    /// whose partial is gone goes alone, and anything else is not the cache's to touch.
    fn sweep_one(&self, path: &Path, now: SystemTime) {
        if named(path, META_SUFFIX) {
            self.drop_orphan_record(path);
        } else if named(path, PART_SUFFIX) && aged_out(path, now) {
            self.discard(path);
        } else if is_packages(path) && aged_out(path, now) {
            self.drop_packages(path);
        }
    }

    /// A record beside a partial that is no longer there vouches for nothing.
    fn drop_orphan_record(&self, record: &Path) {
        if partial_of(record).is_file() {
            return;
        }
        // best effort: a record that stays vouches for nothing, and the next sweep takes it
        let _ = std::fs::remove_file(record);
    }
}

/// Whether `path` is a folder [`Cache::packages`] names.
fn is_packages(path: &Path) -> bool {
    path.is_dir()
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(PACKAGES_PREFIX))
}

/// Whether the last component of `path` ends with `suffix`.
fn named(path: &Path, suffix: &str) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().ends_with(suffix))
}

/// The partial a record belongs to: `<partial>.meta` with the `.meta` taken off.
fn partial_of(record: &Path) -> PathBuf {
    let Some(name) = record
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return record.to_path_buf();
    };
    record.with_file_name(name.trim_end_matches(".meta"))
}

/// Whether `path` is older than [`KEEP_FOR`] beside `now`. A file whose age cannot be read stays:
/// the sweep removes what it knows, and a clock that is ahead of the file is no age at all.
fn aged_out(path: &Path, now: SystemTime) -> bool {
    path.metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .is_some_and(|written| now.duration_since(written).is_ok_and(|age| age > KEEP_FOR))
}

/// `source` to `destination`, as a new private file: the fallback of [`Cache::promote`] when the
/// two names are not on one device and no rename reaches.
fn copy(source: &Path, destination: &Path) -> Result<(), ArchiveError> {
    let mut input = File::open(source)?;
    let mut output = private_file(destination, PrivateOpen::CreateNew)?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packages of an engine whose install did not finish wait a week for the next try.
    #[test]
    fn the_sweep_takes_the_packages_of_an_install_nobody_came_back_to() {
        let dir = crate::testkit::TempDir::new("cache-packages");
        let cache = Cache::new(dir.join("downloads"));
        cache.prepare().unwrap();
        let kept = cache.packages("vllm-1.0-windows");
        std::fs::create_dir_all(kept.join("http-v2")).unwrap();

        cache.sweep(SystemTime::now()).unwrap();
        assert!(kept.is_dir(), "a folder inside the window stays");
        let beyond = SystemTime::now() + KEEP_FOR + Duration::from_secs(1);
        cache.sweep(beyond).unwrap();
        assert!(!kept.exists());
    }
}
