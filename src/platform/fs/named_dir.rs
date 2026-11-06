//! The directory an operator-named control socket lives in: judged when it exists, created
//! private when it does not.
//!
//! Start at [`ensure_named_dir`]. A directory a stranger made, or one anybody else can add or
//! rename entries in, would let that stranger stand in for the daemon, so it is refused and left
//! as found: the owner must be this user or root, and the group and others must not be able to
//! write to it unless it is sticky (`/tmp`: nobody can rename another user's entry). The verdict
//! is taken from the opened descriptor (`fstat`), not from a name looked at earlier, and a link
//! in the last component is never followed. The per-user default locations are held to the
//! stricter rule of `ensure_user_dir`; this is the rule for a path the operator chose.
//!
//! Unix only: Windows protects the control directory with a DACL (`private_directory`).

use super::user_dir::{UserDirError, open_error};
use super::{effective_uid, open_dir_nofollow};
use std::fs::File;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::Path;

/// The write bits of the group and others.
const GROUP_OR_OTHER_WRITE: u32 = 0o022;
const STICKY: u32 = 0o1000;
const PRIVATE: u32 = 0o700;

/// Why a directory that exists is not acceptable, before the path is attached.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Owned by a user who is neither this one nor root.
    Foreign,
    /// The group or others can add or rename entries in it, and it is not sticky.
    Writable { mode: u32 },
}

/// The rule, as a function of what `fstat` said (`owner`, the permission and sticky `mode`) and
/// the user the process acts as (`own`).
pub(super) fn verdict(owner: u32, mode: u32, own: u32) -> Result<(), Refusal> {
    if owner != own && owner != 0 {
        return Err(Refusal::Foreign);
    }
    if mode & GROUP_OR_OTHER_WRITE != 0 && mode & STICKY == 0 {
        return Err(Refusal::Writable { mode });
    }
    Ok(())
}

/// Accepts the directory at `path` if it is one this user may bind a socket in, or creates it
/// (with its missing parents) private. A link, a file, a stranger's directory and a directory
/// others can write to are refused with an error that names `path`; nothing is repaired.
pub(crate) fn ensure_named_dir(path: &Path) -> Result<(), UserDirError> {
    ensure_named_dir_created_with(path, PRIVATE)
}

/// [`ensure_named_dir`] with the mode the mkdir asks for; a test names one a umask would leave.
pub(super) fn ensure_named_dir_created_with(
    path: &Path,
    create_mode: u32,
) -> Result<(), UserDirError> {
    match open_dir_nofollow(path) {
        Ok(directory) => check_opened(path, &directory),
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_private(path, create_mode),
        Err(source) => Err(open_error(path, source)),
    }
}

/// Judges the opened directory `directory`, which was opened as `path`.
pub(super) fn check_opened(path: &Path, directory: &File) -> Result<(), UserDirError> {
    let metadata = directory.metadata().map_err(|source| UserDirError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(UserDirError::NotADirectory {
            path: path.to_path_buf(),
        });
    }
    let mode = metadata.mode() & 0o7777;
    verdict(metadata.uid(), mode, effective_uid()).map_err(|refusal| match refusal {
        Refusal::Foreign => UserDirError::Foreign {
            path: path.to_path_buf(),
        },
        Refusal::Writable { mode } => UserDirError::Writable {
            path: path.to_path_buf(),
            mode,
        },
    })
}

/// Creates `path` and its missing parents mode 0700, then secures what is there: the directory
/// must be this user's (not root's, since it was just made), and its mode is set to 0700 on the
/// descriptor whatever the umask did.
fn create_private(path: &Path, create_mode: u32) -> Result<(), UserDirError> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(create_mode)
        .create(path)
        .map_err(|source| UserDirError::Create {
            path: path.to_path_buf(),
            source,
        })?;
    let directory = open_dir_nofollow(path).map_err(|source| open_error(path, source))?;
    let metadata = directory.metadata().map_err(|source| UserDirError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() || metadata.uid() != effective_uid() {
        return Err(UserDirError::Foreign {
            path: path.to_path_buf(),
        });
    }
    directory
        .set_permissions(std::fs::Permissions::from_mode(PRIVATE))
        .map_err(|source| UserDirError::Open {
            path: path.to_path_buf(),
            source,
        })
}
