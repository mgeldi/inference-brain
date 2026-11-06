//! A pseudo-terminal for tests that need a real terminal descriptor. Unix only.
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};

/// A pseudo-terminal in raw mode, as `(master, slave)`: what the master writes is at once input
/// on the slave, with no line buffering or echo in the way. On Linux `isatty` is true for both
/// ends; the raw mode is set on the slave only, so a test hands the slave to the code under
/// test and drives it through the master.
pub(crate) fn raw_pty() -> (File, File) {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: the two out-pointers refer to live `c_int`s; the null ones ask for no name, termios
    // or window size, which the call allows.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(opened, 0, "openpty: {}", std::io::Error::last_os_error());
    // SAFETY: `openpty` succeeded (asserted above) and returned a fresh descriptor that nothing
    // else owns; the `File` closes it.
    let master = unsafe { File::from_raw_fd(master) };
    // SAFETY: as for `master`, a second fresh descriptor, distinct from the first.
    let slave = unsafe { File::from_raw_fd(slave) };
    // SAFETY: `termios` is a C struct of integers and an array, valid when all zero; the next
    // calls overwrite it.
    let mut settings: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `slave` owns an open terminal descriptor and `settings` is a live, exclusively
    // borrowed `termios`.
    let read = unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut settings) };
    assert_eq!(read, 0);
    // SAFETY: `settings` is a live, exclusively borrowed `termios` that `tcgetattr` filled.
    unsafe { libc::cfmakeraw(&mut settings) };
    // SAFETY: `slave` owns an open terminal descriptor and `settings` is a live `termios` that
    // the call only reads.
    let written = unsafe { libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &settings) };
    assert_eq!(written, 0);
    (master, slave)
}
