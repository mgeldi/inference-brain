//! Unix implementation of the owned-process façade: each owned child leads its own process group
//! and, on Linux, receives SIGTERM when its parent thread ends. Every child of the daemon is
//! forked on the one process-lifetime thread of this module.
use super::{Birth, ExitState, ProcessError, Scope, Signal, SignalOutcome};
use crate::platform::stdio::error_line;
use crate::units::Pid;
use std::any::Any;
use std::io;
use std::os::unix::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Child, Command};
use std::sync::{Arc, OnceLock, mpsc};

/// One unit of work for the fork thread: normally `command.spawn()`.
type SpawnJob = Box<dyn FnOnce() -> io::Result<Child> + Send>;

struct SpawnRequest {
    job: SpawnJob,
    reply: mpsc::SyncSender<io::Result<Child>>,
}

/// Fork `command` as a group leader that is told to die with its owner.
pub(super) fn spawn_owned(mut command: Command) -> io::Result<Child> {
    command.process_group(0);
    die_with_owner(&mut command, Signal::Terminate);
    spawn_child(command)
}

/// Fork `command` exactly as the caller configured it.
///
/// `PR_SET_PDEATHSIG` fires when the *thread* that created the child ends, not when the process
/// does. A caller that is itself a short-lived thread (a job thread of the desktop app, a
/// request worker) would therefore take its child down the moment it returns. Every child is
/// forked on one `owned-spawner` thread that lives as long as the process, so the signal
/// arrives exactly when the process dies.
pub(super) fn spawn_child(mut command: Command) -> io::Result<Child> {
    run_on_fork_thread(move || command.spawn())
}

/// Run `job` on the fork thread and hand back its result. A job that panics is reported as an
/// error of kind `Other`; the thread survives it (see [`start_spawner`]).
///
/// A job must not call this function or [`spawn_child`] itself: the fork thread would wait for
/// its own queue and every spawn in the process would hang.
pub(super) fn run_on_fork_thread(
    job: impl FnOnce() -> io::Result<Child> + Send + 'static,
) -> io::Result<Child> {
    let (reply, answer) = mpsc::sync_channel(1);
    spawner()?
        .send(SpawnRequest {
            job: Box::new(job),
            reply,
        })
        .map_err(|_| spawner_stopped())?;
    answer.recv().map_err(|_| spawner_stopped())?
}

fn spawner_stopped() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "the owned-process spawner stopped",
    )
}

fn spawner() -> io::Result<&'static mpsc::Sender<SpawnRequest>> {
    static SPAWNER: OnceLock<Result<mpsc::Sender<SpawnRequest>, Arc<ProcessError>>> =
        OnceLock::new();
    SPAWNER
        .get_or_init(|| start_spawner().map_err(Arc::new))
        .as_ref()
        .map_err(|error| io::Error::other(Arc::clone(error)))
}

/// Start the fork thread, the one thread every child of this process is forked on.
///
/// It must never end before the process does: `PR_SET_PDEATHSIG` fires when the *parent
/// thread* exits, so the end of this thread would signal every child it ever forked at once
/// (SIGKILL to the model servers, SIGTERM to the owned children) and leave every later spawn
/// failing. A job that panics is therefore caught, reported to its requester and survived.
fn start_spawner() -> Result<mpsc::Sender<SpawnRequest>, ProcessError> {
    let (sender, requests) = mpsc::channel::<SpawnRequest>();
    // Ends with the process: the sender lives in a static, so the channel never closes.
    std::thread::Builder::new()
        .name("owned-spawner".to_string())
        .spawn(move || {
            for SpawnRequest { job, reply } in requests {
                // Sound to assert: the job is consumed by the call and what it captured is dropped
                // by the unwind; this thread keeps no other state than the receiver.
                let result = catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|payload| {
                    Err(io::Error::other(format!(
                        "spawn job panicked: {}",
                        panic_message(payload.as_ref())
                    )))
                });
                if let Err(mpsc::SendError(Ok(mut orphan))) = reply.send(result) {
                    // Nobody waits for this child any more, so it must not run on.
                    super::kill_and_reap(&mut orphan);
                }
            }
        })
        .map(|_| sender)
        .map_err(ProcessError::StartSpawner)
}

/// The text a panic carried, when it carried text (`panic!("..")` and `panic!("{x}")` do).
fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

/// Have the child receive `signal` when this process dies (Linux `PR_SET_PDEATHSIG`; other Unix
/// systems have no such mechanism and the child is simply not tied to its owner).
///
/// The signal is tied to the thread that forks the child: fork on a thread that lives as long
/// as the process, such as the one behind [`spawn_child`], or on the main thread.
pub(super) fn die_with_owner(command: &mut Command, signal: Signal) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: `getpid` takes no arguments and cannot fail.
        let owner = unsafe { libc::getpid() };
        let number = signal_number(signal);
        // SAFETY: the closure runs in the forked child before exec and calls only
        // async-signal-safe functions (`prctl`, `getppid`, `_exit`); the error it returns is read
        // from `errno` without allocating, and it captures two plain integers.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, number) != 0 {
                    return Err(io::Error::last_os_error());
                }
                // The owner may have died before the signal was armed.
                if libc::getppid() != owner {
                    libc::_exit(125);
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    // best effort: nothing is discarded, only Linux arms the parent-death signal
    let _ = (command, signal);
}

/// Start `command` in a session of its own with no standard streams, so it outlives this
/// process, and reap it from a thread that ends when the child does.
///
/// This is the only kind of unowned spawn allowed: it is for windows the user asked for
/// (a terminal, `xdg-open`) and they must not close with the app that opened them.
pub(super) fn spawn_detached(command: &mut Command) -> io::Result<()> {
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: the closure runs in the forked child before exec and calls only `setsid`, which is
    // async-signal-safe and takes no arguments; its failure (the child already leads a group)
    // leaves the child in its parent's session, which is harmless here.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    // Ends when the child exits; its exit status is not needed.
    let reaper = std::thread::Builder::new()
        .name(format!("detached-reaper-{}", child.id()))
        .spawn(move || {
            let _ = child.wait(); // best effort: the status is not needed, only the reap
        });
    if let Err(error) = reaper {
        // best effort: without the thread the child stays a zombie until this process exits
        error_line!("[inference-brain] could not start the reaper of a detached process: {error}");
    }
    Ok(())
}

/// Signal the process group the unreaped `child` leads. Its PID stays reserved until it is
/// reaped, so the group id cannot belong to anyone else.
pub(super) fn signal_owned(child: &Child, signal: Signal) -> io::Result<()> {
    killpg(Pid::from(child.id()), signal).map(|_| ())
}

/// Signal group `pgid`; the caller has already shown it is the recorded group.
pub(super) fn signal_group(pgid: Pid, signal: Signal) -> io::Result<SignalOutcome> {
    killpg(pgid, signal)
}

impl Pid {
    /// The system's own id for this process, `None` when it does not fit `libc::pid_t`: such a
    /// number names no process, and a wrapped value would name some other one (a negative
    /// `pid_t` is a process group to `kill`). Visible to `platform` only: every call that takes
    /// the system's id lives here, so this is the one conversion.
    pub(in crate::platform) fn as_raw(self) -> Option<libc::pid_t> {
        libc::pid_t::try_from(self.get()).ok()
    }
}

/// The operating system's number for `signal`.
pub(super) fn signal_number(signal: Signal) -> libc::c_int {
    match signal {
        Signal::Terminate => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    }
}

/// An id that can be signalled or probed: group 0 is our own group and id 1 is init (as a group,
/// every process). Neither is ever a recorded child, and a signal to either would hit something
/// that was not spawned for this purpose. An id beyond `pid_t` names no process.
fn signalable(pid: Pid) -> Option<libc::pid_t> {
    pid.as_raw().filter(|raw| *raw > 1)
}

/// The `kill` target for `pid`: the process itself, or its group as a negative id. `None` for an
/// id that is refused: 0 (our own group), 1 (init, or as a group every process) and anything
/// beyond `pid_t`, which would wrap to `-1` (every process the user may signal). The one place a
/// `kill` target is made, and pure, so the refusal is tested without a syscall.
pub(super) fn kill_target(pid: Pid, scope: Scope) -> Option<libc::pid_t> {
    signalable(pid).map(|raw| match scope {
        Scope::Group => -raw,
        Scope::Process => raw,
    })
}

/// The `kill` target for process `pid`, or an `InvalidInput` error for a refused id.
pub(super) fn signal_target(pid: Pid) -> io::Result<libc::pid_t> {
    kill_target(pid, Scope::Process)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a process id"))
}

/// The id of group `pgid` for `killpg`, or an `InvalidInput` error for a refused id.
pub(super) fn group_id(pgid: Pid) -> io::Result<libc::pid_t> {
    signalable(pgid)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a process group id"))
}

fn killpg(pgid: Pid, signal: Signal) -> io::Result<SignalOutcome> {
    let pgid = group_id(pgid)?;
    // SAFETY: `killpg` takes no pointers; `group_id` kept `pgid` above 1, so off our own group,
    // off init's and never a negative id.
    if unsafe { libc::killpg(pgid, signal_number(signal)) } == 0 {
        return Ok(SignalOutcome::Sent);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(SignalOutcome::Gone)
    } else {
        Err(error)
    }
}

/// Signal `pid`, or with [`Scope::Group`] the process group it leads. A process that is already
/// gone is `Ok`: the signal had nothing left to do. A refused id (0, 1, beyond `pid_t`) is an
/// `InvalidInput` error and nothing is sent.
///
/// For a process this process spawned and still holds (an unreaped `Child` keeps its PID
/// reserved) and for the groups those lead. A PID read from a status document, a file or a
/// socket is never signalled this way: [`super::signal_group_if_same`] checks its identity first.
pub(crate) fn signal_pid(pid: Pid, scope: Scope, signal: Signal) -> io::Result<()> {
    if scope == Scope::Group {
        return killpg(pid, signal).map(|_| ());
    }
    let target = signal_target(pid)?;
    // SAFETY: `kill` takes no pointers; `signal_target` kept `target` above 1, so off 0 (our own
    // group), off 1 (init) and off every negative id (`-1` is every process the user may signal).
    if unsafe { libc::kill(target, signal_number(signal)) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error)
    }
}

/// Whether process `pid` still exists. Only the kernel's "no such process" makes this `false`
/// (a process of another user still counts). Pid 1 is asked like any other: in a container our
/// own daemon, installer or a lease holder may be pid 1, and signal 0 sends nothing. Pid 0 (which
/// would answer for our own group) and an id beyond `pid_t` name no process and are `false`
/// without a probe.
pub(crate) fn alive(pid: Pid) -> bool {
    exists(pid.as_raw().filter(|raw| *raw > 0))
}

/// Whether process group `pgid` still has a member. A refused id (0, 1, beyond `pid_t`) is never
/// probed and is `false`: no child of ours leads such a group.
pub(crate) fn group_alive(pgid: Pid) -> bool {
    exists(kill_target(pgid, Scope::Group))
}

/// Signal 0 delivers nothing; `kill` only reports whether `target` (a negative id is a group)
/// could be signalled. No target, no probe.
fn exists(target: Option<libc::pid_t>) -> bool {
    let Some(target) = target else {
        return false;
    };
    // SAFETY: `kill` takes no pointers, and signal 0 sends nothing: it only checks that `target`
    // can be signalled. The callers kept it off 0 and -1 (`alive` passes only ids above 0,
    // `group_alive` only `-raw` with `raw` above 1), which would answer for our own group or for
    // everyone.
    if unsafe { libc::kill(target, 0) } == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Whether `child` is running, has exited or was collected by somebody else, without reaping it.
/// The unreaped child keeps its PID reserved, so a process group it leads cannot become an
/// unrelated group before the caller has cleaned up. `ECHILD` from the kernel means somebody else
/// collected the exit.
pub(crate) fn exit_state(child: &Child) -> io::Result<ExitState> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: `info` is a writable `siginfo_t`; `WNOHANG | WNOWAIT` only look, so nothing is
    // reaped and the call does not block.
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id() as libc::id_t,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result != 0 {
        let error = io::Error::last_os_error();
        return if was_collected_elsewhere(&error) {
            Ok(ExitState::Collected)
        } else {
            Err(error)
        };
    }
    // SAFETY: the buffer was zeroed, which is a valid `siginfo_t`, and `waitid` succeeded, so the
    // value is whole whether or not it wrote to it.
    let info = unsafe { info.assume_init() };
    // SAFETY: `si_pid` reads a field of the union in `info`, which `waitid` zeroed or filled; it
    // is zero unless a child changed state.
    let exited = unsafe { info.si_pid() } != 0;
    Ok(if exited {
        ExitState::Exited
    } else {
        ExitState::Running
    })
}

/// Whether `error` says the child was already collected by somebody else (`ECHILD`): a wait that
/// came too late, not a failure of the wait.
pub(crate) fn was_collected_elsewhere(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::ECHILD)
}

/// The error a wait reports for a child somebody else collected, for tests that cannot make a
/// real one.
#[cfg(test)]
pub(crate) fn collected_elsewhere_error() -> io::Error {
    io::Error::from_raw_os_error(libc::ECHILD)
}

/// The process group `pid` belongs to; `None` when no such process exists. Id 0 would answer for
/// the calling process, so it names no process here.
pub(crate) fn family(pid: Pid) -> Option<Pid> {
    let raw = pid.as_raw().filter(|raw| *raw > 0)?;
    // SAFETY: `getpgid` takes no pointers and sends nothing; a process that does not exist gives
    // -1, which `try_from` below refuses.
    let group = unsafe { libc::getpgid(raw) };
    u32::try_from(group).ok().map(Pid::from)
}

/// Whether the process `pid` leads a process group of its own: its group id is its own id.
pub(crate) fn leads_own_group(pid: Pid) -> bool {
    family(pid) == Some(pid)
}

/// The kernel's short name for `pid` (`/proc/<pid>/comm`); `None` when the process is gone or
/// unreadable, and on a system without procfs.
#[cfg(target_os = "linux")]
pub(crate) fn name(pid: Pid) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(comm.trim().to_owned())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn name(_pid: Pid) -> Option<String> {
    None
}

/// Bytes `pid` caused to be fetched from storage (the `read_bytes:` line of `/proc/<pid>/io`);
/// `None` when the process is gone or unreadable, and on a system without procfs.
#[cfg(target_os = "linux")]
pub(crate) fn io_read_bytes(pid: Pid) -> Option<u64> {
    read_bytes_from_io(&std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn io_read_bytes(_pid: Pid) -> Option<u64> {
    None
}

/// The `read_bytes:` line of a `/proc/<pid>/io` text.
#[cfg(target_os = "linux")]
pub(super) fn read_bytes_from_io(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix("read_bytes:"))?
        .trim()
        .parse()
        .ok()
}

/// The id of the process group this process belongs to.
pub(super) fn own_group_id() -> libc::pid_t {
    // SAFETY: `getpgrp` takes no arguments and cannot fail.
    unsafe { libc::getpgrp() }
}

/// The process group this process belongs to: a group that is alive, for the tests that need one.
#[cfg(test)]
pub(crate) fn own_group() -> Pid {
    Pid::from(u32::try_from(own_group_id()).expect("a process group id is positive"))
}

/// Give `signal` its default action again and deliver it to this process, so that whoever waits
/// for it sees it die of `signal` and not exit with a code. If the signal does not end the
/// process (the default is to ignore it) the call simply returns.
pub(crate) fn raise_default(signal: i32) {
    // SAFETY: `signal` takes a number and `SIG_DFL`, no pointer; an invalid number is `EINVAL`
    // and does nothing. The previous handler it returns is not used.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
    }
    // SAFETY: `raise` takes a number and sends it to the calling thread only, never to another
    // process; an invalid number is `EINVAL` and does nothing.
    unsafe {
        libc::raise(signal);
    }
}

/// Nothing to release: a Unix child owns no handle besides its PID.
pub(super) fn release(_child: &Child) {}

/// Process start time (`starttime`, field 22 of `/proc/<pid>/stat`, in clock ticks since boot).
#[cfg(target_os = "linux")]
pub(super) fn read_birth(pid: Pid) -> Birth {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => birth_from_stat(&stat).map_or(Birth::Unreadable, Birth::At),
        // A missing entry means "no such process" only while procfs itself answers.
        Err(error) if is_missing(&error) && procfs_answers() => Birth::NoSuchProcess,
        Err(_) => Birth::Unreadable,
    }
}

/// Without procfs there is no birth time to read, so no process can be proven to be the
/// recorded one and `signal_group_if_same` signals nothing.
#[cfg(not(target_os = "linux"))]
pub(super) fn read_birth(_pid: Pid) -> Birth {
    Birth::Unreadable
}

#[cfg(target_os = "linux")]
fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
}

/// `/proc` is mounted and readable: a missing `/proc/<pid>` is then really a missing process.
#[cfg(target_os = "linux")]
fn procfs_answers() -> bool {
    std::fs::metadata("/proc/self/stat").is_ok()
}

/// The start time out of the text of a `/proc/<pid>/stat` line. The command name is in
/// parentheses and may hold spaces, so the fields are counted from the last `)`.
pub(super) fn birth_from_stat(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// Only Linux has an `oom_score_adj` to set; another Unix has nothing to steer, and nothing failed.
#[cfg(not(target_os = "linux"))]
pub(crate) fn set_oom_score_adj(_pid: Pid, _adj: i32) -> io::Result<()> {
    Ok(())
}
