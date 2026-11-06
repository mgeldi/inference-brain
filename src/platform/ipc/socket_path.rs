//! How long a control socket path may be, and the refusal of one that is longer.
//!
//! A Unix socket address holds its path in a fixed field (`sun_path`, 108 bytes on Linux, 104 on
//! macOS and the BSDs, 108 in Winsock's `AF_UNIX`), and the path must leave room for the NUL that
//! ends it. `bind` and `connect` fail on a longer path with the kernel's or the standard
//! library's words ("path must be shorter than SUN_LEN"), which name neither the length nor the
//! limit. [`check_socket_path`] says it first, in a typed error, so a caller can refuse before it
//! spawns a daemon that could only die on its first bind.
//!
//! Start at [`check_socket_path`]. The limit is a fact of the platform, so it is read from the
//! address structure and not written down for one system.

use std::path::{Path, PathBuf};

/// The longest socket path, in bytes, that fits the address field and its NUL: 107 on Linux and
/// Windows.
#[cfg(unix)]
pub(crate) const fn socket_path_limit() -> usize {
    std::mem::size_of::<libc::sockaddr_un>() - std::mem::offset_of!(libc::sockaddr_un, sun_path) - 1
}

/// The longest socket path, in bytes, that fits the address field and its NUL: 107, the 108-byte
/// path field of Winsock's `AF_UNIX` address less the NUL.
#[cfg(windows)]
pub(crate) const fn socket_path_limit() -> usize {
    107
}

/// Why a path cannot be the control socket.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SocketPathError {
    /// The path does not fit the address field of a socket.
    #[error(
        "the control socket path {} is {bytes} bytes long, and a socket path can have at most {limit} bytes on this platform; use a shorter one (the `socket` setting of app.toml, --socket, or INFERENCE_BRAIN_SOCKET)",
        .path.display()
    )]
    TooLong {
        /// The path that was refused.
        path: PathBuf,
        /// Its length in bytes.
        bytes: usize,
        /// The longest length the platform accepts.
        limit: usize,
    },
}

/// Refuses a socket path longer than [`socket_path_limit`], before anything binds or spawns for it.
///
/// # Errors
///
/// [`SocketPathError::TooLong`] when the path has more bytes than the limit.
pub(crate) fn check_socket_path(path: &Path) -> Result<(), SocketPathError> {
    let bytes = path.as_os_str().len();
    let limit = socket_path_limit();
    if bytes > limit {
        return Err(SocketPathError::TooLong {
            path: path.to_path_buf(),
            bytes,
            limit,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path of exactly `bytes` bytes below a root every platform has.
    fn path_of(bytes: usize) -> PathBuf {
        let mut text = String::from("/s/");
        text.push_str(&"a".repeat(bytes - text.len()));
        PathBuf::from(text)
    }

    #[test]
    fn the_limit_leaves_room_for_the_nul_of_the_address_field() {
        #[cfg(target_os = "linux")]
        assert_eq!(socket_path_limit(), 107);
        assert!(
            socket_path_limit() >= 103,
            "the smallest field is 104 bytes"
        );
    }

    #[test]
    fn a_path_of_the_limit_passes_and_one_byte_more_is_refused_with_both_numbers() {
        let limit = socket_path_limit();
        assert!(check_socket_path(&path_of(limit)).is_ok());

        let long = path_of(limit + 1);
        let error = check_socket_path(&long).unwrap_err();
        assert!(matches!(
            &error,
            SocketPathError::TooLong { bytes, limit: named, .. }
                if *bytes == limit + 1 && *named == limit
        ));
        let text = error.to_string();
        assert!(
            text.contains(&format!("{} bytes long", limit + 1)),
            "{text}"
        );
        assert!(text.contains(&format!("at most {limit} bytes")), "{text}");
        assert!(text.contains(long.to_str().unwrap()), "{text}");
    }

    #[test]
    fn the_limit_is_the_one_the_kernel_enforces() {
        // `bind` of a path one byte over the limit must fail and of the limit itself must not
        // fail for its length: the number is the platform's, not a guess.
        #[cfg(unix)]
        {
            let dir = crate::testkit::TempDir::new("socket-limit");
            let root = dir.path().to_string_lossy().into_owned();
            let name_room = socket_path_limit().saturating_sub(root.len() + 1);
            assert!(
                name_room > 0,
                "TMPDIR is too long to leave room for a name below it ({root}): use a short one"
            );
            let fits = dir.path().join("b".repeat(name_room));
            assert!(check_socket_path(&fits).is_ok());
            let bound = std::os::unix::net::UnixListener::bind(&fits);
            assert!(bound.is_ok(), "{bound:?}");
            let over = dir.path().join("b".repeat(name_room + 1));
            assert!(check_socket_path(&over).is_err());
            let refused = std::os::unix::net::UnixListener::bind(&over).unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
        }
    }
}
