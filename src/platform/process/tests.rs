//! Unix tests of the owned-process façade. Victims are real `sleep` and `sh` processes; nothing
//! here signals a PID that the test did not start itself.
use super::*;
use crate::testkit::{PATIENCE, TempDir, is_running, wait_for, wait_until};
use std::os::unix::process::{CommandExt, ExitStatusExt};

/// The environment variable that turns `owned_parent_fixture` into the parent process.
const PARENT_FIXTURE: &str = "INFERENCE_BRAIN_OWNED_PARENT_MARKER";

pub(super) fn sleeper() -> Command {
    let mut command = Command::new("sleep");
    command.arg("60");
    command
}

/// The fields of `/proc/<pid>/stat` after the command name: state, ppid, pgrp, ...
fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    Some(
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    )
}

fn group_of(pid: u32) -> Option<u32> {
    stat_fields(pid)?.get(2)?.parse().ok()
}

/// A plain group leader the test spawned itself: it stands in for a PID read from a status
/// document. It is killed and reaped when the test ends.
struct Leader(Child);

impl Leader {
    fn spawn(mut command: Command) -> Self {
        Self(command.process_group(0).spawn().unwrap())
    }

    fn pid(&self) -> Pid {
        Pid::from(self.0.id())
    }
}

impl Drop for Leader {
    fn drop(&mut self) {
        kill_and_reap(&mut self.0);
    }
}

#[test]
fn kill_and_reap_leaves_no_zombie() {
    let mut child = sleeper().spawn().unwrap();
    let pid = child.id();
    assert!(is_running(pid));

    kill_and_reap(&mut child);

    // Reaped, not merely dead: a zombie would still have a `/proc` entry.
    assert!(
        stat_fields(pid).is_none(),
        "the killed child is still listed: {:?}",
        stat_fields(pid)
    );
}

#[test]
fn kill_and_reap_of_a_child_that_already_exited_is_harmless() {
    let mut child = Command::new("true").spawn().unwrap();
    wait_until("the child to exit", PATIENCE, || {
        // Observe without reaping, so the exit is still there for `kill_and_reap` to collect.
        stat_fields(child.id()).is_some_and(|fields| fields[0] == "Z")
    });

    kill_and_reap(&mut child);

    assert!(stat_fields(child.id()).is_none());
}

fn read_pid(path: &std::path::Path) -> u32 {
    wait_for("a process to report its pid", PATIENCE, || {
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    })
}

#[test]
fn spawn_owned_puts_the_child_in_its_own_group() {
    let mut child = spawn_owned(&mut sleeper()).unwrap();
    assert_eq!(group_of(child.id().get()), Some(child.id().get()));
    child.kill_and_reap();
}

#[test]
fn an_owned_process_reports_the_identity_it_was_spawned_with() {
    let mut child = spawn_owned(&mut sleeper()).unwrap();

    let identity = child.identity();

    assert_eq!(identity.pid, child.id());
    assert!(identity.birth.is_some());
    assert_eq!(identity_of(child.id()), Some(identity));
    child.kill_and_reap();
}

#[test]
fn signal_kills_the_whole_group() {
    let dir = TempDir::new("owned-group");
    let marker = dir.join("grandchild.pid");
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("sleep 60 & echo $! > {}; wait", marker.display()));
    let mut child = spawn_owned(&mut command).unwrap();
    let grandchild = read_pid(&marker);
    assert_eq!(group_of(grandchild), Some(child.id().get()));

    child.signal(Signal::Kill).unwrap();
    child.wait().unwrap();

    wait_until("the grandchild to die with its group", PATIENCE, || {
        !is_running(grandchild)
    });
}

/// The parent process of `owned_child_dies_when_its_parent_exits`: it spawns an owned `sleep`,
/// reports its pid and ends, which must take the `sleep` with it. A plain run of the test
/// binary does nothing here.
#[test]
fn owned_parent_fixture() {
    let Some(marker) = std::env::var_os(PARENT_FIXTURE) else {
        return;
    };
    let child = spawn_owned(&mut sleeper()).unwrap();
    std::fs::write(marker, child.id().to_string()).unwrap();
}

/// Signals the leftover of a failed `owned_child_dies_when_its_parent_exits`, so a failure does
/// not leave a minute-long `sleep` behind. Identity-checked like every signal on a stored PID.
struct KillOnDrop(Option<ProcessIdentity>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(identity) = self.0 {
            let _ = signal_group_if_same(identity, Signal::Kill); // best effort: test cleanup
        }
    }
}

#[test]
fn owned_child_dies_when_its_parent_exits() {
    let dir = TempDir::new("owned-parent");
    let marker = dir.join("child.pid");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "platform::process::tests::owned_parent_fixture",
            "--test-threads=1",
        ])
        .env(PARENT_FIXTURE, &marker)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "the fixture parent failed: {status:?}");
    let child = read_pid(&marker);
    let _cleanup = KillOnDrop(identity_of(Pid::from(child)));

    wait_until("the owned child to die with its parent", PATIENCE, || {
        !is_running(child)
    });
}

/// The desktop app starts its daemon from a short-lived job thread. `PR_SET_PDEATHSIG` follows
/// the creating thread, so the child must not be forked on that thread.
#[test]
fn owned_child_outlives_the_thread_that_spawned_it() {
    let mut child = std::thread::spawn(|| spawn_owned(&mut sleeper()).unwrap())
        .join()
        .unwrap();

    // negative assertion: bounded observation window
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the child died with the thread that spawned it"
    );
    child.kill_and_reap();
}

/// The environment variable that turns `kill_parent_fixture` into the parent process.
const KILL_PARENT_FIXTURE: &str = "INFERENCE_BRAIN_KILL_PARENT_MARKER";

/// A child that ignores SIGTERM (the disposition survives `exec`), so only SIGKILL ends it, and
/// says so in `ready` once it does: a signal that arrives earlier would find it unprepared.
fn term_ignorer(ready: &std::path::Path) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!(
        "trap '' TERM; echo ready > {}; exec sleep 60",
        ready.display()
    ));
    command
}

/// Not a test of its own: the parent process of
/// `a_child_armed_with_kill_dies_with_its_parent_even_when_it_ignores_term`. Run by itself, it
/// starts the child through `spawn_child` armed with `Signal::Kill`, waits until the child ignores
/// SIGTERM, and exits.
#[test]
fn kill_parent_fixture() {
    let Some(marker) = std::env::var_os(KILL_PARENT_FIXTURE) else {
        return;
    };
    let marker = std::path::PathBuf::from(marker);
    let ready = marker.with_extension("ready");
    let mut command = term_ignorer(&ready);
    die_with_owner(&mut command, Signal::Kill);
    command.process_group(0);
    // The fixture exits without waiting: the child dying with its parent is what is observed.
    #[allow(clippy::zombie_processes)]
    let child = spawn_child(&mut command).unwrap();
    wait_until("the child to ignore SIGTERM", PATIENCE, || ready.exists());
    std::fs::write(marker, child.id().to_string()).unwrap();
}

#[test]
fn a_child_armed_with_kill_dies_with_its_parent_even_when_it_ignores_term() {
    let dir = TempDir::new("kill-parent");
    let marker = dir.join("child.pid");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "platform::process::tests::kill_parent_fixture",
            "--test-threads=1",
        ])
        .env(KILL_PARENT_FIXTURE, &marker)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "the fixture parent failed: {status:?}");
    let child = read_pid(&marker);
    let _cleanup = KillOnDrop(identity_of(Pid::from(child)));

    wait_until("the child to die with its parent", PATIENCE, || {
        !is_running(child)
    });
}

/// The backend launcher forks through `spawn_child` from whatever thread runs it; the death
/// signal follows the thread that forks, so the fork must not happen on the caller's thread.
#[test]
fn a_child_forked_with_spawn_child_outlives_the_thread_that_called() {
    let mut child = std::thread::spawn(|| {
        let mut command = sleeper();
        die_with_owner(&mut command, Signal::Kill);
        spawn_child(&mut command).unwrap()
    })
    .join()
    .unwrap();

    // negative assertion: bounded observation window
    std::thread::sleep(std::time::Duration::from_millis(300));
    let alive = child.try_wait().unwrap().is_none();
    kill_and_reap(&mut child);
    assert!(
        alive,
        "the child died with the thread that called spawn_child"
    );
}

/// Every child is forked on one thread, and the death signal of all of them follows that
/// thread. A panic that ended it would signal every child at once and fail every later spawn.
#[test]
fn a_panicking_spawn_job_leaves_the_fork_thread_serving() {
    let (seen, forked_on) = std::sync::mpsc::channel();
    let panicking = seen.clone();
    // `resume_unwind` unwinds without the panic hook, so the test output stays quiet.
    let error = imp::run_on_fork_thread(move || -> io::Result<Child> {
        panicking.send(std::thread::current().id()).unwrap();
        std::panic::resume_unwind(Box::new(String::from("injected")))
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other, "{error}");
    assert!(
        error.to_string().contains("spawn job panicked: injected"),
        "{error}"
    );

    let mut child = imp::run_on_fork_thread(move || {
        seen.send(std::thread::current().id()).unwrap();
        Command::new("true").spawn()
    })
    .expect("the fork thread stopped serving after a panic");
    assert!(child.wait().unwrap().success());
    assert_eq!(
        forked_on.recv().unwrap(),
        forked_on.recv().unwrap(),
        "the job after the panic ran on another thread"
    );
    let mut command = Command::new("true");
    spawn_child(&mut command).unwrap().wait().unwrap();
}

#[cfg(feature = "tray")]
#[test]
fn a_detached_child_leads_its_own_session_and_is_reaped_when_it_ends() {
    let dir = TempDir::new("detached");
    let marker = dir.join("child.pid");
    let release = dir.join("release");
    // The child lives until the test releases it, so a slow test thread cannot outlast it. The
    // loop also ends when the directory is removed, and after `PATIENCE` whatever happened to
    // the test (a killed test process leaves the directory behind).
    let polls = PATIENCE.as_millis() / 50;
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!(
        "echo $$ > {marker}; n=0; \
         while [ -e {marker} ] && [ ! -e {release} ] && [ $n -lt {polls} ]; \
         do sleep 0.05; n=$((n+1)); done",
        marker = marker.display(),
        release = release.display(),
    ));

    spawn_detached(&mut command).unwrap();

    let child = read_pid(&marker);
    // The fields after the command name: state, ppid, pgrp, session.
    let session = stat_fields(child).expect("the child is running")[3].clone();
    assert_eq!(
        session,
        child.to_string(),
        "the child leads its own session"
    );
    assert_eq!(
        std::fs::read_link(format!("/proc/{child}/fd/0")).unwrap(),
        std::path::Path::new("/dev/null"),
        "the child has no terminal"
    );
    std::fs::write(&release, "").unwrap();
    wait_until("the detached child to end and be reaped", PATIENCE, || {
        stat_fields(child).is_none()
    });
}

#[test]
fn kill_and_reap_ends_the_group_and_collects_the_leader() {
    let mut child = spawn_owned(&mut sleeper()).unwrap();
    let pid = child.id();

    child.kill_and_reap();

    let status = child.try_wait().unwrap().expect("the leader was collected");
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
}

#[test]
fn identity_of_reports_a_birth_time_for_a_live_pid() {
    let me = identity_of(Pid::from(std::process::id())).expect("this process is alive");
    assert_eq!(me.pid, Pid::from(std::process::id()));
    assert!(me.birth.is_some());
    assert_eq!(
        identity_of(me.pid),
        Some(me),
        "a birth time does not change"
    );
    assert_eq!(
        identity_of(Pid::from(i32::MAX as u32)),
        None,
        "no such process"
    );
}

#[test]
fn signal_group_if_same_refuses_a_recycled_pid() {
    let victim = Leader::spawn(sleeper());
    let real = identity_of(victim.pid()).unwrap();

    // The PID now belongs to a process that started at another time.
    let recycled = ProcessIdentity {
        pid: real.pid,
        birth: real.birth.map(|birth| birth + 1),
    };
    assert_eq!(
        signal_group_if_same(recycled, Signal::Kill).unwrap(),
        SignalOutcome::IdentityChanged
    );
    // An identity that never had a birth time cannot be proven either.
    let unproven = ProcessIdentity {
        pid: real.pid,
        birth: None,
    };
    assert_eq!(
        signal_group_if_same(unproven, Signal::Kill).unwrap(),
        SignalOutcome::Unverified
    );
    assert!(is_running(victim.pid().get()), "the victim was signalled");
}

#[test]
fn signal_group_if_same_kills_a_matching_group() {
    let mut victim = Leader::spawn(sleeper());
    let identity = identity_of(victim.pid()).unwrap();

    assert_eq!(
        signal_group_if_same(identity, Signal::Kill).unwrap(),
        SignalOutcome::Sent
    );

    let status = wait_for("the group leader to die", PATIENCE, || {
        victim.0.try_wait().unwrap()
    });
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[test]
fn signal_group_if_same_reports_gone_for_a_dead_pid() {
    let mut child = Leader::spawn(Command::new("true"));
    let identity = identity_of(child.pid()).unwrap();
    child.0.wait().unwrap();

    assert_eq!(
        signal_group_if_same(identity, Signal::Kill).unwrap(),
        SignalOutcome::Gone
    );
}

/// A model server's group can outlive its leader (the leader dies with the daemon, a worker
/// does not). The leader's PID is then free in `/proc` but still reserved as a group id, so the
/// recorded group is still the only thing that PID can name.
#[test]
fn signal_group_if_same_kills_a_group_whose_leader_is_gone() {
    let dir = TempDir::new("owned-orphan");
    let marker = dir.join("member.pid");
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("sleep 60 & echo $! > {}", marker.display()));
    let mut leader = Leader::spawn(command);
    let member = read_pid(&marker);
    let identity = identity_of(leader.pid()).unwrap();
    leader.0.wait().unwrap();
    assert_eq!(group_of(member), Some(identity.pid.get()));
    assert!(identity_of(identity.pid).is_none(), "the leader is gone");

    assert_eq!(
        signal_group_if_same(identity, Signal::Kill).unwrap(),
        SignalOutcome::Sent
    );

    wait_until("the orphaned member to die", PATIENCE, || {
        !is_running(member)
    });
}

/// The same orphaned group as above, but the identity was recorded without a birth time: with
/// nothing to compare, the group is not signalled just because its leader is missing.
#[test]
fn signal_group_if_same_refuses_a_group_recorded_without_a_birth_time() {
    let dir = TempDir::new("owned-unproven");
    let marker = dir.join("member.pid");
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("sleep 60 & echo $! > {}", marker.display()));
    let mut leader = Leader::spawn(command);
    let member = read_pid(&marker);
    let proven = identity_of(leader.pid()).unwrap();
    leader.0.wait().unwrap();
    assert!(identity_of(proven.pid).is_none(), "the leader is gone");

    let unproven = ProcessIdentity {
        pid: proven.pid,
        birth: None,
    };
    assert_eq!(
        signal_group_if_same(unproven, Signal::Kill).unwrap(),
        SignalOutcome::Unverified
    );

    // negative assertion: bounded observation window (SIGKILL is not instant)
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(is_running(member), "the group was signalled without proof");
    // Clean up with the identity that does carry the birth time.
    assert_eq!(
        signal_group_if_same(proven, Signal::Kill).unwrap(),
        SignalOutcome::Sent
    );
    wait_until("the orphaned member to die", PATIENCE, || {
        !is_running(member)
    });
}

#[test]
fn only_a_recorded_birth_time_that_still_matches_lets_a_signal_through() {
    use Birth::{At, NoSuchProcess, Unreadable};
    // No recorded birth time: nothing can be compared, whatever the platform says.
    for now in [At(5), NoSuchProcess, Unreadable] {
        assert_eq!(verdict(None, now), Verdict::Unverified);
    }
    // A birth time the platform cannot read is not "no such process".
    assert_eq!(verdict(Some(5), Unreadable), Verdict::Unverified);
    assert_eq!(verdict(Some(5), At(6)), Verdict::IdentityChanged);
    assert_eq!(verdict(Some(5), At(5)), Verdict::Signal);
    assert_eq!(verdict(Some(5), NoSuchProcess), Verdict::Signal);
}

#[test]
fn read_birth_tells_a_missing_process_from_a_live_one() {
    assert!(matches!(
        imp::read_birth(Pid::from(std::process::id())),
        Birth::At(_)
    ));
    assert_eq!(
        imp::read_birth(Pid::from(i32::MAX as u32)),
        Birth::NoSuchProcess
    );
}

/// A command that `spawn_owned` took is spent: starting it again would create an unowned
/// process, so it must fail instead.
#[test]
fn spawn_owned_leaves_a_command_that_cannot_be_started_again() {
    let mut command = sleeper();
    let mut child = spawn_owned(&mut command).unwrap();

    let error = command.spawn().unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    child.kill_and_reap();
}

#[test]
fn group_ids_that_name_everything_or_ourselves_are_refused() {
    use super::unix::group_id;
    for refused in [0, 1, u32::MAX] {
        let error = group_id(Pid::from(refused)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{refused}");
    }
    assert_eq!(group_id(Pid::from(4242)).unwrap(), 4242);
}

#[test]
fn an_id_beyond_pid_t_is_refused_and_never_wrapped() {
    assert_eq!(Pid::from(4242).as_raw(), Some(4242));
    assert_eq!(Pid::from(i32::MAX.unsigned_abs()).as_raw(), Some(i32::MAX));
    // Wrapped, these would be negative: a process group (or every process) to `kill`.
    for refused in [i32::MAX.unsigned_abs() + 1, u32::MAX] {
        assert_eq!(Pid::from(refused).as_raw(), None, "{refused}");
    }
}
