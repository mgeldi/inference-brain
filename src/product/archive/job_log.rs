//! The log of an install job: what the tools it runs wrote, kept in a file a person can open.
//!
//! The file is the job's `log_path` (`logs/jobs/<job name>.log` below the product's data folder),
//! private to its owner and started afresh for each run. `JobLog::open` creates it, `note` adds a
//! line of the installer's own (the step it is at), and `stdio` hands the file to a child as its
//! output and error streams, so that pip's text lands in it unfiltered. `tail` reads the end of it
//! back for the one reader that needs it: the fault classifier (`install_fault`).
//!
//! Start at [`JobLog::open`]. The log is the person's, not the program's: nothing here is parsed
//! for a decision except through `tail`.
use super::ArchiveError;
use crate::platform::fs::{PrivateOpen, private_directory, private_file};
use crate::product::jobs::JobHandle;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::Stdio;

/// How much of the end of the log the classifier reads: a pip failure states its cause in the last
/// lines, and a download log of megabytes of progress is not read whole.
const TAIL_BYTES: u64 = 64 * 1024;

/// An open job log.
pub(super) struct JobLog {
    path: PathBuf,
    file: File,
}

impl JobLog {
    /// Opens the log of `job`, empty, creating the folder it is in. A job that has no log path
    /// (the store has already forgotten it) gets none: `Ok(None)`.
    pub(super) fn open(job: &JobHandle) -> Result<Option<Self>, ArchiveError> {
        let path = job.log_path();
        let Some(parent) = path.parent().filter(|_| !path.as_os_str().is_empty()) else {
            return Ok(None);
        };
        let open = |source| ArchiveError::OpenLog {
            path: path.clone(),
            source,
        };
        private_directory(parent).map_err(open)?;
        // Windows append handles cannot truncate. Reset the old contents before opening for append.
        private_file(&path, PrivateOpen::OpenOrCreate)
            .and_then(|file| file.set_len(0))
            .map_err(open)?;
        let file = private_file(&path, PrivateOpen::Append).map_err(open)?;
        Ok(Some(Self { path, file }))
    }

    /// Adds `line` to the log, marked as the installer's own.
    pub(super) fn note(&self, line: &str) {
        let mut file = &self.file;
        // best effort: a line that cannot be written leaves the log shorter, the install goes on
        let _ = writeln!(file, "== {line}");
    }

    /// The log as a child's output and error streams (both append to the same file).
    pub(super) fn stdio(&self) -> std::io::Result<(Stdio, Stdio)> {
        Ok((
            Stdio::from(self.file.try_clone()?),
            Stdio::from(self.file.try_clone()?),
        ))
    }

    /// The end of the log as text; empty when it cannot be read.
    pub(super) fn tail(&self) -> String {
        let read = || -> std::io::Result<String> {
            let mut file = File::open(&self.path)?;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
            let mut bytes = Vec::new();
            file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        read().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::jobs::JobStore;
    use crate::testkit::TempDir;

    #[test]
    fn a_retry_resets_the_log_and_appends_new_output() {
        let temp = TempDir::new("install-job-log");
        let store = JobStore::default();
        let job = store.create("install", temp.join("logs/install.log"));
        let first = JobLog::open(&job).unwrap().unwrap();
        first.note("first attempt");
        assert_eq!(first.tail(), "== first attempt\n");
        drop(first);

        let retry = JobLog::open(&job).unwrap().unwrap();
        assert!(retry.tail().is_empty());
        retry.note("second attempt");
        retry.note("validated");
        assert_eq!(retry.tail(), "== second attempt\n== validated\n");
    }
}
