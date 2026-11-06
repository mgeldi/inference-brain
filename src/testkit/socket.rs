//! Socket fixtures for tests of connect deadlines. Unix only.
use crate::platform::ipc::UnixListener;
use std::os::fd::AsRawFd;

/// Shrinks the backlog of `listener` to zero. On Linux a zero backlog still holds one pending
/// connection, so after one `connect` that is never accepted the next one never completes: the
/// stall a connect deadline has to cut short.
pub(crate) fn zero_backlog(listener: &UnixListener) {
    // SAFETY: the descriptor belongs to `listener`, which is alive for the whole call.
    let status = unsafe { libc::listen(listener.as_raw_fd(), 0) };
    assert_eq!(status, 0, "listen: {}", std::io::Error::last_os_error());
}
