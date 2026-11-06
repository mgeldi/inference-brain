//! Why the daemon could not serve, and why one control connection failed. The `Display` text of
//! every variant is the message the daemon printed before the types existed (`ib daemon` prints
//! it as `error: <text>`); `daemon::error::tests` pins each one. A connection error reaches the
//! operator's terminal only, never the client, whose view of a failure is the reply it was sent.

use crate::args::ArgsError;
use crate::context_probe::ProbeError;
use crate::hibernation_policy::PolicyError;
use crate::inference_gateway::ListenError;
use crate::model_history::HistoryError;
use crate::platform::ipc::SocketPathError;
use crate::platform::signals::SignalError;
use crate::supervisor::{StopFailure, SupervisorError};
use std::fmt;
use std::io;
use std::path::PathBuf;

/// Why serving one control connection failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnectionError {
    #[error("write response: {0}")]
    WriteResponse(#[source] io::Error),
    #[error("the control plane has no /status snapshot")]
    NoStatusSnapshot,
    #[error("write stream headers: {0}")]
    WriteStreamHeaders(#[source] io::Error),
    #[error("write stream snapshot: {0}")]
    WriteStreamSnapshot(#[source] io::Error),
    #[error("clone accepted control connection: {0}")]
    Clone(#[source] io::Error),
    #[error("spawn control connection handler: {0}")]
    SpawnHandler(#[source] io::Error),
}

/// Why the daemon could not start, could not keep serving the control socket, or could not stop
/// what it started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DaemonError {
    /// An option of `ib daemon` is malformed.
    #[error(transparent)]
    Args(#[from] ArgsError),
    #[error(transparent)]
    Signals(#[from] SignalError),
    /// The control socket and its lock could not be set up.
    #[error(transparent)]
    Bind(#[from] BindError),
    #[error("set nonblocking {}: {source}", path.display())]
    SetNonblocking {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Policy(#[from] PolicyError),
    /// The public inference port could not be served.
    #[error(transparent)]
    Gateway(#[from] ListenError),
    /// The gateway could not be handed to the supervisor.
    #[error(transparent)]
    ConfigureGateway(SupervisorError),
    /// The OS gave no random bytes for the gateway's bearer token: a token-mode port cannot
    /// stand without a token, and the daemon says so at its door.
    #[error("gateway bearer token: the operating system gave no random bytes: {source}")]
    GatewayEntropy {
        #[source]
        source: std::io::Error,
    },
    /// The context probe did not stop at shutdown.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    #[error("exit watchdog thread panicked")]
    WatchdogPanicked,
    #[error("performance collector thread panicked")]
    CollectorPanicked,
    #[error("remembered-model resume thread panicked")]
    ResumePanicked,
    #[error("energy sampler thread panicked")]
    EnergySamplerPanicked,
    #[error("model history save failed during shutdown: {0}")]
    HistoryFlush(#[source] HistoryError),
    #[error("energy history save failed during shutdown: {0}")]
    EnergyFlush(#[source] crate::energy::EnergyError),
    /// What ended the serving loop.
    #[error(transparent)]
    Serving(#[from] ServeFailure),
    /// What the supervisor could not stop at shutdown.
    #[error(transparent)]
    Stopping(#[from] StopFailures),
    /// Both: the serving loop ended on a failure and the children could not all be stopped.
    #[error("{serving}; {stopping}")]
    ServingAndStopping {
        serving: ServeFailure,
        stopping: StopFailures,
    },
}

/// Why the loop that accepts control connections ended.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ServeFailure {
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error("accept: {0}")]
    Accept(#[source] io::Error),
}

/// The failures of `Supervisor::shutdown`, in the order they happened.
#[derive(Debug)]
pub(crate) struct StopFailures(pub(crate) Vec<StopFailure>);

impl fmt::Display for StopFailures {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, failure) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{failure}")?;
        }
        Ok(())
    }
}

impl std::error::Error for StopFailures {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0
            .first()
            .map(|failure| failure as &(dyn std::error::Error + 'static))
    }
}

/// Why the control socket could not be bound: the runtime directory, the daemon lock, the socket
/// that may already be there, and the permissions of what is created.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BindError {
    /// The socket path is longer than a socket address holds: refused before a directory or a
    /// lock is made for it, with the limit named.
    #[error(transparent)]
    SocketPath(#[from] SocketPathError),
    #[error("control socket requires a parent directory")]
    NoParent,
    /// The control directory is a link, another user's, or open to others (a per-user default
    /// location: to anybody; a named one: for writing): it is refused, not repaired. The text
    /// names the way out, because a directory in a shared place cannot always be removed.
    #[cfg(unix)]
    #[error(
        "{0}; remove or fix it as its owner (or root), or set INFERENCE_BRAIN_SOCKET (or pass --socket) to a path in a directory of your own"
    )]
    UserDirectory(crate::platform::fs::UserDirError),
    #[error("inference-brain daemon is already running on {}", socket.display())]
    AlreadyRunning { socket: PathBuf },
    #[error(transparent)]
    Lock(#[from] LockError),
    #[cfg(unix)]
    #[error("remove stale socket {}: {source}", socket.display())]
    RemoveStaleSocket {
        socket: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error("refusing to replace a non-socket or foreign socket path")]
    NotOurSocket,
    #[cfg(unix)]
    #[error("inspect socket {}: {source}", socket.display())]
    InspectSocket {
        socket: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error("bind {}: {source}", socket.display())]
    Bind {
        socket: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error(transparent)]
    SecureSocket(io::Error),
    #[cfg(windows)]
    #[error("private control directory: {0}")]
    PrivateDirectory(#[source] io::Error),
    #[cfg(windows)]
    #[error("refusing to replace a non-socket control path")]
    NotAnEndpoint,
    #[cfg(windows)]
    #[error(transparent)]
    OpenEndpoint(io::Error),
    #[cfg(windows)]
    #[error(transparent)]
    RemoveEndpoint(io::Error),
    #[cfg(windows)]
    #[error(transparent)]
    InspectEndpoint(io::Error),
    #[cfg(windows)]
    #[error("bind private control socket: {0}")]
    BindPrivate(#[source] io::Error),
}

/// Why the daemon lock could not be taken.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LockError {
    #[cfg(unix)]
    #[error("open daemon lock {}: {source}", path.display())]
    Open {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(windows)]
    #[error("open daemon lock: {0}")]
    Open(#[source] io::Error),
    #[cfg(unix)]
    #[error(transparent)]
    Inspect(io::Error),
    #[cfg(unix)]
    #[error("daemon lock must be a regular file owned exclusively by this user")]
    NotPrivate,
    #[cfg(unix)]
    #[error(transparent)]
    Secure(io::Error),
    #[error("inference-brain daemon is already running for {}", socket.display())]
    Held { socket: PathBuf },
    #[cfg(unix)]
    #[error("lock daemon file {}: {source}", path.display())]
    Lock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(windows)]
    #[error("lock daemon file: {0}")]
    Lock(#[source] io::Error),
    #[cfg(unix)]
    #[error("truncate daemon lock {}: {source}", path.display())]
    Truncate {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(unix)]
    #[error("write daemon lock {}: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(windows)]
    #[error(transparent)]
    Truncate(io::Error),
    #[cfg(windows)]
    #[error(transparent)]
    Write(io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn io() -> io::Error {
        io::Error::other("denied")
    }

    fn path(name: &str) -> PathBuf {
        PathBuf::from(format!("/run/ib/{name}"))
    }

    #[test]
    fn error_text_is_unchanged() {
        let cases = [
            (
                ConnectionError::WriteResponse(io()),
                "write response: denied",
            ),
            (
                ConnectionError::NoStatusSnapshot,
                "the control plane has no /status snapshot",
            ),
            (
                ConnectionError::WriteStreamHeaders(io()),
                "write stream headers: denied",
            ),
            (
                ConnectionError::WriteStreamSnapshot(io()),
                "write stream snapshot: denied",
            ),
            (
                ConnectionError::Clone(io()),
                "clone accepted control connection: denied",
            ),
            (
                ConnectionError::SpawnHandler(io()),
                "spawn control connection handler: denied",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    fn stopped() -> StopFailures {
        StopFailures(vec![
            StopFailure::Model(SupervisorError::CacheRestoreUnfinished),
            StopFailure::Approval(SupervisorError::ShuttingDown),
        ])
    }

    #[test]
    fn daemon_error_text_is_unchanged() {
        let cases = [
            (
                DaemonError::Args(ArgsError::MissingValue {
                    name: "--log-dir".into(),
                }),
                "option --log-dir needs a value",
            ),
            (
                DaemonError::SetNonblocking {
                    path: path("control.sock"),
                    source: io(),
                },
                "set nonblocking /run/ib/control.sock: denied",
            ),
            (
                DaemonError::WatchdogPanicked,
                "exit watchdog thread panicked",
            ),
            (
                DaemonError::CollectorPanicked,
                "performance collector thread panicked",
            ),
            (
                DaemonError::ResumePanicked,
                "remembered-model resume thread panicked",
            ),
            (
                DaemonError::EnergySamplerPanicked,
                "energy sampler thread panicked",
            ),
            (
                DaemonError::EnergyFlush(crate::energy::EnergyError::Write {
                    path: path("2026-11-01.json"),
                    source: io(),
                }),
                "energy history save failed during shutdown: cannot write /run/ib/2026-11-01.json: denied",
            ),
            (
                DaemonError::Serving(ServeFailure::Accept(io())),
                "accept: denied",
            ),
            (
                DaemonError::Serving(ServeFailure::Connection(ConnectionError::NoStatusSnapshot)),
                "the control plane has no /status snapshot",
            ),
            (
                DaemonError::Stopping(stopped()),
                "stopping the model failed during shutdown: prompt cache restore did not finish before stop deadline; stopping the approval sidecar failed during shutdown: daemon is shutting down",
            ),
            (
                DaemonError::ServingAndStopping {
                    serving: ServeFailure::Accept(io()),
                    stopping: StopFailures(vec![StopFailure::Model(SupervisorError::ShuttingDown)]),
                },
                "accept: denied; stopping the model failed during shutdown: daemon is shutting down",
            ),
            (
                DaemonError::Bind(BindError::NoParent),
                "control socket requires a parent directory",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
        assert_eq!(StopFailures(Vec::new()).to_string(), "");
        assert!(stopped().source().is_some());
    }

    #[test]
    fn bind_and_lock_error_text_is_unchanged() {
        let socket = || path("control.sock");
        let mut cases = vec![
            (
                BindError::SocketPath(SocketPathError::TooLong {
                    path: path("control.sock"),
                    bytes: 140,
                    limit: 107,
                }),
                "the control socket path /run/ib/control.sock is 140 bytes long, and a socket path can have at most 107 bytes on this platform; use a shorter one (the `socket` setting of app.toml, --socket, or INFERENCE_BRAIN_SOCKET)".to_owned(),
            ),
            (
                BindError::NoParent,
                "control socket requires a parent directory".to_owned(),
            ),
            (
                BindError::AlreadyRunning { socket: socket() },
                "inference-brain daemon is already running on /run/ib/control.sock".to_owned(),
            ),
            (
                BindError::Lock(LockError::Held { socket: socket() }),
                "inference-brain daemon is already running for /run/ib/control.sock".to_owned(),
            ),
        ];
        #[cfg(unix)]
        cases.extend([
            (
                BindError::UserDirectory(crate::platform::fs::UserDirError::Foreign {
                    path: path("dir"),
                }),
                "refusing to use /run/ib/dir: it is owned by another user; remove or fix it as its owner (or root), or set INFERENCE_BRAIN_SOCKET (or pass --socket) to a path in a directory of your own".to_owned(),
            ),
            (
                BindError::RemoveStaleSocket {
                    socket: socket(),
                    source: io(),
                },
                "remove stale socket /run/ib/control.sock: denied".to_owned(),
            ),
            (
                BindError::NotOurSocket,
                "refusing to replace a non-socket or foreign socket path".to_owned(),
            ),
            (
                BindError::InspectSocket {
                    socket: socket(),
                    source: io(),
                },
                "inspect socket /run/ib/control.sock: denied".to_owned(),
            ),
            (
                BindError::Bind {
                    socket: socket(),
                    source: io(),
                },
                "bind /run/ib/control.sock: denied".to_owned(),
            ),
            (BindError::SecureSocket(io()), "denied".to_owned()),
            (
                BindError::Lock(LockError::Open {
                    path: path("control.sock.lock"),
                    source: io(),
                }),
                "open daemon lock /run/ib/control.sock.lock: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Inspect(io())),
                "denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::NotPrivate),
                "daemon lock must be a regular file owned exclusively by this user".to_owned(),
            ),
            (
                BindError::Lock(LockError::Secure(io())),
                "denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Lock {
                    path: path("control.sock.lock"),
                    source: io(),
                }),
                "lock daemon file /run/ib/control.sock.lock: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Truncate {
                    path: path("control.sock.lock"),
                    source: io(),
                }),
                "truncate daemon lock /run/ib/control.sock.lock: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Write {
                    path: path("control.sock.lock"),
                    source: io(),
                }),
                "write daemon lock /run/ib/control.sock.lock: denied".to_owned(),
            ),
        ]);
        #[cfg(windows)]
        cases.extend([
            (
                BindError::PrivateDirectory(io()),
                "private control directory: denied".to_owned(),
            ),
            (
                BindError::NotAnEndpoint,
                "refusing to replace a non-socket control path".to_owned(),
            ),
            (BindError::OpenEndpoint(io()), "denied".to_owned()),
            (BindError::RemoveEndpoint(io()), "denied".to_owned()),
            (BindError::InspectEndpoint(io()), "denied".to_owned()),
            (
                BindError::BindPrivate(io()),
                "bind private control socket: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Open(io())),
                "open daemon lock: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Lock(io())),
                "lock daemon file: denied".to_owned(),
            ),
            (
                BindError::Lock(LockError::Truncate(io())),
                "denied".to_owned(),
            ),
            (BindError::Lock(LockError::Write(io())), "denied".to_owned()),
        ]);
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
