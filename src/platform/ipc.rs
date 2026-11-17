//! Local filesystem-addressed IPC. Windows requires AF_UNIX (Windows 11).

use std::time::{Duration, Instant};

#[cfg(unix)]
mod peer;
mod socket_path;

#[cfg(unix)]
pub(crate) use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub(crate) use uds_windows::{UnixListener, UnixStream};

pub(crate) use socket_path::{SocketPathError, check_socket_path};

/// Why a local connection could not be made.
#[derive(Debug, thiserror::Error)]
pub(crate) enum IpcError {
    /// The time budget of the request ran out.
    #[error("request deadline exceeded")]
    DeadlineExceeded,
    #[cfg(unix)]
    #[error("invalid Unix socket path")]
    InvalidPath,
    #[cfg(unix)]
    #[error("socket: {0}")]
    Socket(#[source] std::io::Error),
    #[error("connect {}: {source}", .path.display())]
    Connect {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[cfg(unix)]
    #[error("configure socket: {0}")]
    Configure(#[source] std::io::Error),
    /// The socket is served by a user who is neither this one nor root: another account may own
    /// the path and answer in the daemon's place, so nothing is sent to it.
    #[cfg(unix)]
    #[error(
        "refusing to talk to {}: it is served by user {uid}, who is neither you nor root, so another account may have made that path; set INFERENCE_BRAIN_SOCKET to a socket of your own",
        .path.display()
    )]
    PeerNotOwner { path: std::path::PathBuf, uid: u32 },
    /// The operating system did not say who serves the socket, so it is not trusted.
    #[cfg(unix)]
    #[error("refusing to talk to {}: its owner is unknown: {source}", .path.display())]
    PeerCredentials {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[cfg(windows)]
    #[error("control socket path must be Unicode")]
    PathNotUnicode,
    #[cfg(windows)]
    #[error("control socket path exceeds the AF_UNIX limit (107 UTF-8 bytes)")]
    PathTooLong,
    #[cfg(windows)]
    #[error("initialize Winsock")]
    WinsockInit,
    /// A Winsock call failed; the text is the operating system's.
    #[cfg(windows)]
    #[error(transparent)]
    System(std::io::Error),
}

/// What is left of a request's time budget; an error once `deadline` has passed.
pub(crate) fn time_left(deadline: Instant) -> Result<Duration, IpcError> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or(IpcError::DeadlineExceeded)
}

/// `AF_UNIX` in the width of `sockaddr_un.sun_family`. The check runs when the crate is built, so a
/// platform where the family does not fit fails the build and not a connection.
#[cfg(unix)]
const FAMILY_UNIX: libc::sa_family_t = {
    assert!(libc::AF_UNIX >= 0 && libc::AF_UNIX <= libc::sa_family_t::MAX as libc::c_int);
    // why: the assertion above proved the value fits the width.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let family = libc::AF_UNIX as libc::sa_family_t;
    family
};

/// Connects to the Unix socket at `path`, polling the non-blocking connect until `deadline`.
/// The connection is made only to a socket served by this user or root (`peer`): the server's
/// user id is read from the connected socket before a byte is written.
#[cfg(unix)]
pub(crate) fn connect_before(
    path: &std::path::Path,
    deadline: Instant,
) -> Result<UnixStream, IpcError> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: `sockaddr_un` is a C struct of integers and bytes, valid when all zero; zeroing
    // also makes the padding and the unused tail of `sun_path` defined.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.len() >= address.sun_path.len() || bytes.contains(&0) {
        return Err(IpcError::InvalidPath);
    }
    address.sun_family = FAMILY_UNIX;
    for (target, source) in address.sun_path.iter_mut().zip(bytes) {
        *target = libc::c_char::from_ne_bytes([*source]);
    }
    // SAFETY: `socket` takes no pointers and every argument is a constant it defines; the
    // descriptor it returns is wrapped in an `OwnedFd` right below, before anything can fail.
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(IpcError::Socket(std::io::Error::last_os_error()));
    }
    // SAFETY: `fd` was just returned by `socket` and checked `>= 0`, so it is open and nothing
    // else owns it; the `OwnedFd` closes it on every error return below.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let length: libc::socklen_t = crate::units::saturating_u32_from_usize(
        std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1,
    );
    loop {
        time_left(deadline)?;
        // SAFETY: `address` is a live, initialised `sockaddr_un` and `length` (the offset of
        // `sun_path` plus the path and its NUL) cannot exceed its size, because the path was
        // checked shorter than `sun_path`; `owned` is an open socket for the whole call.
        let result = unsafe {
            libc::connect(
                owned.as_raw_fd(),
                (&address as *const libc::sockaddr_un).cast(),
                length,
            )
        };
        if result == 0 {
            break;
        }
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EISCONN) => break,
            Some(libc::EAGAIN | libc::EINPROGRESS | libc::EALREADY | libc::EINTR) => {
                std::thread::sleep(time_left(deadline)?.min(Duration::from_millis(5)));
            }
            _ => {
                return Err(IpcError::Connect {
                    path: path.to_path_buf(),
                    source: error,
                });
            }
        }
    }
    peer::verify(&owned, path)?;
    let stream = UnixStream::from(owned);
    stream.set_nonblocking(false).map_err(IpcError::Configure)?;
    Ok(stream)
}

/// A `sockaddr_un` as Winsock lays it out: the family and a 108-byte NUL-terminated path.
#[cfg(windows)]
#[repr(C)]
struct Address {
    family: u16,
    path: [u8; 108],
}

#[cfg(windows)]
impl Address {
    /// The address of the socket at `path`, which must be Unicode, shorter than the path field
    /// and free of NULs. AF_UNIX addresses are UTF-8 byte paths, including on Windows.
    fn new(path: &std::path::Path) -> Result<Self, IpcError> {
        use windows_sys::Win32::Networking::WinSock::AF_UNIX;
        let bytes = path.to_str().ok_or(IpcError::PathNotUnicode)?.as_bytes();
        if bytes.len() >= 108 || bytes.contains(&0) {
            return Err(IpcError::PathTooLong);
        }
        let mut address = Self {
            family: AF_UNIX,
            path: [0; 108],
        };
        address.path[..bytes.len()].copy_from_slice(bytes);
        Ok(address)
    }
}

/// A new Winsock stream socket of the UNIX family, owned by the returned stream, and the raw
/// socket it wraps.
#[cfg(windows)]
fn new_socket() -> Result<(UnixStream, windows_sys::Win32::Networking::WinSock::SOCKET), IpcError> {
    use std::os::windows::io::FromRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        AF_UNIX, INVALID_SOCKET, SOCK_STREAM, WSAGetLastError, WSAStartup, socket,
    };
    // SAFETY: `WSADATA` is a C struct of integers and byte arrays, valid when all zero;
    // `WSAStartup` overwrites it.
    let mut startup = unsafe { std::mem::zeroed() };
    // SAFETY: `startup` is a live, exclusively borrowed `WSADATA`; version 2.2 is a plain
    // number. Each success only raises Winsock's reference count, and it is never cleaned up
    // (it stays initialised for the process lifetime, matching `uds_windows`).
    if unsafe { WSAStartup(0x202, &mut startup) } != 0 {
        return Err(IpcError::WinsockInit);
    }
    // SAFETY: `socket` takes no pointers; Winsock was initialised by the call above.
    let raw = unsafe { socket(AF_UNIX as i32, SOCK_STREAM, 0) };
    if raw == INVALID_SOCKET {
        return Err(IpcError::System(std::io::Error::from_raw_os_error(
            // SAFETY: `WSAGetLastError` takes no arguments and reads this thread's error code.
            unsafe { WSAGetLastError() },
        )));
    }
    // SAFETY: `raw` was just returned by `socket` and checked against `INVALID_SOCKET`, so it
    // is an open socket that nothing else owns; the stream closes it on drop.
    let stream = unsafe { UnixStream::from_raw_socket(raw as _) };
    Ok((stream, raw))
}

#[cfg(windows)]
pub(crate) fn connect_before(
    path: &std::path::Path,
    deadline: Instant,
) -> Result<UnixStream, IpcError> {
    use windows_sys::Win32::Networking::WinSock::{
        WSAEALREADY, WSAEINPROGRESS, WSAEWOULDBLOCK, WSAGetLastError, connect,
    };
    let address = Address::new(path)?;
    let (stream, raw) = new_socket()?;
    stream.set_nonblocking(true).map_err(IpcError::System)?;
    // SAFETY: `address` is a live `repr(C)` value of `size_of::<Address>()` bytes (family and a
    // 108-byte path, NUL-terminated because the path is shorter and the rest zeroed), and the
    // length passed is that size; `raw` stays open because `stream` owns it and outlives the call.
    let result = unsafe {
        connect(
            raw,
            (&address as *const Address).cast(),
            crate::units::size_of_u32::<Address>().cast_signed(),
        )
    };
    if result != 0 {
        // SAFETY: `WSAGetLastError` takes no arguments and reads this thread's error code.
        let code = unsafe { WSAGetLastError() };
        if ![WSAEWOULDBLOCK, WSAEINPROGRESS, WSAEALREADY].contains(&code) {
            return Err(IpcError::Connect {
                path: path.to_path_buf(),
                source: std::io::Error::from_raw_os_error(code),
            });
        }
        wait_connected(&stream, deadline)?;
    }
    stream.set_nonblocking(false).map_err(IpcError::System)?;
    Ok(stream)
}

/// Waits until the connect that was still in progress finishes or `deadline` passes. A connect
/// that finished with an error returns it.
#[cfg(windows)]
fn wait_connected(stream: &UnixStream, deadline: Instant) -> Result<(), IpcError> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        POLLWRNORM, SOCKET_ERROR, WSAGetLastError, WSAPOLLFD, WSAPoll,
    };
    loop {
        let left = time_left(deadline)?;
        let mut descriptor = WSAPOLLFD {
            fd: crate::units::saturating_usize(stream.as_raw_socket()),
            events: POLLWRNORM,
            revents: 0,
        };
        // SAFETY: `descriptor` is one live `WSAPOLLFD` that the call may write for its
        // duration, and the count passed is 1; the socket it names is owned by `stream`.
        let ready = unsafe { WSAPoll(&mut descriptor, 1, left.as_millis().clamp(1, 50) as i32) };
        if ready == SOCKET_ERROR {
            return Err(IpcError::System(std::io::Error::from_raw_os_error(
                // SAFETY: `WSAGetLastError` takes no arguments and reads this thread's
                // error code.
                unsafe { WSAGetLastError() },
            )));
        }
        if ready > 0 {
            return match stream.take_error().map_err(IpcError::System)? {
                Some(error) => Err(IpcError::System(error)),
                None => Ok(()),
            };
        }
    }
}

pub(crate) fn peer_disconnected(stream: &UnixStream) -> bool {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let mut descriptor = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        // SAFETY: `descriptor` is one live `pollfd` that the call may write for its duration, and
        // the count passed is 1; the descriptor is open because `stream` is borrowed.
        let ready = unsafe { libc::poll(&mut descriptor, 1, 0) } > 0;
        ready && descriptor.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{
            POLLERR, POLLHUP, POLLNVAL, WSAPOLLFD, WSAPoll,
        };
        let mut descriptor = WSAPOLLFD {
            fd: crate::units::saturating_usize(stream.as_raw_socket()),
            events: 0,
            revents: 0,
        };
        // SAFETY: `descriptor` is one live `WSAPOLLFD` that the call may write for its duration,
        // and the count passed is 1; the socket is open because `stream` is borrowed.
        let ready = unsafe { WSAPoll(&mut descriptor, 1, 0) } > 0;
        ready && descriptor.revents & (POLLHUP | POLLERR | POLLNVAL) != 0
    }
}

/// Waits until a client is waiting to be accepted on `listener`, or `timeout` has passed, and says
/// which of the two it was. The accept loop of the daemon calls it where it used to sleep, so a
/// request is taken the moment it arrives and the loop still looks at its flags every `timeout`.
///
/// `true` means the listener has something for `accept`, a connection or an error that `accept`
/// then reports. When the wait itself fails (a signal that interrupts it is a failure here) the call
/// sleeps the whole `timeout` and says `false`: the caller gets the pause it always had, never a busy
/// loop, and a turn that was interrupted late can last up to twice `timeout`.
pub(crate) fn listener_readable(listener: &UnixListener, timeout: Duration) -> bool {
    wait_or_sleep(timeout, || poll_listener(listener, timeout))
}

/// The answer of `wait`, or, when it failed, `false` after sleeping `timeout`.
fn wait_or_sleep(timeout: Duration, wait: impl FnOnce() -> std::io::Result<bool>) -> bool {
    wait().unwrap_or_else(|_| {
        std::thread::sleep(timeout);
        false
    })
}

/// `timeout` as the whole milliseconds a poll takes, rounded up so that a wait is never zero.
fn poll_milliseconds(timeout: Duration) -> i32 {
    i32::try_from(timeout.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
}

#[cfg(unix)]
fn poll_listener(listener: &UnixListener, timeout: Duration) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut descriptor = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `descriptor` is one live `pollfd` that the call may write for its duration, and the
    // count passed is 1; the descriptor is open because `listener` is borrowed.
    let ready = unsafe { libc::poll(&mut descriptor, 1, poll_milliseconds(timeout)) };
    match ready {
        0 => Ok(false),
        1.. => Ok(true),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(windows)]
fn poll_listener(listener: &UnixListener, timeout: Duration) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        POLLRDNORM, SOCKET_ERROR, WSAGetLastError, WSAPOLLFD, WSAPoll,
    };
    let mut descriptor = WSAPOLLFD {
        fd: crate::units::saturating_usize(listener.as_raw_socket()),
        events: POLLRDNORM,
        revents: 0,
    };
    // SAFETY: `descriptor` is one live `WSAPOLLFD` that the call may write for its duration, and
    // the count passed is 1; the socket is open because `listener` is borrowed.
    let ready = unsafe { WSAPoll(&mut descriptor, 1, poll_milliseconds(timeout)) };
    if ready == SOCKET_ERROR {
        return Err(std::io::Error::from_raw_os_error(
            // SAFETY: `WSAGetLastError` takes no arguments and reads this thread's error code.
            unsafe { WSAGetLastError() },
        ));
    }
    Ok(ready > 0)
}

#[cfg(all(test, unix))]
mod peer_tests;

#[cfg(test)]
mod listener_wait_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_lite::{self, HttpError, Limits, Request, Response, Transport};
    use std::io::{Read, Write};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn send_status(
        socket: &Path,
        request: &Request<'_>,
        timeout: Duration,
    ) -> Result<Response, HttpError> {
        let limits = Limits {
            timeout,
            max_response_bytes: 64 * 1024,
            cancel: None,
        };
        http_lite::send(&Transport::Unix(socket.to_path_buf()), request, &limits)
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows: wine 11 has no AF_UNIX sockets (error 10047); needs the native Windows run (M5)"
    )]
    fn local_http_roundtrip_and_read_deadline() {
        let temp = crate::testkit::TempDir::new("ib-ipc");
        let directory = temp.join("socket");
        crate::platform::fs::private_directory(&directory).unwrap();
        let path = directory.join("test.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
        });
        let request = Request {
            method: "GET",
            path: "/status",
            headers: &[],
            body: b"",
        };
        let response = send_status(&path, &request, Duration::from_secs(2)).unwrap();
        assert_eq!(response.body, b"{}");
        server.join().unwrap();
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        // The server takes the connection and stays silent until the client has given up, so the
        // error can only be the client's own deadline: no clock is asserted on.
        let (gave_up, released) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            released.recv_timeout(crate::testkit::PATIENCE).unwrap();
        });
        assert!(send_status(&path, &request, Duration::from_millis(50)).is_err());
        gave_up.send(()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn error_text_is_unchanged() {
        let io = || std::io::Error::other("denied");
        let path = || std::path::PathBuf::from("/run/ib.sock");
        let mut cases = vec![
            (
                IpcError::DeadlineExceeded,
                "request deadline exceeded".to_owned(),
            ),
            (
                IpcError::Connect {
                    path: path(),
                    source: io(),
                },
                "connect /run/ib.sock: denied".to_owned(),
            ),
        ];
        #[cfg(unix)]
        cases.extend([
            (IpcError::InvalidPath, "invalid Unix socket path".to_owned()),
            (IpcError::Socket(io()), "socket: denied".to_owned()),
            (
                IpcError::Configure(io()),
                "configure socket: denied".to_owned(),
            ),
            (
                IpcError::PeerNotOwner {
                    path: path(),
                    uid: 1001,
                },
                "refusing to talk to /run/ib.sock: it is served by user 1001, who is neither you nor root, so another account may have made that path; set INFERENCE_BRAIN_SOCKET to a socket of your own".to_owned(),
            ),
            (
                IpcError::PeerCredentials {
                    path: path(),
                    source: io(),
                },
                "refusing to talk to /run/ib.sock: its owner is unknown: denied".to_owned(),
            ),
        ]);
        #[cfg(windows)]
        cases.extend([
            (
                IpcError::PathNotUnicode,
                "control socket path must be Unicode".to_owned(),
            ),
            (
                IpcError::PathTooLong,
                "control socket path exceeds the AF_UNIX limit (107 UTF-8 bytes)".to_owned(),
            ),
            (IpcError::WinsockInit, "initialize Winsock".to_owned()),
            (IpcError::System(io()), "denied".to_owned()),
        ]);
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn a_past_deadline_is_the_deadline_error() {
        let error = time_left(Instant::now()).unwrap_err();

        assert!(matches!(error, IpcError::DeadlineExceeded));
        assert!(time_left(Instant::now() + Duration::from_secs(60)).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_path_with_a_nul_byte_is_invalid_and_a_missing_socket_names_its_path() {
        use std::os::unix::ffi::OsStrExt;
        let deadline = Instant::now() + Duration::from_secs(2);

        let nul = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/a\0b.sock"));
        let error = connect_before(nul, deadline).unwrap_err();
        assert_eq!(error.to_string(), "invalid Unix socket path");

        let missing = Path::new("/nonexistent-ib-test-dir/ib.sock");
        let error = connect_before(missing, deadline).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("connect /nonexistent-ib-test-dir/ib.sock: "),
            "{error}"
        );
    }
}
