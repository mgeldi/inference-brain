//! A directory this user keeps for themselves below a place others can write to: created
//! private when missing, otherwise accepted only if it already is what a private directory is.
//!
//! Start at [`ensure_user_dir`]. It never repairs what it finds: a directory another user
//! owns, a link, or a directory with group or other bits is refused with an error that names
//! it, because chmod or chown on a stranger's directory would either fail or take part in what
//! the stranger prepared. What is checked is what was opened (the descriptor, `fstat`), not what
//! the name resolved to a moment before. After the check, a later use goes by name again; that
//! is sound because the directory is owned by this user and not writable by anyone else, and its
//! parent is either the sticky `/tmp` or a directory of this user's: nobody else can rename it
//! away or put a link in its place.
//!
//! Unix only: Windows protects its per-user directories with a DACL (`private_directory`).

use super::{open_dir_nofollow, owned_by_current_user};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Mode bits that give the group or others any access.
const GROUP_AND_OTHER: u32 = 0o077;
/// What a directory of this kind is: the owner's alone.
const PRIVATE: u32 = 0o700;

/// Why a per-user directory is not usable. Every variant names the path.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UserDirError {
    #[error("create {}: {source}", .path.display())]
    Create {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("refusing to use {}: {source}", .path.display())]
    Open {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("refusing to use {}: it is not a directory (a symbolic link is refused too)", .path.display())]
    NotADirectory { path: PathBuf },
    #[error("refusing to use {}: it is owned by another user", .path.display())]
    Foreign { path: PathBuf },
    #[error(
        "refusing to use {}: its mode {mode:04o} gives access to the group or others (it must be 0700)",
        .path.display()
    )]
    Exposed { path: PathBuf, mode: u32 },
    #[error(
        "refusing to use {}: its mode {mode:04o} lets the group or others add or rename entries in it, and it is not sticky",
        .path.display()
    )]
    Writable { path: PathBuf, mode: u32 },
}

/// Creates `path` private (mode 0700, whatever the umask allows) if it is missing, then checks
/// the directory that is there: a real directory, owned by this user, without group or other
/// bits. The parent has to exist. A directory this call made is set to 0700 on its descriptor,
/// so a umask that strips owner bits cannot leave it unusable. Nothing is changed in a directory
/// that was already there, and fails the check.
pub(crate) fn ensure_user_dir(path: &Path) -> Result<(), UserDirError> {
    ensure_user_dir_created_with(path, PRIVATE)
}

/// [`ensure_user_dir`] with the mode the mkdir asks for; a test names one a umask would leave.
pub(super) fn ensure_user_dir_created_with(
    path: &Path,
    create_mode: u32,
) -> Result<(), UserDirError> {
    let created = match std::fs::DirBuilder::new().mode(create_mode).create(path) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(source) => {
            return Err(UserDirError::Create {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let directory = open_dir_nofollow(path).map_err(|source| open_error(path, source))?;
    let metadata = directory.metadata().map_err(|source| UserDirError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(UserDirError::NotADirectory {
            path: path.to_path_buf(),
        });
    }
    if !owned_by_current_user(&metadata) {
        return Err(UserDirError::Foreign {
            path: path.to_path_buf(),
        });
    }
    // Ours, by the descriptor: what this call made may be secured, what was there is judged.
    let mode = if created {
        directory
            .set_permissions(std::fs::Permissions::from_mode(PRIVATE))
            .map_err(|source| UserDirError::Open {
                path: path.to_path_buf(),
                source,
            })?;
        PRIVATE
    } else {
        metadata.mode() & 0o7777
    };
    if mode & GROUP_AND_OTHER != 0 {
        return Err(UserDirError::Exposed {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

/// A symbolic link in the last component (`ELOOP`, or `ENOTDIR` with `O_DIRECTORY`) and a
/// non-directory are the same refusal. A directory that cannot be entered is, in practice,
/// another user's with mode 0700: it is reported as foreign (the lookup only words the message;
/// the refusal is the same either way). Any other failure keeps its cause.
pub(super) fn open_error(path: &Path, source: io::Error) -> UserDirError {
    let link_or_file =
        source.kind() == io::ErrorKind::NotADirectory || source.raw_os_error() == Some(libc::ELOOP);
    let foreign = source.kind() == io::ErrorKind::PermissionDenied
        && std::fs::symlink_metadata(path).is_ok_and(|found| !owned_by_current_user(&found));
    let path = path.to_path_buf();
    if link_or_file {
        UserDirError::NotADirectory { path }
    } else if foreign {
        UserDirError::Foreign { path }
    } else {
        UserDirError::Open { path, source }
    }
}
