//! Owned child processes: every spawn is owned, and a signal only goes to a process this module can
//! prove is the one that was started (`docs/development/style.md`, rules 5 and 6).
//!
//! - [`spawn_owned`] starts a child that leads its own process group (Unix) or Job object (Windows)
//!   and dies with its owner; the [`OwnedProcess`] signals the whole group or job.
//! - [`signal_group_if_same`] signals a process this process did not just spawn (a PID read from a
//!   status document) only after comparing its birth time with the recorded [`ProcessIdentity`].
//! - [`signal_pid`] signals a child this process holds, or the group it leads, and refuses the ids
//!   0 and 1 and any beyond `pid_t`; [`alive`] and [`group_alive`] only ask (signal 0 sends nothing).
//! - [`OwnedProcess::wait_with_output_within`] is the one bounded runner of a short-lived helper
//!   (`secret-tool`, the engine probes, `nvidia-smi`): a deadline and a cap on its output.
//! - [`birth`], [`family`], [`name`] and [`io_read_bytes`] say what the system knows of a process;
//!   [`in_family`] says whether it was started by another, wherever its own group is, and
//!   [`parent`] names the process that started it (Linux; `None` elsewhere).
//! - [`Escaped`] remembers the descendants of a group leader that left its group, so that a
//!   teardown reaches them too, also after the leader has gone (Linux).
//! - Linux only: signal forwarding and the subreaper of the protected-command runner.
//! - Both implementations share one signature each (checked by the `const _: fn(..)` items below).

use crate::units::Pid;
use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod escaped;
#[cfg(target_os = "linux")]
mod forward;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;
#[cfg(windows)]
mod working_set;
#[cfg(windows)]
pub(crate) use working_set::family_working_set_mib;

pub(crate) use escaped::Escaped;
#[cfg(target_os = "linux")]
pub(crate) use forward::{RunnerSignals, SignalForwarder, kill_descendants};
#[cfg(all(test, target_os = "linux"))]
pub(crate) use linux::oom_score_adj;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Reaped, Subreaper, reap_any_child, set_oom_score_adj};
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
pub(crate) use linux::{command_line, running_pids};
#[cfg(all(test, unix))]
pub(crate) use unix::collected_elsewhere_error;
#[cfg(all(test, unix))]
pub(crate) use unix::own_group;
#[cfg(unix)]
use unix::own_group_id;
#[cfg(all(unix, not(target_os = "linux")))]
pub(crate) use unix::set_oom_score_adj;
#[cfg(unix)]
pub(crate) use unix::{
    alive, exit_state, family, group_alive, io_read_bytes, leads_own_group, name, raise_default,
    signal_pid, was_collected_elsewhere,
};
#[cfg(windows)]
pub(crate) use windows::{
    alive, exit_state, family, io_read_bytes, name, release_owned, set_oom_score_adj, spawn,
    terminate_owned, was_collected_elsewhere,
};

/// Why a thread that spawns processes could not be started. A spawn that fails is an
/// [`io::Error`] of its own; this is the machinery behind the spawns.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProcessError {
    /// The fork thread every Unix child is spawned on.
    #[cfg(unix)]
    #[error("start the owned-process spawner: {0}")]
    StartSpawner(#[source] io::Error),
    /// The worker that queues backend spawns (`process_lifecycle`).
    #[error(transparent)]
    StartWorker(io::Error),
}

/// What to send to an owned process group or job. Windows has no graceful signal, so both
/// terminate the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Terminate,
    Kill,
}

/// How far a signal or a wait reaches: the child alone, or everything in its process group
/// (Unix) or job (Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Process,
    Group,
}

/// Whether a teardown that takes a while or hands a process over may tell the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Output {
    Terminal,
    Silent,
}

/// How a child is torn down: how far the signals reach and whether the console hears about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Teardown {
    pub scope: Scope,
    pub output: Output,
}

/// How a teardown ended. Either way the process is no longer the caller's
/// concern: a child Inference Brain itself SIGKILLed is dead, and the GPU release wait
/// that follows every stop already guards the memory it may still be unwinding.
#[derive(Debug)]
pub(crate) enum Termination {
    /// Reaped; the exit status is known.
    Exited(ExitStatus),
    /// SIGKILLed but not reaped within the bound, or a signal/wait syscall
    /// failed. The background reaper owns it and keeps SIGKILL+wait going.
    Reaping { reason: String },
}

/// What a look at a child's exit found, without collecting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitState {
    /// The child is still running.
    Running,
    /// The child has exited and nobody has collected it yet, so its PID is still reserved.
    Exited,
    /// Somebody else already collected the exit: the child can no longer be seen by its PID.
    /// Never on Windows, where a handle keeps the exit visible.
    #[cfg_attr(
        windows,
        expect(
            dead_code,
            reason = "a Windows handle keeps the exit visible, so only Unix finds a child collected"
        )
    )]
    Collected,
}

/// Kill the child itself and collect its exit, so no zombie is left. For a child that leads a
/// family, [`OwnedProcess::kill_and_reap`] signals the whole group first.
pub(crate) fn kill_and_reap(child: &mut Child) {
    let _ = child.kill(); // best effort: a child that already exited cannot be killed again
    let _ = child.wait(); // best effort: a failed wait leaves a zombie until this process exits
}

/// A process as it was when it was recorded: the PID alone can be recycled, the PID together
/// with its birth time cannot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProcessIdentity {
    pub pid: Pid,
    /// Process start time in the platform's own unit (clock ticks since boot on Linux, the
    /// creation FILETIME on Windows). `Some` only when it was read from the live process, or
    /// reported for it by the process that spawned it; that is the provenance of the group id,
    /// and the only thing that lets [`signal_group_if_same`] signal the group of a leader that
    /// has since exited. `None` when it never could be read: such an identity can never be
    /// proven to be, or to have been, the process that led the group.
    pub birth: Option<u64>,
}

/// What [`signal_group_if_same`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignalOutcome {
    /// The signal was delivered to the group or job.
    Sent,
    /// Nothing of ours was left to signal: the process and its group are gone (on Windows also:
    /// no Job of this process holds that PID).
    Gone,
    /// The PID now belongs to a different process. Nothing was signalled.
    IdentityChanged,
    /// The recorded identity has no birth time, or the process's birth time cannot be read (no
    /// procfs, a platform without one): the process cannot be proven to be the recorded one.
    /// Nothing was signalled.
    Unverified,
}

/// What reading a process's birth time found. "No such process" and "could not tell" are
/// different answers: only the first lets [`signal_group_if_same`] look past a missing leader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Birth {
    At(u64),
    /// The platform answered, and no process has this PID.
    NoSuchProcess,
    /// The read failed, was refused, or the platform has no way to ask.
    Unreadable,
}

/// A child this process started with [`spawn_owned`] (or took over with [`OwnedProcess::adopt`]),
/// and the only handle through which it is signalled. Dropping it neither signals nor waits: the
/// owner-death mechanisms (`PDEATHSIG`, `KILL_ON_JOB_CLOSE`) bound its life, and the caller
/// decides when it stops. A process that must be collected after a failed run is handed to
/// [`OwnedProcess::reap_in_background`], never to a `Drop`: dropping an owned engine must not kill it.
#[derive(Debug)]
pub(crate) struct OwnedProcess {
    child: Child,
    /// The exit status was collected: the PID is free for reuse from here on, so nothing may be
    /// sent to it any more.
    reaped: bool,
}

impl OwnedProcess {
    pub(crate) fn id(&self) -> Pid {
        Pid::from(self.child.id())
    }

    /// The PID with its birth time as read now. For a child that has not been reaped (it keeps
    /// its PID reserved, even as a zombie) this is the identity it was spawned with.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "no production caller yet; the tests use it today")
    )]
    pub(crate) fn identity(&self) -> ProcessIdentity {
        identity_of(self.id()).unwrap_or(ProcessIdentity {
            pid: self.id(),
            birth: None,
        })
    }

    /// Signal the whole process group (Unix) or Job (Windows). A process that was already
    /// reaped is not signalled: its group id may belong to someone else by now.
    pub(crate) fn signal(&self, signal: Signal) -> io::Result<()> {
        if self.reaped {
            return Ok(());
        }
        imp::signal_owned(&self.child, signal)
    }

    /// The child's piped standard error, once: for the owner that copies it somewhere while the
    /// child runs. `None` when it was not piped, or was taken before. A stream that is taken must
    /// be read until it ends, or the child blocks on a full pipe.
    pub(crate) fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.stderr.take()
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.mark_reaped();
        }
        Ok(status)
    }

    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait()?;
        self.mark_reaped();
        Ok(status)
    }

    /// Takes over a child that [`spawn_child`] forked (through the backend spawn queue, which
    /// hands the child back without an owner) and that leads its own process group (Unix) or runs
    /// in its private Job (Windows): from here it is signalled and collected like one from
    /// [`spawn_owned`]. A child that is not a group leader would not be signalled as a group:
    /// the group signal fails and only the leader is killed, so descendants would survive. That
    /// precondition is checked in debug builds on Linux.
    pub(crate) fn adopt(child: Child) -> Self {
        #[cfg(target_os = "linux")]
        debug_assert!(
            leads_own_group(Pid::from(child.id())),
            "an adopted child must lead its own process group"
        );
        Self {
            child,
            reaped: false,
        }
    }

    /// Runs a helper to its end under one deadline: write `input` to the child's piped standard
    /// input and close it, then collect what it writes on its piped output and error streams and
    /// its exit; a stream that is not piped reads as empty. Writing, collecting and waiting all
    /// have `timeout` between them, and each output stream may carry at most [`MAX_HELPER_OUTPUT`]
    /// bytes. A child that has not finished by then is killed with its whole group and the call
    /// fails with [`io::ErrorKind::TimedOut`]; one that writes more than the cap fails the call at
    /// once (see [`output_too_large`]); any other failure stops it as well, so nothing is left
    /// running.
    ///
    /// The call returns within `timeout` plus the time a SIGKILLed group takes to be collected, at
    /// most [`COLLECT_AFTER_KILL`]. A leader that does not die by then (one in uninterruptible
    /// sleep) is left uncollected: the caller asks [`Self::try_wait`] later, or hands it to
    /// [`Self::reap_in_background`]. A leader that exited is collected first, so its group is
    /// not signalled: on Unix the group id may be free for reuse once the leader is collected,
    /// and a descendant that still holds a stream is left to close it by itself, with the call
    /// ending at the deadline; on Windows collecting the leader closes its Job, which ends the
    /// descendants.
    pub(crate) fn wait_with_output_within(
        &mut self,
        input: &[u8],
        timeout: Duration,
    ) -> io::Result<std::process::Output> {
        let output = Instant::now()
            .checked_add(timeout)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the helper's timeout is too long",
                )
            })
            .and_then(|deadline| self.exchange_before(input, deadline));
        if output.is_err() {
            self.kill_and_collect_within(COLLECT_AFTER_KILL);
        }
        output
    }

    fn exchange_before(
        &mut self,
        input: &[u8],
        deadline: Instant,
    ) -> io::Result<std::process::Output> {
        let input = input.to_vec();
        let writer = match self.child.stdin.take() {
            Some(mut stdin) => Some(in_background(move || stdin.write_all(&input))?),
            None => None,
        };
        let mut stdout = Collected::of(self.child.stdout.take())?;
        let mut stderr = Collected::of(self.child.stderr.take())?;
        let status = self.wait_before(deadline, [&mut stdout, &mut stderr])?;
        if let Some(writer) = writer {
            result_before(&writer, deadline)?;
        }
        Ok(std::process::Output {
            status,
            stdout: stdout.finish(deadline)?,
            stderr: stderr.finish(deadline)?,
        })
    }

    /// The exit of the child, polled for until `deadline`. A stream that ends in an error on the
    /// way (more output than the cap) ends the wait with it.
    fn wait_before(
        &mut self,
        deadline: Instant,
        mut streams: [&mut Collected; 2],
    ) -> io::Result<ExitStatus> {
        loop {
            for stream in &mut streams {
                stream.poll()?;
            }
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(deadline_missed());
            }
            std::thread::sleep(remaining.min(EXIT_POLL));
        }
    }

    /// SIGKILL the whole group (or terminate the Job), then collect the leader's exit.
    pub(crate) fn kill_and_reap(&mut self) {
        if self.signal(Signal::Kill).is_err() {
            // best effort: the group could not be signalled, so at least stop the leader
            let _ = self.child.kill();
        }
        // best effort: a failed wait leaves a zombie until this process exits, nothing more
        let _ = self.wait();
    }

    /// SIGKILL the whole group (or terminate the Job), then look for the leader's exit for at most
    /// `bound`. Whether it was collected is [`Self::try_wait`]'s to say afterwards.
    fn kill_and_collect_within(&mut self, bound: Duration) {
        if self.signal(Signal::Kill).is_err() {
            // best effort: the group could not be signalled, so at least stop the leader
            let _ = self.child.kill();
        }
        let deadline = Instant::now() + bound;
        // Still running and time left: look again. Collected, or a wait that fails (the exit was
        // collected elsewhere): nothing more to look for.
        while matches!(self.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(EXIT_POLL);
        }
    }

    /// Hands a process its caller is done with to a thread of its own, unless it is collected: the
    /// thread kills the group again (best effort) and waits for the exit, so that a leader that
    /// outlived [`COLLECT_AFTER_KILL`] does not stay a zombie until this process ends. `OwnedProcess`
    /// has no `Drop` that does it, because dropping an owned engine must never kill it.
    pub(crate) fn reap_in_background(mut self) {
        if matches!(self.try_wait(), Ok(Some(_))) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("owned-helper-reaper".into())
            .spawn(move || {
                // ends when the group's leader has been collected
                // best effort: a group that cannot be signalled was killed already
                let _ = self.signal(Signal::Kill);
                // best effort: a failed wait leaves a zombie until this process exits, nothing more
                let _ = self.wait();
            });
        // best effort: without a thread the process stays uncollected until this one ends
        let _ = spawned;
    }

    /// [`Self::wait_with_output_within`] for a caller that keeps nothing of the process: one that
    /// failed is handed to [`Self::reap_in_background`] and so ends collected.
    pub(crate) fn output_within(
        mut self,
        input: &[u8],
        timeout: Duration,
    ) -> io::Result<std::process::Output> {
        let output = self.wait_with_output_within(input, timeout);
        if output.is_err() {
            self.reap_in_background();
        }
        output
    }

    fn mark_reaped(&mut self) {
        self.reaped = true;
        imp::release(&self.child);
    }
}

/// The most a helper may write on either of its output streams.
const MAX_HELPER_OUTPUT: usize = 1024 * 1024;

/// How long [`OwnedProcess::wait_with_output_within`] looks for the exit of a leader it has just
/// SIGKILLed, so that a call that failed never waits on a process that cannot die.
const COLLECT_AFTER_KILL: Duration = Duration::from_millis(250);

/// How often [`OwnedProcess::wait_with_output_within`] looks for the exit of a child that is still
/// running.
const EXIT_POLL: Duration = Duration::from_millis(5);

/// The error of a helper that wrote more than [`MAX_HELPER_OUTPUT`] on one stream.
#[derive(Debug, thiserror::Error)]
#[error("the helper wrote more than 1 MiB on one stream")]
struct OutputTooLarge;

/// Whether `error`, from [`OwnedProcess::wait_with_output_within`], says the helper wrote more
/// than [`MAX_HELPER_OUTPUT`] on one stream.
pub(crate) fn output_too_large(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<OutputTooLarge>())
}

/// Everything `stream` yields until it ends, up to [`MAX_HELPER_OUTPUT`]; nothing for a stream
/// that was not piped. More than the cap fails, and the stream closes with the reader, so a
/// helper that keeps writing ends on a broken pipe.
fn read_capped(stream: Option<impl Read>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(stream) = stream {
        stream
            .take(MAX_HELPER_OUTPUT as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_HELPER_OUTPUT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, OutputTooLarge));
        }
    }
    Ok(bytes)
}

/// One output stream of a helper being read on a thread of its own.
struct Collected {
    receiver: mpsc::Receiver<io::Result<Vec<u8>>>,
    /// What the reader delivered before it was asked for.
    bytes: Option<Vec<u8>>,
}

impl Collected {
    fn of(stream: Option<impl Read + Send + 'static>) -> io::Result<Self> {
        Ok(Self {
            receiver: in_background(move || read_capped(stream))?,
            bytes: None,
        })
    }

    /// Takes the reader's result if it has one, without waiting. Its error is this call's.
    fn poll(&mut self) -> io::Result<()> {
        if self.bytes.is_some() {
            return Ok(());
        }
        match self.receiver.try_recv() {
            Ok(result) => self.bytes = Some(result?),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => return Err(reader_panicked()),
        }
        Ok(())
    }

    /// The stream's bytes, waited for until `deadline`.
    fn finish(self, deadline: Instant) -> io::Result<Vec<u8>> {
        match self.bytes {
            Some(bytes) => Ok(bytes),
            None => result_before(&self.receiver, deadline),
        }
    }
}

fn reader_panicked() -> io::Error {
    io::Error::other("a helper stream reader panicked")
}

/// Runs `job` on a thread of its own and hands back the receiver of its result. The thread ends
/// when `job` returns, which is when the stream it works on closes: the child's exit or the group
/// kill after the deadline sees to that, so the caller never joins it and a missed deadline never
/// waits for it.
fn in_background<T: Send + 'static>(
    job: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<mpsc::Receiver<io::Result<T>>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    // ends when `job` returns, as the function's documentation says
    std::thread::Builder::new()
        .name("owned-helper-io".into())
        .spawn(move || {
            // best effort: the receiver is gone when the deadline passed, and nobody wants this
            let _ = sender.send(job());
        })?;
    Ok(receiver)
}

/// What a background `job` produced, waited for until `deadline`.
fn result_before<T>(receiver: &mpsc::Receiver<io::Result<T>>, deadline: Instant) -> io::Result<T> {
    match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(deadline_missed()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(reader_panicked()),
    }
}

fn deadline_missed() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "the helper missed its deadline")
}

/// What a spent `Command` is replaced with: a program that cannot exist, so using it again
/// fails with `NotFound` instead of starting a second, unowned process.
fn consumed_command() -> Command {
    Command::new("/nonexistent/spawn_owned-already-consumed-this-command")
}

/// Start `command` as an owned child: its own process group or Job, and a signal to the whole
/// family when this process dies. The command is consumed, also when the spawn fails: the
/// caller's `Command` is left pointing at a program that does not exist.
pub(crate) fn spawn_owned(command: &mut Command) -> io::Result<OwnedProcess> {
    let command = std::mem::replace(command, consumed_command());
    imp::spawn_owned(command).map(|child| OwnedProcess {
        child,
        reaped: false,
    })
}

/// Start `command` as the caller configured it, on a thread that lives as long as this process
/// (Unix), so that a death signal armed with [`die_with_owner`] fires when the process dies and
/// not when the calling thread does. On Windows the child runs in a private Job.
///
/// [`spawn_owned`] is this plus the process group (Unix) and the owner-death signal. Use this one
/// when the caller has to choose both itself, as the backend launcher does. The command is
/// consumed, as for [`spawn_owned`].
pub(crate) fn spawn_child(command: &mut Command) -> io::Result<Child> {
    let command = std::mem::replace(command, consumed_command());
    imp::spawn_child(command)
}

/// Have `command`'s child receive `signal` when this process dies (Linux; where the platform
/// has no such mechanism the Windows Job does it, and other Unix systems do nothing). Armed in
/// the child between fork and exec; see [`spawn_child`] for the thread it must be forked from.
pub(crate) fn die_with_owner(command: &mut Command, signal: Signal) {
    imp::die_with_owner(command, signal);
}

/// Start `command` in a session of its own with no standard streams, so that it outlives this
/// process. The only kind of unowned spawn allowed: for windows the user asked for (a terminal,
/// `xdg-open`, `explorer`, the desktop window the tray opens), which must not close with the app
/// that opened it — the tray app, the desktop shell. The daemon is never started this way.
#[cfg(any(unix, windows))]
pub(crate) fn spawn_detached(command: &mut Command) -> io::Result<()> {
    imp::spawn_detached(command)
}

/// The birth time of the live process `pid`; `None` when no such process exists or it cannot be
/// read.
pub(crate) fn birth(pid: Pid) -> Option<u64> {
    match imp::read_birth(pid) {
        Birth::At(birth) => Some(birth),
        Birth::NoSuchProcess | Birth::Unreadable => None,
    }
}

/// [`birth`] with the reason when there is none: `NotFound` when no process has this id,
/// `PermissionDenied` when one has and its birth time cannot be read.
pub(crate) fn try_birth(pid: Pid) -> io::Result<u64> {
    match imp::read_birth(pid) {
        Birth::At(birth) => Ok(birth),
        Birth::NoSuchProcess => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "process no longer exists",
        )),
        Birth::Unreadable => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cannot inspect process identity",
        )),
    }
}

/// The identity of the live process `pid`; `None` when no such process exists or its birth time
/// cannot be read.
pub(crate) fn identity_of(pid: Pid) -> Option<ProcessIdentity> {
    birth(pid).map(|birth| ProcessIdentity {
        pid,
        birth: Some(birth),
    })
}

/// Whether `pid` is `root` or a process `root` started: one in the process group (Unix) or Job
/// (Windows) `root` leads, or, where `/proc` lists parents (Linux), one that descends from
/// `root` whatever group it put itself into. A backend whose workers make groups of their own
/// (Strata's) is only found by the second; the group alone sees none of their device memory.
/// A process that was started by `root` and has lost its parent since is not found.
pub(crate) fn in_family(pid: Pid, root: Pid) -> bool {
    pid == root || family(pid) == Some(root) || descends_from(pid, root)
}

/// The process that started `pid` (its parent), as the system names it now; `None` when the
/// process is gone, its parent cannot be read, or the system does not list parents (everything but
/// Linux). A process whose parent died names `init` or a subreaper from then on. This is one hop:
/// a caller that walks the chain bounds its own walk.
#[cfg(target_os = "linux")]
pub(crate) fn parent(pid: Pid) -> Option<Pid> {
    linux::parent(pid)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn parent(_pid: Pid) -> Option<Pid> {
    None
}

#[cfg(target_os = "linux")]
fn descends_from(pid: Pid, root: Pid) -> bool {
    linux::descends_from(pid, root)
}

#[cfg(not(target_os = "linux"))]
fn descends_from(_pid: Pid, _root: Pid) -> bool {
    false
}

/// Whether a signal may go to a recorded process. Fails closed: only a birth time that was
/// recorded and is still the process's, or a process that provably no longer exists, lets one
/// through.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Signal,
    IdentityChanged,
    Unverified,
}

fn verdict(recorded: Option<u64>, now: Birth) -> Verdict {
    match (recorded, now) {
        (None, _) | (_, Birth::Unreadable) => Verdict::Unverified,
        (Some(recorded), Birth::At(now)) if recorded == now => Verdict::Signal,
        (Some(_), Birth::At(_)) => Verdict::IdentityChanged,
        // The leader is gone, but its group may not be: see `signal_group_if_same`.
        (Some(_), Birth::NoSuchProcess) => Verdict::Signal,
    }
}

/// Signal the process group (Unix) or Job (Windows) of a process recorded earlier, but only
/// while it is provably still the same process.
///
/// A PID read from JSON, a file or a socket is never signalled directly. The recorded identity
/// needs a birth time, and the PID must either belong to a process with that birth time, or
/// provably to no process at all: a group whose leader has exited can still have members, and a
/// PID that is in use as a group id is never handed to a new process, so a group signal then
/// reaches exactly the recorded group. That holds only when the group id is known to have been
/// the leader's: an identity recorded without a birth time (the leader was never seen alive) is
/// refused, whatever `/proc` says now. A birth time that cannot be read is not "no process":
/// the answer is [`SignalOutcome::Unverified`] and nothing is signalled.
pub(crate) fn signal_group_if_same(
    identity: ProcessIdentity,
    signal: Signal,
) -> io::Result<SignalOutcome> {
    match verdict(identity.birth, imp::read_birth(identity.pid)) {
        Verdict::Signal => imp::signal_group(identity.pid, signal),
        Verdict::IdentityChanged => Ok(SignalOutcome::IdentityChanged),
        Verdict::Unverified => Ok(SignalOutcome::Unverified),
    }
}

// Compiled on both targets: the Unix and Windows implementations meet the same signatures.
const _: fn(&mut Command) -> io::Result<OwnedProcess> = spawn_owned;
const _: fn(Pid) -> Option<ProcessIdentity> = identity_of;
const _: fn(Pid) -> Option<u64> = birth;
const _: fn(Pid) -> io::Result<u64> = try_birth;
const _: fn(Pid) -> Option<Pid> = family;
const _: fn(Pid, Pid) -> bool = in_family;
const _: fn(Pid) -> Option<Pid> = parent;
const _: fn(Pid) -> Option<String> = name;
const _: fn(Pid) -> Option<u64> = io_read_bytes;
const _: fn(ProcessIdentity, Signal) -> io::Result<SignalOutcome> = signal_group_if_same;
const _: fn(&OwnedProcess) -> Pid = OwnedProcess::id;
const _: fn(&OwnedProcess, Signal) -> io::Result<()> = OwnedProcess::signal;
const _: fn(&mut OwnedProcess) -> io::Result<Option<ExitStatus>> = OwnedProcess::try_wait;
const _: fn(&mut OwnedProcess) -> io::Result<ExitStatus> = OwnedProcess::wait;
const _: fn(&mut OwnedProcess) = OwnedProcess::kill_and_reap;
const _: fn(&mut OwnedProcess, &[u8], Duration) -> io::Result<std::process::Output> =
    OwnedProcess::wait_with_output_within;
const _: fn(Child) -> OwnedProcess = OwnedProcess::adopt;
const _: fn(OwnedProcess) = OwnedProcess::reap_in_background;
const _: fn(OwnedProcess, &[u8], Duration) -> io::Result<std::process::Output> =
    OwnedProcess::output_within;
const _: fn(&mut Child) = kill_and_reap;
const _: fn(&mut Command) -> io::Result<Child> = spawn_child;
const _: fn(&mut Command, Signal) = die_with_owner;
const _: fn(Pid) -> bool = alive;
const _: fn(&Child) -> io::Result<ExitState> = exit_state;
const _: fn(&io::Error) -> bool = was_collected_elsewhere;

#[cfg(all(test, unix))]
mod bounded_output_tests;
#[cfg(all(test, target_os = "linux"))]
mod family_tests;
#[cfg(all(test, target_os = "linux"))]
mod oom_tests;
#[cfg(all(test, target_os = "linux"))]
mod oom_window_tests;
#[cfg(all(test, unix))]
mod output_tests;
#[cfg(all(test, target_os = "linux"))]
mod parent_tests;
#[cfg(all(test, target_os = "linux"))]
mod procfs_tests;
#[cfg(all(test, unix))]
mod signal_tests;
#[cfg(all(test, unix))]
mod tests;
#[cfg(all(test, windows))]
mod windows_output_tests;

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("no threads left");
        assert_eq!(
            ProcessError::StartWorker(io()).to_string(),
            "no threads left"
        );
        #[cfg(unix)]
        assert_eq!(
            ProcessError::StartSpawner(io()).to_string(),
            "start the owned-process spawner: no threads left"
        );
    }
}
