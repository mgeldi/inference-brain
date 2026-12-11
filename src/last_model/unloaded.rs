//! The mark of a model the owner unloaded on purpose.
//!
//! An idle daemon leaves a manually unloaded model parked for requests, even when it would eagerly
//! resume the last model otherwise. An ownership-checked unload holds the endpoint stopped until
//! a model is started. Both cases keep the last-model file and a start clears the mark.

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

#[derive(Clone, Copy)]
pub(crate) enum UnloadMark {
    /// Also the spelling used by earlier versions for an ordinary unload.
    Parked,
    Held,
}

impl UnloadMark {
    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Parked => b"unloaded\n",
            Self::Held => b"held\n",
        }
    }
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
pub(crate) fn mark_unloaded(last_model_file: &Path, mark: UnloadMark) -> Result<(), MarkError> {
    let path = mark_path(last_model_file);
    write_atomic(&path, mark.bytes(), Mode::Private).map_err(|source| MarkError { path, source })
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

/// Whether the ownership-checked unload also blocks requests after an idle restart.
pub(crate) fn is_held(last_model_file: &Path) -> bool {
    fs::read(mark_path(last_model_file)).is_ok_and(|bytes| bytes == UnloadMark::Held.bytes())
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
        mark_unloaded(&last, UnloadMark::Parked).unwrap();
        assert!(is_unloaded(&last));
        assert!(!is_held(&last));
        assert!(temp.join("state/last-model.unloaded").is_file());
        assert!(!last.exists(), "the mark is not the last-model file");

        mark_unloaded(&last, UnloadMark::Held).unwrap();
        assert!(is_unloaded(&last));
        assert!(is_held(&last));
        clear_unloaded(&last).unwrap();
        assert!(!is_unloaded(&last));
        assert!(!is_held(&last));
        clear_unloaded(&last).expect("an absent mark is the goal reached");
    }

    #[test]
    fn a_mark_that_cannot_be_written_says_where() {
        let temp = TempDir::new("unload-mark-blocked");
        // a directory with content at the mark's path: the replace fails
        temp.write("last-model.unloaded/keep.txt", b"previous");

        let error = mark_unloaded(&temp.join("last-model"), UnloadMark::Parked).unwrap_err();

        assert!(error.to_string().contains("write unload mark"), "{error}");
    }
}
