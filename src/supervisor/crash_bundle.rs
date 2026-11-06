//! A crash bundle is published as one directory: it is written next to its final place under a
//! hidden staging name and renamed into position, so a reader finds no bundle or a complete one,
//! never a directory that holds some of its files.

use crate::platform::fs::{self, Mode, temp_sibling, write_atomic};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A hidden staging directory this old was left by a daemon that died while writing a bundle:
/// writing one takes milliseconds, and every file written bumps the directory's mtime.
const STALE_STAGING_AFTER: Duration = Duration::from_secs(60 * 60);

/// What the sweep for stale staging directories did, for the caller to put in the event log.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SweepReport {
    /// How many stale staging directories were removed.
    pub(super) removed: usize,
    /// One line per thing that could not be listed or removed.
    pub(super) failures: Vec<String>,
}

/// Makes `directory` hold `files` (name, content), private to the user, then sweeps the stale
/// staging directories of earlier interrupted bundles from its parent. `after_file` runs
/// after each file is written, with the staging directory; production passes a no-op, and a
/// test uses it to look at what a reader could see in between.
pub(super) fn publish(
    directory: &Path,
    files: &[(&str, &[u8])],
    mut after_file: impl FnMut(&Path),
) -> io::Result<SweepReport> {
    let staging = temp_sibling(directory);
    fs::private_directory(&staging)?;
    let published = (|| {
        for (name, bytes) in files {
            write_atomic(&staging.join(name), bytes, Mode::Private)?;
            after_file(&staging);
        }
        fs::replace(&staging, directory)?;
        match directory.parent() {
            Some(parent) => fs::sync_directory(parent),
            None => Ok(()),
        }
    })();
    match (published, directory.parent()) {
        (Err(error), _) => {
            // best effort: the bundle failed already; a stale hidden directory is the lesser harm.
            let _ = std::fs::remove_dir_all(&staging);
            Err(error)
        }
        (Ok(()), Some(crashes)) => Ok(sweep_stale_staging(crashes, &staging, STALE_STAGING_AFTER)),
        (Ok(()), None) => Ok(SweepReport::default()),
    }
}

/// Removes the hidden staging directories of earlier, interrupted bundles from `crashes`: the
/// ones named like [`temp_sibling`] makes them, older than `older_than`, other than `keep`
/// (the staging directory of the bundle being written, which `publish` has renamed away by
/// then: the check is a second line). Finished bundles, links and anything else in there are
/// left alone. Best effort: what cannot be listed or removed is in the report and tried again
/// with the next bundle.
pub(super) fn sweep_stale_staging(
    crashes: &Path,
    keep: &Path,
    older_than: Duration,
) -> SweepReport {
    let mut report = SweepReport::default();
    let entries = match std::fs::read_dir(crashes) {
        Ok(entries) => entries,
        Err(error) => {
            report
                .failures
                .push(format!("cannot list {}: {error}", crashes.display()));
            return report;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_staging = entry.file_name().to_str().is_some_and(is_staging_name);
        if path == keep || !is_staging || !is_stale_directory(&entry, older_than) {
            continue;
        }
        match std::fs::remove_dir_all(&path) {
            Ok(()) => report.removed += 1,
            Err(error) => report
                .failures
                .push(format!("cannot remove {}: {error}", path.display())),
        }
    }
    report
}

/// `.{name}.tmp-{pid}-{seq}`, the shape of [`temp_sibling`].
fn is_staging_name(name: &str) -> bool {
    let Some((hidden, suffix)) = name.rsplit_once(".tmp-") else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    hidden.len() > 1
        && hidden.starts_with('.')
        && suffix
            .split_once('-')
            .is_some_and(|(pid, sequence)| digits(pid) && digits(sequence))
}

fn is_stale_directory(entry: &std::fs::DirEntry, older_than: Duration) -> bool {
    let Ok(metadata) = entry.metadata() else {
        return false;
    };
    // A link is not a staging directory, and a modification time in the future is not stale.
    metadata.is_dir()
        && metadata
            .modified()
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > older_than)
}
