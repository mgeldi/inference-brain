//! Terminal descriptors as plain file descriptors: waiting until one can be read or written,
//! moving bytes without being tied to one blocking call, and throwing away what a terminal has
//! queued. Unix only; the callers have no Windows counterpart.
//!
//! The descriptor is borrowed (`AsFd`): the file, the standard input or the terminal device the
//! caller holds, open for the whole call and neither closed nor kept. A caller cannot name a
//! number it does not own. The calls never fault on the descriptor, they fail: a descriptor that
//! is open the wrong way round (read from a write end) gives `EBADF`.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::time::Instant;

/// The terminal this process is attached to (`/dev/tty`), open for reading and writing. An error
/// when it has none, such as a daemon started without a session.
pub(crate) fn open_controlling_terminal() -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
}

/// What [`wait`] waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Interest {
    /// Bytes to read, or a hang-up (which a read then reports as the end of the input).
    Readable,
    /// Room to write.
    Writable,
}

/// How a [`wait`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    /// The descriptor is ready, or the other side hung up or failed (the next read or write says
    /// which).
    Ready,
    /// The time ran out first.
    TimedOut,
    /// A signal came first: wait again.
    Interrupted,
    /// `poll` failed for a reason other than a signal, or reported the descriptor as not open
    /// (`POLLNVAL`). The borrow (`AsFd`) keeps a descriptor open for the whole call, so that
    /// second case needs a caller that broke the contract, by wrapping a descriptor that was
    /// closed or never open.
    Failed,
}

/// Waits until `fd` has what `interest` asks for, or `until` passes. A time already past asks
/// once without waiting.
pub(crate) fn wait(fd: impl AsFd, interest: Interest, until: Instant) -> Wait {
    let fd = fd.as_fd().as_raw_fd();
    let events = match interest {
        Interest::Readable => libc::POLLIN,
        Interest::Writable => libc::POLLOUT,
    };
    let left = until.saturating_duration_since(Instant::now());
    let millis =
        libc::c_int::try_from(left.as_micros().div_ceil(1_000)).unwrap_or(libc::c_int::MAX);
    let mut entry = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: `entry` is one live, exclusively borrowed `pollfd` and the count passed is 1, so the
    // call reads and writes only that struct; `fd` is borrowed from the caller (`AsFd`), so it is
    // open for the whole call.
    let result = unsafe { libc::poll(&mut entry, 1, millis) };
    // Read at once: `errno` belongs to the call above only until the next system call.
    let error = io::Error::last_os_error().kind();
    classify_poll(result, entry.revents, error)
}

/// How a `poll` of one descriptor ended: `result` is what it returned, `revents` the events it
/// reported for the descriptor and `error` the kind of `errno` right after it (read only when
/// `result` is negative).
fn classify_poll(result: libc::c_int, revents: libc::c_short, error: io::ErrorKind) -> Wait {
    match result {
        0 => Wait::TimedOut,
        n if n > 0 => {
            if revents & libc::POLLNVAL != 0 {
                Wait::Failed
            } else {
                Wait::Ready
            }
        }
        _ if error == io::ErrorKind::Interrupted => Wait::Interrupted,
        _ => Wait::Failed,
    }
}

/// Reads at most `buffer.len()` bytes from `fd`: the count, `0` at the end of the input, or the
/// system's error (`Interrupted` after a signal, `WouldBlock` on a descriptor that reads without
/// waiting and has nothing yet).
pub(crate) fn read_some(fd: impl AsFd, buffer: &mut [u8]) -> io::Result<usize> {
    let fd = fd.as_fd().as_raw_fd();
    // SAFETY: `buffer` is valid for `buffer.len()` writable bytes, which is the count passed, and
    // `read` writes at most that many; `fd` is borrowed from the caller (`AsFd`), so it is open for
    // the whole call.
    let count = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    usize::try_from(count).map_err(|_| io::Error::last_os_error())
}

/// Writes at most `bytes.len()` bytes to `fd`: the count taken, or the system's error
/// (`Interrupted` after a signal, `WouldBlock` on a descriptor that writes without waiting and
/// has no room).
pub(crate) fn write_some(fd: impl AsFd, bytes: &[u8]) -> io::Result<usize> {
    let fd = fd.as_fd().as_raw_fd();
    // SAFETY: `bytes` is valid for `bytes.len()` readable bytes, which is the count passed, and
    // `write` reads at most that many; `fd` is borrowed from the caller (`AsFd`), so it is open for
    // the whole call.
    let count = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
    usize::try_from(count).map_err(|_| io::Error::last_os_error())
}

/// Throws away the input still queued on `fd`, but only when it is a terminal: on a pipe or a
/// socket this does nothing. Returns whether anything was flushed.
pub(crate) fn discard_pending_input(fd: impl AsFd) -> bool {
    let fd = fd.as_fd().as_raw_fd();
    // SAFETY: `isatty` takes no pointer and only asks the descriptor what it is; `fd` is borrowed
    // from the caller (`AsFd`), so it is open for the whole call.
    let is_terminal = unsafe { libc::isatty(fd) } == 1;
    if !is_terminal {
        return false;
    }
    // SAFETY: `tcflush` takes no pointer; it discards the input queued on `fd`, which is still
    // borrowed and which `isatty` just said is a terminal (on anything else it would fail and
    // change nothing).
    let flushed = unsafe { libc::tcflush(fd, libc::TCIFLUSH) };
    flushed == 0
}

#[cfg(test)]
mod controlling_tests;
#[cfg(test)]
mod tests;
