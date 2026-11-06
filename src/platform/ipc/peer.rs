//! Who serves the socket a client just connected to.
//!
//! A control socket in a directory another account could have prepared may be that account's
//! stand-in for the daemon: it would answer `/status`, read the commands sent to it and name an
//! attacker's port in `/gateway`, where a harness then sends the gateway token. The directory
//! rules keep the daemon out of such a directory; this is the client's side. Right after
//! `connect`, before a byte is written, the operating system is asked for the user id of the
//! process that serves the socket (`SO_PEERCRED`; `getpeereid` on the BSDs and macOS). Only this
//! user and root are trusted. The answer concerns the connection that was made, not a path
//! looked at earlier, so a swap between a check and the connect cannot get past it.
//!
//! Unix only: a Windows endpoint is protected by its directory's DACL.

use super::IpcError;
use crate::platform::fs::effective_uid;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;

/// Whether a socket served by user `peer` may be talked to by a process acting as `own`: this
/// user, or root, who can read this user's files and processes anyway.
pub(super) fn peer_trusted(peer: u32, own: u32) -> bool {
    peer == own || peer == 0
}

/// Refuses a connection whose server is a user `peer_trusted` does not trust. A failure to learn
/// the server's user id is a refusal too: an unknown peer is not a trusted one.
pub(super) fn verify(socket: &OwnedFd, path: &Path) -> Result<(), IpcError> {
    let uid = peer_uid(socket).map_err(|source| IpcError::PeerCredentials {
        path: path.to_path_buf(),
        source,
    })?;
    if peer_trusted(uid, effective_uid()) {
        Ok(())
    } else {
        Err(IpcError::PeerNotOwner {
            path: path.to_path_buf(),
            uid,
        })
    }
}

/// The user id of the process at the other end of the connected socket.
#[cfg(target_os = "linux")]
fn peer_uid(socket: &OwnedFd) -> io::Result<u32> {
    // SAFETY: `ucred` is a C struct of integers, valid when all zero; `getsockopt` overwrites it.
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length: libc::socklen_t = crate::units::size_of_u32::<libc::ucred>();
    // SAFETY: `socket` is an open descriptor for the whole call; `credentials` is a live
    // `ucred` that the call may write, `length` holds its size, and both outlive the call.
    let result = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if length != crate::units::size_of_u32::<libc::ucred>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the credentials of the peer have an unexpected size",
        ));
    }
    Ok(credentials.uid)
}

/// The user id of the process at the other end of the connected socket.
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
fn peer_uid(socket: &OwnedFd) -> io::Result<u32> {
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: `socket` is an open descriptor for the whole call; `uid` and `gid` are live
    // integers that the call may write and that outlive it.
    let result = unsafe { libc::getpeereid(socket.as_raw_fd(), &mut uid, &mut gid) };
    if result == 0 {
        Ok(uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A Unix without a peer-credential call this program knows is not trusted with a client's
/// requests: the connection is refused.
#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
fn peer_uid(_socket: &OwnedFd) -> io::Result<u32> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this system has no peer-credential call",
    ))
}
