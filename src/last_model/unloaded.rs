//! The mark of a model the owner unloaded on purpose.
//!
//! `/unload` keeps the last-model file on purpose: `ib start` and a daemon without `--idle` still
//! load that model. An idle daemon that resumes the remembered model (`[settings].load_last_model`)
//! must not. The owner who unloaded it, to free the card for a game say, did not ask for it back at
//! the next login, after a Quit and a relaunch, or when the window restarts the daemon after a new
//! key. So the unload leaves a mark beside the last-model file, and only the resume reads it. A
//! start of any model takes the mark away again: the owner's last word is then a load.

use crate::platform::fs::{Mode, write_atomic};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Why the unload could not be marked.
#[derive(Debug, thiserror::Error)]
#[error("write unload mark {}: {source}", .path.display())]
pub(crate) struct MarkError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// The mark of `last_model_file`: a file of the same directory, named after it.
fn mark_path(last_model_file: &Path) -> PathBuf {
    let mut name = last_model_file
        .file_name()
        .map(OsString::from)
        .unwrap_or_default();
    name.push(".unloaded");
    last_model_file.with_file_name(name)
}

/// Records that the owner unloaded the model, whole or not at all and for the owner's eyes only.
pub(crate) fn mark_unloaded(last_model_file: &Path) -> Result<(), MarkError> {
    let path = mark_path(last_model_file);
    write_atomic(&path, b"unloaded\n", Mode::Private).map_err(|source| MarkError { path, source })
}

/// Takes the mark away: a model was started. An absent mark is the goal reached.
pub(crate) fn clear_unloaded(last_model_file: &Path) -> io::Result<()> {
    match fs::remove_file(mark_path(last_model_file)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether the owner's last word on the remembered model was an unload.
pub(crate) fn is_unloaded(last_model_file: &Path) -> bool {
    mark_path(last_model_file).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn the_mark_sits_beside_the_last_model_file_and_comes_and_goes() {
        let temp = TempDir::new("unload-mark");
        let last = temp.join("state/last-model");

        assert!(!is_unloaded(&last), "nothing is marked at first");
        mark_unloaded(&last).unwrap();
        assert!(is_unloaded(&last));
        assert!(temp.join("state/last-model.unloaded").is_file());
        assert!(!last.exists(), "the mark is not the last-model file");

        clear_unloaded(&last).unwrap();
        assert!(!is_unloaded(&last));
        clear_unloaded(&last).expect("an absent mark is the goal reached");
    }

    #[test]
    fn a_mark_that_cannot_be_written_says_where() {
        let temp = TempDir::new("unload-mark-blocked");
        // a directory with content at the mark's path: the replace fails
        temp.write("last-model.unloaded/keep.txt", b"previous");

        let error = mark_unloaded(&temp.join("last-model")).unwrap_err();

        assert!(error.to_string().contains("write unload mark"), "{error}");
    }
}
