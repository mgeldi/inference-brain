//! Which catalog an `ib` command reads, and how it says so.
//!
//! A command that runs from a service, a shell profile or a desktop launcher has no catalog in
//! its working directory. The catalog is therefore looked for in this order, and the first place
//! that names one wins:
//!
//! 1. the `--config PATH` option;
//! 2. the `INFERENCE_BRAIN_CONFIG` variable (an empty value is unset);
//! 3. `inference-brain.models.toml` in the working directory, **when it is there**: the person is
//!    standing by that catalog, and it is the one every earlier version read, so a catalog the
//!    desktop pinned never takes a checkout's place;
//! 4. the catalog `app.toml` pins: its `config` key, the same file the desktop writes. A pin that
//!    is not there, or an `app.toml` that cannot be read, is passed over and said so;
//! 5. for a **read-only** command (`models`, `doctor`, `health`, `print-env`, `dry-run`), the
//!    catalog the running daemon names in `configuration.catalog_path` of its `/status`. A command
//!    that writes the catalog or starts something never takes its catalog from a daemon.
//!
//! When no place names a catalog, the answer is the working directory's file all the same, and the
//! command reports it missing as it always has.
//!
//! [`Search::resolve`] is the whole rule over values it is given: a test passes temporary
//! directories and a socket of its own, and nothing here reads the person's real places.
//! [`CatalogRequest`] is the one reader of the process (the variable, the person's `app.toml`, the
//! default control socket) and the one place that says which source answered, on standard error:
//!
//! - with `--verbose`, for every command;
//! - for `ib doctor`, whenever the source was none of the two the person typed (the option or the
//!   working directory);
//! - **before it does anything**, for every command that is not read-only (it writes a catalog or
//!   state, or starts a model or a daemon), unless the person typed the path with `--config`. A
//!   write that resolved from the variable or the `app.toml` says so in that line, which is what
//!   keeps a command from changing a catalog the person did not mean without a word.
//!
//! Start at [`CatalogRequest::resolve`]. Resolution never fails and never creates anything.

use crate::app::config::{AppConfig, CATALOG_FILE, app_config_path, named_in};
use crate::platform::paths::default_socket_path;
use crate::protocol::client::ControlClient;
use crate::protocol::status::StatusDto;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable that names the catalog for `ib`, beside the launcher's own reading of it.
const CONFIG_VARIABLE: &str = "INFERENCE_BRAIN_CONFIG";

/// How long a command waits for the running daemon to say which catalog it runs. A daemon that
/// does not answer within this is no source: the command goes on to the working directory.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(1);

/// The commands that only read: they may take their catalog from the daemon that runs. Every
/// other command either writes the catalog, starts a model or a daemon, or is the daemon.
const READ_ONLY: [&str; 6] = [
    "models",
    "--list",
    "doctor",
    "health",
    "print-env",
    "dry-run",
];

/// Where the catalog of a command came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// `--config PATH`.
    Option,
    /// `INFERENCE_BRAIN_CONFIG`.
    Variable,
    /// The `config` key of the `app.toml` at `file`.
    AppConfig { file: PathBuf },
    /// The running daemon that answers on `socket`.
    Daemon { socket: PathBuf },
    /// `inference-brain.models.toml` in the working directory.
    WorkingDirectory,
}

impl Source {
    /// What the person typed or is used to: the option and the working directory. Every other
    /// source is a lookup the person did not spell out, which `ib doctor` says.
    fn is_spelled_out(&self) -> bool {
        matches!(self, Self::Option | Self::WorkingDirectory)
    }

    /// The source in words, for the line that says where the catalog came from.
    fn words(&self) -> String {
        match self {
            Self::Option => "--config".to_owned(),
            Self::Variable => CONFIG_VARIABLE.to_owned(),
            Self::AppConfig { file } => format!("app.toml {}", file.display()),
            Self::Daemon { socket } => format!("the running daemon on {}", socket.display()),
            Self::WorkingDirectory => "the working directory".to_owned(),
        }
    }
}

/// A place that could have named the catalog and did not: said, so that a catalog from further
/// down the list is not a surprise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PassedOver {
    /// The `app.toml` at `file` pins `catalog`, and there is no such file.
    PinnedCatalogMissing { file: PathBuf, catalog: PathBuf },
    /// The `app.toml` at `file` is there and cannot be read as one.
    AppConfigUnreadable { file: PathBuf },
    /// The running daemon says it runs `catalog`, and there is no such file.
    DaemonCatalogMissing { catalog: PathBuf },
}

impl PassedOver {
    fn words(&self) -> String {
        match self {
            Self::PinnedCatalogMissing { file, catalog } => format!(
                "app.toml {} pins {}, which is not there",
                file.display(),
                catalog.display()
            ),
            Self::AppConfigUnreadable { file } => {
                format!(
                    "app.toml {} cannot be read; its catalog is ignored",
                    file.display()
                )
            }
            Self::DaemonCatalogMissing { catalog } => format!(
                "the running daemon names {}, which is not there",
                catalog.display()
            ),
        }
    }
}

/// The catalog a command reads and the place that named it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Resolved {
    pub(super) path: PathBuf,
    pub(super) source: Source,
    pub(super) passed_over: Vec<PassedOver>,
}

impl Resolved {
    /// Whether the lookup ended at the working directory and the catalog is not there: the
    /// command is about to fail on a file that no place of the lookup named.
    fn is_nowhere(&self) -> bool {
        self.source == Source::WorkingDirectory && !self.path.is_file()
    }

    /// The one line that says which catalog is read and where it came from.
    pub(super) fn line(&self) -> String {
        format!(
            "catalog {} (from {})",
            self.path.display(),
            self.source.words()
        )
    }
}

/// What a command that finds no catalog anywhere says beside the error of the missing file.
const NOWHERE: &str = "no catalog found: name one with --config PATH or INFERENCE_BRAIN_CONFIG, \
or run where inference-brain.models.toml is";

/// Everything the rule reads, as values. `app_config` and `daemon_socket` are `None` where that
/// source does not apply (no place for an `app.toml`; a command that is not read-only).
pub(super) struct Search<'a> {
    pub(super) option: Option<PathBuf>,
    pub(super) variable: Option<OsString>,
    pub(super) app_config: Option<&'a Path>,
    pub(super) daemon_socket: Option<&'a Path>,
    pub(super) working_dir: &'a Path,
}

impl Search<'_> {
    /// The catalog by the order in the module header.
    pub(super) fn resolve(self) -> Resolved {
        let mut passed_over = Vec::new();
        let found = self
            .option
            .map(|path| (path, Source::Option))
            .or_else(|| from_variable(self.variable))
            .or_else(|| in_working_directory(self.working_dir))
            .or_else(|| {
                self.app_config
                    .and_then(|file| from_app_config(file, &mut passed_over))
            })
            .or_else(|| {
                self.daemon_socket
                    .and_then(|socket| from_daemon(socket, &mut passed_over))
            });
        let (path, source) = found.unwrap_or_else(|| {
            (
                self.working_dir.join(CATALOG_FILE),
                Source::WorkingDirectory,
            )
        });
        Resolved {
            path,
            source,
            passed_over,
        }
    }
}

/// The catalog the variable names; empty is unset, as everywhere else in the product.
fn from_variable(value: Option<OsString>) -> Option<(PathBuf, Source)> {
    value
        .filter(|value| !value.is_empty())
        .map(|value| (PathBuf::from(value), Source::Variable))
}

/// The catalog file of the working directory, when it is there.
fn in_working_directory(dir: &Path) -> Option<(PathBuf, Source)> {
    let catalog = dir.join(CATALOG_FILE);
    catalog
        .is_file()
        .then_some((catalog, Source::WorkingDirectory))
}

/// The catalog the `app.toml` at `file` pins, when the file is there, reads, names a `config` and
/// that catalog exists. A relative `config` is below the file's `workdir`, as the app resolves it.
fn from_app_config(file: &Path, passed_over: &mut Vec<PassedOver>) -> Option<(PathBuf, Source)> {
    if !file.is_file() {
        return None;
    }
    let Ok(app) = AppConfig::load(file) else {
        passed_over.push(PassedOver::AppConfigUnreadable {
            file: file.to_owned(),
        });
        return None;
    };
    if !named_in(file).config {
        return None;
    }
    let catalog = app.catalog_path();
    if catalog.is_file() {
        return Some((
            catalog,
            Source::AppConfig {
                file: file.to_owned(),
            },
        ));
    }
    passed_over.push(PassedOver::PinnedCatalogMissing {
        file: file.to_owned(),
        catalog,
    });
    None
}

/// The catalog the daemon on `socket` says it runs: `configuration.catalog_path` of `/status`.
/// A socket nobody answers on, a daemon that loaded no catalog file and an answer that is not a
/// status are no source.
fn from_daemon(socket: &Path, passed_over: &mut Vec<PassedOver>) -> Option<(PathBuf, Source)> {
    let status = ControlClient::new(socket)
        .get::<StatusDto>("/status", DISCOVERY_TIMEOUT)
        .ok()?;
    let catalog = PathBuf::from(status.configuration?.catalog_path?);
    if catalog.is_file() {
        return Some((
            catalog,
            Source::Daemon {
                socket: socket.to_owned(),
            },
        ));
    }
    passed_over.push(PassedOver::DaemonCatalogMissing { catalog });
    None
}

/// Whether `command` only reads, and so may take its catalog from the running daemon.
fn is_read_only(command: Option<&str>) -> bool {
    command.is_some_and(|command| READ_ONLY.contains(&command))
}

/// What one invocation of `ib` asks of the lookup: the option it was given, the directory it runs
/// in, and whether it was asked to say where the catalog came from.
pub(super) struct CatalogRequest {
    pub(super) option: Option<PathBuf>,
    pub(super) working_dir: PathBuf,
    pub(super) verbose: bool,
}

impl CatalogRequest {
    /// The catalog `command` reads (`None` for the terminal UI session), looked up in this
    /// process: the variable, the person's own `app.toml` where it has an absolute place, and the
    /// default control socket for a read-only command. The answer is announced on standard error
    /// as [`Self::announce`] decides.
    pub(super) fn resolve(&self, command: Option<&str>) -> Resolved {
        let app_config = app_config_path();
        let socket = default_socket_path();
        let resolved = Search {
            option: self.option.clone(),
            variable: std::env::var_os(CONFIG_VARIABLE),
            // Without a home directory the place is relative to wherever the command runs, which
            // is not the person's file.
            app_config: Some(app_config.as_path()).filter(|file| file.is_absolute()),
            daemon_socket: is_read_only(command).then_some(socket.as_path()),
            working_dir: &self.working_dir,
        }
        .resolve();
        self.announce(&resolved, command);
        resolved
    }

    /// Says which catalog is read and where it came from, when [`Self::says_where`] has a reason
    /// to, and how to name one when there is none. Standard error only, so what a command prints on
    /// standard output is what it always was.
    fn announce(&self, resolved: &Resolved, command: Option<&str>) {
        if self.says_where(resolved, command) {
            for passed in &resolved.passed_over {
                eprintln!("note: {}", passed.words());
            }
            eprintln!("note: {}", resolved.line());
        }
        if resolved.is_nowhere() {
            eprintln!("note: {NOWHERE}");
        }
    }

    /// Whether the line that names the catalog is due: with `--verbose`; for `ib doctor` when the
    /// source was a lookup; and for a command that is not read-only, unless the path was typed
    /// (`--config`) or there is no catalog to name (the command fails before it changes anything,
    /// and the note on how to name one is said instead).
    fn says_where(&self, resolved: &Resolved, command: Option<&str>) -> bool {
        let doctor_of_a_lookup = command == Some("doctor") && !resolved.source.is_spelled_out();
        let changes_something =
            !is_read_only(command) && resolved.source != Source::Option && !resolved.is_nowhere();
        self.verbose || doctor_of_a_lookup || changes_something
    }
}

#[cfg(test)]
mod tests;
