//! The process's own standard output and error: lines that cannot panic, and the release of
//! standard error.
//!
//! `eprintln!` and `println!` panic when the stream is gone. A daemon whose standard error is a
//! pipe that its owner read (the app that started it) meets that the day the owner dies: the
//! next line it says is an `EPIPE`, and the panic ends the very stop that the owner's death asked
//! for, before the model servers are stopped and the socket is removed. [`error_line!`] and
//! [`out_line!`] write the same lines and drop the failure, because a line nobody can read has
//! nobody to tell; the daemon's code uses them everywhere it says something.
//!
//! [`release_stderr`] ends the dependence at its root: a daemon started with `--release-stderr`
//! points its own standard error at the null device once it serves, so that the pipe the owner
//! read to learn why a start failed is given up, the owner's reader ends, and nothing the daemon
//! does later waits for an owner that may have stopped reading. Unix replaces descriptor 2
//! (`dup2`), which closes the pipe there and then. Windows replaces the process's standard-error
//! handle and leaves the handle that *was* standard error open, made non-inheritable: a thread can
//! be inside a write on it at the moment of the swap, and the C runtime's descriptor 2 holds it
//! from the start, so closing it could hand a holder's next write to a handle number the system
//! gave to another object. It closes with the process. Children started after the release inherit
//! the null device on both, and never the pipe.
//!
//! Start at [`error_line!`] for the lines and at [`release_stderr`] for the release.

use std::fmt;
use std::io::{self, Write};

/// Writes `args` and a line break to `sink`, and drops a failure: the line is a note for someone
/// who may be gone.
fn write_line(sink: &mut dyn Write, args: fmt::Arguments<'_>) {
    // a stream that nobody reads any more (a closed pipe, a full disk) has nobody to tell, and a
    // panic here would end the work the line is about
    let _ = writeln!(sink, "{args}"); // best effort: the line is a note for whoever may still read
}

/// One line on standard error, never a panic. Use through [`error_line!`].
pub(crate) fn write_error_line(args: fmt::Arguments<'_>) {
    write_line(&mut io::stderr().lock(), args);
}

/// One line on standard output, never a panic. Use through [`out_line!`].
pub(crate) fn write_out_line(args: fmt::Arguments<'_>) {
    write_line(&mut io::stdout().lock(), args);
}

/// `eprintln!` that cannot panic.
macro_rules! error_line {
    ($($arg:tt)*) => {
        $crate::platform::stdio::write_error_line(format_args!($($arg)*))
    };
}
pub(crate) use error_line;

/// `println!` that cannot panic.
macro_rules! out_line {
    ($($arg:tt)*) => {
        $crate::platform::stdio::write_out_line(format_args!($($arg)*))
    };
}
pub(crate) use out_line;

/// Points this process's standard error at the null device, closing whatever it was (a pipe an
/// owner read). From here on a line on standard error is dropped, and a child started later
/// inherits the null device.
///
/// # Errors
///
/// The null device cannot be opened or installed; standard error is then left as it was.
#[cfg(unix)]
pub(crate) fn release_stderr() -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let null = std::fs::OpenOptions::new().write(true).open("/dev/null")?;
    // SAFETY: `null` is an open descriptor that lives to the end of this function, and
    // `STDERR_FILENO` is a descriptor number every process has; `dup2` closes the old descriptor 2
    // and makes it a copy of `null` in one step, so no other thread sees it unopened.
    let duplicated = unsafe { libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO) };
    if duplicated < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Points this process's standard error at the null device: a stream that asks for standard error
/// anew, and every child started later, writes to the null device from here on. The handle that
/// *was* standard error is not closed (a writer may hold it, see the module header); it is made
/// non-inheritable, so that a child the daemon starts later does not carry the pipe along and keep
/// its owner's reader from ending. The pipe closes when the process exits.
///
/// # Errors
///
/// The null device cannot be opened or installed; standard error is then left as it was.
#[cfg(windows)]
pub(crate) fn release_stderr() -> io::Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle};
    let null = std::fs::OpenOptions::new()
        .write(true)
        .open("NUL")?
        .into_raw_handle();
    // SAFETY: `GetStdHandle` takes no pointers; it only reads the process's standard handle.
    let was = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    // why: `was` is left open. Whoever holds it (a write under way on another thread, the C
    // runtime's descriptor 2) writes on to the pipe its reader is about to leave, which the line
    // writers drop; a `CloseHandle` here would free the number for the system to give to another
    // object, and that holder's next write would land in it. Its inherit flag goes first, before
    // the swap, so that a child another thread spawns in between does not carry the pipe along.
    if !was.is_null() && was != INVALID_HANDLE_VALUE {
        // SAFETY: `was` is a handle of this process, and the call only clears its inherit flag.
        // best effort: a flag that stays set only lets a later child carry the pipe along
        let _ = unsafe { SetHandleInformation(was, HANDLE_FLAG_INHERIT, 0) };
    }
    // SAFETY: `null` is an open handle that this function owns; `SetStdHandle` makes it the
    // process's standard error and the process keeps it from here on.
    if unsafe { SetStdHandle(STD_ERROR_HANDLE, null) } == 0 {
        let error = io::Error::last_os_error();
        // SAFETY: `null` is open, nothing else refers to it, and it is closed once, here.
        unsafe { CloseHandle(null) };
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sink that fails as a closed pipe does.
    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }

    #[test]
    fn a_line_to_a_stream_that_is_gone_is_dropped_and_not_a_panic() {
        write_line(
            &mut Broken,
            format_args!("[inference-brain] stopping {}", 3),
        );
    }

    #[test]
    fn a_line_to_a_working_stream_is_the_text_and_a_line_break() {
        let mut sink = Vec::new();
        write_line(&mut sink, format_args!("{} and {}", "one", 2));
        assert_eq!(sink, b"one and 2\n");
    }
}

/// The release replaces a descriptor of the process that calls it, so it is proved on a child
/// process: this test binary runs itself with `CHILD`, and the child does the release.
#[cfg(all(test, unix))]
mod release_tests {
    use super::*;
    use std::io::Read;
    use std::process::{Command, Stdio};

    /// Set in the environment of the child run.
    const CHILD: &str = "IB_TEST_RELEASE_STDERR_CHILD";

    /// In the plain run this is nothing; as the child it says a line, releases standard error,
    /// says another (dropped), and then waits for the parent to close its standard input.
    #[test]
    fn child_body() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        error_line!("said before the release");
        release_stderr().unwrap();
        error_line!("said after the release");
        let mut rest = Vec::new();
        io::stdin().read_to_end(&mut rest).unwrap();
    }

    #[test]
    fn after_the_release_the_pipe_that_was_standard_error_reaches_its_end_while_the_process_lives()
    {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::stdio::release_tests::child_body",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = String::new();
        // ends only when the child's descriptor 2 no longer is the pipe: the child is blocked on
        // its standard input, which this test still holds
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "the child lives on after the release"
        );
        drop(child.stdin.take());
        let status = child.wait().unwrap();

        assert!(said.contains("said before the release"), "{said}");
        assert!(!said.contains("said after the release"), "{said}");
        assert!(status.success(), "{status:?}");
    }
}

/// The release replaces a handle of the process that calls it, so it is proved on a child process:
/// this test binary runs itself with `CHILD`, and the child does the release and says on its
/// standard output what became of the handle that was standard error.
#[cfg(all(test, windows))]
mod windows_release_tests {
    use super::*;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};

    /// Set in the environment of the child run.
    const CHILD: &str = "IB_TEST_RELEASE_STDERR_WINDOWS_CHILD";

    /// In the plain run this is nothing; as the child it takes the handle that is standard error,
    /// says a line, releases standard error, says another, and then asks the system about the old
    /// handle: whether it is still a handle of the process, and whether a child would inherit it.
    #[test]
    fn child_body() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        // SAFETY: `GetStdHandle` takes no pointers; it only reads this process's standard handle.
        let old = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        error_line!("said before the release");
        release_stderr().unwrap();
        error_line!("said after the release");
        let mut flags = 0_u32;
        // SAFETY: `GetHandleInformation` writes the flags to `flags`, which lives to the end of
        // the call, and fails (answers 0) for a value that is no handle of this process.
        let open = unsafe { GetHandleInformation(old, &mut flags) } != 0;
        // SAFETY: as above, `GetStdHandle` only reads.
        let moved = unsafe { GetStdHandle(STD_ERROR_HANDLE) } != old;
        out_line!(
            "open={open} inheritable={} moved={moved}",
            flags & HANDLE_FLAG_INHERIT != 0
        );
    }

    /// The parent reads what the child said on both streams. The pipe holds the line said before
    /// the release and not the one after it; the old handle is still open (a writer that holds it
    /// finds it as it was, and no other object has its number) but no longer inheritable (a child
    /// of the daemon does not carry the pipe along).
    #[test]
    fn the_release_leaves_the_handle_that_was_standard_error_open_and_not_inheritable() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::stdio::windows_release_tests::child_body",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        let facts = String::from_utf8_lossy(&output.stdout);

        assert!(
            output.status.success(),
            "{:?}\n{said}\n{facts}",
            output.status
        );
        assert!(said.contains("said before the release"), "{said}");
        assert!(
            !said.contains("said after the release"),
            "{said}: standard error is the null device after the release"
        );
        assert!(
            facts.contains("open=true inheritable=false moved=true"),
            "{facts}: the handle that was standard error stays open, is no longer inheritable, \
             and is no longer the standard handle"
        );
    }
}
