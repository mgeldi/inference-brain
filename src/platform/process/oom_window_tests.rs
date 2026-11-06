//! The write of `oom_score_adj` meets a process in the middle of an `execve`: the kernel lists
//! the `/proc/<pid>` files of such a process as owned by root for a few microseconds, so the open
//! of the file is refused with `PermissionDenied` although nothing is wrong with the process. The
//! retry that carries a backend over that window (`retry_while_denied`) is tried here on attempts
//! the test decides; the write itself on a real child is in `oom_tests`.
use super::linux::{retry_while_denied, set_oom_score_adj_observed};
use super::{Pid, oom_score_adj};
use crate::testkit::PATIENCE;
use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(1);

fn refused() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}

#[test]
fn a_refusal_that_ends_with_the_exec_is_tried_again_and_succeeds() {
    let attempts = Cell::new(0);

    let result = retry_while_denied(PATIENCE, POLL, || {
        attempts.set(attempts.get() + 1);
        if attempts.get() < 3 {
            Err(refused())
        } else {
            Ok(())
        }
    });

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(attempts.get(), 3);
}

#[test]
fn a_write_that_succeeds_is_not_repeated() {
    let attempts = Cell::new(0);

    let result = retry_while_denied(PATIENCE, POLL, || {
        attempts.set(attempts.get() + 1);
        Ok(())
    });

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(attempts.get(), 1);
}

#[test]
fn a_refusal_that_stays_is_given_up_on_when_the_patience_is_spent() {
    let attempts = Cell::new(0);

    let result = retry_while_denied(Duration::from_millis(20), POLL, || {
        attempts.set(attempts.get() + 1);
        Err(refused())
    });

    let error = result.expect_err("a refusal that never ends is the answer");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(attempts.get() > 1, "it was tried again before it gave up");
}

#[test]
fn a_process_that_is_gone_or_any_other_refusal_is_final_at_once() {
    for kind in [
        io::ErrorKind::NotFound,
        io::ErrorKind::InvalidInput,
        io::ErrorKind::ReadOnlyFilesystem,
    ] {
        let attempts = Cell::new(0);

        let result = retry_while_denied(PATIENCE, POLL, || {
            attempts.set(attempts.get() + 1);
            Err(io::Error::from(kind))
        });

        assert_eq!(result.expect_err("final").kind(), kind);
        assert_eq!(attempts.get(), 1, "{kind:?}");
    }
}

/// The environment variable that turns [`not_dumpable_fixture`] into the process it describes.
const FIXTURE: &str = "INFERENCE_BRAIN_OOM_FIXTURE";

/// Not a test of its own: a process the kernel lists as owned by root, the way it lists one in
/// the middle of an exec, until its standard input delivers a byte. It says `ready` first.
#[test]
fn not_dumpable_fixture() {
    if std::env::var_os(FIXTURE).is_none() {
        return;
    }
    // SAFETY: `PR_SET_DUMPABLE` takes a flag and no pointer.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) }, 0);
    println!("ready");
    let mut byte = [0_u8; 1];
    let mut input = std::io::stdin();
    input.read_exact(&mut byte).unwrap();
    // SAFETY: `PR_SET_DUMPABLE` takes a flag and no pointer.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 1) }, 0);
    // Alive until the test closes the pipe.
    while input.read(&mut byte).is_ok_and(|read| read > 0) {}
}

/// Start this test binary on [`not_dumpable_fixture`] and wait until it is not dumpable.
fn start_not_dumpable_fixture() -> (std::process::Child, std::process::ChildStdin) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "platform::process::oom_window_tests::not_dumpable_fixture",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(FIXTURE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let release = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.trim_end().ends_with("ready") {
        line.clear();
        assert!(lines.read_line(&mut line).unwrap() > 0, "the fixture ended");
    }
    // Kept open until the child ends: its output must not hit a closed pipe.
    std::mem::forget(lines);
    (child, release)
}

#[test]
fn a_process_that_is_refused_for_a_while_gets_its_value_when_the_refusal_ends() {
    let (mut child, mut release) = start_not_dumpable_fixture();
    let pid = Pid::from(child.id());
    let direct = std::fs::write(format!("/proc/{pid}/oom_score_adj"), "500");
    assert_eq!(
        direct.expect_err("the fixture is refused").kind(),
        io::ErrorKind::PermissionDenied,
        "the fixture is not what it claims to be"
    );
    // The refusal ends when the write has been refused once: not before, and not by a clock.
    let (refusals, refused) = std::sync::mpsc::channel();
    let lifting = std::thread::spawn(move || {
        refused
            .recv_timeout(PATIENCE)
            .expect("the write was refused");
        release.write_all(b"x").unwrap();
        release
    });

    let result = set_oom_score_adj_observed(pid, 500, PATIENCE, |_| {
        // best effort: the lifting thread needs one refusal, and the later ones find it gone
        let _ = refusals.send(());
    });

    let release = lifting.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(oom_score_adj(pid).unwrap(), 500);
    drop(release);
    child.kill().unwrap();
    child.wait().unwrap();
}
