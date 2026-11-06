//! The windows of the owner the shell may open, and the "Start at login" entry it writes.
//!
//! A terminal with the dashboard, a file manager on the log folder or on one crash folder of the
//! product's own log directory, and the autostart entry are the things a shell can do that are not
//! a read of the daemon or a job of the product service. They are spawns and file writes, so they
//! live here and not in the Tauri crate (style rule 13): the shell's command calls
//! [`DesktopCore::open_logs`](super::core::DesktopCore::open_logs) and this module does the work.
//!
//! The terminal and the file manager are the owner's own windows: they outlive the shell, so they
//! are the one kind of spawn that is not owned (`platform::process::spawn_detached`, the boundary
//! rule 6 allows for them). The daemon is never started from here.
//!
//! `INFERENCE_BRAIN_SOCKET` is put into the terminal's environment, as the tray app's own open does:
//! the `ib tui` that starts in it must read the daemon of this run, not the one of a session that
//! resolved a different socket.

use super::error::DesktopError;
use crate::app::autostart::{self, LoginStart, Origin};
use crate::app::config::AppConfig;
use crate::app::error::AppError;
use crate::platform::process::spawn_detached;
use crate::product::AutostartIssue;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The program that opens a folder on this system.
#[cfg(windows)]
const FILE_MANAGER: &str = "explorer";
/// The program that opens a folder: `xdg-open` everywhere else.
#[cfg(not(windows))]
const FILE_MANAGER: &str = "xdg-open";

/// The argv of the terminal the owner asked for, running `program` with `args`.
fn terminal_command(
    app: &AppConfig,
    program: &Path,
    args: &[&str],
) -> Result<Command, DesktopError> {
    let terminal = std::env::var("TERMINAL")
        .ok()
        .filter(|value| !value.is_empty());
    let argv = app
        .terminal_argv(program, args, terminal.as_deref())
        .map_err(|source| DesktopError::Terminal {
            source: DesktopError::cause(source),
        })?;
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env("INFERENCE_BRAIN_SOCKET", &app.socket);
    Ok(command)
}

/// A terminal running `ib tui` on the socket of this run.
pub(crate) fn open_terminal_dashboard(app: &AppConfig, control: &Path) -> Result<(), DesktopError> {
    let mut command = terminal_command(app, control, &["tui"])?;
    spawn(&mut command, "the terminal")
}

/// A terminal running `ib hibernation settings`: the limits are the terminal's screen, and the
/// window has none of its own yet.
pub(crate) fn open_hibernation_settings(
    app: &AppConfig,
    control: &Path,
) -> Result<(), DesktopError> {
    let mut command = terminal_command(app, control, &["hibernation", "settings"])?;
    spawn(&mut command, "the terminal")
}

/// The folder of the logs, in the file manager of the desktop.
pub(crate) fn open_logs(app: &AppConfig) -> Result<(), DesktopError> {
    let mut command = Command::new(FILE_MANAGER);
    command.arg(&app.log_dir);
    spawn(&mut command, &app.log_dir.display().to_string())
}

/// One crash folder of this install, in the file manager of the desktop. The path is not one this
/// module judges: it is the folder [`crash::crash_folder`](super::crash::crash_folder) accepted,
/// which is what makes it a folder of the product's own log directory. Like the logs it is a
/// window of the owner, opened detached; the daemon is never started from here.
pub(crate) fn open_crash_folder(folder: &Path) -> Result<(), DesktopError> {
    let mut command = Command::new(FILE_MANAGER);
    command.arg(folder);
    spawn(&mut command, &folder.display().to_string())
}

/// The models folder of this PC, in the file manager of the desktop. The folder is the product's
/// own resolution of the catalog's `model_dir` (`ProductSnapshot::models_dir`), which the caller
/// read from its snapshot: the window names no path. A folder the catalog points at that is not
/// there is the open's own failure, said in its words; nothing here creates one.
pub(crate) fn open_models_folder(folder: &Path) -> Result<(), DesktopError> {
    let mut command = Command::new(FILE_MANAGER);
    command.arg(folder);
    spawn(&mut command, &folder.display().to_string())
}

/// The browser of the desktop gets a link the window navigated to: `xdg-open` (or `explorer`) with
/// an `http` or `https` address and nothing else. A `file:` address would open a program, a
/// `javascript:` one would open nothing, and a word that starts with `-` would be an option.
pub(crate) fn open_url(url: &str) -> Result<(), DesktopError> {
    let target = web_address(url)?;
    let mut command = Command::new(FILE_MANAGER);
    command.arg(target);
    spawn(&mut command, target)
}

/// `url` when it is a web address the system browser may be given.
fn web_address(url: &str) -> Result<&str, DesktopError> {
    let lower = url.to_ascii_lowercase();
    let web = lower.starts_with("https://") || lower.starts_with("http://");
    if !web || url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err(DesktopError::Refused {
            action: "open_url",
            reason: "only a web address (http or https) is handed to the system browser",
        });
    }
    Ok(url)
}

/// One detached spawn, with the program in the words of the failure.
fn spawn(command: &mut Command, what: &str) -> Result<(), DesktopError> {
    let program = command.get_program().to_string_lossy().into_owned();
    spawn_detached(command).map_err(|source| DesktopError::Open {
        program,
        what: what.to_owned(),
        source: DesktopError::cause(source),
    })
}

/// The program a "Start at login" entry names, and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoginTarget {
    /// The executable the entry names.
    pub(crate) exe: PathBuf,
    /// Its arguments, in order.
    pub(crate) args: &'static [&'static str],
    /// Whether that program is an installed one: a build folder writes no entry.
    pub(crate) origin: Origin,
}

impl LoginTarget {
    /// A window that owns its daemon starts itself: the shell with `--autostart`.
    pub(crate) fn this_window(exe: PathBuf, origin: Origin) -> Self {
        Self {
            exe,
            args: &["--autostart"],
            origin,
        }
    }

    /// A window beside the tray app does not own the daemon, so the login entry stays the tray
    /// app's own: `ib app --autostart`, the line its own toggle writes. Flipping the setting in
    /// the window must not replace the light tray with the window at the next login.
    pub(crate) fn tray_app(ib: PathBuf, origin: Origin) -> Self {
        Self {
            exe: ib,
            args: &["app", "--autostart"],
            origin,
        }
    }

    /// The start the entry is judged and written for.
    pub(crate) fn start(&self) -> LoginStart<'_> {
        LoginStart {
            exe: &self.exe,
            args: self.args,
            origin: self.origin,
        }
    }
}

/// Where the "Start at login" entry lives and what it starts.
pub(crate) struct Entry<'a> {
    /// What the entry starts.
    pub(crate) target: &'a LoginTarget,
    /// The directory a desktop session reads its autostart entries from.
    pub(crate) dir: &'a Path,
}

/// What the window has words for in a refused toggle.
fn issue_of(error: &AppError) -> Option<AutostartIssue> {
    match error {
        #[cfg(unix)]
        AppError::AutostartForeignEntry { .. } => Some(AutostartIssue::ForeignEntry),
        AppError::AutostartBuildFolder => Some(AutostartIssue::BuildFolder),
        _ => None,
    }
}

/// Writes, or takes away, the "Start at login" entry: `app.toml` records the toggle and the entry
/// names its target, so a session that starts the app obeys the toggle. A file at the entry's name
/// that the product did not make, and a copy that runs from a build folder, refuse the toggle (the
/// error carries which, for the window's words).
pub(crate) fn set_autostart(
    enabled: bool,
    app: &mut AppConfig,
    app_config: &Path,
    entry: &Entry<'_>,
) -> Result<(), DesktopError> {
    autostart::set(enabled, app, app_config, entry.dir, &entry.target.start()).map_err(|source| {
        DesktopError::Autostart {
            path: app_config.to_path_buf(),
            issue: issue_of(&source),
            source: DesktopError::cause(source),
        }
    })
}

/// Makes the entry the setting promises, when a shell that owns its daemon has just started: the
/// setting is on until a person turns it off, and nothing wrote the entry for it
/// ([`autostart::ensure_entry`]). What is not an error is said briefly on standard error, which the
/// shell's log keeps (a file the product did not make was left as it is; a build folder writes no
/// entry); a failed write is said with its cause. The window then shows the toggle off
/// (`LoginWatch`): a toggle that is turned on again tries the write again and says why it failed.
///
/// A shell that only attaches (`--attach-only`, or the window of the tray app's daemon) writes
/// nothing: it is a guest of an owner that did, and a smoke run or a screenshot must not leave an
/// entry in the person's session.
pub(crate) fn make_entry_at_start(app: &AppConfig, entry: &Entry<'_>) {
    let Err(error) = autostart::ensure_entry(app, entry.dir, &entry.target.start()) else {
        return;
    };
    let words = match issue_of(&error) {
        Some(AutostartIssue::ForeignEntry) => {
            "left an autostart entry that is not its own as it is"
        }
        Some(_) => "writes no autostart entry from a build folder",
        None => "could not write its autostart entry",
    };
    eprintln!("[inference-brain desktop] {words}: {error}");
}

#[cfg(test)]
mod open_tests;
