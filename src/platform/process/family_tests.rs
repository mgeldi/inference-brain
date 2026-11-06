//! Linux tests of what a protected command's runner does to its process family: it adopts the
//! descendants that lose their parent, collects them, and passes the signals it receives on to
//! each of them. These change process-wide state (the child subreaper flag, signal dispositions,
//! the set of children), so each one runs in a process of its own: the test starts the binary
//! again on a fixture that does nothing unless its environment variable is set.
use super::forward::Delivered;
use super::linux::Walk;
use super::tests::sleeper;
use super::*;
use crate::testkit::{PATIENCE, is_running, leader_with_worker, wait_for, wait_until};
use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;

/// The environment variable that turns a fixture below into the process it describes: it holds
/// the fixture's name, and every other fixture and test ignores it.
const FIXTURE: &str = "INFERENCE_BRAIN_FAMILY_FIXTURE";

/// Whether this process was started to be the fixture `name`.
fn is_fixture(name: &str) -> bool {
    std::env::var(FIXTURE).is_ok_and(|selected| selected == name)
}

/// Start this test binary on the fixture `name` and require it to end well.
fn run_fixture(name: &str) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("platform::process::family_tests::{name}"),
            "--test-threads=1",
        ])
        .env(FIXTURE, name)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "the fixture {name} failed: {:?}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
    );
    // A name that stopped matching would run no test at all, and end well.
    assert!(
        stdout.contains("1 passed"),
        "the fixture {name} did not run:\n{stdout}"
    );
}

/// Not a test of its own: the process `reap_any_child` collects the children of. Collecting is
/// not selective, so it cannot run beside other tests that wait for their own children.
#[test]
fn reap_fixture() {
    if !is_fixture("reap_fixture") {
        return;
    }
    assert_eq!(reap_any_child().unwrap(), Reaped::NoChildren);
    // Never waited for here: `reap_any_child` collects it.
    #[allow(clippy::zombie_processes)]
    let child = Command::new("true").spawn().unwrap();
    wait_for(
        "the child to be collected",
        PATIENCE,
        || match reap_any_child().unwrap() {
            Reaped::One => Some(()),
            Reaped::NoneYet => None,
            Reaped::NoChildren => panic!("the child vanished without being collected"),
        },
    );
    drop(child);
    assert_eq!(reap_any_child().unwrap(), Reaped::NoChildren);
}

#[test]
fn reap_any_child_collects_children_until_none_are_left() {
    run_fixture("reap_fixture");
}

/// The parent PID in `/proc/<pid>/stat`.
fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// Not a test of its own: a subreaper whose child leaves an orphan behind.
#[test]
fn subreaper_fixture() {
    if !is_fixture("subreaper_fixture") {
        return;
    }
    let _subreaper = Subreaper::install().unwrap();
    // The shell exits at once and leaves its background `sleep` behind.
    let mut shell = Command::new("sh")
        .args(["-c", "sleep 60 & echo $!"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(shell.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let orphan: u32 = line.trim().parse().unwrap();
    shell.wait().unwrap();
    // Adopted by this process, not handed to `init`.
    wait_until("the orphan to be adopted", PATIENCE, || {
        parent_of(orphan) == Some(std::process::id())
    });

    kill_descendants(Pid::from(std::process::id()));

    wait_until("the orphan to be collected", PATIENCE, || {
        loop {
            match reap_any_child().unwrap() {
                Reaped::One => {}
                Reaped::NoneYet => break false,
                Reaped::NoChildren => break true,
            }
        }
    });
    assert!(!alive(Pid::from(orphan)));
}

#[test]
fn a_subreaper_adopts_an_orphan_and_kill_descendants_ends_it() {
    run_fixture("subreaper_fixture");
}

/// The handler `signal` has now: `SIG_DFL` (0) until somebody installs one.
fn disposition(signal: libc::c_int) -> libc::sighandler_t {
    // SAFETY: all-zero is a valid `sigaction`; with a null new action the call only reads the
    // current disposition into it.
    let mut current: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: `current` is a live, exclusively borrowed `sigaction`; the new action is null, so
    // the call changes nothing and only reads the disposition into it.
    unsafe { libc::sigaction(signal, std::ptr::null(), &mut current) };
    current.sa_sigaction
}

/// Not a test of its own: a runner that receives `SIGTERM` while it has a descendant.
#[test]
fn runner_fixture() {
    if !is_fixture("runner_fixture") {
        return;
    }
    let signals = RunnerSignals::install().unwrap();
    assert_ne!(disposition(libc::SIGTERM), libc::SIG_DFL);
    let mut forwarder = SignalForwarder::default();
    let mut child = sleeper().spawn().unwrap();

    // Sent by a process and not by the kernel, so it is forwarded; without the handler it would
    // end this fixture.
    signal_pid(
        Pid::from(std::process::id()),
        Scope::Process,
        Signal::Terminate,
    )
    .unwrap();

    let status = wait_for("the descendant to receive the signal", PATIENCE, || {
        forwarder.forward();
        child.try_wait().unwrap()
    });
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    drop(signals);
    assert_eq!(disposition(libc::SIGTERM), libc::SIG_DFL);
}

#[test]
fn a_runner_forwards_a_received_signal_to_its_descendants_and_restores_the_dispositions() {
    run_fixture("runner_fixture");
}

#[test]
fn a_walk_from_a_parent_seen_with_another_birth_time_signals_nobody() {
    // The leader is `sleep` after its `exec`, and the worker is its child.
    let (mut leader, worker) = leader_with_worker();
    let parent = Pid::from(leader.id());
    let birth = super::birth(parent).unwrap();
    let mut delivered = Delivered::new();

    // The PID was recycled since the birth time was recorded: whatever it is now is not walked.
    Walk {
        signal: libc::SIGKILL,
        delivered: &mut delivered,
        spared_group: None,
    }
    .descendants_of(parent, Some(birth + 1));

    // negative assertion: bounded observation window (signal delivery is not instant)
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(is_running(worker), "a recycled parent had its child killed");
    assert!(delivered.is_empty());

    // The same walk with the birth time it was seen with does reach the child.
    Walk {
        signal: libc::SIGKILL,
        delivered: &mut delivered,
        spared_group: None,
    }
    .descendants_of(parent, Some(birth));

    wait_until("the child of the true parent to die", PATIENCE, || {
        !is_running(worker)
    });
    kill_and_reap(&mut leader);
}
