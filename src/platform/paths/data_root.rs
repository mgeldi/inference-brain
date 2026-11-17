//! The product's per-user data root, derived from an injected environment: `inference-brain` below
//! `$XDG_DATA_HOME` (set and not empty), else below `$HOME/.local/share`; on Windows
//! `InferenceBrain` below `%LOCALAPPDATA%`, else below `%USERPROFILE%\AppData\Local`.
//!
//! The one home of the rule: `product::paths` builds the product's places on it, and the launcher
//! asks it which runtimes are the product's own (`launcher::reader_template`). It reads only
//! `environment`, so the rule is checked on any host and no test reads the real home. It names no
//! file and creates nothing; the resolver of the real place that refuses a test process is
//! `ProductPaths::default_for_user`.

use std::ffi::OsString;
use std::path::PathBuf;

/// The folder below the data root that holds the runtimes the product installs.
pub(crate) const RUNTIMES_LEAF: &str = "runtimes";

/// Why the environment names no usable data root.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DataRootFault {
    /// No variable names a place.
    Unnamed,
    /// The place the variables name is not an absolute path.
    Relative(PathBuf),
}

/// The data root of the user `environment` describes.
///
/// # Errors
///
/// [`DataRootFault::Unnamed`] when no variable names a place, and [`DataRootFault::Relative`] when
/// the place is not an absolute path.
pub(crate) fn data_root_in<F>(environment: F) -> Result<PathBuf, DataRootFault>
where
    F: Fn(&str) -> Option<OsString>,
{
    #[cfg(windows)]
    let root = environment("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            environment("USERPROFILE").map(|path| PathBuf::from(path).join("AppData").join("Local"))
        })
        .ok_or(DataRootFault::Unnamed)?
        .join("InferenceBrain");
    #[cfg(unix)]
    let root = environment("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            environment("HOME").map(|path| PathBuf::from(path).join(".local").join("share"))
        })
        .ok_or(DataRootFault::Unnamed)?
        .join("inference-brain");
    if root.is_absolute() {
        Ok(root)
    } else {
        Err(DataRootFault::Relative(root))
    }
}
