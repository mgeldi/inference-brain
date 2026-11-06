//! Why the tray app, the headless app or the hibernation editor failed. The `Display` text of
//! every variant is the message the app produced before its errors were typed (`ib app` prints
//! it as `error: <text>`, the tray shows it in a notification); `app::error::tests` pins each
//! one.
use crate::args::ArgsError;
use crate::config::ConfigError;
use crate::daemon_launch::start_log::{exit_account, exit_tail};
use crate::hibernation_policy::PolicyError;
use crate::platform::ipc::SocketPathError;
use crate::platform::signals::SignalError;
use crate::protocol::error::ClientError;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppError {
    #[error(transparent)]
    Args(#[from] ArgsError),
    #[error("unknown app argument: {argument}")]
    UnknownArgument { argument: String },
    /// The catalog `--check-config` loads does not load.
    #[error(transparent)]
    Catalog(#[from] ConfigError),
    #[error(transparent)]
    Signals(#[from] SignalError),
    #[error("locate own binary: {0}")]
    LocateBinary(#[source] io::Error),
    /// A file operation whose text has always been the operating system's alone.
    #[error(transparent)]
    Io(#[from] io::Error),

    // ---- app.toml
    #[error("{}: {source}", path.display())]
    ReadConfig {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {source}", path.display())]
    ParseConfig {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error(transparent)]
    SerializeConfig(toml::ser::Error),
    #[error("{}: {source}", path.display())]
    WriteConfig {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("no terminal configured (set $TERMINAL or terminal in app.toml)")]
    NoTerminal,

    // ---- one app per user
    #[error("{}: {source}", path.display())]
    LockDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {source}", path.display())]
    OpenLock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the Inference Brain app is already running (lock {})", path.display())]
    AlreadyRunning { path: PathBuf },

    // ---- the daemon the app owns
    #[error("start the Inference Brain daemon: {0}")]
    StartDaemon(#[source] io::Error),
    /// The control socket path is longer than the platform's socket address holds, so no daemon
    /// is started for it.
    #[error(transparent)]
    SocketPath(#[from] SocketPathError),
    /// The daemon exited before it answered. `reason` is the last meaningful line of its standard
    /// error (`daemon_launch::start_log::reason_of`), or, when that stream was released and its
    /// tail gives nothing, the headline of the last words the daemon left
    /// (`daemon_launch::last_words`); `log` is the file that holds the standard error.
    #[error("the Inference Brain daemon exited during start: {}", exit_account(.status, .reason.as_deref()))]
    DaemonExitedDuringStart {
        status: ExitStatus,
        reason: Option<String>,
        log: Option<PathBuf>,
    },
    #[error("the Inference Brain daemon did not answer on {} within {seconds} s", socket.display())]
    DaemonSilent { socket: PathBuf, seconds: u64 },
    #[error("the start of the Inference Brain daemon was cancelled by a stop")]
    DaemonStartCancelled,
    #[error("the attached Inference Brain daemon did not shut down within {seconds} s")]
    AttachedDaemonStuck { seconds: u64 },
    /// The daemon stopped on its own after it had answered: the app's poll found it. `status` is
    /// there for a daemon this app started (an attached one leaves no handle), and `reason` is the
    /// headline of the last words that daemon left in its log folder
    /// (`daemon_launch::last_words`), `None` when it left none of this run.
    #[error("the Inference Brain daemon exited unexpectedly{}", exit_tail(.status.as_ref(), .reason.as_deref()))]
    DaemonExited {
        status: Option<ExitStatus>,
        reason: Option<String>,
    },

    // ---- calls to the daemon
    /// The daemon refused. `message` is what the tray shows for it: the daemon's own error text,
    /// else the status. The refusal ends the story, so it has no source.
    #[error("{message}")]
    Refused { message: String },
    /// The call did not complete: no connection, a deadline, a malformed or oversized reply.
    #[error(transparent)]
    Daemon(ClientError),
    #[error("read hibernation settings: {0}")]
    ReadHibernationSettings(#[source] serde_json::Error),
    #[error(transparent)]
    Policy(#[from] PolicyError),
    #[cfg(all(feature = "tray", unix))]
    #[error("hibernation settings worker stopped")]
    HibernationWorkerStopped,

    // ---- start at login
    #[cfg(unix)]
    #[error("{}: {source}", path.display())]
    AutostartDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error("{}: {source}", path.display())]
    AutostartEntry {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error("{}: not made by Inference Brain, so it was left as it is", path.display())]
    AutostartForeignEntry { path: PathBuf },
    #[error("this copy runs from a build folder, so it writes no autostart entry")]
    AutostartBuildFolder,
    #[cfg(unix)]
    #[error("no absolute autostart directory ({}): neither XDG_CONFIG_HOME nor HOME names one", path.display())]
    AutostartNoDirectory { path: PathBuf },
    #[cfg(windows)]
    #[error("open current-user autostart: {code}")]
    RegistryOpen { code: u32 },
    #[cfg(windows)]
    #[error("update current-user autostart: {code}")]
    RegistryUpdate { code: u32 },

    // ---- the tray
    #[cfg(all(feature = "tray", unix))]
    #[error(transparent)]
    Icons(#[from] crate::app::icons::IconError),
    #[cfg(all(feature = "tray", unix))]
    #[error("tray: {0}")]
    Tray(#[source] ksni::Error),
    /// The tray's "Open Inference Brain" found no program to start (it was there when the menu was
    /// drawn and is gone now, or `INFERENCE_BRAIN_DESKTOP_BIN` names a file that is not there).
    #[cfg(all(feature = "tray", unix))]
    #[error(
        "the Inference Brain window is not installed ({name} was not found; scripts/install-app.sh installs it, INFERENCE_BRAIN_DESKTOP_BIN names it)"
    )]
    NoDesktopWindow { name: &'static str },
}

/// Why an answer typed into the hibernation form is refused. The text is the prompt the form
/// prints before it asks again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum InvalidAnswer {
    #[error("Enter on or off")]
    OnOrOff,
    #[error("Enter a positive whole number")]
    PositiveWholeNumber,
    #[error("Enter a positive number of minutes that fits a duration")]
    Minutes,
    #[error("Enter a positive GiB value with at most 9 decimal places")]
    Gib,
    #[error("Enter unload or keep")]
    UnloadOrKeep,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn io() -> io::Error {
        io::Error::other("denied")
    }

    fn path() -> PathBuf {
        PathBuf::from("/home/me/app.toml")
    }

    fn exit_status(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw(code.cast_unsigned())
        }
    }

    #[test]
    fn error_text_is_unchanged() {
        let parse =
            toml::from_str::<crate::app::config::AppConfig>("autostart = \"maybe\"\n").unwrap_err();
        let parse_text = parse.to_string();
        let write = toml::to_string(&toml::Value::Boolean(true)).unwrap_err();
        let write_text = write.to_string();
        let json = serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let json_text = json.to_string();
        let status = exit_status(1);
        let mut cases = vec![
            (
                AppError::Args(ArgsError::MissingValue {
                    name: "--app-config".into(),
                }),
                "option --app-config needs a value".to_owned(),
            ),
            (
                AppError::UnknownArgument {
                    argument: "--bogus".into(),
                },
                "unknown app argument: --bogus".to_owned(),
            ),
            (
                AppError::LocateBinary(io()),
                "locate own binary: denied".to_owned(),
            ),
            (AppError::Io(io()), "denied".to_owned()),
            (
                AppError::ReadConfig {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::ParseConfig {
                    path: path(),
                    source: parse,
                },
                format!("/home/me/app.toml: {parse_text}"),
            ),
            (AppError::SerializeConfig(write), write_text),
            (
                AppError::WriteConfig {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::NoTerminal,
                "no terminal configured (set $TERMINAL or terminal in app.toml)".to_owned(),
            ),
            (
                AppError::LockDirectory {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::OpenLock {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::AlreadyRunning { path: path() },
                "the Inference Brain app is already running (lock /home/me/app.toml)".to_owned(),
            ),
            (
                AppError::StartDaemon(io()),
                "start the Inference Brain daemon: denied".to_owned(),
            ),
            (
                AppError::DaemonExitedDuringStart {
                    status,
                    reason: None,
                    log: None,
                },
                format!("the Inference Brain daemon exited during start: {status}"),
            ),
            (
                AppError::DaemonExitedDuringStart {
                    status,
                    reason: Some("bind /run/ib.sock: path must be shorter than SUN_LEN".into()),
                    log: Some("/logs/daemon-start.log".into()),
                },
                format!(
                    "the Inference Brain daemon exited during start: bind /run/ib.sock: path must be shorter than SUN_LEN ({status})"
                ),
            ),
            (
                AppError::SocketPath(SocketPathError::TooLong {
                    path: "/run/ib.sock".into(),
                    bytes: 140,
                    limit: 107,
                }),
                "the control socket path /run/ib.sock is 140 bytes long, and a socket path can have at most 107 bytes on this platform; use a shorter one (the `socket` setting of app.toml, --socket, or INFERENCE_BRAIN_SOCKET)".to_owned(),
            ),
            (
                AppError::DaemonSilent {
                    socket: "/run/ib.sock".into(),
                    seconds: 10,
                },
                "the Inference Brain daemon did not answer on /run/ib.sock within 10 s".to_owned(),
            ),
            (
                AppError::DaemonStartCancelled,
                "the start of the Inference Brain daemon was cancelled by a stop".to_owned(),
            ),
            (
                AppError::AttachedDaemonStuck { seconds: 150 },
                "the attached Inference Brain daemon did not shut down within 150 s".to_owned(),
            ),
            (
                AppError::DaemonExited {
                    status: None,
                    reason: None,
                },
                "the Inference Brain daemon exited unexpectedly".to_owned(),
            ),
            (
                AppError::DaemonExited {
                    status: Some(status),
                    reason: None,
                },
                format!("the Inference Brain daemon exited unexpectedly: {status}"),
            ),
            (
                AppError::DaemonExited {
                    status: Some(status),
                    reason: Some("the model server closed its port".into()),
                },
                format!(
                    "the Inference Brain daemon exited unexpectedly: the model server closed its port ({status})"
                ),
            ),
            (
                AppError::ReadHibernationSettings(json),
                format!("read hibernation settings: {json_text}"),
            ),
        ];
        #[cfg(all(feature = "tray", unix))]
        cases.extend([
            (
                AppError::HibernationWorkerStopped,
                "hibernation settings worker stopped".to_owned(),
            ),
            (
                AppError::NoDesktopWindow {
                    name: "inference-brain",
                },
                "the Inference Brain window is not installed (inference-brain was not found; scripts/install-app.sh installs it, INFERENCE_BRAIN_DESKTOP_BIN names it)".to_owned(),
            ),
        ]);
        #[cfg(unix)]
        cases.extend([
            (
                AppError::AutostartDirectory {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::AutostartEntry {
                    path: path(),
                    source: io(),
                },
                "/home/me/app.toml: denied".to_owned(),
            ),
            (
                AppError::AutostartForeignEntry { path: path() },
                "/home/me/app.toml: not made by Inference Brain, so it was left as it is"
                    .to_owned(),
            ),
            (
                AppError::AutostartNoDirectory { path: path() },
                "no absolute autostart directory (/home/me/app.toml): neither XDG_CONFIG_HOME nor HOME names one"
                    .to_owned(),
            ),
        ]);
        cases.push((
            AppError::AutostartBuildFolder,
            "this copy runs from a build folder, so it writes no autostart entry".to_owned(),
        ));
        #[cfg(windows)]
        cases.extend([
            (
                AppError::RegistryOpen { code: 5 },
                "open current-user autostart: 5".to_owned(),
            ),
            (
                AppError::RegistryUpdate { code: 5 },
                "update current-user autostart: 5".to_owned(),
            ),
        ]);
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn a_refusal_shows_the_daemons_message_and_a_failed_call_the_clients() {
        let refusal = ClientError::Status(crate::http_lite::StatusReply {
            code: 409,
            status_line: "HTTP/1.1 409 Conflict".into(),
            body: r#"{"error":"GPU is lent"}"#.into(),
        });
        let error = AppError::daemon(refusal);
        assert!(matches!(error, AppError::Refused { .. }), "{error:?}");
        assert_eq!(error.to_string(), "GPU is lent");
        assert!(error.source().is_none());

        let timeout =
            AppError::daemon(ClientError::Transport(crate::http_lite::HttpError::Timeout));
        assert!(matches!(timeout, AppError::Daemon(_)), "{timeout:?}");
        assert_eq!(timeout.to_string(), "request deadline exceeded");
    }

    #[test]
    fn form_answers_are_refused_with_these_prompts() {
        for (error, text) in [
            (InvalidAnswer::OnOrOff, "Enter on or off"),
            (
                InvalidAnswer::PositiveWholeNumber,
                "Enter a positive whole number",
            ),
            (
                InvalidAnswer::Minutes,
                "Enter a positive number of minutes that fits a duration",
            ),
            (
                InvalidAnswer::Gib,
                "Enter a positive GiB value with at most 9 decimal places",
            ),
            (InvalidAnswer::UnloadOrKeep, "Enter unload or keep"),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }
}
