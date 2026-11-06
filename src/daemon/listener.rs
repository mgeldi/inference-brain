//! Binding the control socket: a private runtime directory, the daemon lock, and replacing a
//! stale socket without touching anything else.

use super::error::BindError;
use super::lock::{DaemonLock, acquire_daemon_lock};
use crate::platform;
use crate::platform::ipc::{UnixListener, connect_before};
use std::fs;
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn control_socket_accepts_connections(socket: &Path) -> bool {
    connect_before(socket, Instant::now() + Duration::from_millis(100)).is_ok()
}

#[cfg(unix)]
pub(super) fn prepare_daemon_listener(
    socket: &Path,
) -> Result<(DaemonLock, UnixListener), BindError> {
    // A bare filename has an empty parent; it binds in the working directory.
    let parent = socket.parent().ok_or(BindError::NoParent).map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })?;
    prepare_runtime_directory(parent)?;
    if control_socket_accepts_connections(socket) {
        return Err(already_running(socket));
    }

    let daemon_lock = acquire_daemon_lock(socket)?;
    if control_socket_accepts_connections(socket) {
        return Err(already_running(socket));
    }

    match fs::symlink_metadata(socket) {
        Ok(metadata)
            if metadata.file_type().is_socket()
                && platform::fs::owned_by_current_user(&metadata) =>
        {
            fs::remove_file(socket).map_err(|source| BindError::RemoveStaleSocket {
                socket: socket.to_path_buf(),
                source,
            })?
        }
        Ok(_) => return Err(BindError::NotOurSocket),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(source) => {
            return Err(BindError::InspectSocket {
                socket: socket.to_path_buf(),
                source,
            });
        }
    }
    // Residual window, documented in docs/operation.md ("Runtime data"): the directory above was
    // judged on the descriptor that was opened, and that descriptor is closed here, so this bind
    // and the lock go by path, and the parent of `parent` is not judged. An account that can
    // write that parent can swap the directory before this call. It buys that account no read of
    // the socket: `platform::ipc::peer` checks, on every connection, who serves it, before a
    // byte is sent — what is left is a denial of service.
    let listener = UnixListener::bind(socket).map_err(|source| BindError::Bind {
        socket: socket.to_path_buf(),
        source,
    })?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))
        .map_err(BindError::SecureSocket)?;
    Ok((daemon_lock, listener))
}

/// Makes the directory the socket goes in, and refuses one somebody else could stand in for the
/// daemon in. A directory in a per-user default location (`platform::paths`) is created and
/// verified link by link and must be exactly private. A directory the operator named is created
/// private when it is missing; an existing one must be a real directory (never a link), owned by
/// this user or root, and not writable by the group or others unless it is sticky. Both judge
/// the opened directory, and neither repairs what it refuses.
#[cfg(unix)]
fn prepare_runtime_directory(parent: &Path) -> Result<(), BindError> {
    if platform::paths::ensure_default_directory(parent).map_err(BindError::UserDirectory)? {
        return Ok(());
    }
    platform::fs::ensure_named_dir(parent).map_err(BindError::UserDirectory)
}

fn already_running(socket: &Path) -> BindError {
    BindError::AlreadyRunning {
        socket: socket.to_path_buf(),
    }
}

#[cfg(windows)]
pub(super) fn prepare_daemon_listener(
    socket: &Path,
) -> Result<(DaemonLock, UnixListener), BindError> {
    let parent = socket
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or(BindError::NoParent)?;
    platform::fs::private_directory(parent).map_err(BindError::PrivateDirectory)?;
    let lock = acquire_daemon_lock(socket)?;
    if control_socket_accepts_connections(socket) {
        return Err(already_running(socket));
    }
    match fs::symlink_metadata(socket) {
        Ok(metadata) => {
            // Windows AF_UNIX endpoints are filesystem reparse points tagged
            // IO_REPARSE_TAG_AF_UNIX. Never unlink an arbitrary file/junction.
            if !platform::fs::is_unix_socket_endpoint(socket, &metadata)
                .map_err(BindError::OpenEndpoint)?
            {
                return Err(BindError::NotAnEndpoint);
            }
            fs::remove_file(socket).map_err(BindError::RemoveEndpoint)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => (),
        Err(error) => return Err(BindError::InspectEndpoint(error)),
    }
    let listener = UnixListener::bind(socket).map_err(BindError::BindPrivate)?;
    // The protected parent DACL grants only the current user access.
    Ok((lock, listener))
}
