//! Why an `ib` command failed. `cli::main` prints it as `error: <text>` and exits 1; the
//! `Display` text of every variant is the message the command line printed before its errors
//! were typed, and `tests/cli_error_output.rs` pins the output of the real binary for the
//! failures a user can cause. `cli::error::tests` pins each variant.
use crate::app::error::AppError;
use crate::args::ArgsError;
use crate::config::ConfigError;
use crate::credentials::CredentialError;
use crate::daemon::error::DaemonError;
use crate::doctor::DoctorError;
use crate::host_performance::HostPerfError;
use crate::inference_gateway::ListenError;
use crate::launch::LaunchError;
#[cfg(windows)]
use crate::platform::paths::PathsError;
use crate::protocol::error::ClientError;
use crate::tui::error::TuiError;
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    // ---- dispatch
    #[cfg(windows)]
    #[error(transparent)]
    Paths(#[from] PathsError),
    #[error("current_dir: {0}")]
    CurrentDirectory(#[source] io::Error),
    #[error(transparent)]
    Args(#[from] ArgsError),
    #[error(
        "performance-run must be the first argument and takes no --config: it reads no catalog"
    )]
    PerformanceRunConfig,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("unknown command: {command}")]
    UnknownCommand { command: String },
    /// A command that takes no argument was given one (WIN-204): refused, with its usage line.
    #[error("ib {command} takes no argument, and `{extra}` was given; usage: {usage}")]
    UnexpectedArgument {
        command: String,
        extra: String,
        usage: String,
    },

    // ---- what a command runs
    #[error(transparent)]
    Doctor(#[from] DoctorError),
    #[error(transparent)]
    Daemon(#[from] DaemonError),
    #[error(transparent)]
    App(#[from] AppError),
    #[error(transparent)]
    Tui(#[from] TuiError),
    #[error(transparent)]
    Launch(#[from] LaunchError),
    #[error(transparent)]
    HostPerformance(#[from] HostPerfError),
    /// A `@credential:` value of the backend's environment could not be read; the text names the
    /// credential, never its value.
    #[error(transparent)]
    Credential(#[from] CredentialError),
    /// `ib gateway token` on a keyring that holds no token (R-M3-48): the words say what that
    /// means for the public port and what the operator can do, because a daemon that could not
    /// read the keyring generated no token — there is no value to print, and its token-mode port
    /// answers 503 `gateway_token_unavailable` to every request.
    #[error(
        "the OS keyring holds no `gateway-token`: no daemon has stored a bearer token for the public inference port, so a token-mode port answers 503 `gateway_token_unavailable` to every request. Unlock the keyring and start a daemon, then run this command again, or set `[settings].gateway_auth = \"off\"` and restart the daemon to serve the port on the loopback with no token"
    )]
    NoGatewayToken,

    // ---- the arguments of switch, launch, dry-run and mode
    #[error("invalid port: {port}")]
    InvalidPort { port: String },
    #[error("{command} needs a model")]
    NeedsModel { command: &'static str },
    #[error("--effective only applies to dry-run")]
    EffectiveNeedsDryRun,
    /// The port a launch is published on cannot be given the engine a private one behind the
    /// gateway (`dry-run --effective` of port 0).
    #[error(transparent)]
    Listen(#[from] ListenError),
    #[error("mode needs fast, coding, thinking, deep, instruct, or manual")]
    ModeNeeded,
    #[error("preset mode only accepts optional --preserve-thinking true|false")]
    PresetModeOptions,
    #[error("--preserve-thinking needs `true` or `false`")]
    PreserveThinkingValue,
    #[error("mode manual option {flag} needs a value")]
    ManualOptionNeedsValue { flag: String },
    #[error("manual mode needs at least one parameter")]
    ManualModeEmpty,
    #[error("{flag} needs a numeric value")]
    NeedsNumber { flag: String },
    #[error("{flag} needs an unsigned integer value")]
    NeedsUnsigned { flag: String },
    #[error("--reasoning needs `on` or `off`")]
    ReasoningValue,
    #[error("--reasoning-effort needs low, medium, or xhigh")]
    ReasoningEffortValue,
    #[error("unsupported manual mode option {flag}")]
    UnsupportedManualOption { flag: String },

    #[error(transparent)]
    Migrate(#[from] super::migrate::MigrateCommandError),
    #[error(transparent)]
    Profile(#[from] super::profile::ProfileCommandError),
    #[error(transparent)]
    ImportHistory(#[from] super::import_history::ImportCommandError),

    // ---- uninstall-data
    /// The person's folders could not be named (no data directory, no socket path).
    #[error(transparent)]
    DataPlaces(#[from] crate::product::ProductError),
    #[error("unknown uninstall-data option: {option} (it takes only --yes)")]
    UninstallDataOption { option: String },
    #[error("{left} folder(s) could not be deleted")]
    UninstallDataLeft { left: usize },

    // ---- performance-run
    #[error("performance-run requires -- COMMAND [ARGS...]")]
    PerformanceRunDelimiter,
    #[error("unknown performance-run option: {option}")]
    PerformanceRunOption { option: String },
    #[error("performance-run needs a command")]
    PerformanceRunCommand,

    // ---- the daemon's answers
    /// The daemon refused. `text` is what the command prints for it: the body the daemon sent,
    /// or, for the commands that quote the status line of a refusal, that line. The refusal ends
    /// the story, so it has no source.
    #[error("{text}")]
    Refused { text: String },
    /// The call did not complete: no connection, a deadline, a malformed or oversized reply.
    #[error(transparent)]
    Client(ClientError),

    // ---- the one-shot terminal session
    #[error("timed out waiting for daemon socket {}", socket.display())]
    DaemonNotReady { socket: PathBuf },
    #[error("daemon thread panicked")]
    DaemonThreadPanicked,
    /// Two failures of one session, as `<first>; <second>`.
    #[error("{first}; {second}")]
    Both {
        first: Box<CliError>,
        second: Box<CliError>,
    },
}

impl CliError {
    /// A failed call: a refusal is printed as the body the daemon sent, any other failure as the
    /// client reports it.
    pub(crate) fn reply(error: ClientError) -> Self {
        match error {
            ClientError::Status(reply) => Self::Refused { text: reply.body },
            other => Self::Client(other),
        }
    }

    /// A failed call of a command that quotes the status line of a refusal, as `ib shutdown` and
    /// `ib health` always have.
    pub(crate) fn quoted(error: ClientError) -> Self {
        match error {
            ClientError::Status(reply) => Self::Refused {
                text: reply.status_line,
            },
            other => Self::Client(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_lite::{HttpError, StatusReply};
    use std::error::Error;

    fn refusal() -> ClientError {
        ClientError::Status(StatusReply {
            code: 409,
            status_line: "HTTP/1.1 409 Conflict".into(),
            body: r#"{"error":"running"}"#.into(),
        })
    }

    #[test]
    fn error_text_is_unchanged() {
        let cases = vec![
            (
                CliError::CurrentDirectory(io::Error::other("denied")),
                "current_dir: denied".to_owned(),
            ),
            (
                CliError::Args(ArgsError::MissingValue {
                    name: "--config".into(),
                }),
                "option --config needs a value".to_owned(),
            ),
            (
                CliError::PerformanceRunConfig,
                "performance-run must be the first argument and takes no --config: it reads no catalog".to_owned(),
            ),
            (
                CliError::UnknownCommand {
                    command: "frobnicate".into(),
                },
                "unknown command: frobnicate".to_owned(),
            ),
            (
                CliError::UnexpectedArgument {
                    command: "status".into(),
                    extra: "extra".into(),
                    usage: "ib status".into(),
                },
                "ib status takes no argument, and `extra` was given; usage: ib status".to_owned(),
            ),
            (
                CliError::Credential(CredentialError::EmptyValue),
                "credential value cannot be empty".to_owned(),
            ),
            (
                CliError::InvalidPort { port: "abc".into() },
                "invalid port: abc".to_owned(),
            ),
            (
                CliError::NeedsModel { command: "switch" },
                "switch needs a model".to_owned(),
            ),
            (
                CliError::NeedsModel { command: "launch" },
                "launch needs a model".to_owned(),
            ),
            (
                CliError::EffectiveNeedsDryRun,
                "--effective only applies to dry-run".to_owned(),
            ),
            (
                CliError::Listen(ListenError::PublicPortZero),
                "public inference port must be nonzero".to_owned(),
            ),
            (
                CliError::ModeNeeded,
                "mode needs fast, coding, thinking, deep, instruct, or manual".to_owned(),
            ),
            (
                CliError::PresetModeOptions,
                "preset mode only accepts optional --preserve-thinking true|false".to_owned(),
            ),
            (
                CliError::PreserveThinkingValue,
                "--preserve-thinking needs `true` or `false`".to_owned(),
            ),
            (
                CliError::ManualOptionNeedsValue {
                    flag: "--temp".into(),
                },
                "mode manual option --temp needs a value".to_owned(),
            ),
            (
                CliError::ManualModeEmpty,
                "manual mode needs at least one parameter".to_owned(),
            ),
            (
                CliError::NeedsNumber {
                    flag: "--temp".into(),
                },
                "--temp needs a numeric value".to_owned(),
            ),
            (
                CliError::NeedsUnsigned {
                    flag: "--top-k".into(),
                },
                "--top-k needs an unsigned integer value".to_owned(),
            ),
            (
                CliError::ReasoningValue,
                "--reasoning needs `on` or `off`".to_owned(),
            ),
            (
                CliError::ReasoningEffortValue,
                "--reasoning-effort needs low, medium, or xhigh".to_owned(),
            ),
            (
                CliError::UnsupportedManualOption {
                    flag: "--bogus".into(),
                },
                "unsupported manual mode option --bogus".to_owned(),
            ),
            (
                CliError::PerformanceRunDelimiter,
                "performance-run requires -- COMMAND [ARGS...]".to_owned(),
            ),
            (
                CliError::PerformanceRunOption {
                    option: "--bogus".into(),
                },
                "unknown performance-run option: --bogus".to_owned(),
            ),
            (
                CliError::PerformanceRunCommand,
                "performance-run needs a command".to_owned(),
            ),
            (
                CliError::reply(refusal()),
                r#"{"error":"running"}"#.to_owned(),
            ),
            (
                CliError::reply(ClientError::Transport(HttpError::Timeout)),
                "request deadline exceeded".to_owned(),
            ),
            (
                CliError::quoted(refusal()),
                "HTTP/1.1 409 Conflict".to_owned(),
            ),
            (
                CliError::quoted(ClientError::Transport(HttpError::Timeout)),
                "request deadline exceeded".to_owned(),
            ),
            (
                CliError::DaemonNotReady {
                    socket: "/run/ib.sock".into(),
                },
                "timed out waiting for daemon socket /run/ib.sock".to_owned(),
            ),
            (
                CliError::DaemonThreadPanicked,
                "daemon thread panicked".to_owned(),
            ),
            (
                CliError::Both {
                    first: Box::new(CliError::DaemonNotReady {
                        socket: "/run/ib.sock".into(),
                    }),
                    second: Box::new(CliError::DaemonThreadPanicked),
                },
                "timed out waiting for daemon socket /run/ib.sock; daemon thread panicked"
                    .to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_only_error_text_is_unchanged() {
        assert_eq!(
            CliError::Paths(PathsError::UserIdentity(io::Error::other("denied"))).to_string(),
            "current-user IPC identity: denied"
        );
    }

    #[test]
    fn a_refusal_ends_the_chain_and_a_failed_call_keeps_its_own() {
        assert!(CliError::reply(refusal()).source().is_none());
        assert!(CliError::quoted(refusal()).source().is_none());
        let timeout = CliError::reply(ClientError::Transport(HttpError::Timeout));
        assert!(matches!(timeout, CliError::Client(_)));
    }

    #[test]
    fn a_pass_through_error_prints_the_message_of_its_cause_once() {
        use crate::app::error::AppError;
        use crate::daemon::error::{BindError, LockError};
        use crate::product::{ArchiveError, CatalogError, ProductError, StorageError};

        let io = || io::Error::other("a distinctive io failure");
        let json = || serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let toml_read = || "[broken".parse::<toml::Table>().unwrap_err();
        let toml_write = || toml::to_string(&toml::Value::Boolean(true)).unwrap_err();
        let http = || {
            reqwest::blocking::Client::new()
                .get("http://[::1")
                .build()
                .unwrap_err()
        };
        let unreachable =
            || ClientError::Transport(HttpError::Connect("connect /run/ib.sock: refused".into()));
        // Each error with the message of the cause it passes through.
        let mut cases: Vec<(Box<dyn Error>, String)> = vec![
            (Box::new(AppError::from(io())), io().to_string()),
            (
                Box::new(AppError::SerializeConfig(toml_write())),
                toml_write().to_string(),
            ),
            (
                Box::new(AppError::daemon(unreachable())),
                unreachable().to_string(),
            ),
            (Box::new(ArchiveError::from(io())), io().to_string()),
            (
                Box::new(ArchiveError::HttpClient(http())),
                http().to_string(),
            ),
            (
                Box::new(ArchiveError::Zip(zip::result::ZipError::FileNotFound)),
                zip::result::ZipError::FileNotFound.to_string(),
            ),
            (Box::new(CatalogError::Json(json())), json().to_string()),
            (
                Box::new(CatalogError::TomlSyntax(toml_read())),
                toml_read().to_string(),
            ),
            (
                Box::new(CatalogError::TomlWrite(toml_write())),
                toml_write().to_string(),
            ),
            (Box::new(ProductError::from(io())), io().to_string()),
            (Box::new(ProductError::Json(json())), json().to_string()),
            (
                Box::new(ProductError::ControlCall(crate::product::Cause::new(
                    unreachable(),
                ))),
                unreachable().to_string(),
            ),
            (
                Box::new(StorageError::Serialize(json())),
                json().to_string(),
            ),
            (
                Box::new(CliError::reply(unreachable())),
                unreachable().to_string(),
            ),
            (
                Box::new(CliError::quoted(unreachable())),
                unreachable().to_string(),
            ),
            (
                Box::new(crate::hibernation_policy::PolicyError::Serialize(json())),
                json().to_string(),
            ),
            (
                Box::new(crate::config_edit::ConfigEditError::Version(io())),
                io().to_string(),
            ),
            (
                Box::new(ConfigError::Toml(Box::new(toml_read()))),
                toml_read().to_string(),
            ),
            (
                Box::new(crate::control_http::RequestReadError::SetTimeout(io())),
                io().to_string(),
            ),
            (
                Box::new(crate::tui::DashboardRejection::NotJson(json())),
                json().to_string(),
            ),
        ];
        #[cfg(unix)]
        cases.push((
            Box::new(crate::credentials::CredentialError::Io(io())) as Box<dyn Error>,
            io().to_string(),
        ));
        #[cfg(windows)]
        cases.push((
            Box::new(crate::platform::ipc::IpcError::System(io())) as Box<dyn Error>,
            io().to_string(),
        ));
        #[cfg(unix)]
        cases.extend([
            (
                Box::new(BindError::Lock(LockError::Inspect(io()))) as Box<dyn Error>,
                io().to_string(),
            ),
            (Box::new(BindError::SecureSocket(io())), io().to_string()),
            (Box::new(LockError::Secure(io())), io().to_string()),
        ]);
        #[cfg(windows)]
        cases.extend([
            (
                Box::new(BindError::OpenEndpoint(io())) as Box<dyn Error>,
                io().to_string(),
            ),
            (Box::new(BindError::RemoveEndpoint(io())), io().to_string()),
            (Box::new(BindError::InspectEndpoint(io())), io().to_string()),
            (Box::new(LockError::Truncate(io())), io().to_string()),
            (Box::new(LockError::Write(io())), io().to_string()),
        ]);
        #[cfg(all(feature = "tray", unix))]
        cases.push((
            Box::new(crate::app::icons::IconError::Decode(
                png::DecodingError::IoError(io()),
            )),
            png::DecodingError::IoError(io()).to_string(),
        ));
        for (error, message) in &cases {
            assert!(!message.is_empty());
            assert_eq!(
                crate::testkit::error_chain(error.as_ref())
                    .matches(message.as_str())
                    .count(),
                1,
                "the message of the cause repeats down the chain of {error:?}: {}",
                crate::testkit::error_chain(error.as_ref())
            );
        }
    }
}
