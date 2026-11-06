//! The daemon lock: one daemon per control socket, held for the life of the process.

use super::error::LockError;
use crate::platform;
use std::ffi::OsString;
#[cfg(unix)]
use std::fs;
use std::fs::File;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct DaemonLock {
    _file: File,
}

pub(super) fn daemon_lock_path(socket: &Path) -> PathBuf {
    let mut path = OsString::from(socket.as_os_str());
    path.push(".lock");
    PathBuf::from(path)
}

#[cfg(unix)]
pub(super) fn acquire_daemon_lock(socket: &Path) -> Result<DaemonLock, LockError> {
    let lock_path = daemon_lock_path(socket);
    let mut file =
        platform::fs::private_file(&lock_path, crate::platform::fs::PrivateOpen::OpenOrCreate)
            .map_err(|source| LockError::Open {
                path: lock_path.clone(),
                source,
            })?;
    let metadata = file.metadata().map_err(LockError::Inspect)?;
    if !metadata.is_file()
        || !platform::fs::owned_by_current_user(&metadata)
        || metadata.nlink() != 1
    {
        return Err(LockError::NotPrivate);
    }
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(LockError::Secure)?;
    platform::fs::lock_exclusive(&file).map_err(|error| {
        if platform::fs::lock_contended(&error) {
            LockError::Held {
                socket: socket.to_path_buf(),
            }
        } else {
            LockError::Lock {
                path: lock_path.clone(),
                source: error,
            }
        }
    })?;
    file.set_len(0).map_err(|source| LockError::Truncate {
        path: lock_path.clone(),
        source,
    })?;
    writeln!(file, "{}", std::process::id()).map_err(|source| LockError::Write {
        path: lock_path,
        source,
    })?;
    Ok(DaemonLock { _file: file })
}

#[cfg(windows)]
pub(super) fn acquire_daemon_lock(socket: &Path) -> Result<DaemonLock, LockError> {
    let lock_path = daemon_lock_path(socket);
    let mut file =
        platform::fs::private_file(&lock_path, crate::platform::fs::PrivateOpen::OpenOrCreate)
            .map_err(LockError::Open)?;
    platform::fs::lock_exclusive(&file).map_err(|error| {
        if platform::fs::lock_contended(&error) {
            LockError::Held {
                socket: socket.to_path_buf(),
            }
        } else {
            LockError::Lock(error)
        }
    })?;
    file.set_len(0).map_err(LockError::Truncate)?;
    writeln!(file, "{}", std::process::id()).map_err(LockError::Write)?;
    Ok(DaemonLock { _file: file })
}
