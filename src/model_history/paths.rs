//! Where the speed history lives: the file below a log directory and the writer lock beside it.
//!
//! The daemon opens the history at [`history_path`] and holds the lock at [`writer_lock_in`] for
//! as long as it may write the file; `ib import-history` names the same two files, so a path is
//! never spelled twice. Start at either function.

use std::path::{Path, PathBuf};

/// The history file below a log directory, relative to it.
const HISTORY_FILE: &str = "telemetry/model-speeds.json";
/// The writer lock, in the directory of the history file.
const WRITER_LOCK_FILE: &str = "model-speeds.lock";

/// Where the history of a daemon whose log directory is `log_dir` is kept.
pub(crate) fn history_path(log_dir: &Path) -> PathBuf {
    log_dir.join(HISTORY_FILE)
}

/// The writer lock of the history file that sits in `directory`.
pub(super) fn writer_lock_in(directory: &Path) -> PathBuf {
    directory.join(WRITER_LOCK_FILE)
}
