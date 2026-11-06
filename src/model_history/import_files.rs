//! The files around the fold of `import`: read a schema 1 history, check where the result would
//! go, write it as a new private file.
//!
//! [`prepare`] reads the source the way the daemon reads its own history (a regular file within
//! the size limit, parsed and validated), folds it and renders the bytes the writer would write;
//! it touches nothing. [`PreparedImport::publish`] then creates the destination, and only if
//! nothing is there: a file that exists, or that appears before the new one is in place, is never
//! replaced ([`require_absent`] is the check for a caller that wants to know first).
//! The file is 0600 in a 0700 directory where the directory had to be made.
//!
//! Needs no daemon, keyring or network. The daemon rewrites the history on its next flush, so
//! the caller makes sure none is running before it publishes. Every daemon that can write the
//! history holds the exclusive lock on `model-speeds.lock` beside it for as long as it runs, so
//! [`claim_writer`] takes that lock too and keeps it while the file is created: a daemon that is
//! up (whatever socket it listens on, and however slowly it answers) refuses the claim, and one
//! that starts meanwhile finds the lock taken and opens the history read-only.

use super::import::{ImportError, fold_history};
use super::{
    CurrentLaunch, HistoryError, ImportReport, lock_writer, paths, read_document,
    serialize_document,
};
use crate::config_edit::ConfigEditError;
use crate::platform::fs::{
    Mode, PrivateOpen, lock_contended, private_directory, private_file, was_published,
    write_new_guarded,
};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// Why a history could not be prepared or written.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportFileError {
    /// The history is not one that can be folded.
    #[error(transparent)]
    Fold(#[from] ImportError),
    /// The source could not be read as a history file, or the result is too large for one.
    #[error(transparent)]
    History(#[from] HistoryError),
    #[error("{} does not exist", .path.display())]
    SourceMissing { path: PathBuf },
    /// The destination is taken (or cannot be inspected): it is never replaced.
    #[error(transparent)]
    Destination(#[from] ConfigEditError),
    /// Another process holds the writer lock of the history: a daemon that writes this log
    /// directory is running.
    #[error(
        "the history writer lock {} is held: a daemon that writes this log directory is running; stop it first, it would write over the imported history",
        .path.display()
    )]
    WriterLocked { path: PathBuf },
    #[error("cannot take the history writer lock {}: {source}", .path.display())]
    Lock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("write {}: {source}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The file is in place; only making it survive a crash failed.
    #[error("{} was written, but syncing its directory failed: {source}", .path.display())]
    NotSynced {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// `Ok` when nothing, not even a dangling link, is at `destination`.
pub(crate) fn require_absent(destination: &Path) -> Result<(), ImportFileError> {
    Ok(crate::config_edit::require_absent(destination)?)
}

/// What a claim of the writer lock is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    /// A check that writes nothing: only a lock file that is there is tried, and nothing is made.
    Probe,
    /// A write: the directory and the lock file are made if need be (the directory private), and
    /// the lock is kept until the claim is dropped.
    Hold,
}

/// The writer lock of the history beside the destination, taken. Dropping it lets go.
pub(crate) struct WriterClaim {
    _lock: Option<File>,
}

/// Takes the writer lock of the history that would sit at `destination`, as the daemon takes it
/// (a contended lock is retried briefly, since a child another thread is starting can hold a
/// copy of a descriptor that was just closed). A lock another process holds is
/// [`ImportFileError::WriterLocked`]. A probe with no lock file there claims nothing: no daemon
/// has ever opened this history.
pub(crate) fn claim_writer(
    destination: &Path,
    claim: Claim,
) -> Result<WriterClaim, ImportFileError> {
    let directory = destination.parent().ok_or(HistoryError::PathHasNoParent)?;
    let lock_path = paths::writer_lock_in(directory);
    let lock_error = |source| ImportFileError::Lock {
        path: lock_path.clone(),
        source,
    };
    if claim == Claim::Probe {
        match fs::symlink_metadata(&lock_path) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WriterClaim { _lock: None });
            }
            Err(error) => return Err(lock_error(error)),
        }
    } else if !directory.exists() {
        private_directory(directory).map_err(|source| ImportFileError::Write {
            path: directory.to_path_buf(),
            source,
        })?;
    }
    let lock = private_file(&lock_path, PrivateOpen::OpenOrCreate).map_err(lock_error)?;
    match lock_writer(&lock) {
        Ok(()) => Ok(WriterClaim { _lock: Some(lock) }),
        Err(error) if lock_contended(&error) => Err(ImportFileError::WriterLocked {
            path: lock_path.clone(),
        }),
        Err(error) => Err(lock_error(error)),
    }
}

/// A history folded and rendered, ready to be written.
pub(crate) struct PreparedImport {
    bytes: Vec<u8>,
    report: ImportReport,
}

/// Reads the history at `source` and folds it into `launches`. Nothing is written.
pub(crate) fn prepare(
    source: &Path,
    launches: &[CurrentLaunch],
) -> Result<PreparedImport, ImportFileError> {
    let document = read_document(source)?.ok_or_else(|| ImportFileError::SourceMissing {
        path: source.to_path_buf(),
    })?;
    let folded = fold_history(document, launches)?;
    Ok(PreparedImport {
        bytes: serialize_document(&folded.document)?,
        report: folded.report,
    })
}

impl PreparedImport {
    pub(crate) fn report(&self) -> &ImportReport {
        &self.report
    }

    /// Creates `destination` with the folded history. A file already there is never replaced.
    pub(crate) fn publish(&self, destination: &Path) -> Result<(), ImportFileError> {
        let path = || destination.to_path_buf();
        match write_new_guarded(destination, &self.bytes, Mode::Private, |_| Ok(())) {
            Ok(()) => Ok(()),
            Err(source) if was_published(&source) => Err(ImportFileError::NotSynced {
                path: path(),
                source,
            }),
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
                Err(ConfigEditError::AlreadyExists { path: path() }.into())
            }
            Err(source) => Err(ImportFileError::Write {
                path: path(),
                source,
            }),
        }
    }
}
