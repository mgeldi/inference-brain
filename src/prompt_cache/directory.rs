//! The directory the prompt cache keeps its states in: made private and probed for writing.
//!
//! Start at `private_directory`. A directory in a per-user default location
//! (`/tmp/inference-brain-<uid>/...`, see `platform::paths`) is created and verified first
//! (`platform::paths::ensure_default_directory`): a link, another user's directory or one with
//! group or other bits is refused with an error that names it, never chmod-ed and never used. An
//! operator's own directory keeps the older, more forgiving rule below: a chmod the file system
//! refuses is said once and the cache carries on.

#[cfg(all(test, unix))]
use super::io;
use super::{CacheError, DirectoryError, DirectoryMode, Path, fs, probe_writable};
#[cfg(unix)]
use super::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
use crate::platform::stdio::error_line;

/// Creates and checks the per-user default directories `dir` lies in; a path elsewhere is an
/// explicit setting and passes untouched.
#[cfg(unix)]
fn ensure_default_location(dir: &Path) -> Result<(), CacheError> {
    crate::platform::paths::ensure_default_directory(dir)
        .map(|_| ())
        .map_err(|error| CacheError::Directory(DirectoryError::UserDirectory(error)))
}

pub(super) fn private_directory(dir: &Path, mode: DirectoryMode) -> Result<(), CacheError> {
    #[cfg(unix)]
    ensure_default_location(dir)?;
    #[cfg(unix)]
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|source| {
            CacheError::Directory(DirectoryError::CreateDirectory {
                path: dir.to_path_buf(),
                source,
            })
        })?;
    #[cfg(windows)]
    if matches!(mode, DirectoryMode::Private | DirectoryMode::ArchivePrivate) {
        crate::platform::fs::private_directory(dir)
            .map_err(DirectoryError::CreatePrivateDirectory)?;
    } else {
        fs::create_dir_all(dir)?;
    }
    let metadata = fs::symlink_metadata(dir)?;
    if !metadata.is_dir() {
        return Err(CacheError::Directory(DirectoryError::NotADirectory));
    }
    // A filesystem without POSIX modes, or a directory another user owns,
    // refuses the chmod; the cache still works there, so say so once and
    // carry on rather than turn the refusal into a dead cache.
    #[cfg(unix)]
    let restricted = match mode {
        DirectoryMode::Private | DirectoryMode::ArchivePrivate => {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        }
        DirectoryMode::Preserve | DirectoryMode::ArchivePreserve => Ok(()),
        #[cfg(all(test, unix))]
        DirectoryMode::Unsupported => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
    };
    #[cfg(unix)]
    if let Err(error) = restricted {
        static WARNED: std::sync::Once = std::sync::Once::new();
        WARNED.call_once(|| {
            error_line!(
                "[inference-brain] prompt cache directory {} keeps its current mode: {error}",
                dir.display()
            );
        });
    }
    probe_writable(dir).map_err(|source| {
        CacheError::Directory(DirectoryError::NotWritable {
            path: dir.to_path_buf(),
            source,
        })
    })
}
