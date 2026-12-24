//! The crash bundle of a model that stopped: the few lines the window shows as the reason.
//!
//! When a model stops by itself the Supervisor writes a folder under the product's own log
//! directory — `<log_dir>/crashes/<unix_ms>-<model>-pid<N>/`, holding `metadata.json`,
//! `raw-logs.json` and `events.json` — and names it in `last_crash_log_dir` of the status. This
//! module reads the one thing of that folder the window needs: the last lines of the backend's
//! output that look like trouble, **of the process that stopped**: the log ring holds the
//! lines of every model that ran before it, and a line names its process (`pid`), so only the lines
//! of the folder's `pid<N>` are kept; a line that names no process, and every line of a
//! folder name that states none, are kept.
//!
//! The rule, which a caller cannot talk around: **only a folder directly below
//! `<log_dir>/crashes` of this install's own log directory is a crash folder**. The log directory
//! and the target are both canonicalised, so a symbolic link planted in `crashes` that points
//! elsewhere is refused, as are the log directory itself, the `crashes` folder itself, a sibling
//! of it, and any path with a `.` or `..` part. Only `raw-logs.json` of that folder is opened,
//! only as a regular file of at most 2 MiB (`platform::fs::open_regular_within`, which never
//! blocks), and a bigger file is refused and never read in part. Nothing is written, and no
//! process and no daemon is started.
//!
//! Start at [`crash_summary`]; `crash_folder` is the same door the file-manager open uses, so
//! the window can only be shown a folder this module has read. The answer is `{ "path", "lines" }`
//! with the lines oldest first: the last twenty of the backend's output that carry one of the words
//! of `SIGNALS`, in the order they were written. Both of its streams are read: which one an engine
//! reports an error on is its own choice, and an update may change it.
//!
//! Every refusal is a [`DesktopError::Refused`] that names the command: a path outside the rule,
//! a folder that is not there, a folder with no `raw-logs.json`, a file past the bound, a document
//! the product did not write. Nothing panics, and no line is forwarded raw: a control character
//! of a line becomes a space, so one line of the file stays one line of the reply.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::error::DesktopError;
use crate::platform::fs::open_regular_within;

/// The most one `raw-logs.json` may weigh: 2 MiB. Past it the folder is refused, not read in part.
pub(crate) const LIMIT: u64 = 2 * 1024 * 1024;

/// The most lines of the backend's output the window is given.
pub(crate) const LINES: usize = 20;

/// The words that make a line of the backend's output one a person should be shown. The
/// two spaced ones are the level letters a backend writes between its stamp and its text.
pub(crate) const SIGNALS: [&str; 8] = [
    " E ",
    " W ",
    "error",
    "Error",
    "failed",
    "exiting",
    "Traceback",
    "panicked",
];

/// The name of the log document inside a crash folder: the one file this read opens.
const RAW_LOGS: &str = "raw-logs.json";
/// The folder of the bundles, below the log directory.
const CRASHES: &str = "crashes";
/// The role word of the stream of the model the daemon launched.
const BACKEND: &str = "model";

/// The words of the folder rule, which every refusal of a path states.
const RULE: &str =
    "only a folder the product wrote below its own log folder's crashes folder is a crash folder";

/// The last lines of one crash folder, and the folder they came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CrashSummary {
    /// The folder, as the window gave it.
    pub path: String,
    /// The lines, oldest first, at most `LINES` of them.
    pub lines: Vec<String>,
}

/// The last lines of the backend's output in the crash folder `path` below `log_dir`.
///
/// # Errors
///
/// [`DesktopError::Refused`] for a path that is not a crash folder of this install, for a folder
/// or a `raw-logs.json` that is not there, for a file past `LIMIT`, and for a document that is
/// not the one the product writes.
pub fn crash_summary(log_dir: &Path, path: &Path) -> Result<CrashSummary, DesktopError> {
    const ACTION: &str = "crash_summary";
    let folder = crash_folder(log_dir, path, ACTION)?;
    let text = read_document(&folder, ACTION)?;
    let logs = parse(&text, ACTION)?;
    Ok(CrashSummary {
        path: path.display().to_string(),
        lines: trouble(&logs, pid_of_folder(&folder)),
    })
}

/// The process a crash folder is named after: the `<N>` of `<unix_ms>-<model>-pid<N>`.
fn pid_of_folder(folder: &Path) -> Option<u32> {
    let name = folder.file_name()?.to_str()?;
    name.rsplit_once("-pid")?.1.parse().ok()
}

/// `path` when it is a crash folder of this install: a folder directly below
/// `<log_dir>/crashes`, read through every symbolic link. `action` is the command's wire name,
/// which the refusal names.
///
/// # Errors
///
/// [`DesktopError::Refused`] for any path the module header's rule refuses.
pub(crate) fn crash_folder(
    log_dir: &Path,
    path: &Path,
    action: &'static str,
) -> Result<PathBuf, DesktopError> {
    if !is_one_name(path) {
        return Err(DesktopError::Refused {
            action,
            reason: RULE,
        });
    }
    // The crashes folder itself is resolved, not the log folder above it: where a file system
    // layer serves one path from two places (the per-package redirection of a packaged Windows
    // app), the log folder and a crash folder below it can resolve to different places, while a
    // crash folder and its own parent never do.
    let crashes =
        std::fs::canonicalize(log_dir.join(CRASHES)).map_err(|_| DesktopError::Refused {
            action,
            reason: "this install has no crashes folder to read a crash folder under",
        })?;
    let folder = std::fs::canonicalize(path).map_err(|_| DesktopError::Refused {
        action,
        reason: "that crash folder is not there",
    })?;
    if folder.parent() != Some(crashes.as_path()) {
        return Err(DesktopError::Refused {
            action,
            reason: RULE,
        });
    }
    Ok(folder)
}

/// A path that cannot mean "one folder up": absolute, with a last component of its own, and with
/// no `.` or `..` part. The rule of the module header, read off the path itself.
fn is_one_name(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && !path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
}

/// The `raw-logs.json` of `folder`, read whole: the open has already bounded it to `LIMIT`.
fn read_document(folder: &Path, action: &'static str) -> Result<String, DesktopError> {
    let mut handle = open_regular_within(&folder.join(RAW_LOGS), LIMIT).map_err(|source| {
        DesktopError::Refused {
            action,
            reason: why_not_openable(&source),
        }
    })?;
    let mut text = String::new();
    handle
        .read_to_string(&mut text)
        .map_err(|_| DesktopError::Refused {
            action,
            reason: "the raw-logs.json of that folder cannot be read",
        })?;
    Ok(text)
}

/// Why the bounded open refused, in words that fit the window's sentence.
fn why_not_openable(source: &std::io::Error) -> &'static str {
    match source.kind() {
        std::io::ErrorKind::NotFound => "that crash folder holds no raw-logs.json",
        std::io::ErrorKind::FileTooLarge => {
            "its raw-logs.json is longer than the 2 MiB the shell reads"
        }
        std::io::ErrorKind::InvalidInput => "its raw-logs.json is not a regular file",
        _ => "its raw-logs.json cannot be opened for reading",
    }
}

/// The document of the log snapshot, read for the one thing of it this read answers.
fn parse(text: &str, action: &'static str) -> Result<Logs, DesktopError> {
    serde_json::from_str(text).map_err(|_| DesktopError::Refused {
        action,
        reason: "the raw-logs.json of that folder is not a log document the product wrote",
    })
}

/// The lines of the backend's output that look like trouble, of the process `pid` when it is known:
/// the last `LINES` of them, oldest first, each on one line of its own. The sort is stable, so the
/// lines of one stream keep their order.
fn trouble(logs: &Logs, pid: Option<u32>) -> Vec<String> {
    let mut kept: Vec<&Line> = logs
        .streams
        .iter()
        .filter(|stream| stream.role == BACKEND)
        .flat_map(|stream| stream.lines.iter())
        .filter(|line| pid.is_none_or(|pid| line.pid.is_none_or(|own| own == pid)))
        .filter(|line| looks_like_trouble(&line.text))
        .collect();
    kept.sort_by_key(|line| line.timestamp_ms);
    kept[kept.len().saturating_sub(LINES)..]
        .iter()
        .map(|line| one_line(&line.text))
        .collect()
}

/// Whether the text of a line carries one of the words of `SIGNALS`.
fn looks_like_trouble(text: &str) -> bool {
    SIGNALS.iter().any(|word| text.contains(word))
}

/// `text` as one line: every control character (and every run of spaces, tabs and newlines a line
/// carries) becomes one space, so a line of the file is never forwarded as two.
fn one_line(text: &str) -> String {
    text.split(|ch: char| ch.is_control() || ch.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The part of the `/logs` document this read needs: the streams, and the text of each line.
#[derive(Deserialize)]
struct Logs {
    streams: Vec<Stream>,
}

/// One stream of the snapshot: the role it was captured from, and its lines.
#[derive(Deserialize)]
struct Stream {
    role: String,
    lines: Vec<Line>,
}

/// One captured line: when it was read, its text, and the process that wrote it where the writer
/// names one.
#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    timestamp_ms: u64,
    text: String,
    #[serde(default)]
    pid: Option<u32>,
}
