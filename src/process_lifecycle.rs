//! Ownership and deadlines for backend process families.
//!
//! A teardown is SIGTERM, a grace, SIGKILL, and a wait for the exit. A child torn down as a group
//! reaches its whole process group, and, through [`family::Family`], the descendants that put
//! themselves into groups of their own (`platform::process::Escaped`): none of them outlives the
//! stop of the model that started it.

use crate::backend_kind::BackendKind;
use crate::credentials::{CredentialError, SecretEnv};
use crate::launch::LaunchCommand;
use crate::platform::host::ProcessHost;
use crate::platform::process::{
    ExitState, Output, ProcessError, Scope, Signal, Teardown, Termination, exit_state,
    was_collected_elsewhere,
};
#[cfg(unix)]
use crate::platform::process::{leads_own_group, signal_pid};
use crate::platform::scope::{Placement, ScopeError, ScopeRequest};
use crate::platform::stdio::error_line;
use crate::units::Pid;
use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

mod family;
#[cfg(all(test, unix))]
mod family_tests;

use family::Family;
pub(crate) use family::Workers;

const POLL: Duration = Duration::from_millis(25);
const TERM_GRACE: Duration = Duration::from_secs(2);
/// A SIGKILLed process is dead by definition; only its exit bookkeeping is
/// pending, and that scales with the device memory the kernel has to unwind. The
/// bound therefore matches the GPU release wait rather than a signal round trip.
/// Past it the background reaper owns the process and the stop counts as done.
const KILL_REAP_BOUND: Duration = Duration::from_secs(60);
/// Re-send SIGKILL and retry the wait this often while the reaper owns a process.
const REAPER_POLL: Duration = Duration::from_secs(1);
/// A wait that keeps failing with anything but ECHILD backs off up to this.
const REAPER_BACKOFF_CAP: Duration = Duration::from_secs(30);
/// How long a child nobody will ask about is waited for after SIGKILL before
/// the reaper takes it. Its exit status is not needed, and the dropping thread
/// may be the switch path holding the supervisor lock.
const ABANDONED_KILL_WAIT: Duration = Duration::from_secs(2);
/// Longest the spawn worker waits for an abandoned reply's cleanup before serving
/// again: TERM grace, the short SIGKILL wait and slack for the reaper hand-off.
const ABANDONED_CLEANUP_WAIT: Duration = Duration::from_secs(2 + 2 + 1);
const _: () = assert!(
    ABANDONED_CLEANUP_WAIT.as_millis() > TERM_GRACE.as_millis() + ABANDONED_KILL_WAIT.as_millis(),
    "the spawn worker must outwait an abandoned child's teardown"
);
/// A request the worker cannot hand back this far before its deadline is not
/// forked: the caller's `recv_timeout` would race a reply that then needs a teardown.
const SPAWN_MARGIN: Duration = Duration::from_millis(250);

struct SpawnRequest {
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
    deadline: Instant,
    reply: mpsc::SyncSender<io::Result<SpawnedChild>>,
    performance: Option<crate::host_performance::PerformanceLease>,
}

/// An abandoned reply still owns its child. Dropping a queued successful reply
/// must tear it down even when sending won a race with the caller's deadline.
struct SpawnedChild {
    child: Option<Child>,
    scope: Scope,
    finished: mpsc::SyncSender<()>,
    performance: Option<crate::host_performance::PerformanceLease>,
}
impl Drop for SpawnedChild {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            // Nobody owns this child any more, so the console is the only
            // place a deferred reap can be seen.
            let pid = Pid::from(child.id());
            let teardown = Teardown {
                scope: self.scope,
                output: Output::Terminal,
            };
            // best effort: the reaper, if one was needed, outlives this drop
            let _ = abandon_process(
                Family::new(child),
                teardown,
                TERM_GRACE,
                ABANDONED_KILL_WAIT,
            );
            if let Some(lease) = self.performance.take() {
                lease.retire(pid, self.scope == Scope::Group);
            }
        }
        // best effort: the waiter stopped waiting
        let _ = self.finished.send(());
    }
}

/// Tear down a process whose exit status nobody needs: SIGTERM, SIGKILL, a
/// short wait, then the background reaper. Returns the reaper's handle when
/// it took over. Never blocks for the full reap bound, because the dropping
/// thread may be holding the supervisor lock.
fn abandon_process<P: Reapable + Send + 'static>(
    mut process: P,
    teardown: Teardown,
    term_grace: Duration,
    kill_grace: Duration,
) -> Option<std::thread::JoinHandle<()>> {
    let reason = match terminate_process(&mut process, teardown, term_grace, kill_grace) {
        Ok(Some(_)) => return None,
        Ok(None) => format!(
            "abandoned; not reaped within {} ms of SIGKILL",
            kill_grace.as_millis()
        ),
        Err(error) => format!("abandoned; teardown failed: {error}"),
    };
    hand_to_reaper(process, teardown, &reason, REAPER_POLL)
}

/// A backend is forked by `platform::process::spawn_child`, on the thread that lives as long as
/// the process, because PDEATHSIG follows the *creating thread*: never a short-lived HTTP/probe
/// worker. This module's worker only queues the requests and holds the next fork back until the
/// previous child has an owner.
#[cfg(all(test, unix))]
pub(crate) fn spawn_backend(
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
) -> io::Result<Child> {
    spawn_backend_before(command, shutdown, Instant::now() + Duration::from_secs(30))
}

/// All waiting, including queue admission and fork/exec, shares this deadline.
pub(crate) fn spawn_backend_before(
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
    deadline: Instant,
) -> io::Result<Child> {
    submit_spawn(spawn_sender()?, command, shutdown, deadline)
}

pub(crate) fn spawn_backend_guarded(
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
    performance: crate::host_performance::PerformanceLease,
) -> io::Result<Child> {
    submit_spawn_with_performance(
        spawn_sender()?,
        command,
        shutdown,
        Instant::now() + Duration::from_secs(30),
        Some(performance),
    )
}

/// A spawn queue of its own whose forker the test chooses, so that a test can hold a fork up
/// without holding up the shared worker and fork thread that every other test uses.
#[cfg(all(test, unix))]
pub(crate) struct PrivateSpawner(mpsc::SyncSender<SpawnRequest>);

#[cfg(all(test, unix))]
impl PrivateSpawner {
    pub(crate) fn forking_with(
        fork: impl FnMut(&mut Command) -> io::Result<Child> + Send + 'static,
    ) -> Self {
        Self(spawn_worker_with(fork, ABANDONED_CLEANUP_WAIT).unwrap())
    }

    /// `spawn_backend_before` on this queue.
    pub(crate) fn spawn_before(&self, command: Command, deadline: Instant) -> io::Result<Child> {
        submit_spawn(&self.0, command, None, deadline)
    }
}

fn spawn_sender() -> io::Result<&'static mpsc::SyncSender<SpawnRequest>> {
    static SPAWNER: OnceLock<Result<mpsc::SyncSender<SpawnRequest>, Arc<ProcessError>>> =
        OnceLock::new();
    SPAWNER
        .get_or_init(|| spawn_worker(ABANDONED_CLEANUP_WAIT).map_err(Arc::new))
        .as_ref()
        .map_err(|error| io::Error::other(Arc::clone(error)))
}

fn spawn_worker(cleanup_wait: Duration) -> Result<mpsc::SyncSender<SpawnRequest>, ProcessError> {
    spawn_worker_with(crate::platform::process::spawn_child, cleanup_wait)
}

/// The worker with its forker named: production forks on the process-wide fork thread, a test
/// that needs a slow or failing fork brings its own and holds nothing shared.
fn spawn_worker_with(
    fork: impl FnMut(&mut Command) -> io::Result<Child> + Send + 'static,
    cleanup_wait: Duration,
) -> Result<mpsc::SyncSender<SpawnRequest>, ProcessError> {
    let (sender, receiver) = mpsc::sync_channel::<SpawnRequest>(8);
    std::thread::Builder::new()
        .name("backend-spawner".to_string())
        .spawn(move || serve_spawn_requests(&receiver, fork, cleanup_wait))
        .map(|_| sender)
        .map_err(ProcessError::StartWorker)
}

fn serve_spawn_requests(
    receiver: &mpsc::Receiver<SpawnRequest>,
    mut fork: impl FnMut(&mut Command) -> io::Result<Child>,
    cleanup_wait: Duration,
) {
    while let Ok(mut request) = receiver.recv() {
        if Instant::now() + SPAWN_MARGIN >= request.deadline {
            // best effort: the requester stopped waiting
            let _ = request.reply.send(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process spawn deadline expired before launch",
            )));
            continue;
        }
        if shutdown_requested(&request.shutdown) {
            // best effort: the requester stopped waiting
            let _ = request.reply.send(Err(shutdown_error()));
            continue;
        }
        let (finished, completion) = mpsc::sync_channel(1);
        let result = fork(&mut request.command).map(|child| {
            #[cfg(unix)]
            let scope = if leads_own_group(Pid::from(child.id())) {
                Scope::Group
            } else {
                Scope::Process
            };
            #[cfg(not(unix))]
            let scope = Scope::Process;
            let mut performance = request.performance.take();
            if let Some(lease) = &mut performance {
                lease.bind_process(Pid::from(child.id()));
            }
            SpawnedChild {
                child: Some(child),
                scope,
                finished,
                performance,
            }
        });
        // Both a rejected send and an abandoned queued reply drop the
        // ownership guard before an untracked backend can escape.
        let spawned = result.is_ok();
        // best effort: a rejected send drops the child, whose guard terminates it
        let _ = request.reply.send(result);
        // Do not fork a replacement until the caller took ownership or the
        // abandoned-spawn cleanup finished. Serving continues either way: this
        // one worker also samples the GPU, so a teardown that outlives the wait
        // must never take every later launch down with it. The reaper owns
        // whatever the cleanup could not finish.
        if spawned {
            // best effort: a cleanup that outlives the wait is finished by the reaper
            let _ = completion.recv_timeout(cleanup_wait);
        }
    }
}

fn submit_spawn(
    sender: &mpsc::SyncSender<SpawnRequest>,
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
    deadline: Instant,
) -> io::Result<Child> {
    submit_spawn_with_performance(sender, command, shutdown, deadline, None)
}

fn submit_spawn_with_performance(
    sender: &mpsc::SyncSender<SpawnRequest>,
    command: Command,
    shutdown: Option<Arc<AtomicBool>>,
    deadline: Instant,
    performance: Option<crate::host_performance::PerformanceLease>,
) -> io::Result<Child> {
    let (reply, receiver) = mpsc::sync_channel(1);
    // The request carries the signal to the worker; this side watches it through its own handle.
    let watching = shutdown.clone();
    let mut pending = SpawnRequest {
        command,
        shutdown,
        deadline,
        reply,
        performance,
    };
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process spawn deadline exceeded",
            ));
        }
        if shutdown_requested(&watching) {
            return Err(shutdown_error());
        }
        match sender.try_send(pending) {
            Ok(()) => break,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "backend spawn worker stopped",
                ));
            }
            Err(mpsc::TrySendError::Full(request)) => {
                pending = request;
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "backend spawn queue deadline exceeded",
                    ));
                }
                std::thread::sleep(remaining.min(Duration::from_millis(5)));
            }
        }
    }
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!("backend spawn deadline: {error}"),
            )
        })?
        .and_then(|mut spawned| {
            // A shutdown arriving during fork/exec still cleans up this owned
            // child before the caller can publish a successful replacement.
            if shutdown_requested(&watching) {
                return Err(shutdown_error());
            }
            spawned
                .child
                .take()
                .ok_or_else(|| io::Error::other("spawn reply carried no child"))
        })
}

fn shutdown_requested(signal: &Option<Arc<AtomicBool>>) -> bool {
    signal
        .as_ref()
        .is_some_and(|signal| signal.load(Ordering::Acquire))
}

fn shutdown_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "daemon is shutting down")
}

/// The process that runs `command`: its program, its arguments and its environment, with every
/// `@credential:NAME` value replaced by the secret `secrets` holds for it. The one place a launch
/// command becomes a process, so the primary model, the sidecar, a context probe and `ib launch`
/// agree on what the backend sees. The caller adds its standard streams and, for a backend it
/// owns, [`configure_process_group`], and then spawns.
///
/// The caller read `secrets` from the plan of the command (`LaunchPlan::materialize`), before the
/// old model stopped where there was one. The resolved secrets live in the returned `Command` and
/// nowhere else: a log line or an event shows the `command` it was made from, which still holds
/// the marker. A marker `secrets` were not read for fails the call and leaves nothing started.
pub(crate) fn backend_process(
    command: &LaunchCommand,
    secrets: &SecretEnv,
) -> Result<Command, CredentialError> {
    let mut process = Command::new(&command.program);
    process.args(&command.args);
    secrets.set_on(&mut process, &command.env)?;
    Ok(process)
}

/// How far a signal to a backend started with [`configure_process_group`] reaches: its whole
/// process group when the backend runs in one, else the process alone.
pub(crate) fn teardown_scope(backend: BackendKind) -> Scope {
    if backend.capabilities().process_group {
        Scope::Group
    } else {
        Scope::Process
    }
}

pub(crate) fn configure_process_group(command: &mut Command, backend: BackendKind) {
    #[cfg(unix)]
    if backend.capabilities().process_group {
        command.process_group(0);
    }
    // Linux does not inherit PDEATHSIG across a later fork, so backend grandchildren rely on
    // the process group: the daemon kills the group on stop, and the tray app kills the model
    // groups itself when the daemon did not (quit timeout, daemon crash; see
    // app::daemon_child).
    crate::platform::process::die_with_owner(command, Signal::Kill);
    #[cfg(not(unix))]
    // best effort: nothing is discarded, only unix reads the backend here
    let _ = backend;
}

pub(crate) fn try_reap_child(child: &mut Child, scope: Scope) -> io::Result<Option<ExitStatus>> {
    #[cfg(unix)]
    {
        match exit_state(child)? {
            ExitState::Running => return Ok(None),
            ExitState::Exited => {
                // Signal descendants while the group leader PID is still ours.
                if scope == Scope::Group {
                    signal_pid(Pid::from(child.id()), Scope::Group, Signal::Kill)?;
                }
            }
            ExitState::Collected => return child.try_wait(),
        }
    }
    #[cfg(windows)]
    {
        // best effort: nothing is discarded, Windows has no process groups
        let _ = scope;
        if exit_state(child)? != ExitState::Exited {
            return Ok(None);
        }
        // best effort: the child is reaped by the `try_wait` below either way
        let _ = crate::platform::process::terminate_owned(Pid::from(child.id()));
    }
    let result = child.try_wait();
    #[cfg(windows)]
    if matches!(result, Ok(Some(_))) {
        crate::platform::process::release_owned(Pid::from(child.id()));
    }
    result
}

/// The two operations a teardown needs, so the timing logic runs against a
/// fake in tests: no real process can be made to survive SIGKILL on demand.
trait Reapable {
    fn pid(&self) -> Pid;
    fn signal(&mut self, scope: Scope, signal: Signal) -> io::Result<()>;
    fn reap(&mut self, scope: Scope) -> io::Result<Option<ExitStatus>>;
    /// The process has exited after a SIGTERM: end whatever it started that is still running once
    /// `deadline` has passed. Nothing for a process that started nothing the signal missed.
    fn sweep(&mut self, _scope: Scope, _deadline: Instant) {}
}

impl Reapable for Child {
    fn pid(&self) -> Pid {
        Pid::from(self.id())
    }

    fn signal(&mut self, scope: Scope, signal: Signal) -> io::Result<()> {
        #[cfg(unix)]
        {
            signal_pid(Pid::from(self.id()), scope, signal)
        }
        #[cfg(not(unix))]
        {
            // best effort: nothing is discarded, Windows terminates without a scope or a signal
            let _ = (scope, signal);
            crate::platform::process::terminate_owned(Pid::from(self.id())).or_else(|_| self.kill())
        }
    }

    fn reap(&mut self, scope: Scope) -> io::Result<Option<ExitStatus>> {
        try_reap_child(self, scope)
    }
}

/// SIGTERM, then SIGKILL, then wait a generous bound for the exit. This never
/// fails: whatever cannot be collected in time is handed to the reaper, because
/// re-installing an already-SIGKILLed child as "still running" only turns one
/// slow exit into a failed switch, a spurious crash bundle and a fallback boot.
pub(crate) fn terminate_child(child: Child, teardown: Teardown) -> Termination {
    let mut family = Family::new(child);
    let reason = match terminate_process(&mut family, teardown, TERM_GRACE, KILL_REAP_BOUND) {
        Ok(Some(status)) => return Termination::Exited(status),
        Ok(None) => format!(
            "not reaped within {} ms of SIGKILL",
            KILL_REAP_BOUND.as_millis()
        ),
        Err(error) => format!("teardown failed: {error}"),
    };
    hand_to_reaper(family, teardown, &reason, REAPER_POLL);
    Termination::Reaping { reason }
}

/// The host's processes: children are torn down by [`terminate_child`], and a lease holder is
/// alive while its pid still has the start time it was recorded with.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SystemProcessHost;

impl ProcessHost for SystemProcessHost {
    fn terminate(&self, child: Child, teardown: Teardown) -> Termination {
        terminate_child(child, teardown)
    }

    fn holder_alive(&self, pid: Pid, birth: Option<u64>) -> bool {
        crate::gpu_lease::holder_alive(pid, birth)
    }

    fn set_oom_score_adj(&self, pid: Pid, adj: i32) -> io::Result<()> {
        crate::platform::process::set_oom_score_adj(pid, adj)
    }

    fn place_in_scope(&self, request: &ScopeRequest<'_>) -> Result<Placement, ScopeError> {
        crate::platform::scope::place_in_system_scope(request)
    }
}

/// How much more the kernel's out-of-memory killer is made to prefer a backend process than the
/// daemon: a backend that grows past memory is the victim, and the daemon that supervises it
/// stays to report it. Set right after the spawn (`ProcessHost::set_oom_score_adj`); a failure
/// is an event, never a failed start. Raising a child's value needs no privilege.
pub(crate) const BACKEND_OOM_SCORE_ADJ: i32 = 500;

/// Own a process its stop gave up on: keep SIGKILL+wait going on a thread of
/// its own until the exit is collected, or until the pid stops being ours.
fn hand_to_reaper<P: Reapable + Send + 'static>(
    process: P,
    teardown: Teardown,
    reason: &str,
    poll: Duration,
) -> Option<std::thread::JoinHandle<()>> {
    let pid = process.pid();
    let terminal_output = teardown.output == Output::Terminal;
    if terminal_output {
        error_line!(
            "[inference-brain] backend pid={pid} handed to the background reaper: {reason}"
        );
    }
    let reaper = Reaper {
        process,
        teardown,
        pid,
        poll,
        started: Instant::now(),
        // A wait that keeps failing (anything but ECHILD) is retried with a
        // growing pause, so a persistent error costs a log line and a wakeup
        // every `backoff_cap` rather than every poll.
        backoff_cap: REAPER_BACKOFF_CAP.max(poll),
        terminal_output,
        last_error: None,
    };
    match std::thread::Builder::new()
        .name(format!("backend-reaper-{pid}"))
        .spawn(move || reaper.run())
    {
        Ok(handle) => Some(handle),
        Err(error) => {
            // Without a thread the process stays unreaped; PDEATHSIG and the
            // daemon's exit still bound how long it can linger.
            if terminal_output {
                error_line!(
                    "[inference-brain] could not start the background reaper for pid={pid}: {error}"
                );
            }
            None
        }
    }
}

/// How one reaping attempt ended.
enum Attempt {
    /// The exit was collected, or the process is not ours any more: nothing is left to do.
    Done,
    /// The process is still there.
    Waiting,
    /// The wait itself failed, so the process is still ours.
    Failed,
}

/// The state of one background reaper thread.
struct Reaper<P> {
    process: P,
    teardown: Teardown,
    pid: Pid,
    poll: Duration,
    started: Instant,
    backoff_cap: Duration,
    terminal_output: bool,
    last_error: Option<String>,
}

impl<P: Reapable> Reaper<P> {
    fn run(mut self) {
        let mut pause = self.poll;
        loop {
            let failed = match self.attempt() {
                Attempt::Done => return,
                Attempt::Waiting => false,
                Attempt::Failed => true,
            };
            // best effort: the next attempt re-sends the signal and collects the exit
            let _ = self.process.signal(self.teardown.scope, Signal::Kill);
            if !failed {
                pause = self.poll;
            }
            std::thread::sleep(pause);
            if failed {
                pause = pause.saturating_mul(2).min(self.backoff_cap);
            }
        }
    }

    /// Reap first: only a process this attempt found unreaped may be signalled, because once it
    /// is collected its PID (and group id) can belong to someone else.
    fn attempt(&mut self) -> Attempt {
        let pid = self.pid;
        match self.process.reap(self.teardown.scope) {
            Ok(Some(status)) => {
                if self.terminal_output {
                    error_line!(
                        "[inference-brain] background reaper collected pid={pid} status={status:?} after {} ms",
                        self.started.elapsed().as_millis()
                    );
                }
                Attempt::Done
            }
            Ok(None) => Attempt::Waiting,
            Err(error) if was_collected_elsewhere(&error) => {
                // Reaped elsewhere or never ours: nothing left to collect.
                if self.terminal_output {
                    error_line!(
                        "[inference-brain] background reaper: pid={pid} is no longer a child of this daemon"
                    );
                }
                Attempt::Done
            }
            Err(error) => {
                // The wait failed without collecting anything, so the process is still ours.
                let message = error.to_string();
                if self.terminal_output && self.last_error.as_ref() != Some(&message) {
                    error_line!(
                        "[inference-brain] background reaper: pid={pid} wait failed: {message}"
                    );
                }
                self.last_error = Some(message);
                Attempt::Failed
            }
        }
    }
}

/// SIGTERM, wait `term_grace`, SIGKILL, wait `kill_grace`. `Ok(None)` means the
/// process was SIGKILLed but had not been reaped when `kill_grace` ran out.
fn terminate_process<P: Reapable>(
    process: &mut P,
    teardown: Teardown,
    term_grace: Duration,
    kill_grace: Duration,
) -> io::Result<Option<ExitStatus>> {
    if let Some(status) = process.reap(teardown.scope)? {
        return Ok(Some(status));
    }
    let term_deadline = Instant::now() + term_grace;
    process.signal(teardown.scope, Signal::Terminate)?;
    if let Some(status) = poll_exit(process, teardown, term_grace)? {
        process.sweep(teardown.scope, term_deadline);
        return Ok(Some(status));
    }
    process.signal(teardown.scope, Signal::Kill)?;
    poll_exit(process, teardown, kill_grace)
}

fn poll_exit<P: Reapable>(
    process: &mut P,
    teardown: Teardown,
    timeout: Duration,
) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = process.reap(teardown.scope)? {
            return Ok(Some(status));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(remaining.min(POLL));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::platform::process::alive;
    use crate::sync::LockExt;
    use crate::testkit::{PATIENCE, TempDir, is_running, leader_with_worker, wait_until};

    fn sleep_command() -> Command {
        let mut command = Command::new("sleep");
        command.arg("30");
        command
    }

    /// Only the child itself, and nothing on the console.
    const QUIET: Teardown = Teardown {
        scope: Scope::Process,
        output: Output::Silent,
    };

    /// Ask a private worker directly so the reply guard can be held by the test.
    fn request_guard(
        sender: &mpsc::SyncSender<SpawnRequest>,
        command: Command,
        deadline: Instant,
    ) -> io::Result<SpawnedChild> {
        let (reply, receiver) = mpsc::sync_channel(1);
        sender
            .send(SpawnRequest {
                command,
                shutdown: None,
                deadline,
                reply,
                performance: None,
            })
            .unwrap();
        receiver.recv().unwrap()
    }

    #[test]
    fn spawn_worker_recovers_after_unkillable_abandoned_child() {
        let cleanup_wait = Duration::from_millis(50);
        let sender = spawn_worker(cleanup_wait).unwrap();
        // Holding the guard past the worker's patience is what an abandoned
        // child whose teardown does not finish looks like from the worker.
        let stuck = request_guard(
            &sender,
            sleep_command(),
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
        std::thread::sleep(cleanup_wait * 4);

        let next = submit_spawn(
            &sender,
            Command::new("true"),
            None,
            Instant::now() + Duration::from_secs(5),
        );
        drop(stuck);
        let mut next = next.unwrap_or_else(|error| {
            panic!("worker must keep serving after a stuck abandoned child: {error}")
        });
        next.wait().unwrap();
    }

    /// A process that ignores SIGTERM and needs `exits_after_kills` SIGKILLs
    /// before it is reapable: no real process can be made to do that on demand.
    #[derive(Clone)]
    struct FakeProcess {
        state: Arc<std::sync::Mutex<FakeState>>,
    }

    #[derive(Default)]
    struct FakeState {
        terms: usize,
        kills: usize,
        exits_after_kills: usize,
        /// Waits that fail (with an error other than "collected elsewhere") before one succeeds.
        failing_waits: usize,
        waits: usize,
        reaped: bool,
        /// Every `signal` and `reap` call, in order.
        calls: Vec<&'static str>,
        /// The wait reports ECHILD: the process was collected by someone else.
        reaped_elsewhere: bool,
    }

    impl FakeProcess {
        fn exiting_after_kills(exits_after_kills: usize) -> Self {
            Self {
                state: Arc::new(std::sync::Mutex::new(FakeState {
                    exits_after_kills,
                    ..FakeState::default()
                })),
            }
        }
    }

    impl Reapable for FakeProcess {
        fn pid(&self) -> Pid {
            Pid::from(4242)
        }

        fn signal(&mut self, _scope: Scope, signal: Signal) -> io::Result<()> {
            let mut state = self.state.lock_recover();
            state.calls.push("signal");
            match signal {
                Signal::Terminate => state.terms += 1,
                Signal::Kill => state.kills += 1,
            }
            Ok(())
        }

        fn reap(&mut self, _scope: Scope) -> io::Result<Option<ExitStatus>> {
            use std::os::unix::process::ExitStatusExt;
            let mut state = self.state.lock_recover();
            state.calls.push("reap");
            state.waits += 1;
            if state.reaped_elsewhere {
                return Err(crate::platform::process::collected_elsewhere_error());
            }
            if state.failing_waits > 0 {
                state.failing_waits -= 1;
                return Err(io::Error::other("the wait failed"));
            }
            if state.kills >= state.exits_after_kills {
                state.reaped = true;
                return Ok(Some(ExitStatus::from_raw(9)));
            }
            Ok(None)
        }
    }

    #[test]
    fn sigkilled_process_unreaped_within_the_bound_is_handed_to_the_reaper() {
        let process = FakeProcess::exiting_after_kills(3);
        let mut owned = process.clone();

        let outcome = terminate_process(
            &mut owned,
            QUIET,
            Duration::from_millis(1),
            Duration::from_millis(1),
        )
        .unwrap();
        assert!(
            outcome.is_none(),
            "a SIGKILLed process that is not reaped within the bound ends the wait, not the stop"
        );
        {
            let state = process.state.lock_recover();
            assert_eq!((state.terms, state.kills), (1, 1));
            assert!(!state.reaped);
        }

        let reaper = hand_to_reaper(owned, QUIET, "test", Duration::from_millis(1))
            .expect("reaper thread starts");
        reaper.join().unwrap();
        let state = process.state.lock_recover();
        assert!(
            state.reaped,
            "the reaper keeps SIGKILL+wait going until the exit is collected"
        );
        assert!(state.kills >= 3);
    }

    /// The drop path of an abandoned spawn reply runs on the switch thread,
    /// which may hold the supervisor lock: it must not wait the reap bound.
    #[test]
    fn abandoned_process_is_handed_to_the_reaper_within_the_short_bound() {
        let process = FakeProcess::exiting_after_kills(3);
        let owned = process.clone();
        let term_grace = Duration::from_millis(1);
        let kill_grace = Duration::from_millis(1);

        let started = Instant::now();
        let reaper = abandon_process(owned, QUIET, term_grace, kill_grace);
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_millis(500),
            "abandoning returned after {elapsed:?}, not within the short bound"
        );
        let reaper = reaper.expect("an unreaped process is handed to the reaper");
        {
            let state = process.state.lock_recover();
            assert_eq!((state.terms, state.kills), (1, 1));
            assert!(!state.reaped);
        }
        reaper.join().unwrap();
        assert!(process.state.lock_recover().reaped);
    }

    #[test]
    fn abandoned_process_that_exits_in_time_needs_no_reaper() {
        let process = FakeProcess::exiting_after_kills(1);
        let reaper = abandon_process(
            process.clone(),
            QUIET,
            Duration::from_millis(1),
            Duration::from_millis(1),
        );
        assert!(reaper.is_none());
        assert!(process.state.lock_recover().reaped);
    }

    #[test]
    fn dropping_a_spawn_reply_returns_within_the_abandoned_cleanup_wait() {
        let (finished, completion) = mpsc::sync_channel(1);
        let child = sleep_command().spawn().unwrap();
        let spawned = SpawnedChild {
            child: Some(child),
            scope: Scope::Process,
            finished,
            performance: None,
        };
        let started = Instant::now();
        drop(spawned);
        assert!(started.elapsed() < ABANDONED_CLEANUP_WAIT);
        completion.recv_timeout(Duration::from_secs(1)).unwrap();
    }

    #[test]
    fn reaper_backs_off_while_the_wait_keeps_failing() {
        let process = FakeProcess::exiting_after_kills(1);
        process.state.lock_recover().failing_waits = 4;
        let poll = Duration::from_millis(10);

        let started = Instant::now();
        let reaper =
            hand_to_reaper(process.clone(), QUIET, "test", poll).expect("reaper thread starts");
        reaper.join().unwrap();
        let elapsed = started.elapsed();

        let state = process.state.lock_recover();
        assert!(state.reaped);
        assert_eq!(state.waits, 5, "four failures, then the collecting wait");
        // Flat polling would have slept 4 x poll; doubling sleeps 1+2+4+8 x poll.
        assert!(
            elapsed >= poll * 15,
            "the pause between failed waits must grow: {elapsed:?}"
        );
    }

    fn reaper_calls(process: &FakeProcess) -> Vec<&'static str> {
        let reaper = hand_to_reaper(process.clone(), QUIET, "test", Duration::from_millis(1))
            .expect("reaper thread starts");
        reaper.join().unwrap();
        process.state.lock_recover().calls.clone()
    }

    #[test]
    fn reaper_reaps_before_it_signals() {
        // Needs one SIGKILL before it can be collected.
        let process = FakeProcess::exiting_after_kills(1);

        assert_eq!(reaper_calls(&process), ["reap", "signal", "reap"]);
    }

    #[test]
    fn reaper_never_signals_after_the_process_was_reaped() {
        // Already collectable when the reaper first looks: its PID may be reused from here on.
        let process = FakeProcess::exiting_after_kills(0);

        assert_eq!(reaper_calls(&process), ["reap"]);
    }

    #[test]
    fn reaper_never_signals_a_process_that_was_reaped_elsewhere() {
        let process = FakeProcess::exiting_after_kills(5);
        process.state.lock_recover().reaped_elsewhere = true;

        assert_eq!(reaper_calls(&process), ["reap"]);
    }

    #[test]
    fn terminate_child_reports_a_reaped_exit() {
        let child = sleep_command().spawn().unwrap();
        assert!(matches!(
            terminate_child(child, QUIET),
            Termination::Exited(_)
        ));
    }

    #[test]
    fn teardown_of_a_group_kills_descendants() {
        let (leader, descendant) = leader_with_worker();
        assert!(is_running(descendant));

        let outcome = terminate_child(
            leader,
            Teardown {
                scope: Scope::Group,
                output: Output::Silent,
            },
        );

        assert!(matches!(outcome, Termination::Exited(_)), "{outcome:?}");
        wait_until("the descendant to die with its group", PATIENCE, || {
            !is_running(descendant)
        });
    }

    #[test]
    fn teardown_of_a_process_leaves_its_descendants_alone() {
        let (leader, descendant) = leader_with_worker();

        let outcome = terminate_child(leader, QUIET);

        assert!(matches!(outcome, Termination::Exited(_)), "{outcome:?}");
        // negative assertion: bounded observation window (signal delivery is not instant)
        std::thread::sleep(Duration::from_millis(300));
        let survived = is_running(descendant);
        // best effort: the descendant is the test's own, and the test is over
        let _ = signal_pid(Pid::from(descendant), Scope::Process, Signal::Kill);
        assert!(survived, "a process-scope teardown killed the descendant");
    }

    #[test]
    fn spawn_worker_skips_requests_inside_the_deadline_margin() {
        let sender = spawn_worker(Duration::from_secs(1)).unwrap();
        let dir = TempDir::new("process-lifecycle");
        let marker = dir.join("margin");
        let mut command = Command::new("touch");
        command.arg(&marker);

        let result = submit_spawn(&sender, command, None, Instant::now() + SPAWN_MARGIN / 2);

        assert!(
            matches!(&result, Err(error) if error.kind() == io::ErrorKind::TimedOut),
            "a request that cannot be fulfilled before its deadline must not fork: {result:?}"
        );
        // negative assertion: bounded observation window
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !marker.exists(),
            "the worker forked a child its caller had already given up on"
        );
    }
    #[test]
    fn abandoned_spawn_keeps_performance_hold_until_cleanup() {
        #[derive(Debug)]
        struct Profiles(Arc<std::sync::Mutex<Vec<&'static str>>>);
        use crate::host_performance::ProviderError;
        impl crate::host_performance::ProfileProvider for Profiles {
            fn hold(&mut self) -> Result<u32, ProviderError> {
                self.0.lock_recover().push("hold");
                Ok(1)
            }
            fn release(&mut self, _: u32) {
                self.0.lock_recover().push("release");
            }
            fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
                Ok(("performance".into(), vec![1]))
            }
        }
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let guard = crate::host_performance::HostPerformance::test_provider(Box::new(Profiles(
            events.clone(),
        )));
        let sender = spawn_worker(Duration::from_millis(20)).unwrap();
        let (reply, receiver) = mpsc::sync_channel(1);
        sender
            .send(SpawnRequest {
                command: sleep_command(),
                shutdown: None,
                deadline: Instant::now() + Duration::from_secs(5),
                reply,
                performance: Some(guard.acquire().unwrap()),
            })
            .unwrap();
        let spawned = receiver.recv().unwrap().unwrap();
        let pid = spawned.child.as_ref().unwrap().id();
        // This is a caller whose timeout abandoned a queued reply. The worker
        // has already timed out waiting for ownership, but the child is alive.
        // negative assertion: bounded observation window
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*events.lock_recover(), vec!["hold"]);
        drop(spawned);
        wait_until(
            "the abandoned spawn to release its performance hold",
            PATIENCE,
            || events.lock_recover().len() >= 2,
        );
        assert!(!alive(Pid::from(pid)), "the abandoned child is gone");
        assert_eq!(*events.lock_recover(), vec!["hold", "release"]);
    }
}
