//! Why a desktop call fails, in words a window can show.
//!
//! One `thiserror` enum for the whole module (style rule 3): every variant is a fact the shell can
//! name, its `Display` is the text the window shows, and a cause that belongs to a lower layer
//! rides along boxed as a [`Cause`], so the public API names no type that is private to the crate.
//! Nothing here branches on error text, and no variant carries a secret: the token door answers
//! with [`DesktopError::Token`], whose words name the keyring, never a value.

use super::preview::PreviewError;
use super::restart_guard::RestartBusy;
use crate::app::error::AppError;
use crate::platform::ipc::SocketPathError;
use crate::product::{AutostartIssue, Cause, LocateError};
use std::path::{Path, PathBuf};

/// What the desktop core answers when it cannot do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    /// The per-user app lock is held: the tray app, or another window, already owns a daemon.
    #[error(
        "Inference Brain is already running: the app lock at {} is held by the tray app or by \
         another desktop window. Open that window, or quit that app, before starting this one.",
        .path.display()
    )]
    AlreadyRunning {
        /// The lock that is held.
        path: PathBuf,
    },
    /// The lock could not be opened at all.
    #[error("cannot take the app lock at {}: {source}", .path.display())]
    App {
        /// The lock of this run.
        path: PathBuf,
        #[source]
        /// The app layer's own error.
        source: Cause,
    },
    /// The window is told to attach only, and no daemon answers on the socket.
    #[error(
        "no daemon answers on {}: attach-only was asked for, so none was started",
        .socket.display()
    )]
    NothingToAttach {
        /// The socket of this run.
        socket: PathBuf,
    },
    /// A fact of the daemon this core owns: it did not start, it went away, it would not stop.
    #[error("the daemon: {source}")]
    Daemon {
        #[source]
        /// The app layer's own error, kept whole.
        source: Cause,
    },
    /// The daemon this core started exited before it answered. `reason` is the last meaningful
    /// line of its standard error (`None` when it said nothing) and `log` the file that holds all
    /// of it, in the log folder the window's "Logs" button opens.
    #[error(
        "the daemon exited during start ({status}){}{}",
        reason_tail(.reason.as_deref()),
        log_tail(.log.as_deref())
    )]
    DaemonExitedDuringStart {
        /// How the daemon's process ended, as the operating system words it.
        status: String,
        /// What the daemon said last.
        reason: Option<String>,
        /// The file of the daemon's standard error.
        log: Option<PathBuf>,
    },
    /// The control socket path is longer than a socket address holds, so no daemon was started for
    /// it: it could only have died on its first bind.
    #[error(
        "the control socket path {} is {bytes} bytes long, and a socket path can have at most {limit} bytes on this platform: set a shorter `socket` in app.toml or INFERENCE_BRAIN_SOCKET",
        .path.display()
    )]
    SocketPathTooLong {
        /// The path from `app.toml` or the default.
        path: PathBuf,
        /// Its length in bytes.
        bytes: usize,
        /// The longest length the platform accepts.
        limit: usize,
    },
    /// The daemon answered a route, and not with what the route is defined to answer.
    #[error("the daemon's answer to {path} is not usable: {source}")]
    Control {
        /// The route that answered.
        path: String,
        #[source]
        /// The client's own error.
        source: Cause,
    },
    /// The read of a route answered nothing: no socket, no reply, a reply past its bound.
    #[error("cannot read {path} from the daemon: {source}")]
    Unreachable {
        /// The route that was read.
        path: String,
        #[source]
        /// The client's own error.
        source: Cause,
    },
    /// A product action was refused, cancelled, or is not one this build knows.
    #[error("the product service: {source}")]
    Product {
        #[source]
        /// The service's own error.
        source: Cause,
    },
    /// The OS keyring could not be asked, refused the store of a new value, or the door that
    /// writes the clipboard refused it.
    #[error("the gateway token is not available: {source}")]
    Token {
        #[source]
        /// The credential layer's own error.
        source: Cause,
    },
    /// The preferences file could not be read or written.
    #[error("cannot use the window preferences at {}: {source}", .path.display())]
    Prefs {
        /// `ui.toml` of this run.
        path: PathBuf,
        #[source]
        /// The file's own error.
        source: Cause,
    },
    /// `app.toml` could not be read.
    #[error("cannot read the app config at {}: {source}", .path.display())]
    Config {
        /// `app.toml` of this run.
        path: PathBuf,
        #[source]
        /// The app layer's own error.
        source: Cause,
    },
    /// The product service's files could not be opened at the root of this run.
    #[error("the product service cannot open its files at {}: {source}", .root.display())]
    ProductFiles {
        /// The root of the product's files.
        root: PathBuf,
        #[source]
        /// The service's own error.
        source: Cause,
    },
    /// The command came from a session start and the toggle is off: a plain reason to exit, not a
    /// failure a person should see as one.
    #[error("the session start asked for the window, and \"Start at login\" is off")]
    AutostartDisabled,
    /// The model catalog the daemon of this run loads is not there: `app.toml`'s `config` names a
    /// file that does not exist (a first run, or a mistyped path). The product service makes none
    /// on its own: the setup's own writes make the starter catalog (`catalog_link`, `Need::Setup`),
    /// every other write is refused with this, and the daemon cannot start before one exists.
    #[error(
        "there is no model catalog at {}: the daemon cannot start without one, and the setup \
         creates it",
        .path.display()
    )]
    CatalogMissing {
        /// The file `app.toml`'s `config` names, resolved against the working directory.
        path: PathBuf,
    },
    /// The catalog of this run is there and holds no model: the setup has made its starter and has
    /// no model yet, and the daemon cannot load a catalog without one. It is started with the first
    /// model, so a start before that is refused with the words of the setup, not left to exit.
    #[error(
        "the model catalog at {} holds no model yet: the daemon cannot start before the setup \
         has added one",
        .path.display()
    )]
    CatalogUnconfigured {
        /// The catalog `app.toml` names.
        path: PathBuf,
    },
    /// The window opened onto a daemon that was already running, and that daemon names no catalog
    /// of its own: its `GET /status` carries no `configuration.catalog_path`, which is what a daemon
    /// too old to name its catalog answers. A change to the catalog of `app.toml` might not reach it, and the
    /// core does not guess which file it runs.
    #[error(
        "the daemon on {} was already running when this window opened, and it does not say which \
         catalog it runs: a change to {} might not reach it, so the catalog is not edited from \
         here. Update that daemon, or stop it and let this window start its own, to edit a catalog \
         from here.",
        .socket.display(),
        .catalog.display()
    )]
    AttachedCatalogUnknown {
        /// The socket of the daemon that answered.
        socket: PathBuf,
        /// The catalog `app.toml` names, which is the one the edit would have changed.
        catalog: PathBuf,
    },
    /// The catalog the daemon runs is not the file the window was showing: the daemon was
    /// reloaded, restarted or replaced, and it names another file now. The window has been pointed
    /// at the new one, and the change that was asked for is not made: it was written for the file
    /// the window showed, and never lands in a file its author did not see.
    #[error(
        "the daemon runs {} now, and this window was showing {}: the window shows the new catalog \
         now. Check it, and make the change again.",
        .to.display(),
        .from.display()
    )]
    CatalogMoved {
        /// The catalog the window showed.
        from: PathBuf,
        /// The catalog the daemon names now.
        to: PathBuf,
    },
    /// The daemon names a catalog by a path that cannot be used from this process: a relative
    /// one, which would mean a different file here than it does to the daemon, or one with a `.`
    /// or `..` part, which is not the path the daemon opened.
    #[error(
        "the daemon on {} names its catalog as `{path}`, which is {why}: a path from the daemon \
         is used only when it is absolute and has no `.` or `..` part, so the catalog is not edited \
         from here",
        .socket.display()
    )]
    CatalogPathUnusable {
        /// The socket of the daemon that answered.
        socket: PathBuf,
        /// The path as the daemon sent it.
        path: String,
        /// What is wrong with it, in a few words.
        why: &'static str,
    },
    /// The daemon answers and says it runs without a catalog file: `configuration` is there and
    /// `catalog_path` is `null`. There is no file of the daemon's to edit.
    #[error(
        "the daemon on {} runs without a catalog file, so there is no catalog of its to edit from \
         here",
        .socket.display()
    )]
    DaemonWithoutCatalogFile {
        /// The socket of the daemon that answered.
        socket: PathBuf,
    },
    /// The window attached to a daemon that no longer answers, so the catalog it ran is not known.
    #[error(
        "no daemon answers on {} any more: the one this window attached to has gone, so the \
         catalog it ran is not known and is not edited from here. Start a daemon, or open the \
         window again once one is up.",
        .socket.display()
    )]
    AttachedDaemonSilent {
        /// The socket that answers nothing.
        socket: PathBuf,
    },
    /// A role is written to the user catalog the daemon layers over its catalog, and this daemon
    /// does not say which file that is (`user_catalog_path` of `GET /status`).
    #[error(
        "the daemon on {} does not say which user catalog it layers over its catalog, so a role \
         has no file to be written to from here. Update that daemon to set roles from this window.",
        .socket.display()
    )]
    UserCatalogUnknown {
        /// The socket of the daemon that answered.
        socket: PathBuf,
    },
    /// The catalog is a file of another user's: replacing it would give it to this one.
    #[error(
        "{} belongs to another user, so this window does not rewrite it: a rewrite would make it \
         this user's file",
        .path.display()
    )]
    CatalogNotOurs {
        /// The catalog the daemon runs.
        path: PathBuf,
    },
    /// The catalog cannot be opened for writing by this user.
    #[error("{} cannot be written by this user, so the catalog is not edited from here", .path.display())]
    CatalogReadOnly {
        /// The catalog the daemon runs.
        path: PathBuf,
    },
    /// The profile preview of a model row could not be made: the catalog does not read, the key is
    /// no row, an edit is refused. Its `Display` is the preview's own sentence.
    #[error(transparent)]
    Preview(#[from] PreviewError),
    /// The look for an engine's program in a folder could not be made: the engine is unknown, or
    /// the folder cannot be read. Its `Display` is the sentence of the lookup.
    #[error(transparent)]
    Locate(#[from] LocateError),
    /// The tuning recipes of this machine could not be read: a directory that cannot be opened, or
    /// a file the loader refuses (its words name the file and the field).
    #[error("the tuning recipes of this machine cannot be read: {source}")]
    Recipes {
        #[source]
        /// The loader's own error.
        source: Cause,
    },
    /// The window asked for the fit of a recipe this machine does not have.
    #[error("this machine has no tuning recipe `{id}`")]
    UnknownRecipe {
        /// The id the window sent.
        id: String,
    },
    /// The process has no signal handler: a session that ends is not heard by the shell, which is
    /// the one thing an owner of a daemon must know.
    #[error("cannot watch for the end of the session: {source}")]
    Signals {
        #[source]
        /// The platform's own reason.
        source: Cause,
    },
    /// The program to start as the daemon, and the program the "Start at login" entry names, is
    /// this executable: a process that cannot say where it lives cannot record itself as a session
    /// start.
    #[error("cannot find the program this run started from: {source}")]
    LocateBinary {
        #[source]
        /// The operating system's own reason.
        source: Cause,
    },
    /// The terminal the owner asked for is not there: no `terminal` in `app.toml` and no `$TERMINAL`,
    /// or the command the file names is not a program.
    #[error("cannot open a terminal for the dashboard: {source}")]
    Terminal {
        #[source]
        /// The app layer's own error.
        source: Cause,
    },
    /// The file manager or the terminal refused to start: a desktop session without the program, or
    /// a folder that is not there.
    #[error("cannot open {what} with {program}: {source}")]
    Open {
        /// The program the shell asked for.
        program: String,
        /// What it was to show: the folder, or the dashboard.
        what: String,
        #[source]
        /// The spawn's own error.
        source: Cause,
    },
    /// `app.toml` could not be written: the setup's first write pins the catalog it made there.
    #[error("cannot write the app config at {}: {source}", .path.display())]
    ConfigWrite {
        /// `app.toml` of this run.
        path: PathBuf,
        #[source]
        /// The app layer's own error.
        source: Cause,
    },
    /// The "Start at login" toggle could not be written: the XDG entry, `app.toml`, or the registry
    /// value on Windows.
    #[error("cannot change \"Start at login\" in {}: {source}", .path.display())]
    Autostart {
        /// `app.toml` of this run.
        path: PathBuf,
        /// Why, when the window has words for it: a file the product did not make is in the way,
        /// or this copy runs from a build folder. `None` for a failure of the disk.
        issue: Option<AutostartIssue>,
        #[source]
        /// The app layer's own error.
        source: Cause,
    },
    /// The window asked for an action it may not ask for: the shell owns the daemon, the token has
    /// its own door, and a raw route is not a vocabulary a window gets.
    #[error("the window may not ask for {action}: {reason}")]
    Refused {
        /// The action, by the name it has on the wire.
        action: &'static str,
        /// Why not, in a sentence.
        reason: &'static str,
    },
    /// A quit is already under way: the second is the Force stop, which is another call.
    #[error("Inference Brain is already stopping")]
    AlreadyStopping,
    /// The daemon cannot be started from here: attach-only was asked for, or a quit has begun.
    #[error("{reason}")]
    NoDaemonStart {
        /// The reason, as a sentence.
        reason: &'static str,
    },
    /// "Restart now" would cut off work that is under way: a GPU lease, a switch, a context probe or
    /// a job of the window. The daemon was left running; the words say what to wait for.
    #[error(transparent)]
    RestartBusy(#[from] RestartBusy),
    /// "Restart now" would replace a daemon this window did not start by one on another catalog:
    /// the daemon on the socket runs a catalog that is not the file of `app.toml`, which the new
    /// daemon would load. The daemon was left running.
    #[error(
        "the daemon on {} was not started by this window and runs {}, while a restart would start \
         one on {}: the catalog would change under it, so the daemon is left running. Restart it \
         where you started it, or stop it and start the one of this window.",
        .socket.display(),
        .runs.display(),
        .catalog.display()
    )]
    RestartOtherCatalog {
        /// The socket of the daemon that answered.
        socket: PathBuf,
        /// The catalog that daemon says it runs.
        runs: PathBuf,
        /// The catalog `app.toml` names, which a daemon of this window would load.
        catalog: PathBuf,
    },
    /// "Restart now" would replace a daemon this window did not start, and that daemon does not say
    /// which catalog it runs (an older daemon, one without a catalog file, a path that cannot be
    /// used from here), so it is not known to be the one a new daemon would load. It was left
    /// running.
    #[error(
        "the daemon on {} was not started by this window and does not say which catalog it runs, \
         while a restart would start one on {}: the catalog might change under it, so the daemon is \
         left running. Update it, restart it where you started it, or stop it and start the one of \
         this window.",
        .socket.display(),
        .catalog.display()
    )]
    RestartCatalogUnknown {
        /// The socket of the daemon that answered.
        socket: PathBuf,
        /// The catalog `app.toml` names, which a daemon of this window would load.
        catalog: PathBuf,
    },
    /// The render environment was asked for after the process had started threads: the change of
    /// an environment variable is only sound before the first one.
    #[error(
        "the render environment can only be set before any thread starts, and {threads} are running"
    )]
    EnvironmentTooLate {
        /// How many threads the process had.
        threads: usize,
    },
}

/// `: <reason>` when the daemon said one.
fn reason_tail(reason: Option<&str>) -> String {
    reason.map_or_else(String::new, |reason| format!(": {reason}"))
}

/// `. Its standard error is kept in <file>` when there is a file.
fn log_tail(log: Option<&Path>) -> String {
    log.map_or_else(String::new, |log| {
        format!(". Its standard error is kept in {}", log.display())
    })
}

/// Why a change to the catalog is refused, in the six ways a window words differently. The `word`
/// is what the shell sends beside the sentence of the core (`kind` of a rejected command).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogRefusal {
    /// The daemon on the socket was not started by this window and names no catalog this window may
    /// write: an older one, one without a catalog file, a path that cannot be used, no user catalog.
    Foreign,
    /// The catalog file is another user's, or cannot be opened for writing.
    File,
    /// The daemon this window attached to no longer answers.
    Silent,
    /// The daemon runs another catalog now than the one the window was showing.
    Moved,
    /// The catalog file is not there.
    Missing,
    /// The catalog file is there and holds no model, so no daemon can start on it yet.
    Unconfigured,
}

impl CatalogRefusal {
    /// The word a page branches on.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Foreign => "catalog_foreign",
            Self::File => "catalog_file",
            Self::Silent => "daemon_silent",
            Self::Moved => "catalog_moved",
            Self::Missing => "catalog_missing",
            Self::Unconfigured => "catalog_unconfigured",
        }
    }
}

impl std::fmt::Display for CatalogRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.word())
    }
}

impl DesktopError {
    /// Why this refusal of a change to the catalog is one, when it is: a window words each of the
    /// six in its own language instead of showing the `Display`, which names sockets and paths. A
    /// page branches on the [`CatalogRefusal::word`] and never on the text (rule 3).
    pub const fn catalog_refusal(&self) -> Option<CatalogRefusal> {
        match self {
            Self::AttachedCatalogUnknown { .. }
            | Self::DaemonWithoutCatalogFile { .. }
            | Self::CatalogPathUnusable { .. }
            | Self::UserCatalogUnknown { .. } => Some(CatalogRefusal::Foreign),
            Self::CatalogNotOurs { .. } | Self::CatalogReadOnly { .. } => {
                Some(CatalogRefusal::File)
            }
            Self::AttachedDaemonSilent { .. } => Some(CatalogRefusal::Silent),
            Self::CatalogMoved { .. } => Some(CatalogRefusal::Moved),
            Self::CatalogMissing { .. } => Some(CatalogRefusal::Missing),
            Self::CatalogUnconfigured { .. } => Some(CatalogRefusal::Unconfigured),
            _ => None,
        }
    }

    /// Why a refused "Start at login" toggle was refused, when the window has words for it
    /// (`AutostartIssue::refusal_word` is what the shell sends beside it).
    pub const fn autostart_issue(&self) -> Option<AutostartIssue> {
        match self {
            Self::Autostart { issue, .. } => *issue,
            _ => None,
        }
    }

    /// What a daemon start that failed means to the window: the exit with its reason and the
    /// refusal of a socket path that is too long have a variant of their own, so the shell words
    /// them in both languages; any other failure is kept whole.
    pub(crate) fn daemon_start(error: AppError) -> Self {
        match error {
            AppError::DaemonExitedDuringStart {
                status,
                reason,
                log,
            } => Self::DaemonExitedDuringStart {
                status: status.to_string(),
                reason,
                log,
            },
            AppError::SocketPath(SocketPathError::TooLong { path, bytes, limit }) => {
                Self::SocketPathTooLong { path, bytes, limit }
            }
            other => Self::Daemon {
                source: Self::cause(other),
            },
        }
    }

    /// The log folder a failure of the daemon's start has something in: the shell opens its own
    /// log there, so that "Details are in the logs" is true of a start that never got as far as
    /// opening the window.
    pub fn log_dir(&self) -> Option<&Path> {
        match self {
            Self::DaemonExitedDuringStart { log, .. } => log.as_deref().and_then(Path::parent),
            _ => None,
        }
    }

    /// A cause from a lower layer, kept whole: its `Display` is the words the user reads and its
    /// chain stays reachable.
    pub(crate) fn cause(error: impl std::error::Error + Send + Sync + 'static) -> Cause {
        Cause::new(error)
    }

    /// A cause that is only a fact, for a caller that has nothing more than words.
    pub(crate) fn words(text: impl Into<String>) -> Cause {
        Cause::message(text)
    }
}
