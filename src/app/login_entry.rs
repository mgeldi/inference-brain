//! What the file at the name of the autostart entry is, as far as Inference Brain may touch it.
//!
//! The autostart directory is the person's. Inference Brain writes one file there, named by the
//! application identifier, and marks it with `X-Inference-Brain-Managed=true`. That marker is the
//! whole of the product's claim: a file that carries it is the product's to rewrite and to take
//! away, and a file that does not (one a person or a desktop tool made, a link into a dotfiles
//! repository, a directory, anything that cannot be read as text) is never changed or removed.
//! [`state_of`] reads the file without following a link and says which it is; the writers in
//! `autostart` act on that answer and nothing else.
//!
//! A file of the product's is still judged before it is trusted. It is [`EntryState::Disabled`]
//! when a desktop tool turned it off (GNOME writes `X-GNOME-Autostart-enabled=false`, KDE
//! `Hidden=true`, into the file instead of deleting it), and [`EntryState::Stale`] when the program
//! its `Exec=` names is gone, or is another copy of this very program (the same arguments, a
//! different path: an install that moved). Both are the product's to repair at the next start or
//! toggle; only the first is left alone by a start, because a person chose it. Start at
//! [`state_of`].

use std::path::Path;

/// The line that marks a file as the product's.
pub(crate) const MARKER_LINE: &str = "X-Inference-Brain-Managed=true";

/// The key of the marker line.
const MARKER_KEY: &str = "X-Inference-Brain-Managed";

/// The most of an entry that is read: a real one is a few hundred bytes, and a file that is larger
/// is not ours.
const MAX_ENTRY_BYTES: u64 = 64 * 1024;

/// What is at the name of the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryState {
    /// Nothing is there (or the directory is not).
    Missing,
    /// The product's entry, switched on, whose program is there.
    Current,
    /// The product's entry, switched on, whose program is gone or is another copy of this one.
    Stale,
    /// The product's entry that the desktop switched off.
    Disabled,
    /// A file, a link or a directory the product did not make.
    Foreign,
}

/// The state of the file `path`, for a program that starts as `exe` with `arguments`. A link is
/// never followed: it is foreign, whatever it points at, and so is anything that cannot be read.
pub(crate) fn state_of(path: &Path, exe: &Path, arguments: &str) -> EntryState {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if is_absent(&error) => return EntryState::Missing,
        // a directory that cannot be listed says nothing about the file: do not write into it
        Err(_) => return EntryState::Foreign,
    };
    if !meta.file_type().is_file() || meta.len() > MAX_ENTRY_BYTES {
        return EntryState::Foreign;
    }
    match std::fs::read_to_string(path) {
        Ok(text) => classify(&text, exe, arguments),
        Err(_) => EntryState::Foreign,
    }
}

/// Whether `error` says that there is no file, or no directory to hold one.
fn is_absent(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// The state of an entry whose text is `text`.
fn classify(text: &str, exe: &Path, arguments: &str) -> EntryState {
    let keys = desktop_entry_keys(text);
    let get = |name: &str| {
        keys.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    };
    if get(MARKER_KEY) != Some("true") {
        return EntryState::Foreign;
    }
    let off = |name: &str, word: &str| get(name).is_some_and(|v| v.eq_ignore_ascii_case(word));
    if off("Hidden", "true") || off("X-GNOME-Autostart-enabled", "false") {
        return EntryState::Disabled;
    }
    match get("Exec").and_then(split_exec) {
        Some((program, rest)) => program_state(&program, &rest, exe, arguments),
        None => EntryState::Stale,
    }
}

/// The `key=value` lines of the `[Desktop Entry]` group, as written (no value is unescaped).
fn desktop_entry_keys(text: &str) -> Vec<(&str, &str)> {
    let mut in_group = false;
    let mut keys = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
        } else if let Some((key, value)) = line.split_once('=')
            && in_group
            && !line.starts_with('#')
        {
            keys.push((key.trim_end(), value.trim_start()));
        }
    }
    keys
}

/// How the program an `Exec=` line names stands: gone, or another copy of `exe` started the same
/// way, is stale; anything else is current. A program that is not an absolute path (found on the
/// `PATH` at login) is not judged.
fn program_state(program: &str, rest: &str, exe: &Path, arguments: &str) -> EntryState {
    let program = Path::new(program);
    if !program.is_absolute() {
        return EntryState::Current;
    }
    if !program.exists() {
        return EntryState::Stale;
    }
    if rest == arguments && !same_file(program, exe) {
        return EntryState::Stale;
    }
    EntryState::Current
}

/// Whether two paths name one file (links resolved when they can be).
fn same_file(first: &Path, second: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(first) == real(second)
}

/// The program and the rest of an `Exec=` value, undone from the two escapes the entry's writer
/// puts on them (`autostart::exec_word`): the Desktop Entry string rule (`\\` is one backslash),
/// `%%` for a literal percent sign, and the `Exec` quoting rule (inside double quotes a backslash
/// makes the next of `"`, `` ` ``, `$` and `\` literal).
pub(crate) fn split_exec(value: &str) -> Option<(String, String)> {
    let text = unescape_string(value).replace("%%", "%");
    let text = text.trim_start();
    let (program, rest) = match text.strip_prefix('"') {
        Some(inner) => quoted_word(inner)?,
        None => plain_word(text),
    };
    if program.is_empty() {
        return None;
    }
    Some((program, rest.trim().to_owned()))
}

/// The word that ends at the closing quote of `text`, and what follows the quote; `None` when the
/// quote is never closed.
fn quoted_word(text: &str) -> Option<(String, &str)> {
    let mut word = String::new();
    let mut chars = text.char_indices();
    while let Some((at, ch)) = chars.next() {
        if ch == '"' {
            return Some((word, &text[at + 1..]));
        }
        if ch != '\\' {
            word.push(ch);
            continue;
        }
        match chars.next() {
            Some((_, next)) if matches!(next, '"' | '`' | '$' | '\\') => word.push(next),
            Some((_, next)) => {
                word.push('\\');
                word.push(next);
            }
            None => word.push('\\'),
        }
    }
    None
}

/// The word up to the first white space of `text`, and the rest.
fn plain_word(text: &str) -> (String, &str) {
    match text.find(char::is_whitespace) {
        Some(at) => (text[..at].to_owned(), &text[at..]),
        None => (text.to_owned(), ""),
    }
}

/// The Desktop Entry string escapes: `\\`, `\s`, `\n`, `\t` and `\r`.
fn unescape_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn entry(exec: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName=Inference Brain\nExec={exec}\n{extra}")
    }

    #[test]
    fn only_a_file_with_the_marker_is_the_products() {
        let temp = TempDir::new("login-entry-marker");
        let program = temp.write("bin/ib", b"");
        let exec = format!("{} app --autostart", program.display());
        let state = |text: String| classify(&text, &program, "app --autostart");

        assert_eq!(state(entry(&exec, "")), EntryState::Foreign);
        assert_eq!(
            state(entry(&exec, "X-GNOME-Autostart-enabled=true\n")),
            EntryState::Foreign,
            "the old lines of the product had no marker"
        );
        assert_eq!(
            state(entry(&exec, &format!("{MARKER_LINE}\n"))),
            EntryState::Current
        );
        assert_eq!(
            state(entry(&exec, "X-Inference-Brain-Managed=false\n")),
            EntryState::Foreign
        );
        assert_eq!(
            classify(
                &format!("[Other]\n{MARKER_LINE}\n[Desktop Entry]\nExec={exec}\n"),
                &program,
                "app --autostart"
            ),
            EntryState::Foreign,
            "a marker in another group is not the entry's"
        );
    }

    #[test]
    fn a_link_a_directory_a_big_file_and_a_gap_are_judged_without_following_anything() {
        let temp = TempDir::new("login-entry-kinds");
        let program = temp.write("bin/ib", b"");
        let ours = entry(
            &format!("{} app --autostart", program.display()),
            &format!("{MARKER_LINE}\n"),
        );
        let file = temp.write("autostart/ours.desktop", ours.as_bytes());
        let state = |name: &str| {
            state_of(
                &temp.join("autostart").join(name),
                &program,
                "app --autostart",
            )
        };
        assert_eq!(state("ours.desktop"), EntryState::Current);
        assert_eq!(state("nothing.desktop"), EntryState::Missing);

        std::os::unix::fs::symlink(&file, temp.join("autostart/linked.desktop")).unwrap();
        assert_eq!(
            state("linked.desktop"),
            EntryState::Foreign,
            "a link to a file with the marker is still a link"
        );
        std::os::unix::fs::symlink("gone.desktop", temp.join("autostart/dangling.desktop"))
            .unwrap();
        assert_eq!(state("dangling.desktop"), EntryState::Foreign);
        std::fs::create_dir(temp.join("autostart/dir.desktop")).unwrap();
        assert_eq!(state("dir.desktop"), EntryState::Foreign);
        temp.write("autostart/big.desktop", vec![b'#'; 70_000]);
        assert_eq!(state("big.desktop"), EntryState::Foreign);
        assert_eq!(
            state_of(&temp.join("autostart/ours.desktop/inside"), &program, ""),
            EntryState::Missing,
            "a path below a file is no entry"
        );
    }

    #[test]
    fn a_program_that_is_gone_or_another_copy_of_this_one_is_stale() {
        let temp = TempDir::new("login-entry-stale");
        let current = temp.write("0.2/ib", b"");
        let old = temp.write("0.1/ib", b"");
        let marked = |exec: String| entry(&exec, &format!("{MARKER_LINE}\n"));
        let state = |exec: String| classify(&marked(exec), &current, "app --autostart");

        assert_eq!(
            state(format!("{} app --autostart", current.display())),
            EntryState::Current
        );
        assert_eq!(
            state(format!("{} app --autostart", old.display())),
            EntryState::Stale,
            "the same start of a program that is not this copy"
        );
        assert_eq!(
            state(format!("{} --autostart", old.display())),
            EntryState::Current,
            "the other program's line (the window's) is not judged by this copy's path"
        );
        assert_eq!(
            state("/gone/for/good/ib --autostart".to_owned()),
            EntryState::Stale,
            "a program that is not there"
        );
        assert_eq!(state("ib app --autostart".to_owned()), EntryState::Current);
        assert_eq!(
            classify(&entry("", &format!("{MARKER_LINE}\n")), &current, ""),
            EntryState::Stale,
            "an empty Exec starts nothing"
        );
    }

    #[test]
    fn what_a_desktop_tool_switched_off_is_disabled() {
        let temp = TempDir::new("login-entry-disabled");
        let program = temp.write("bin/ib", b"");
        let exec = format!("{} app --autostart", program.display());
        for off in [
            "X-GNOME-Autostart-enabled=false\n",
            "Hidden=true\n",
            "Hidden=TRUE\n",
        ] {
            let text = entry(&exec, &format!("{MARKER_LINE}\n{off}"));
            assert_eq!(
                classify(&text, &program, "app --autostart"),
                EntryState::Disabled,
                "{off}"
            );
        }
        let on = entry(
            &exec,
            &format!("{MARKER_LINE}\nX-GNOME-Autostart-enabled=true\nHidden=false\n"),
        );
        assert_eq!(
            classify(&on, &program, "app --autostart"),
            EntryState::Current
        );
    }

    #[test]
    fn the_program_of_an_exec_line_reads_back_as_it_was_written() {
        for path in [
            "/opt/inference-brain/ib",
            "/home/user/My Apps/ib",
            "/opt/a$b/ib",
            "/opt/back\\slash/ib",
            "/opt/50%/ib",
            "/opt/it's \"quoted\" `x`/ib",
        ] {
            let line = crate::app::autostart::LoginStart {
                exe: Path::new(path),
                args: &["app", "--autostart"],
                origin: crate::app::autostart::Origin::Installed,
            }
            .line();
            let (program, rest) = split_exec(&line).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(
                (program.as_str(), rest.as_str()),
                (path, "app --autostart"),
                "{line}"
            );
        }
        assert_eq!(split_exec("\"unclosed"), None);
        assert_eq!(split_exec("   "), None);
    }
}
