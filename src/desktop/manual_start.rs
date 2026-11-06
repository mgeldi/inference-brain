//! The line a person adds to a session's own startup list when the session starts no XDG
//! autostart entries (`platform::session`): the exact command of the "Start at login" entry, in the
//! words of the compositor's configuration.
//!
//! [`list_of`] names the configuration from `XDG_CURRENT_DESKTOP` (and, for Hyprland, from the file
//! the session's configuration is in); [`line_for`] writes the line. Hyprland takes
//! `exec-once = <command>` in `hyprland.conf` and `hl.exec_cmd("<command>")` in `hyprland.lua`, Sway
//! `exec <command>`, all three read by a shell, so the program is quoted for one; niri takes
//! `spawn-at-startup "<program>" "<argument>"`, one string per word. A compositor that is not known
//! gets the command alone. Where a configuration language has its own escapes the line carries
//! them: `hyprland.conf` reads `#` as the start of a comment (`##` is a literal one), the Lua form
//! is a Lua string, the niri form a KDL string. Sway expands `$name` for a name its configuration
//! `set`, in the command as well; a path that holds one is the person's to adjust, and the line
//! leaves it as it is. The program is the absolute path
//! the entry itself names (`LoginStart`), never a name that depends on `PATH`. Start at
//! [`manual_start`].

use crate::app::autostart::LoginStart;
use crate::platform::session::{Reading, desktop_names};
use crate::product::{ManualStart, StartupList};
use std::path::Path;

/// The configuration a `XDG_CURRENT_DESKTOP` value names: the first of its words that is a
/// compositor with a line of its own. `hyprland_lua` says the Hyprland configuration of the
/// session is the Lua one.
pub(crate) fn list_of(desktop: Option<&str>, hyprland_lua: bool) -> StartupList {
    desktop
        .map(desktop_names)
        .into_iter()
        .flatten()
        .find_map(|name| match name.as_str() {
            "hyprland" if hyprland_lua => Some(StartupList::HyprlandLua),
            "hyprland" => Some(StartupList::Hyprland),
            "sway" => Some(StartupList::Sway),
            "niri" => Some(StartupList::Niri),
            _ => None,
        })
        .unwrap_or(StartupList::Other)
}

/// `text` as one word for a POSIX shell: as it is when every character is plain, else in single
/// quotes with each single quote written `'\''`.
fn shell_word(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_-+=:,./@%".contains(ch));
    if plain {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `text` as a string of Lua or of niri's configuration language (KDL): in double quotes, a
/// backslash and a double quote written with a backslash.
fn quoted_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', r#"\""#))
}

/// The line for `list` that starts `exe` with `args`.
pub(crate) fn line_for(list: StartupList, exe: &Path, args: &[&str]) -> String {
    let words =
        || std::iter::once(exe.display().to_string()).chain(args.iter().map(|a| (*a).to_owned()));
    let command = || {
        words()
            .map(|word| shell_word(&word))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match list {
        // `#` starts a comment in hyprlang, also inside quotes; `##` is a literal one
        StartupList::Hyprland => format!("exec-once = {}", command().replace('#', "##")),
        StartupList::HyprlandLua => format!("hl.exec_cmd({})", quoted_string(&command())),
        StartupList::Sway => format!("exec {}", command()),
        StartupList::Niri => format!(
            "spawn-at-startup {}",
            words()
                .map(|word| quoted_string(&word))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        StartupList::Other => command(),
    }
}

/// What to add for `start`, in the configuration the session `reading` names.
pub(crate) fn manual_start(reading: &Reading, start: &LoginStart) -> ManualStart {
    let list = list_of(reading.desktop.as_deref(), reading.hyprland_lua);
    ManualStart {
        list,
        line: line_for(list, start.exe, start.args),
    }
}

#[cfg(test)]
mod tests;
