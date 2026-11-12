//! A path as the operating system names it after its own links, written the way a person writes
//! it.

use std::io;
use std::path::{Path, PathBuf};

/// `path` with every link resolved, as [`std::fs::canonicalize`] answers it, except that Windows
/// does not answer in its verbatim form: `C:\dir\file`, not `\\?\C:\dir\file`. The verbatim
/// prefix is not equal to the ordinary spelling of the same place, so a path kept in the first
/// form never matches one the user typed or one built with `join`, and it is what a finding shown
/// to a person should not carry. A path only the verbatim form can name (a reserved device name,
/// more than the legacy length limit) keeps it. On Unix this is `std::fs::canonicalize`.
pub(crate) fn canonical_path(path: &Path) -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        dunce::canonicalize(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::canonicalize(path)
    }
}

/// `path` in its ordinary spelling, with no look at the disk: on Windows a verbatim `\\?\C:\dir`
/// is `C:\dir` where the ordinary form names the same place (as [`canonical_path`] answers), and
/// any other path is kept. On Unix it is `path`.
pub(crate) fn ordinary_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let simple = dunce::simplified(&path);
        if simple == path.as_path() {
            return path;
        }
        simple.to_path_buf()
    }
    #[cfg(not(windows))]
    {
        path
    }
}
