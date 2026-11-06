//! What the desktop session does at login, as far as the product can tell: whether it runs the XDG
//! autostart entries of `~/.config/autostart`.
//!
//! A compositor that nobody wraps in a session manager (Hyprland, Sway or niri started from a
//! console, without a systemd wrapper such as uwsm) leaves systemd's `xdg-desktop-autostart.target`
//! inactive, so the entry the product writes is never run; the real starter is a line in the
//! compositor's own configuration. The desktop environments that run the entries themselves
//! (`RUNNING_DESKTOPS`) do it with or without that target.
//!
//! [`support_of`] is the rule, a pure function of a [`Reading`]: a known desktop environment runs
//! the entries; otherwise an active target does, an inactive one does not, and when systemd cannot
//! be asked (not installed, no user manager, a slow answer, a state that says neither) the answer
//! is [`Support::Unknown`] and the product says nothing: it claims "this session starts nothing"
//! only when it can tell. [`Session`] reads the system (`systemctl --user show`, an owned child with
//! a deadline, `XDG_CURRENT_DESKTOP`, and for Hyprland whether its configuration is a Lua file) and
//! keeps the reading for [`FRESH`] ([`RECHECK`] while it says no entries run: a session manager
//! may still be on its way), because the shell asks at every poll. In a test process it reads nothing and answers [`Support::Unknown`], like
//! `paths::session_autostart_dir`: a test hands a [`Session`] its own reading
//! ([`Session::reading`]). Start at [`Session::current`].
//!
//! The one lock guards a copy of the last reading and is never held while systemd is asked.

use crate::platform::paths::is_test_process;
use crate::platform::process::spawn_owned;
use crate::sync::LockExt;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The unit systemd's `xdg-autostart-generator` makes the entries of `~/.config/autostart` into
/// units of, and a session manager starts.
const TARGET: &str = "xdg-desktop-autostart.target";

/// How long one question to systemd may take: a user manager that answers at all answers at once.
const ASK_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a reading is kept before systemd is asked again.
const FRESH: Duration = Duration::from_secs(30);

/// How long a reading that says the session runs no entries is kept. Shorter, because that answer
/// is the one a session manager changes: an app started by a compositor before uwsm has reached
/// the target sees it inactive, and must not go on saying so for [`FRESH`].
const RECHECK: Duration = Duration::from_secs(5);

/// The desktop environments (names in `XDG_CURRENT_DESKTOP`, lower case, without an `X-` prefix)
/// whose own session runs the XDG autostart entries.
const RUNNING_DESKTOPS: &[&str] = &[
    "gnome", "kde", "xfce", "cinnamon", "mate", "lxqt", "budgie", "lxde", "unity", "pantheon",
    "deepin", "ukui",
];

/// What systemd says of `xdg-desktop-autostart.target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetState {
    /// The session manager has started it (or is starting it): the entries run.
    Active,
    /// The unit exists and nothing started it: the entries do not run.
    Inactive,
    /// systemd could not be asked, or the unit is missing or failed: nothing is known.
    Unknown,
}

/// What the product reads of the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The state of the autostart target.
    pub(crate) target: TargetState,
    /// `XDG_CURRENT_DESKTOP` as the session set it (a colon-separated list).
    pub(crate) desktop: Option<String>,
    /// The Hyprland configuration of the session is a Lua file (`hyprland_uses_lua_in`).
    pub(crate) hyprland_lua: bool,
}

impl Reading {
    /// A reading that knows nothing.
    pub(crate) const fn unknown() -> Self {
        Self {
            target: TargetState::Unknown,
            desktop: None,
            hyprland_lua: false,
        }
    }
}

/// Whether the session runs the XDG autostart entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Support {
    Runs,
    NotRun,
    /// The product cannot tell, so it claims nothing.
    Unknown,
}

/// The names in a `XDG_CURRENT_DESKTOP` value: lower case, one per colon-separated word, an `X-`
/// prefix (`X-Cinnamon`) taken off.
pub(crate) fn desktop_names(desktop: &str) -> Vec<String> {
    desktop
        .split(':')
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .map(|name| match name.strip_prefix("x-") {
            Some(rest) => rest.to_owned(),
            None => name,
        })
        .collect()
}

/// Whether the session runs the XDG autostart entries: a desktop environment that does says
/// `Runs`; else the target decides, and an unknown target is an unknown answer.
pub(crate) fn support_of(reading: &Reading) -> Support {
    let names = reading.desktop.as_deref().map(desktop_names);
    if names
        .iter()
        .flatten()
        .any(|name| RUNNING_DESKTOPS.contains(&name.as_str()))
    {
        return Support::Runs;
    }
    match reading.target {
        TargetState::Active => Support::Runs,
        TargetState::Inactive => Support::NotRun,
        TargetState::Unknown => Support::Unknown,
    }
}

/// The target's state from the text of `systemctl show --property=LoadState,ActiveState`
/// (`Key=value` lines). Only a loaded unit that is `inactive` is [`TargetState::Inactive`]: a unit
/// that does not exist (a systemd built without the generator), a failed one and any text this
/// does not understand say nothing.
pub(crate) fn target_state_in(shown: &str) -> TargetState {
    let value = |key: &str| {
        shown
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(str::trim)
    };
    match (value("LoadState"), value("ActiveState")) {
        (Some("loaded"), Some("active" | "activating" | "reloading")) => TargetState::Active,
        (Some("loaded"), Some("inactive")) => TargetState::Inactive,
        _ => TargetState::Unknown,
    }
}

/// Whether the Hyprland configuration of the session is Lua: `hyprland.lua` is in the configuration
/// directory (`$XDG_CONFIG_HOME/hypr`, else `~/.config/hypr`) and `hyprland.conf` is not, so a line
/// for the old format would not apply. `exists` is the one question put to the disk, so that the
/// rule is checked on any host and no test reads the real home.
pub(crate) fn hyprland_uses_lua_in<F, E>(environment: F, exists: E) -> bool
where
    F: Fn(&str) -> Option<OsString>,
    E: Fn(&Path) -> bool,
{
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let Some(config_home) = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")))
    else {
        return false;
    };
    let directory = config_home.join("hypr");
    exists(&directory.join("hyprland.lua")) && !exists(&directory.join("hyprland.conf"))
}

/// Asks the user manager of systemd, through `program` (`systemctl`), for the target. A program
/// that is not there, that fails or that misses the deadline is [`TargetState::Unknown`]: the
/// session may well have no systemd at all, which is not an error to report.
fn ask_systemd(program: &OsStr, timeout: Duration) -> TargetState {
    let mut command = Command::new(program);
    command
        .args(["--user", "show", "--property=LoadState,ActiveState", TARGET])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(process) = spawn_owned(&mut command) else {
        return TargetState::Unknown;
    };
    match process.output_within(&[], timeout) {
        Ok(output) if output.status.success() => {
            target_state_in(&String::from_utf8_lossy(&output.stdout))
        }
        _ => TargetState::Unknown,
    }
}

/// The reading of this process's own session; knows nothing in a test process, and nothing on a
/// system that has no XDG autostart (Windows: the entry is a registry value that always runs).
fn read_system() -> Reading {
    if is_test_process() || !cfg!(unix) {
        return Reading::unknown();
    }
    let desktop =
        std::env::var_os("XDG_CURRENT_DESKTOP").and_then(|value| value.into_string().ok());
    let on_hyprland = desktop
        .as_deref()
        .is_some_and(|names| desktop_names(names).iter().any(|name| name == "hyprland"));
    Reading {
        target: ask_systemd(OsStr::new("systemctl"), ASK_TIMEOUT),
        hyprland_lua: on_hyprland
            && hyprland_uses_lua_in(|name| std::env::var_os(name), |path| path.is_file()),
        desktop,
    }
}

/// How long `reading` is kept: [`RECHECK`] while it says the session runs no entries, [`FRESH`]
/// otherwise.
fn keep_for(reading: &Reading) -> Duration {
    if support_of(reading) == Support::NotRun {
        RECHECK
    } else {
        FRESH
    }
}

/// A session, read when asked and kept for [`FRESH`] ([`RECHECK`] while it runs no entries).
#[derive(Debug)]
pub(crate) struct Session {
    read: fn() -> Reading,
    last: Mutex<Option<(Instant, Reading)>>,
}

impl Session {
    /// The session this process runs in.
    pub(crate) fn system() -> Self {
        Self::reading(read_system)
    }

    /// A session that is read by `read`: how a test names the session it runs in.
    pub(crate) fn reading(read: fn() -> Reading) -> Self {
        Self {
            read,
            last: Mutex::new(None),
        }
    }

    /// The session now, from the last reading when it is younger than [`FRESH`].
    pub(crate) fn current(&self) -> Reading {
        let kept = self.last.lock_recover().clone();
        if let Some((taken, reading)) = kept
            && taken.elapsed() < keep_for(&reading)
        {
            return reading;
        }
        let reading = (self.read)();
        *self.last.lock_recover() = Some((Instant::now(), reading.clone()));
        reading
    }
}

#[cfg(test)]
mod tests;
