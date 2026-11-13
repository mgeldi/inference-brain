//! The supervisor the app owns: spawned as a child that dies with the app.
use crate::app::config::AppConfig;
use crate::app::error::AppError;
use crate::daemon_launch::last_words::Since;
use crate::daemon_launch::start_log::StartCapture;
use crate::daemon_launch::{DaemonLaunch, daemon_command, spawn_idle};
use crate::platform::process::{
    OwnedProcess, ProcessIdentity, Signal, SignalOutcome, identity_of, signal_group_if_same,
};
use crate::protocol::client::ControlClient;
use crate::protocol::status::StatusDto;
use crate::units::Pid;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

/// How long Quit waits for the daemon to exit. Then the tray kills the model groups and the
/// daemon it owns, or reports an attached daemon stuck. It is a deadline, not a bound on the
/// stop: it covers a normal stop with the default settings, while a larger
/// `prompt_cache_timeout_ms`, a second 62 s termination (the approval sidecar) or a Quit during
/// a switch can need longer. The steps and their bounds are in docs/architecture.md, "The
/// exception: slow work under the lifecycle lock".
pub(crate) const QUIT_TIMEOUT: Duration = Duration::from_secs(150);
/// How long a start waits for the daemon it spawned to answer.
pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the tray waits for the daemon to accept the shutdown request; `quit` then waits
/// for the daemon to exit for up to [`QUIT_TIMEOUT`].
const SHUTDOWN_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// An attached daemon counts as gone only after this many unanswered pings in a row: a busy
/// daemon can miss one, and dropping it would let Quit leave it (and its model) running.
const MISSED_PINGS_GONE: u32 = 3;

#[derive(Debug, Default)]
pub(crate) struct Liveness {
    misses: u32,
}

impl Liveness {
    /// Feed one ping result; true once the daemon has missed enough pings in a row.
    pub(crate) fn observe(&mut self, responds: bool) -> bool {
        self.misses = if responds { 0 } else { self.misses + 1 };
        self.misses >= MISSED_PINGS_GONE
    }
}

/// The daemon this app watched has left: the exit of a child it owns (`status`, and `reason`, the
/// headline of the last words the daemon left in its log folder, if it left any of this run), or
/// the end of the answers of a daemon it only attached to (no handle, so no status, and nothing of
/// ours to read a reason from).
#[derive(Debug)]
pub(crate) struct DaemonExit {
    status: Option<ExitStatus>,
    reason: Option<String>,
}

impl DaemonExit {
    /// The reason the daemon left, cleaned and cut: what a notification adds to "the daemon is
    /// gone".
    pub(crate) fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// Whether the daemon died: it exited with a failure (killed, crashed), not with the success
    /// of a shutdown someone asked for.
    pub(crate) fn died(&self) -> bool {
        self.status.is_some_and(|status| !status.success())
    }

    /// The error a person reads for this exit: the reason, then the exit status.
    pub(crate) fn into_account(self) -> AppError {
        AppError::DaemonExited {
            status: self.status,
            reason: self.reason,
        }
    }
}

#[derive(Debug)]
pub(crate) struct DaemonChild {
    child: Option<OwnedProcess>,
    /// The copy of the daemon's standard error into the log folder; it answers why the daemon
    /// died while it started.
    capture: Option<StartCapture>,
    /// Where the daemon leaves its last words and since when they are this run's. `None` for a
    /// daemon this app only attached to.
    last_words: Option<Since>,
    socket: PathBuf,
    liveness: Liveness,
    /// The daemon's model server and sidecar as the last status named them, each with its birth
    /// time. They run in their own process groups, so signalling the daemon's group alone would
    /// leave them behind; the birth time keeps a recycled PID from being signalled instead.
    model_groups: Vec<ProcessIdentity>,
}

/// The idle daemon as the tray app starts it: the app's catalog ([`AppConfig::catalog_path`], the
/// file the desktop's product service edits too), files, working directory and `PATH`.
///
/// # Errors
///
/// [`AppError::SocketPath`] when the app's socket path is longer than the platform holds.
pub(crate) fn idle_daemon_command(cfg: &AppConfig, exe: &Path) -> Result<Command, AppError> {
    Ok(daemon_command(&DaemonLaunch {
        program: exe,
        config: &cfg.catalog_path(),
        socket: &cfg.socket,
        last_model_file: &cfg.last_model_file,
        log_dir: &cfg.log_dir,
        workdir: Some(&cfg.workdir),
        path_env: Some(
            cfg.joined_path(std::env::var("PATH").ok().as_deref())
                .into(),
        ),
    })?)
}

/// The identity to remember for a PID the status names. Its birth time is the only thing that
/// later lets the group be signalled once the leader is gone (`signal_group_if_same`), so it
/// comes from the best proof at hand, in this order:
///
/// 1. the birth time the daemon reported with the status: the daemon spawned the process and
///    read the time from it while it lived, which holds even when the leader exits between the
///    daemon building the status and this app reading it, and a stale status carries the
///    start time of the old process, so it can never vouch for a new one;
/// 2. the identity recorded earlier for the same PID, from a poll that saw the process alive:
///    a recycled PID that a stale status still names must not inherit the old process's
///    identity, nor a live stranger's;
/// 3. the birth time of the process that holds the PID now, read once and trusted because the
///    daemon names it.
///
/// With none of the three the birth stays `None`: a PID that was never seen alive is not proven
/// to have been the leader of the group, so its group is not signalled.
fn recorded_identity(
    pid: Pid,
    reported_birth: Option<u64>,
    known: &[ProcessIdentity],
) -> ProcessIdentity {
    let birth = reported_birth
        .or_else(|| {
            known
                .iter()
                .find(|identity| identity.pid == pid)
                .and_then(|identity| identity.birth)
        })
        .or_else(|| identity_of(pid).and_then(|identity| identity.birth));
    ProcessIdentity { pid, birth }
}

impl DaemonChild {
    /// A daemon this app only found: nothing is spawned, nothing is owned, and a quit waits for
    /// it without ever signalling it.
    pub(crate) fn attached(socket: &Path) -> Self {
        Self {
            child: None,
            capture: None,
            last_words: None,
            socket: socket.to_path_buf(),
            liveness: Liveness::default(),
            model_groups: Vec::new(),
        }
    }

    /// Whether the daemon is a child this app spawned (and may therefore kill), as opposed to one
    /// it attached to. One fact of the handle itself, so it cannot disagree with a ping made
    /// before the handle was built.
    pub(crate) fn is_owned(&self) -> bool {
        self.child.is_some()
    }

    /// Attach to a daemon that already answers on the socket, else spawn our own idle one.
    ///
    /// # Errors
    ///
    /// [`AppError::SocketPath`] before anything is spawned, when the socket path is longer than
    /// the platform holds; [`AppError::DaemonExitedDuringStart`] with the reason the daemon gave
    /// on its standard error when it exits before it answers; [`AppError::DaemonSilent`] when it
    /// stays alive and silent.
    pub(crate) fn start(cfg: &AppConfig, exe: &Path) -> Result<Self, AppError> {
        Self::start_within(cfg, exe, START_TIMEOUT, &|| false)
    }

    /// [`DaemonChild::start`] with the wait for the answer bounded by `timeout`, and ended at once
    /// when `cancelled` says so (a Force stop, or the end of the thread that waits): the daemon that
    /// was spawned is killed with its group and reaped before the call returns, so a caller that is
    /// stopped never waits for a daemon that is not coming. `cancelled` is looked at every 100 ms.
    pub(crate) fn start_within(
        cfg: &AppConfig,
        exe: &Path,
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, AppError> {
        if ControlClient::new(&cfg.socket).ping() {
            return Ok(Self::attached(&cfg.socket));
        }
        let mut daemon = Self::spawn_command(
            &mut idle_daemon_command(cfg, exe)?,
            cfg.socket.clone(),
            &cfg.log_dir,
        )?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if cancelled() {
                let now = Instant::now();
                // best effort: the start is over either way, and the deadline is past, so this kills
                let _ = daemon.finish(&|| now);
                return Err(AppError::DaemonStartCancelled);
            }
            if ControlClient::new(&cfg.socket).ping() {
                return Ok(daemon);
            }
            if let Some(error) = daemon.exit_during_start() {
                return Err(error);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // best effort: the start already failed, and the error below is what the caller sees
        let _ = daemon.quit(Duration::from_secs(5));
        Err(AppError::DaemonSilent {
            socket: cfg.socket.clone(),
            seconds: timeout.as_secs(),
        })
    }

    /// The error for a child that has exited, or `None` while it runs.
    fn exit_during_start(&mut self) -> Option<AppError> {
        let status = self.child.as_mut()?.try_wait().ok().flatten()?;
        self.child = None;
        Some(self.died_during_start(status))
    }

    /// The exit of the daemon with the reason it gave: the copy of its standard error, waited
    /// for until it holds the daemon's last words, or, when the release of the stream left it
    /// empty, the headline of the last words the daemon wrote in its log folder, for the error
    /// can land after the release and before the daemon's first answer.
    fn died_during_start(&mut self, status: ExitStatus) -> AppError {
        let capture = self.capture.take();
        let log = capture.as_ref().map(|capture| capture.file().to_path_buf());
        let reason = capture
            .and_then(StartCapture::reason)
            .or_else(|| self.last_words.as_ref().and_then(Since::reason));
        AppError::DaemonExitedDuringStart {
            status,
            reason,
            log,
        }
    }

    /// Spawn `command` as an owned child (own process group, dies with the app), so the daemon
    /// and with it its model server cannot outlive the app, and start keeping its standard error
    /// in `log_dir` ([`spawn_idle`]).
    pub(crate) fn spawn_command(
        command: &mut Command,
        socket: PathBuf,
        log_dir: &Path,
    ) -> Result<Self, AppError> {
        let last_words = Since::now(log_dir);
        let (child, capture) = spawn_idle(command, log_dir).map_err(AppError::StartDaemon)?;
        Ok(Self {
            child: Some(child),
            capture,
            last_words: Some(last_words),
            socket,
            liveness: Liveness::default(),
            model_groups: Vec::new(),
        })
    }

    #[cfg(all(test, unix))]
    pub(crate) fn pid(&self) -> Option<Pid> {
        self.child.as_ref().map(OwnedProcess::id)
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Remember the model server and sidecar the daemon reports, each with the birth time that
    /// proves what the PID was (see [`recorded_identity`]).
    pub(crate) fn note_status(&mut self, status: &StatusDto) {
        let known = std::mem::take(&mut self.model_groups);
        // The daemon reads the start time of its model server when it builds the status, and has
        // none for its sidecar.
        let reported = [
            (status.pid, status.pid_start_time),
            (status.approval.pid, None),
        ];
        self.model_groups = reported
            .into_iter()
            .filter_map(|(pid, birth)| {
                let pid = pid.filter(|pid| *pid > 1).map(Pid::from)?;
                Some(recorded_identity(pid, birth, &known))
            })
            .collect();
    }

    /// Kill the model groups the daemon ran, for when the daemon itself did not tear them down.
    /// A PID that is no longer the process that was recorded, or whose identity was never
    /// recorded, is left alone.
    pub(crate) fn kill_model_groups(&mut self) {
        for identity in self.model_groups.drain(..) {
            match signal_group_if_same(identity, Signal::Kill) {
                Ok(SignalOutcome::Sent | SignalOutcome::Gone) => {}
                Ok(SignalOutcome::IdentityChanged) => eprintln!(
                    "[inference-brain app] pid {} is no longer the model server the daemon reported; not signalling it",
                    identity.pid
                ),
                Ok(SignalOutcome::Unverified) => eprintln!(
                    "[inference-brain app] cannot prove pid {} is still the model server the daemon reported; not signalling it",
                    identity.pid
                ),
                Err(error) => eprintln!(
                    "[inference-brain app] could not stop the model server group {}: {error}",
                    identity.pid
                ),
            }
        }
    }

    /// Our own child exited (its model groups are killed with it), or the daemon we attached
    /// to stopped answering several pings in a row. The answer carries what the daemon left
    /// behind: its exit status, when we have the handle, and the headline of its last words, when
    /// it wrote some after it started ([`DaemonExit::into_account`]). Reading them is a look at one
    /// small file, so any thread may ask.
    pub(crate) fn exited_unexpectedly(&mut self) -> Option<DaemonExit> {
        let Some(child) = self.child.as_mut() else {
            return self
                .liveness
                .observe(ControlClient::new(&self.socket).ping())
                .then_some(DaemonExit {
                    status: None,
                    reason: None,
                });
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                self.kill_model_groups();
                Some(DaemonExit {
                    status: Some(status),
                    reason: self.last_words.as_ref().and_then(Since::reason),
                })
            }
            // still running, or a `try_wait` that failed: the next poll looks again
            Ok(None) | Err(_) => None,
        }
    }

    /// Ask for a shutdown and wait; a daemon that does not go in time is killed with its
    /// process group. An attached daemon is waited for until its socket disappears.
    pub(crate) fn quit(self, timeout: Duration) -> Result<(), AppError> {
        self.ask_shutdown();
        let deadline = Instant::now() + timeout;
        self.finish(&|| deadline)
    }

    /// The request that starts a stop: `POST /shutdown`, answered within
    /// [`SHUTDOWN_REQUEST_TIMEOUT`] or not at all. A daemon that cannot be asked is handled by the
    /// deadline of [`DaemonChild::finish`].
    pub(crate) fn ask_shutdown(&self) {
        // best effort: a daemon that cannot be asked is handled by the deadline of `finish`
        let _ = ControlClient::new(&self.socket).shutdown(SHUTDOWN_REQUEST_TIMEOUT);
    }

    /// Waits for the daemon to go until `deadline()`, which is read again on every turn of the
    /// wait, so a caller can bring it forward (a Force stop) while the wait is under way. At the
    /// deadline a daemon this app owns is killed with the model groups it ran; an attached one is
    /// reported stuck, and left alone.
    pub(crate) fn finish(mut self, deadline: &dyn Fn() -> Instant) -> Result<(), AppError> {
        let started = Instant::now();
        match self.child.take() {
            Some(child) => {
                self.wait_for_owned_exit(child, deadline);
                Ok(())
            }
            None => self.wait_for_attached_exit(started, deadline),
        }
    }

    fn wait_for_owned_exit(&mut self, mut child: OwnedProcess, deadline: &dyn Fn() -> Instant) {
        loop {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            if Instant::now() >= deadline() {
                // The model server and sidecar run in their own groups: a daemon killed
                // here cannot take them down, so they go first.
                self.kill_model_groups();
                child.kill_and_reap();
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_for_attached_exit(
        &self,
        started: Instant,
        deadline: &dyn Fn() -> Instant,
    ) -> Result<(), AppError> {
        loop {
            if !self.socket.exists() {
                return Ok(());
            }
            if Instant::now() >= deadline() {
                return Err(AppError::AttachedDaemonStuck {
                    seconds: started.elapsed().as_secs(),
                });
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::daemon_launch::last_words::FILE_NAME;
    use crate::platform::ipc::SocketPathError;
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::{PATIENCE, TempDir, is_running, leader_with_worker, wait_for, wait_until};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Stdio};
    use std::time::{Duration, SystemTime};

    /// A status document the way a daemon would write it, here with the keys the app reads.
    fn status_of(document: serde_json::Value) -> StatusDto {
        serde_json::from_value(document).expect("a status document")
    }

    /// A command the way `daemon_command` hands it over: no terminal attached.
    fn silent(program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// An app config whose every file is below `dir`: nothing of the person's own.
    fn app_in(dir: &TempDir) -> AppConfig {
        AppConfig {
            config: dir.join("catalog.toml"),
            workdir: dir.path().to_path_buf(),
            log_dir: dir.join("logs"),
            last_model_file: dir.join("last-model"),
            socket: dir.join("control.sock"),
            ..AppConfig::default()
        }
    }

    #[test]
    fn a_daemon_that_dies_while_it_starts_gives_its_reason_and_keeps_its_standard_error() {
        let dir = TempDir::new("app-dies");
        let script = dir.join("dying-daemon");
        write_fake_server(
            &script,
            "#!/usr/bin/env bash\necho 'opening the catalog' >&2\n\
             echo 'error: bind /x/control.sock: path must be shorter than SUN_LEN' >&2\nexit 1\n",
        );

        let error = DaemonChild::start(&app_in(&dir), &script).unwrap_err();

        let AppError::DaemonExitedDuringStart {
            status,
            reason,
            log,
        } = &error
        else {
            panic!("expected the exit of the daemon, got {error:?}");
        };
        assert_eq!(status.code(), Some(1));
        assert_eq!(
            reason.as_deref(),
            Some("bind /x/control.sock: path must be shorter than SUN_LEN")
        );
        assert_eq!(
            log.as_deref(),
            Some(dir.join("logs/daemon-start.log").as_path())
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("logs/daemon-start.log")).unwrap(),
            "opening the catalog\nerror: bind /x/control.sock: path must be shorter than SUN_LEN\n"
        );
        assert_eq!(
            error.to_string(),
            "the Inference Brain daemon exited during start: bind /x/control.sock: path must be shorter than SUN_LEN (exit status: 1)"
        );
    }

    #[test]
    fn a_daemon_that_dies_without_a_word_is_told_by_its_status_alone() {
        let dir = TempDir::new("app-dies-silent");
        let script = dir.join("silent-daemon");
        write_fake_server(&script, "#!/usr/bin/env bash\nexit 3\n");

        let error = DaemonChild::start(&app_in(&dir), &script).unwrap_err();

        assert!(
            matches!(
                &error,
                AppError::DaemonExitedDuringStart { reason: None, .. }
            ),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the Inference Brain daemon exited during start: exit status: 3"
        );
    }

    /// A fake daemon that binds the control socket and then, like the real one with
    /// `--release-stderr`, gives its standard error up, writes its last words and exits without
    /// ever answering the app's ping: its error lands in the window between the release and the
    /// first answer, where the start log holds nothing.
    fn words_daemon(dir: &TempDir) -> PathBuf {
        let script = dir.join("words-daemon");
        write_fake_server(
            &script,
            r#"#!/usr/bin/env python3
import os, socket, sys
args = sys.argv[1:]
path = args[args.index('--socket') + 1]
logs = args[args.index('--log-dir') + 1]
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(path)
server.listen(1)
os.makedirs(logs, exist_ok=True)
os.dup2(os.open('/dev/null', os.O_WRONLY), 2)
open(os.path.join(logs, 'daemon-last-words.txt'), 'w').write(
    'error: the first connection could not be started\n')
sys.exit(1)
"#,
        );
        script
    }

    /// A daemon that dies in that window says its reason in its last words, and the owner that
    /// still waits for an answer reads it there: the start tail the release left empty gives
    /// nothing.
    #[test]
    fn a_daemon_that_dies_between_the_release_and_the_first_answer_is_told_by_its_last_words() {
        let dir = TempDir::new("app-words-at-start");
        let script = words_daemon(&dir);

        let error = DaemonChild::start(&app_in(&dir), &script).unwrap_err();

        let AppError::DaemonExitedDuringStart {
            status,
            reason,
            log,
        } = &error
        else {
            panic!("expected the exit of the daemon, got {error:?}");
        };
        assert_eq!(status.code(), Some(1));
        assert_eq!(
            reason.as_deref(),
            Some("the first connection could not be started")
        );
        assert_eq!(
            log.as_deref(),
            Some(dir.join("logs/daemon-start.log").as_path())
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("logs/daemon-start.log")).unwrap(),
            "",
            "the release left the start tail empty"
        );
        assert_eq!(
            error.to_string(),
            "the Inference Brain daemon exited during start: the first connection could not be started (exit status: 1)"
        );
    }

    /// Gives the file at `path` the modification time `when`.
    fn stamp(path: &Path, when: SystemTime) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    /// A fake daemon (python: it has to answer the app's ping on the control socket) that, like
    /// the real one, gives its standard error up once it serves (`--release-stderr`). It waits
    /// for the `go` file the test makes once the app has the answer, runs the python statements
    /// `at_death` and exits 1.
    fn serving_fake(dir: &TempDir, at_death: &str) -> PathBuf {
        let script = dir.join("serving-daemon");
        let go = dir.join("go");
        let body = format!(
            "#!/usr/bin/env python3\n\
             import os, socket, sys, time\n\
             args = sys.argv[1:]\n\
             path = args[args.index('--socket') + 1]\n\
             server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)\n\
             server.bind(path)\n\
             server.listen(1)\n\
             print('[inference-brain] a notice of the start', file=sys.stderr, flush=True)\n\
             client, _ = server.accept()\n\
             client.recv(4096)\n\
             client.sendall(b'HTTP/1.1 200 OK\\r\\nContent-Length: 2\\r\\nConnection: close\\r\\n\\r\\n{{}}')\n\
             client.close()\n\
             os.dup2(os.open('/dev/null', os.O_WRONLY), 2)\n\
             while not os.path.exists({go:?}):\n\
             \x20   time.sleep(0.01)\n\
             {at_death}\n\
             sys.exit(1)\n",
            go = go.display().to_string(),
        );
        write_fake_server(&script, &body);
        script
    }

    /// The python statement that makes `file` hold `text`.
    fn writes(file: &Path, text: &str) -> String {
        format!(
            "open({:?}, 'w').write({text:?})",
            file.display().to_string()
        )
    }

    /// Starts the fake, lets it die and returns the exit the app sees.
    fn exit_of(dir: &TempDir, script: &Path) -> DaemonExit {
        let mut daemon = DaemonChild::start(&app_in(dir), script).expect("the daemon answers once");
        std::fs::write(dir.join("go"), "").unwrap();
        wait_for("the daemon to exit", PATIENCE, || {
            daemon.exited_unexpectedly()
        })
    }

    /// A daemon that serves, fails and leaves its last words in the log folder: the reason the
    /// user reads is their headline, with the status after it. Its standard error was given up, so
    /// the notice it said while it started is no reason, and a quoted source line of a report
    /// (which can carry a value the person wrote) is none either.
    #[test]
    fn a_daemon_that_serves_fails_and_leaves_last_words_gives_them_as_the_reason() {
        let dir = TempDir::new("app-last-words");
        let last_words = dir.join("logs").join(FILE_NAME);
        let script = serving_fake(
            &dir,
            &writes(
                &last_words,
                "error: the model server closed its port\n3 | hf_note = abc_SECRETVALUE_123\n",
            ),
        );

        let exit = exit_of(&dir, &script);

        assert_eq!(exit.reason(), Some("the model server closed its port"));
        let error = exit.into_account();
        assert_eq!(
            error.to_string(),
            "the Inference Brain daemon exited unexpectedly: the model server closed its port (exit status: 1)"
        );
        assert!(!error.to_string().contains("SECRETVALUE"), "{error}");
    }

    /// A file of an earlier run (older than this daemon's start) says why *that* daemon died.
    #[test]
    fn last_words_from_before_the_start_are_not_the_reason() {
        let dir = TempDir::new("app-stale-last-words");
        let stale = dir.write("logs/daemon-last-words.txt", "error: an earlier run died\n");
        stamp(&stale, SystemTime::now() - Duration::from_secs(3600));
        let script = serving_fake(&dir, "pass");

        let exit = exit_of(&dir, &script);

        assert_eq!(
            exit.into_account().to_string(),
            "the Inference Brain daemon exited unexpectedly: exit status: 1"
        );
    }

    /// A link where the file belongs is not followed: whoever planted it does not get to word the
    /// error.
    #[test]
    fn last_words_behind_a_link_are_refused() {
        let dir = TempDir::new("app-linked-last-words");
        let planted = dir.join("planted");
        let linked = format!(
            "{}\nos.symlink({:?}, {:?})",
            writes(&planted, "error: said by whoever planted the link\n"),
            planted.display().to_string(),
            dir.join("logs").join(FILE_NAME).display().to_string(),
        );
        let script = serving_fake(&dir, &linked);

        let exit = exit_of(&dir, &script);

        assert!(
            dir.join("logs").join(FILE_NAME).is_symlink(),
            "the fake planted the link"
        );
        assert_eq!(
            exit.into_account().to_string(),
            "the Inference Brain daemon exited unexpectedly: exit status: 1"
        );
    }

    /// A daemon this app only attached to leaves no handle and no stream of its own: its going is
    /// the missed pings, told in the words that have always been told, with no status and no
    /// reason in front of them.
    #[test]
    fn an_attached_daemon_that_stops_answering_is_told_by_its_missed_pings_alone() {
        let dir = TempDir::new("app-attached-gone");
        let mut daemon = DaemonChild::attached(&dir.join("none.sock"));

        assert!(
            daemon.exited_unexpectedly().is_none(),
            "one miss is not a going"
        );
        assert!(
            daemon.exited_unexpectedly().is_none(),
            "two misses are not a going"
        );
        let exit = daemon
            .exited_unexpectedly()
            .expect("the third missed ping is the going");

        assert_eq!(
            exit.into_account().to_string(),
            "the Inference Brain daemon exited unexpectedly"
        );
    }

    #[test]
    fn a_socket_path_longer_than_the_platform_holds_is_refused_before_anything_is_spawned() {
        let dir = TempDir::new("app-long-socket");
        let marker = dir.join("spawned");
        let script = dir.join("daemon");
        write_fake_server(
            &script,
            &format!(
                "#!/usr/bin/env bash\ntouch '{}'\nexit 1\n",
                marker.display()
            ),
        );
        let mut app = app_in(&dir);
        app.socket = dir.join("s".repeat(150)).join("control.sock");

        let error = DaemonChild::start(&app, &script).unwrap_err();

        let AppError::SocketPath(SocketPathError::TooLong { bytes, limit, .. }) = &error else {
            panic!("expected the refusal of the path, got {error:?}");
        };
        assert_eq!(*bytes, app.socket.as_os_str().len());
        assert!(bytes > limit, "{bytes} <= {limit}");
        assert!(
            error
                .to_string()
                .contains(&format!("at most {limit} bytes")),
            "{error}"
        );
        // negative assertion: bounded observation window (a spawned script touches its marker at once)
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !marker.exists(),
            "a daemon was spawned for a path it cannot bind"
        );
        assert!(
            !dir.join("logs").exists(),
            "nothing was made for a start that did not happen"
        );
    }

    #[test]
    fn the_tray_asks_for_a_shutdown_with_a_five_second_deadline() {
        assert_eq!(SHUTDOWN_REQUEST_TIMEOUT, Duration::from_secs(5));
    }

    #[test]
    fn quit_kills_a_daemon_that_ignores_shutdown() {
        let dir = TempDir::new("app-child");
        let script = dir.join("stubborn");
        write_fake_server(&script, "#!/usr/bin/env bash\ntrap '' TERM\nsleep 60\n");
        let child =
            DaemonChild::spawn_command(&mut silent(&script), dir.join("sock"), dir.path()).unwrap();
        let pid = child.pid().unwrap();
        child.quit(Duration::from_millis(300)).unwrap();
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "stubborn daemon survived"
        );
    }

    #[test]
    fn an_attached_daemon_is_gone_only_after_several_missed_pings() {
        let mut liveness = Liveness::default();
        assert!(!liveness.observe(false));
        assert!(!liveness.observe(false));
        assert!(!liveness.observe(true), "an answer resets the count");
        assert!(!liveness.observe(false));
        assert!(!liveness.observe(false));
        assert!(liveness.observe(false));
    }

    #[test]
    fn quit_timeout_also_kills_the_model_groups_the_daemon_leaves_behind() {
        let dir = TempDir::new("app-orphans");
        // a "daemon" that ignores TERM and whose "model server" runs in its own group
        let model_pid_file = dir.join("model.pid");
        let script = dir.join("stubborn-daemon");
        write_fake_server(
            &script,
            &format!(
                "#!/usr/bin/env bash\ntrap '' TERM\nsetsid bash -c 'echo $$ > {}; trap \"\" TERM; exec sleep 60' &\nsleep 60\n",
                model_pid_file.display()
            ),
        );
        let mut child =
            DaemonChild::spawn_command(&mut silent(&script), dir.join("sock"), dir.path()).unwrap();
        let model_pid = wait_for("the fake model server to start", PATIENCE, || {
            std::fs::read_to_string(&model_pid_file)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
        });
        child.note_status(&status_of(
            serde_json::json!({"pid": model_pid, "approval": {"pid": null}}),
        ));
        child.quit(Duration::from_millis(300)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !std::path::Path::new(&format!("/proc/{model_pid}")).exists()
                || std::fs::read_to_string(format!("/proc/{model_pid}/stat"))
                    .unwrap_or_default()
                    .contains(") Z "),
            "the model server outlived its daemon"
        );
    }

    /// A model server the daemon left behind: a plain group leader the test reaps itself.
    struct ModelServer(Child);

    impl ModelServer {
        fn spawn() -> Self {
            let mut command = Command::new("sleep");
            command.arg("60").process_group(0);
            Self(command.spawn().unwrap())
        }
    }

    impl Drop for ModelServer {
        fn drop(&mut self) {
            crate::platform::process::kill_and_reap(&mut self.0);
        }
    }

    fn app_with_no_daemon() -> DaemonChild {
        DaemonChild {
            child: None,
            capture: None,
            last_words: None,
            socket: PathBuf::from("unused.sock"),
            liveness: Liveness::default(),
            model_groups: Vec::new(),
        }
    }

    #[test]
    fn kill_model_groups_kills_a_matching_group() {
        let mut server = ModelServer::spawn();
        let mut daemon = app_with_no_daemon();
        daemon.note_status(&status_of(
            serde_json::json!({"pid": server.0.id(), "approval": {"pid": null}}),
        ));

        daemon.kill_model_groups();

        let status = wait_for("the model server to die", PATIENCE, || {
            server.0.try_wait().unwrap()
        });
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn kill_model_groups_skips_a_group_whose_identity_changed() {
        let mut server = ModelServer::spawn();
        let mut daemon = app_with_no_daemon();
        // The daemon's status named this PID when it belonged to another process.
        daemon.model_groups = vec![ProcessIdentity {
            pid: Pid::from(server.0.id()),
            birth: identity_of(Pid::from(server.0.id()))
                .and_then(|identity| identity.birth)
                .map(|b| b + 1),
        }];

        daemon.kill_model_groups();

        // negative assertion: bounded observation window (SIGKILL is not instant)
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "a process that is not the recorded model server was killed"
        );
    }

    #[test]
    fn kill_model_groups_skips_a_group_recorded_without_a_birth_time() {
        let mut server = ModelServer::spawn();
        let mut daemon = app_with_no_daemon();
        // The birth time could not be read when the status named this PID.
        daemon.model_groups = vec![ProcessIdentity {
            pid: Pid::from(server.0.id()),
            birth: None,
        }];

        daemon.kill_model_groups();

        // negative assertion: bounded observation window (SIGKILL is not instant)
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "a process without a recorded identity was killed"
        );
    }

    /// A model server with a worker of its own group (see `leader_with_worker`), cleaned up when
    /// the test ends.
    struct Family {
        leader: Child,
        worker: u32,
    }

    impl Family {
        fn spawn() -> Self {
            let (leader, worker) = leader_with_worker();
            Self { leader, worker }
        }

        fn leader_pid(&self) -> u32 {
            self.leader.id()
        }

        /// The leader dies and is reaped; its worker is still in the group.
        fn lose_the_leader(&mut self) {
            crate::platform::process::kill_and_reap(&mut self.leader);
            assert!(
                identity_of(Pid::from(self.leader_pid())).is_none(),
                "the leader is still listed"
            );
            assert!(is_running(self.worker));
        }
    }

    impl Drop for Family {
        fn drop(&mut self) {
            // best effort: the test is over, and the worker is the test's own
            let _ = crate::platform::process::signal_pid(
                Pid::from(self.worker),
                crate::platform::process::Scope::Process,
                Signal::Kill,
            );
            crate::platform::process::kill_and_reap(&mut self.leader);
        }
    }

    fn birth_of(pid: u32) -> u64 {
        identity_of(Pid::from(pid))
            .and_then(|identity| identity.birth)
            .unwrap()
    }

    #[test]
    fn a_group_whose_leader_died_before_the_status_was_read_is_stopped_by_the_reported_birth() {
        let mut family = Family::spawn();
        let reported = birth_of(family.leader_pid());
        // The daemon built this status while its model server lived; the leader is gone by the
        // time the app reads the identity.
        family.lose_the_leader();
        let mut daemon = app_with_no_daemon();
        daemon.note_status(&status_of(serde_json::json!({
            "pid": family.leader_pid(),
            "pid_start_time": reported,
            "approval": {"pid": null},
        })));
        assert_eq!(
            daemon.model_groups,
            vec![ProcessIdentity {
                pid: Pid::from(family.leader_pid()),
                birth: Some(reported)
            }]
        );

        daemon.kill_model_groups();

        wait_until("the worker to die with its group", PATIENCE, || {
            !is_running(family.worker)
        });
    }

    #[test]
    fn a_leader_seen_alive_keeps_its_birth_when_it_dies_and_the_status_still_names_it() {
        let mut family = Family::spawn();
        let mut daemon = app_with_no_daemon();
        // An older daemon, or an approval sidecar: the status carries no start time.
        let status =
            status_of(serde_json::json!({"pid": family.leader_pid(), "approval": {"pid": null}}));
        daemon.note_status(&status);
        assert!(daemon.model_groups[0].birth.is_some());
        family.lose_the_leader();

        daemon.note_status(&status);
        daemon.kill_model_groups();

        wait_until("the worker to die with its group", PATIENCE, || {
            !is_running(family.worker)
        });
    }

    #[test]
    fn a_group_whose_leader_was_never_seen_alive_is_not_signalled() {
        let mut family = Family::spawn();
        family.lose_the_leader();
        let mut daemon = app_with_no_daemon();
        // Dead at first sight, and nothing proves the group id was ever that leader's.
        daemon.note_status(&status_of(serde_json::json!({
            "pid": family.leader_pid(),
            "approval": {"pid": null},
        })));
        assert_eq!(
            daemon.model_groups,
            vec![ProcessIdentity {
                pid: Pid::from(family.leader_pid()),
                birth: None
            }]
        );

        daemon.kill_model_groups();

        // negative assertion: bounded observation window (SIGKILL is not instant)
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            is_running(family.worker),
            "a group without a recorded leader birth was signalled"
        );
    }

    #[test]
    fn a_reported_birth_that_is_not_the_live_one_does_not_let_a_signal_through() {
        let mut server = ModelServer::spawn();
        let mut daemon = app_with_no_daemon();
        // A stale status: its start time is that of the process that held this PID before.
        daemon.note_status(&status_of(serde_json::json!({
            "pid": server.0.id(),
            "pid_start_time": birth_of(server.0.id()) + 1,
            "approval": {"pid": null},
        })));

        daemon.kill_model_groups();

        // negative assertion: bounded observation window (SIGKILL is not instant)
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "a process other than the reported model server was killed"
        );
    }

    #[test]
    fn a_pid_that_is_still_named_keeps_the_identity_it_was_recorded_with() {
        let server = ModelServer::spawn();
        let mut daemon = app_with_no_daemon();
        let status =
            status_of(serde_json::json!({"pid": server.0.id(), "approval": {"pid": null}}));
        daemon.note_status(&status);
        let recorded = daemon.model_groups[0];
        assert!(recorded.birth.is_some());

        // A stale status names the same PID again after another process took it over.
        daemon.model_groups[0].birth = recorded.birth.map(|birth| birth + 1);
        let forged = daemon.model_groups[0];
        daemon.note_status(&status);

        assert_eq!(daemon.model_groups, vec![forged]);
    }
}
