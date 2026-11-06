//! The command that starts the idle supervisor, shared by the tray app (`app::daemon_child`) and
//! the desktop GUI (`product::service`). Both used to spell the argument list out themselves;
//! one builder keeps them from drifting apart. The caller still has to spawn it with
//! [`crate::platform::process::spawn_owned`] so the daemon dies with its owner.
//!
//! Two things are decided here for every caller. A socket path the platform cannot bind is
//! refused before any process exists ([`daemon_command`]). And the daemon's standard error is
//! piped, never discarded: the caller must hand the spawned child to
//! [`start_log::StartCapture::attach`], which keeps it in the log folder and answers why the
//! daemon died, because a daemon that fails in its first moments says so only there.
//!
//! A third, on Linux with a systemd user manager: the daemon is moved into a transient scope of
//! its own right after it is spawned ([`scope_line`], `platform::scope`). The app and the desktop
//! window run in the control group of the person's session, and a userspace out-of-memory killer
//! that picks a whole control group would take the gateway down with the desktop; in a scope of its
//! own, with the backends it starts in scopes of theirs, the daemon is a victim only on its own
//! account. A host without a user manager, or a manager that refuses, leaves the daemon where it
//! started and costs a line on the app's standard error, never the start.

use crate::platform::ipc::{SocketPathError, check_socket_path};
use crate::platform::process::{OwnedProcess, spawn_owned};
use crate::platform::scope::{
    Placement, ScopeError, ScopeRequest, ScopeRole, place_in_system_scope,
};
use crate::platform::stdio::error_line;
use crate::units::Pid;
use start_log::StartCapture;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) mod last_words;
pub(crate) mod start_log;

/// Where the idle daemon runs and which files it uses.
pub(crate) struct DaemonLaunch<'a> {
    /// The control binary.
    pub program: &'a Path,
    /// The model catalog.
    pub config: &'a Path,
    /// The control socket, also handed to the daemon as `INFERENCE_BRAIN_SOCKET`.
    pub socket: &'a Path,
    pub last_model_file: &'a Path,
    pub log_dir: &'a Path,
    /// The daemon's working directory, where the local overlay lives; the caller's when `None`.
    pub workdir: Option<&'a Path>,
    /// The `PATH` the daemon gets; the caller's when `None`.
    pub path_env: Option<OsString>,
}

/// `<program> --config <c> daemon --idle --socket <s> --last-model-file <l> --log-dir <d>`, with
/// no terminal attached: the daemon writes its own logs, and what it says on standard error
/// before they run is piped to the owner ([`start_log`]).
///
/// # Errors
///
/// [`SocketPathError`] when the socket path is longer than the platform's limit: the daemon
/// could only die on its first bind, so no process is made for it.
pub(crate) fn daemon_command(launch: &DaemonLaunch<'_>) -> Result<Command, SocketPathError> {
    check_socket_path(launch.socket)?;
    let mut command = Command::new(launch.program);
    command
        .arg("--config")
        .arg(launch.config)
        .args(["daemon", "--idle", "--socket"])
        .arg(launch.socket)
        .arg("--last-model-file")
        .arg(launch.last_model_file)
        .arg("--log-dir")
        .arg(launch.log_dir)
        .arg("--release-stderr")
        .env("INFERENCE_BRAIN_SOCKET", launch.socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(workdir) = launch.workdir {
        command.current_dir(workdir);
    }
    if let Some(path) = &launch.path_env {
        command.env("PATH", path);
    }
    Ok(command)
}

/// Spawns the command [`daemon_command`] built as an owned child (its own process group, dying with
/// its owner) and starts keeping its standard error in `log_dir`. The one place that spawns the idle
/// daemon and attaches the reader of the pipe the builder made, so a caller cannot start one without
/// the other: a daemon whose pipe nobody reads blocks on it. Once it is attached, the daemon is
/// moved into a systemd scope of its own where the host has a user manager (see the module).
///
/// # Errors
///
/// The spawn failed, or the thread that reads the pipe could not be started; the child is then
/// stopped, because it must not outlive the reader of its standard error.
pub(crate) fn spawn_idle(
    command: &mut Command,
    log_dir: &Path,
) -> io::Result<(OwnedProcess, Option<StartCapture>)> {
    let mut child = spawn_owned(command)?;
    match StartCapture::attach(&mut child, log_dir) {
        Ok(capture) => {
            if let Some(line) =
                scope_line(place_in_system_scope(&daemon_scope(child.id())), child.id())
            {
                error_line!("{line}");
            }
            Ok((child, capture))
        }
        Err(error) => {
            child.kill_and_reap();
            Err(error)
        }
    }
}

/// The request to put the daemon `pid` in a scope of its own.
fn daemon_scope(pid: Pid) -> ScopeRequest<'static> {
    ScopeRequest {
        role: ScopeRole::Daemon,
        label: "",
        pid,
        memory_high: None,
    }
}

/// The line the app says about the daemon's scope, if it has one to say: where the daemon runs now,
/// or why it stays where it started. A host without a user manager and a daemon that ended before
/// the move say nothing; neither is the person's business.
fn scope_line(outcome: Result<Placement, ScopeError>, pid: Pid) -> Option<String> {
    match outcome {
        Ok(placement) => Some(format!(
            "[inference-brain] daemon pid={pid} runs in its own systemd scope {}{}",
            placement.unit,
            placement.dropped_note()
        )),
        Err(error) if error.is_expected_absence() => None,
        Err(ScopeError::Gone { .. }) => None,
        Err(error) => Some(format!(
            "[inference-brain] daemon pid={pid} stays in the control group it started in: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::config::AppConfig;
    use crate::app::daemon_child::idle_daemon_command;
    use crate::platform::scope::Unavailable;
    use crate::product::{ProductPaths, idle_supervisor_command};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    fn env_of<'a>(command: &'a Command, key: &str) -> Option<&'a OsStr> {
        command
            .get_envs()
            .find(|(name, _)| *name == OsStr::new(key))
            .and_then(|(_, value)| value)
    }

    #[test]
    fn daemon_command_arguments_are_identical_for_tray_and_gui() {
        // An absolute root on every target: the tray resolves `config` to an absolute path, and
        // `/data/ib` has no drive on Windows.
        let paths = ProductPaths::from_root(std::env::temp_dir().join("data-ib"));
        let program = PathBuf::from("/opt/ib/ib");
        let app = AppConfig {
            config: paths.catalog.clone(),
            workdir: PathBuf::from("/work"),
            log_dir: paths.logs.clone(),
            last_model_file: paths.state.with_file_name("last-model"),
            socket: paths.socket.clone(),
            path_prepend: vec![PathBuf::from("/opt/cuda/bin")],
            ..AppConfig::default()
        };

        let tray = idle_daemon_command(&app, &program).unwrap();
        let gui = idle_supervisor_command(&paths, &paths.catalog, &program).unwrap();

        let expected: Vec<&OsStr> = vec![
            OsStr::new("--config"),
            app.config.as_os_str(),
            OsStr::new("daemon"),
            OsStr::new("--idle"),
            OsStr::new("--socket"),
            app.socket.as_os_str(),
            OsStr::new("--last-model-file"),
            app.last_model_file.as_os_str(),
            OsStr::new("--log-dir"),
            app.log_dir.as_os_str(),
            OsStr::new("--release-stderr"),
        ];
        assert_eq!(tray.get_args().collect::<Vec<_>>(), expected);
        assert_eq!(gui.get_args().collect::<Vec<_>>(), expected);
        assert_eq!(tray.get_program(), program.as_os_str());
        assert_eq!(gui.get_program(), program.as_os_str());
        for command in [&tray, &gui] {
            assert_eq!(
                env_of(command, "INFERENCE_BRAIN_SOCKET"),
                Some(app.socket.as_os_str())
            );
        }
    }

    #[test]
    fn working_directory_and_path_are_set_only_when_asked_for() {
        let bare = DaemonLaunch {
            program: Path::new("ib"),
            config: Path::new("c.toml"),
            socket: Path::new("s.sock"),
            last_model_file: Path::new("last"),
            log_dir: Path::new("logs"),
            workdir: None,
            path_env: None,
        };
        let command = daemon_command(&bare).unwrap();
        assert_eq!(command.get_current_dir(), None);
        assert_eq!(env_of(&command, "PATH"), None);

        let full = DaemonLaunch {
            workdir: Some(Path::new("/work")),
            path_env: Some("/opt/cuda/bin:/usr/bin".into()),
            ..bare
        };
        let command = daemon_command(&full).unwrap();
        assert_eq!(command.get_current_dir(), Some(Path::new("/work")));
        assert_eq!(
            env_of(&command, "PATH"),
            Some(OsStr::new("/opt/cuda/bin:/usr/bin"))
        );
    }
    fn daemon_pid() -> Pid {
        Pid::from(4321)
    }

    #[test]
    fn the_daemon_is_asked_for_a_scope_named_after_no_model() {
        let request = daemon_scope(daemon_pid());

        assert_eq!(request.role, ScopeRole::Daemon);
        assert_eq!(request.pid, daemon_pid());
        assert_eq!(request.memory_high, None, "the daemon is not limited");
    }

    #[test]
    fn a_placed_daemon_says_where_it_runs() {
        let line = scope_line(
            Ok(Placement {
                unit: "inference-brain-daemon-4321.scope".into(),
                dropped: Vec::new(),
            }),
            daemon_pid(),
        );

        assert_eq!(
            line.as_deref(),
            Some(
                "[inference-brain] daemon pid=4321 runs in its own systemd scope inference-brain-daemon-4321.scope"
            )
        );
    }

    #[test]
    fn a_host_without_a_user_manager_and_a_daemon_that_ended_say_nothing() {
        for outcome in [
            ScopeError::Unavailable(Unavailable::Disabled),
            ScopeError::Unavailable(Unavailable::TestProcess),
            ScopeError::Gone {
                pid: daemon_pid(),
                unit: "inference-brain-daemon-4321.scope".into(),
            },
        ] {
            assert_eq!(scope_line(Err(outcome), daemon_pid()), None);
        }
    }

    #[test]
    fn a_refusal_of_a_user_manager_that_was_there_is_a_line_and_not_a_failed_start() {
        let line = scope_line(
            Err(ScopeError::NotMoved {
                unit: "inference-brain-daemon-4321.scope".into(),
                pid: daemon_pid(),
                found: "session-2.scope".into(),
            }),
            daemon_pid(),
        )
        .expect("a line");

        assert!(
            line.contains("stays in the control group it started in")
                && line.contains("session-2.scope"),
            "{line}"
        );
    }
}
