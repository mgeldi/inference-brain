//! Proving that code does not wait for something that never comes: `finishes` runs it on a thread
//! of its own so that a regression fails the test instead of hanging it, and `make_fifo` makes the
//! named pipe that an open or a read of would wait on for a writer.

use super::PATIENCE;
use std::sync::mpsc;

/// Runs `work` on a thread of its own and returns what it returns. Panics, naming `what`, when it
/// has not finished within [`PATIENCE`] (or panicked): a stuck thread is left behind and ends with
/// the test process.
pub(crate) fn finishes<T: Send + 'static>(
    what: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        // best effort: the receiver only goes away when the test has already failed
        let _ = sender.send(work());
    });
    match receiver.recv_timeout(PATIENCE) {
        Ok(value) => value,
        Err(error) => panic!("{what} did not finish: {error}"),
    }
}

/// Makes a FIFO (a named pipe) at `path`, which has no writer and no reader until a test gives it
/// one. Unix only.
#[cfg(unix)]
pub(crate) fn make_fifo(path: &std::path::Path) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("a path without NUL");
    // SAFETY: `name` is a NUL-terminated string that outlives the call; `mkfifo` only reads it.
    let status = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert_eq!(status, 0, "mkfifo: {}", std::io::Error::last_os_error());
}
