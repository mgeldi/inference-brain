//! The log files of the product's log directory, as the package carries them when the person
//! chose to include logs. A log is the one source of free text in the package — a backend prints
//! what it likes — so these files go through the scrubber like everything else and the package
//! says what that is worth. Start at [`log_parts`].
//!
//! The files of the folder that are **not** carried are the daemon's start log
//! (`daemon_launch::start_log`) and its last words (`daemon_launch::last_words`, scrubbed already,
//! and not carried all the same: it is made of the same kind of line). The start log holds the
//! daemon's standard error from its first moments, and a parser's report of a catalog it could not
//! read quotes the line it choked on, which is where a key pasted without its quotes sits. The
//! package never quotes a configuration error, and a scrubber that works by the shapes it knows is
//! no promise for a file made of such lines.
//!
//! A file is never read whole: a long run leaves telemetry and job logs without a bound, so only the
//! last [`READ_WINDOW`] bytes of a file are read, as text with invalid bytes replaced. The window
//! is scrubbed **first**, as the text it is — a file that is one pretty-printed JSON document is
//! read as a document, which a window cut to its last lines is not — and then the last lines of the
//! scrubbed window are kept.
use super::super::scrub::{Home, scrub_text};
use super::{LOG_TAIL_LINES, Part, cap, tail};
use crate::daemon_launch::{last_words, start_log};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most log files it carries, newest first: a long-lived run leaves one job log per action.
const LOG_FILES: usize = 20;
/// The deepest the log directory is walked.
const LOG_DEPTH: usize = 3;
/// How much of the end of a file is read: twice what a part may hold, so a cut at a line still
/// leaves a full part.
const READ_WINDOW: u64 = 1024 * 1024;

/// The tail of every log file of the product's log directory, newest files first, each under
/// `logs/<its path in that directory>`.
pub(super) fn log_parts(root: &Path, home: &Home) -> Vec<Part> {
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    gather_logs(root, &mut files, 0);
    files.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    files
        .into_iter()
        .take(LOG_FILES)
        .filter_map(|(_, path)| {
            let (text, truncated) = read_tail(&path)?;
            let inside = path.strip_prefix(root).ok()?;
            let name = format!("logs/{}", inside.to_string_lossy().replace('\\', "/"));
            let shown = tail(&scrub_text(&text, home), LOG_TAIL_LINES);
            let shown = if truncated {
                format!("... the earlier part of this file was not read ...\n{shown}")
            } else {
                shown
            };
            Some(Part {
                name,
                text: cap(shown),
            })
        })
        .collect()
}

/// The regular files under `dir`, with their modification time, to `LOG_DEPTH` levels. A link is not
/// followed and a file that cannot be inspected is passed over: the package is a best-effort picture
/// of a machine that is already in trouble.
fn gather_logs(dir: &Path, files: &mut Vec<(SystemTime, PathBuf)>, depth: usize) {
    if depth > LOG_DEPTH || files.len() >= LOG_FILES * 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        if metadata.is_dir() {
            gather_logs(&path, files, depth + 1);
        } else if metadata.is_file() && !is_start_log(&path) {
            files.push((metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH), path));
        }
    }
}

/// Whether `path` is the daemon's start log, the one before it or its last words: never in the
/// package.
fn is_start_log(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name == start_log::FILE_NAME
            || name == start_log::KEPT_NAME
            || name == last_words::FILE_NAME
    })
}

/// The last [`READ_WINDOW`] bytes of the file as text, and whether the file was longer. A window
/// that begins inside a line drops that partial line.
fn read_tail(path: &Path) -> Option<(String, bool)> {
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(READ_WINDOW);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(READ_WINDOW).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if start == 0 {
        return Some((text, false));
    }
    let whole_lines = text
        .split_once('\n')
        .map_or_else(String::new, |(_, rest)| rest.to_owned());
    Some((whole_lines, true))
}
