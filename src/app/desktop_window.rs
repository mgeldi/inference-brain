//! The desktop window the tray app opens: which program it is and the command that starts it.
//!
//! The window is the Tauri shell (the program `inference-brain`, the crate
//! `desktop/src-tauri`), a program of its own that the tray app never links: the tray stays light
//! (no webview in this process) and the window is the user's own, started detached like the
//! terminal and so free to outlive the tray (`platform::process::spawn_detached`, style rule 6).
//! [`find`] looks for the program in this order: `INFERENCE_BRAIN_DESKTOP_BIN`, the program beside
//! the running `ib`, a directory of `PATH`. [`window_command`] is its command line:
//! `--attach-only` and the `app.toml` this tray runs on, so that the window reads the daemon this
//! tray manages and starts none of its own. Start at `find`.
//!
//! What the window does when it starts next to a tray is the desktop shell's side of the contract
//! (`desktop::start`: a window that finds `app.lock` held by the tray app and a daemon that answers
//! is that tray's window, with no lock, no tray icon of its own and nothing owned).
//!
//! The lookups are functions of the places they are given ([`Places`]), so a test names its own
//! environment, directory and `PATH` and no resolver reads the real ones. Covers every platform;
//! only the tray (Unix with the `tray` feature) calls it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The environment variable that names the desktop shell's program.
pub(crate) const DESKTOP_BIN_ENV: &str = "INFERENCE_BRAIN_DESKTOP_BIN";

/// The file name of the desktop shell on this platform. The Tauri shell's bin is
/// `inference-brain` (the egui binary of that name is gone; task T23 renamed the shell).
pub(crate) const fn program_name() -> &'static str {
    if cfg!(windows) {
        "inference-brain.exe"
    } else {
        "inference-brain"
    }
}

/// Where [`find_in`] looks, as data.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Places<'a> {
    /// `INFERENCE_BRAIN_DESKTOP_BIN` as the process has it.
    pub(crate) from_env: Option<&'a OsStr>,
    /// The running executable: its directory is the second place.
    pub(crate) exe: Option<&'a Path>,
    /// `PATH`: the directories of the third place.
    pub(crate) path: Option<&'a OsStr>,
}

/// The desktop shell's program, looked for in the places of this process, or `None` when there is
/// none (the tray then shows its entry disabled, with the reason).
pub(crate) fn find() -> Option<PathBuf> {
    let from_env = std::env::var_os(DESKTOP_BIN_ENV);
    let exe = std::env::current_exe();
    let path = std::env::var_os("PATH");
    find_in(
        &Places {
            from_env: from_env.as_deref(),
            exe: exe.as_deref().ok(),
            path: path.as_deref(),
        },
        program_name(),
    )
}

/// [`find`] over the given places and file name.
///
/// A variable that is set is the whole answer: the file it names, or `None` when that is no file,
/// so a wrong path is seen instead of a different program started in its place. Without a
/// variable the program beside `exe` wins over the `PATH` directories, in their order.
pub(crate) fn find_in(places: &Places<'_>, name: &str) -> Option<PathBuf> {
    if let Some(named) = places.from_env.filter(|named| !named.is_empty()) {
        let named = PathBuf::from(named);
        return named.is_file().then_some(named);
    }
    let sibling = places
        .exe
        .and_then(Path::parent)
        .map(|directory| directory.join(name))
        .filter(|candidate| candidate.is_file());
    sibling.or_else(|| on_path(places.path?, name))
}

/// The first directory of `path` that holds a file called `name`. An empty entry is the current
/// directory in a shell's `PATH` and is not searched: the tray's working directory is arbitrary.
fn on_path(path: &OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|directory| !directory.as_os_str().is_empty())
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

/// The command that opens the window on the daemon of the tray that runs on `app_config`.
///
/// `--attach-only` is the promise that the window starts no daemon, even if the tray has gone by
/// the time it starts; `--app-config` makes it read the socket, catalog and log folder this tray
/// uses, not the ones of the default `app.toml`.
pub(crate) fn window_command(program: &Path, app_config: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .arg("--attach-only")
        .arg("--app-config")
        .arg(app_config);
    command
}
