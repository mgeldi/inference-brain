//! The "Start at login" toggle: `autostart` in app.toml plus a standard XDG entry.
//!
//! The entry names a program and its arguments: the tray app starts itself with `app --autostart`,
//! the desktop shell with `--autostart` (it is a window, not a subcommand of the CLI). Both obey
//! the toggle in `app.toml`, which is why the toggle is recorded there and not only in the entry:
//! a session with no XDG autostart support calls the program itself and asks it to decide.
//!
//! The entry is the product's only on its own mark. It is named by the application identifier
//! (`ENTRY_NAME`) and carries `X-Inference-Brain-Managed=true`; `login_entry` says what a file at
//! that name is. A file that does not carry the mark (the name earlier builds used, a link into a
//! dotfiles repository, whatever a person or a desktop tool made) is never rewritten, never
//! removed and never counted as "on by Inference Brain": a write that finds one stops with
//! [`AppError::AutostartForeignEntry`], and a write never goes through a link.
//!
//! The setting is `true` until a person turns it off, so a machine can hold the setting without
//! the entry. [`ensure_entry`] closes that gap when a process that owns the daemon starts, and
//! [`shown`] says what a menu or a window may claim: "on" only when the setting is on and the
//! product's own entry is in place, switched on and starting a program that is there. A copy that
//! runs from a build folder ([`Origin`]) writes and removes nothing: its path would be in a login
//! that outlives the build.
use crate::app::config::{self, AppConfig};
use crate::app::error::AppError;
#[cfg(unix)]
use crate::app::login_entry::{EntryState, MARKER_LINE, state_of};
#[cfg(unix)]
use crate::platform::fs::{Mode, write_atomic};
use std::ffi::OsString;
use std::path::Path;

/// The name of the XDG entry, on the systems that read one: the application identifier, the name
/// the window's launcher entry carries and a desktop environment lists the program under.
#[cfg(unix)]
pub(crate) const ENTRY_NAME: &str = "io.github.mgeldi.inference-brain.desktop";

/// Where the copy that asks to write comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A program a person installed.
    Installed,
    /// A program of a build: its folder is a Cargo `target` directory, or Cargo started it.
    BuildFolder,
}

impl Origin {
    /// The origin of the program `exe`, with `environment` the variables of the process that runs
    /// it: a path below a directory called `target`, or `CARGO` or `CARGO_MANIFEST_DIR` set (which
    /// Cargo does for what it runs), is a build.
    pub(crate) fn of<F>(exe: &Path, environment: F) -> Self
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let in_target = exe
            .ancestors()
            .skip(1)
            .any(|directory| directory.file_name().is_some_and(|name| name == "target"));
        let by_cargo = ["CARGO", "CARGO_MANIFEST_DIR"]
            .into_iter()
            .any(|name| environment(name).is_some_and(|value| !value.is_empty()));
        if in_target || by_cargo {
            Self::BuildFolder
        } else {
            Self::Installed
        }
    }

    /// [`Origin::of`] over this process's own environment.
    pub(crate) fn of_process(exe: &Path) -> Self {
        Self::of(exe, |name| std::env::var_os(name))
    }
}

/// What a session start runs: the program, and the arguments it needs to know its role.
pub(crate) struct LoginStart<'a> {
    /// The executable the entry names.
    pub(crate) exe: &'a Path,
    /// Its arguments, in order.
    pub(crate) args: &'a [&'a str],
    /// Where the program is from: a build folder writes no entry.
    pub(crate) origin: Origin,
}

impl LoginStart<'_> {
    /// The arguments as one line: what a `Run` registry value puts after the program.
    pub(crate) fn arguments(&self) -> String {
        self.args.join(" ")
    }

    /// The one line a desktop entry puts after `Exec=`: the program and its arguments.
    #[cfg(unix)]
    pub(crate) fn line(&self) -> String {
        let program = exec_word(self.exe);
        let arguments = self.arguments();
        if arguments.is_empty() {
            return program;
        }
        format!("{program} {arguments}")
    }

    /// The state of the entry in `xdg_dir`, judged for this start.
    #[cfg(unix)]
    fn entry_state(&self, xdg_dir: &Path) -> EntryState {
        state_of(&xdg_dir.join(ENTRY_NAME), self.exe, &self.arguments())
    }
}

/// The characters the Desktop Entry Specification reserves in an `Exec=` argument: a path with one
/// of them is quoted, or the session splits it into several words.
#[cfg(unix)]
const EXEC_RESERVED: &[char] = &[
    ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')',
    '`',
];

/// The program as one word of an `Exec=` line. A plain path stays as the tray app has always
/// written it; a path with a reserved character is put in double quotes. Inside the quotes `"`,
/// backtick, `$` and `\` take a backslash, and the value is then a string of the entry, whose own
/// rule doubles every backslash again (so a literal `\` is four). A literal `%` is `%%` either way,
/// because `%` starts a field code. `login_entry::split_exec` reads it back.
#[cfg(unix)]
fn exec_word(path: &Path) -> String {
    let text = path.display().to_string();
    let quoted = text.contains(EXEC_RESERVED);
    let mut word = String::with_capacity(text.len() + 2);
    if quoted {
        word.push('"');
    }
    for ch in text.chars() {
        match ch {
            '%' => word.push_str("%%"),
            '"' | '`' | '$' if quoted => {
                word.push_str("\\\\");
                word.push(ch);
            }
            '\\' if quoted => word.push_str("\\\\\\\\"),
            other => word.push(other),
        }
    }
    if quoted {
        word.push('"');
    }
    word
}

/// The text of the XDG autostart entry, with the mark that makes it the product's.
#[cfg(unix)]
pub(crate) fn entry_text(start: &LoginStart) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Inference Brain\nComment=Local model supervisor\n\
         Exec={}\nIcon=inference-brain\nTerminal=false\nX-GNOME-Autostart-enabled=true\n{MARKER_LINE}\n",
        start.line()
    )
}

/// What stops a start from writing, before anything is read: a build folder, or a directory that
/// is not an absolute path (the fallback of a session with neither `XDG_CONFIG_HOME` nor `HOME`
/// is relative, and a relative entry would land in whatever directory the program runs in).
#[cfg(unix)]
fn may_write(xdg_dir: &Path, start: &LoginStart) -> Result<(), AppError> {
    if start.origin == Origin::BuildFolder {
        return Err(AppError::AutostartBuildFolder);
    }
    if !xdg_dir.is_absolute() {
        return Err(AppError::AutostartNoDirectory {
            path: xdg_dir.to_path_buf(),
        });
    }
    Ok(())
}

/// Writes the product's entry into `xdg_dir`, making the directory when it is missing: the one
/// write of the entry, for the toggle, for a start and for the desktop shell's login entry. The
/// desktop session reads the entry, so it keeps the default permissions. An entry of the product's
/// is replaced whole (atomically); a file that is not its own, a link above all, stops the write.
///
/// # Errors
///
/// [`AppError::AutostartBuildFolder`] and [`AppError::AutostartNoDirectory`] (see `may_write`),
/// [`AppError::AutostartForeignEntry`] for a file the product did not make, and
/// [`AppError::AutostartDirectory`] or [`AppError::AutostartEntry`] when the disk refuses.
#[cfg(unix)]
pub(crate) fn write_entry(xdg_dir: &Path, start: &LoginStart) -> Result<(), AppError> {
    may_write(xdg_dir, start)?;
    let entry = xdg_dir.join(ENTRY_NAME);
    if start.entry_state(xdg_dir) == EntryState::Foreign {
        return Err(AppError::AutostartForeignEntry { path: entry });
    }
    std::fs::create_dir_all(xdg_dir).map_err(|source| AppError::AutostartDirectory {
        path: xdg_dir.to_path_buf(),
        source,
    })?;
    write_atomic(&entry, entry_text(start).as_bytes(), Mode::Shared).map_err(|source| {
        AppError::AutostartEntry {
            path: entry,
            source,
        }
    })
}

/// Takes the product's entry away; a file that is not its own, or none, is left as it is.
///
/// # Errors
///
/// [`AppError::AutostartEntry`] when the disk refuses to remove the product's own entry.
#[cfg(unix)]
pub(crate) fn remove_entry(xdg_dir: &Path, start: &LoginStart) -> Result<(), AppError> {
    if start.origin == Origin::BuildFolder {
        return Ok(());
    }
    match start.entry_state(xdg_dir) {
        EntryState::Current | EntryState::Stale | EntryState::Disabled => {
            let entry = xdg_dir.join(ENTRY_NAME);
            std::fs::remove_file(&entry).map_err(|source| AppError::AutostartEntry {
                path: entry,
                source,
            })
        }
        EntryState::Missing | EntryState::Foreign => Ok(()),
    }
}

/// Turn start-at-login on or off: app.toml records it (sessions without XDG autostart call
/// `start`, which obeys it) and the XDG entry covers sessions that have one. Turning it on writes
/// the entry (and fails, leaving `app.toml` as it was, when it cannot); turning it off removes the
/// product's own entry and leaves any other file at the name alone.
#[cfg(unix)]
pub(crate) fn set(
    enabled: bool,
    cfg: &mut AppConfig,
    cfg_path: &Path,
    xdg_dir: &Path,
    start: &LoginStart,
) -> Result<(), AppError> {
    if enabled {
        write_entry(xdg_dir, start)?;
    } else {
        remove_entry(xdg_dir, start)?;
    }
    cfg.autostart = enabled;
    cfg.save(cfg_path)
}

/// Makes the entry match a setting that is on: a process that owns the daemon calls it at start.
/// The setting is on by default and nothing wrote the entry for it, so "on" used to be a claim
/// with nothing behind it. A missing entry is written, and so is the product's own whose program is
/// gone or is another copy of this one (an install that moved). One that is in place is kept as it
/// is, and so is one a desktop tool switched off: a person chose that. `app.toml` is not touched.
///
/// # Errors
///
/// The errors of [`write_entry`]; [`AppError::AutostartForeignEntry`] is the answer for a file at
/// the name that is not the product's, which is left as it is.
#[cfg(unix)]
pub(crate) fn ensure_entry(
    cfg: &AppConfig,
    xdg_dir: &Path,
    start: &LoginStart,
) -> Result<(), AppError> {
    if !cfg.autostart {
        return Ok(());
    }
    may_write(xdg_dir, start)?;
    match start.entry_state(xdg_dir) {
        EntryState::Missing | EntryState::Stale => write_entry(xdg_dir, start),
        EntryState::Current | EntryState::Disabled => Ok(()),
        EntryState::Foreign => Err(AppError::AutostartForeignEntry {
            path: xdg_dir.join(ENTRY_NAME),
        }),
    }
}

/// Why "Start at login" is not on although its setting is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    /// A file the product did not make is at the name of the entry.
    #[cfg_attr(
        not(unix),
        expect(
            dead_code,
            reason = "the entry of Windows is one registry value: no file of another maker"
        )
    )]
    ForeignEntry,
    /// This copy runs from a build folder and writes no entry.
    BuildFolder,
    /// The desktop switched the product's entry off.
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "no desktop tool switches a registry value off")
    )]
    Disabled,
    /// The entry is not there, or starts a program that is gone.
    Missing,
}

/// What a menu or a window may say of "Start at login": on, or off and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The setting is on and the product's entry is in place and starts a program that is there.
    pub(crate) on: bool,
    /// What is wrong while the setting is on and `on` is not; `None` when the setting is off.
    pub(crate) issue: Option<Issue>,
}

impl Shown {
    const OFF: Self = Self {
        on: false,
        issue: None,
    };
    const ON: Self = Self {
        on: true,
        issue: None,
    };

    fn because(issue: Issue) -> Self {
        Self {
            on: false,
            issue: Some(issue),
        }
    }
}

/// What may be claimed of "Start at login" now, from the setting `setting` and what is in `xdg_dir`
/// (read, never written).
#[cfg(unix)]
pub(crate) fn shown(setting: bool, xdg_dir: &Path, start: &LoginStart) -> Shown {
    if !setting {
        return Shown::OFF;
    }
    if start.origin == Origin::BuildFolder {
        return Shown::because(Issue::BuildFolder);
    }
    match start.entry_state(xdg_dir) {
        EntryState::Current => Shown::ON,
        EntryState::Missing | EntryState::Stale => Shown::because(Issue::Missing),
        EntryState::Disabled => Shown::because(Issue::Disabled),
        EntryState::Foreign => Shown::because(Issue::ForeignEntry),
    }
}

/// The `autostart` setting of the `app.toml` at `app_config`, read on its own so that a running
/// program sees the change another one made: `DEFAULT_AUTOSTART` when the file or the key is not
/// there (the default), `None` when the file cannot be read as TOML or the key is not a boolean.
pub(crate) fn setting_in(app_config: &Path) -> Option<bool> {
    let default = config::DEFAULT_AUTOSTART;
    let text = match std::fs::read_to_string(app_config) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(default),
        Err(_) => return None,
    };
    let table = text.parse::<toml::Table>().ok()?;
    match table.get("autostart") {
        None => Some(default),
        Some(value) => value.as_bool(),
    }
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(windows)]
pub(crate) fn set(
    enabled: bool,
    cfg: &mut AppConfig,
    cfg_path: &Path,
    _xdg_dir: &Path,
    start: &LoginStart,
) -> Result<(), AppError> {
    use crate::platform::windows::registry::{self, RegistryError};
    if start.origin == Origin::BuildFolder && enabled {
        return Err(AppError::AutostartBuildFolder);
    }
    if enabled {
        registry::set_login_command(start.exe, &start.arguments())
    } else if start.origin == Origin::Installed {
        registry::clear_login_command()
    } else {
        Ok(())
    }
    .map_err(|error| match error {
        RegistryError::Open { code } => AppError::RegistryOpen { code },
        RegistryError::Update { code } => AppError::RegistryUpdate { code },
    })?;
    cfg.autostart = enabled;
    cfg.save(cfg_path)
}

/// On Windows the entry is a registry value: a missing one is written, one that is there is kept.
#[cfg(windows)]
pub(crate) fn ensure_entry(
    cfg: &AppConfig,
    _xdg_dir: &Path,
    start: &LoginStart,
) -> Result<(), AppError> {
    use crate::platform::windows::registry::{self, RegistryError};
    if !cfg.autostart {
        return Ok(());
    }
    if start.origin == Origin::BuildFolder {
        return Err(AppError::AutostartBuildFolder);
    }
    if registry::login_command_present() {
        return Ok(());
    }
    registry::set_login_command(start.exe, &start.arguments()).map_err(|error| match error {
        RegistryError::Open { code } => AppError::RegistryOpen { code },
        RegistryError::Update { code } => AppError::RegistryUpdate { code },
    })
}

/// What may be claimed on Windows: the setting, and a `Run` value behind it.
#[cfg(windows)]
pub(crate) fn shown(setting: bool, _xdg_dir: &Path, start: &LoginStart) -> Shown {
    if !setting {
        return Shown::OFF;
    }
    if start.origin == Origin::BuildFolder {
        return Shown::because(Issue::BuildFolder);
    }
    if crate::platform::windows::registry::login_command_present() {
        Shown::ON
    } else {
        Shown::because(Issue::Missing)
    }
}
