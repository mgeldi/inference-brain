#![allow(clippy::unwrap_used, clippy::expect_used)]
// a failed unwrap is the test failing

// Native CLI behavior is qualified without mutating the host PPD. Guarded
// lifetimes use injected providers; deployment performs explicit live checks.
#![cfg(not(feature = "host-performance"))]

use std::process::Command;

mod common;

use common::tempdir::TempDir;
#[cfg(target_os = "linux")]
use common::wait::{PATIENCE, wait_for_describing, wait_until};

/// The POSIX tools a child runs: fixed paths on Unix, names on `PATH` on Windows, where the gate
/// runs under Git Bash and provides them.
const PRINTF: &str = if cfg!(windows) {
    "printf"
} else {
    "/usr/bin/printf"
};
const SH: &str = if cfg!(windows) { "sh" } else { "/bin/sh" };

#[test]
fn performance_run_preserves_arguments_and_needs_no_catalog() {
    let directory = TempDir::new("performance-cli");
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .current_dir(directory.path())
        .args([
            "performance-run",
            "--application-id",
            "fixture",
            "--reason",
            "CLI test",
            "--",
            PRINTF,
            // The MSYS runtime on Windows splits an argument holding a literal newline; printf expands the escape.
            if cfg!(unix) { "%s\n" } else { "%s\\n" },
            "--config",
            "child config with spaces",
            "--",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"--config\nchild config with spaces\n--\n");
    // The child wrote nothing into its working directory.
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn performance_run_preserves_child_failure_status() {
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .args(["performance-run", "--", SH, "-c", "exit 37"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(37));
}

#[cfg(target_os = "linux")]
#[test]
fn performance_run_child_can_read_from_its_foreground_terminal() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
    command.args([
        "performance-run",
        "--",
        "/bin/sh",
        "-c",
        "IFS= read -r value; printf 'READ:%s\\n' \"$value\"",
    ]);
    let mut runner = PtyRunner::new(command);
    runner.send(b"fixture input with spaces\n");
    assert!(
        runner.finish().success(),
        "foreground stdin child failed: {}",
        runner.text()
    );
    assert!(runner.text().contains("READ:fixture input with spaces"));
}

#[cfg(target_os = "linux")]
struct PtyRunner {
    child: std::process::Child,
    master: std::fs::File,
    output: Vec<u8>,
}

#[cfg(target_os = "linux")]
impl PtyRunner {
    fn new(mut command: Command) -> Self {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::process::CommandExt;
        use std::process::Stdio;
        let mut master = -1;
        let mut slave = -1;
        // SAFETY: the two out-pointers refer to live `c_int`s; the null ones ask for no name,
        // termios or window size, which the call allows.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        assert_eq!(opened, 0);
        // SAFETY: `openpty` succeeded and returned a fresh descriptor that nothing else owns; the
        // `File` closes it.
        let master = unsafe { std::fs::File::from_raw_fd(master) };
        // SAFETY: as for `master`, a second fresh descriptor, distinct from the first.
        let slave = unsafe { std::fs::File::from_raw_fd(slave) };
        let terminal = slave.as_raw_fd();
        command
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: the closure runs in the forked child before exec and calls only `setsid` and
        // `ioctl`, which are async-signal-safe; `terminal` is the slave descriptor, which the
        // command keeps open across the fork, and `setsid` leaves the child a session leader
        // without a controlling terminal, so the ioctl can take this one.
        unsafe {
            command.pre_exec(move || {
                if libc::setsid() < 0 || libc::ioctl(terminal, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        // SAFETY: `master` owns an open descriptor for the whole call; `F_GETFL` reads no memory.
        let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
        assert!(flags >= 0);
        // SAFETY: `master` owns an open descriptor for the whole call; `F_SETFL` takes the flags
        // by value and changes only this descriptor's status flags.
        let set =
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) };
        assert_eq!(set, 0);
        Self {
            child,
            master,
            output: Vec::new(),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        use std::io::Write;
        self.master.write_all(bytes).unwrap();
    }

    fn read(&mut self) {
        use std::io::Read;
        let mut bytes = [0; 1024];
        match self.master.read(&mut bytes) {
            Ok(count) => self.output.extend_from_slice(&bytes[..count]),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.raw_os_error() == Some(libc::EIO) => {}
            Err(error) => panic!("PTY read: {error}"),
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    fn wait_for(&mut self, text: &str) {
        wait_for_describing(&format!("the PTY to produce {text:?}"), PATIENCE, || {
            self.read();
            if self.text().contains(text) {
                Ok(())
            } else {
                Err(self.text())
            }
        });
    }

    /// The child's exit status once it has exited; a child still running after `PATIENCE` fails
    /// the test with what the terminal showed.
    fn finish(&mut self) -> std::process::ExitStatus {
        let status = wait_for_describing("the child to exit", PATIENCE, || {
            self.read();
            self.child.try_wait().unwrap().ok_or_else(|| self.text())
        });
        self.read();
        status
    }
}

#[cfg(target_os = "linux")]
impl Drop for PtyRunner {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn performance_run_keyboard_interrupt_is_delivered_once_to_foreground_child() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
    command
        .args(["performance-run", "--"])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "terminal_signal_fixture",
            "--nocapture",
        ])
        .env("INFERENCE_BRAIN_TTY_SIGNAL_FIXTURE", "1");
    let mut runner = PtyRunner::new(command);
    runner.wait_for("TTY_READY");
    runner.send(&[3]);
    assert!(runner.finish().success(), "{}", runner.text());
    assert!(
        runner.text().contains("TTY_SIGNALS:1"),
        "keyboard interrupt was delivered twice: {}",
        runner.text()
    );
}

#[cfg(target_os = "linux")]
static TTY_SIGNALS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(target_os = "linux")]
extern "C" fn count_terminal_signal(_: libc::c_int) {
    TTY_SIGNALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "subprocess-only terminal signal fixture"]
fn terminal_signal_fixture() {
    if std::env::var_os("INFERENCE_BRAIN_TTY_SIGNAL_FIXTURE").is_none() {
        return;
    }
    // SAFETY: `count_terminal_signal` is an `extern "C"` function item that lives for the whole
    // process and does one atomic add, which is async-signal-safe; SIGINT is a valid number, and
    // the previous handler it returns is not used.
    unsafe {
        libc::signal(
            libc::SIGINT,
            count_terminal_signal as *const () as libc::sighandler_t,
        );
    }
    println!("TTY_READY");
    wait_until("the interrupt to reach the fixture", PATIENCE, || {
        TTY_SIGNALS.load(std::sync::atomic::Ordering::Relaxed) > 0
    });
    // negative assertion: bounded observation window; a second delivery would arrive within it
    std::thread::sleep(std::time::Duration::from_millis(250));
    println!(
        "TTY_SIGNALS:{}",
        TTY_SIGNALS.load(std::sync::atomic::Ordering::Relaxed)
    );
}
