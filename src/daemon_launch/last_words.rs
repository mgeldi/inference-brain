//! `daemon-last-words.txt`: why a daemon that an app started died after it served.
//!
//! The pipe of a daemon's standard error is given up when the daemon serves (`--release-stderr`),
//! so what the daemon says when it fails later goes nowhere: its final `error: ...` line and the
//! message of a panic on its main thread are written to the null device. A daemon started with
//! that option therefore leaves its last words in a file of its log folder, and its owner reads
//! them when it sees the daemon gone.
//!
//! The daemon's half ([`LastWords`]): once it serves, [`LastWords::arm`] removes the file of an
//! earlier run and arms the panic hook; when the run ends on an error, [`LastWords::record`] writes
//! the error; a clean stop writes nothing. The owner's half ([`Since::reason`]): the headline of
//! the file, when the file is newer than the start of the daemon it spawned.
//!
//! The file is one fixed name, replaced as a whole on each write (`platform::fs::write_atomic`,
//! 0600), at most [`MAX_BYTES`] long, and it is scrubbed on a best-effort basis: every line goes
//! through the scrubber the caller passes ([`Scrub`]; the command line hands over `product`'s,
//! which a layer this low cannot name), and the quoted lines of a parser's report of a source it
//! could not read are dropped, because they hold what a person wrote. The diagnostic package never
//! carries the file, as it never carries `daemon-start.log`.
//!
//! The owner reads it bounded and without following a link (`platform::fs::read_regular`, the
//! first [`MAX_BYTES`] of it), so a file that someone else put there is a cut file or none.
//!
//! Start at [`LastWords`] for the writer and at [`Since`] for the reader.

use super::start_log::{headline_of, kept_line};
use crate::platform::fs::{Mode, read_regular, write_atomic};
use crate::platform::stdio::error_line;
use crate::sync::LockExt;
use std::fmt::Display;
use std::io::Read;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};
use std::time::SystemTime;

/// The name of the file in the log folder.
pub(crate) const FILE_NAME: &str = "daemon-last-words.txt";
/// The most the file holds, and the most the owner reads of it.
pub(crate) const MAX_BYTES: usize = 4096;
/// What ends a text that did not fit.
const CUT_NOTE: &str = "[the rest is not kept]";

/// Takes the secrets out of one line of text.
pub(crate) type Scrub = fn(&str) -> String;

/// Where a panic on the main thread writes, while a daemon that leaves its last words serves.
static TARGET: Mutex<Option<LastWords>> = Mutex::new(None);
/// The panic hook is put in front of the previous one once per process.
static HOOKED: Once = Once::new();

/// The writer of one daemon's last words.
#[derive(Clone, Debug)]
pub(crate) struct LastWords {
    path: PathBuf,
    scrub: Scrub,
}

impl LastWords {
    /// The writer for the file in `log_dir`; nothing is touched yet.
    pub(crate) fn in_dir(log_dir: &Path, scrub: Scrub) -> Self {
        Self {
            path: log_dir.join(FILE_NAME),
            scrub,
        }
    }

    /// The daemon serves: the file of an earlier run goes (it would say why *that* run died), and
    /// a panic on the main thread from here on is written.
    pub(crate) fn arm(&self) {
        match std::fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => error_line!(
                "[inference-brain] the last words of an earlier run could not be removed: {error}"
            ),
        }
        *TARGET.lock_recover() = Some(self.clone());
        HOOKED.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                note_panic(info);
                previous(info);
            }));
        });
    }

    /// The daemon's run is over: a panic after this is nobody's last word.
    pub(crate) fn disarm(&self) {
        *TARGET.lock_recover() = None;
    }

    /// Writes `error` as the last words. Not an error itself when it cannot: the daemon is on its
    /// way out and has nowhere left to say so but the stream it gave up.
    pub(crate) fn record(&self, error: &dyn Display) {
        self.write(&format!("error: {error}"));
    }

    fn write(&self, text: &str) {
        let body = render(text, self.scrub);
        if let Err(error) = write_atomic(&self.path, body.as_bytes(), Mode::Private) {
            error_line!("[inference-brain] the daemon's last words could not be written: {error}");
        }
    }
}

/// The hook: a panic on the main thread ends the daemon, so it is the daemon's last word. A panic
/// on another thread does not, and a file that blamed a later kill on it would mislead.
fn note_panic(info: &PanicHookInfo<'_>) {
    if std::thread::current().name() != Some("main") {
        return;
    }
    // the writer is copied out, so that no lock is held across the write
    let target = TARGET.lock_recover().clone();
    let Some(target) = target else {
        return;
    };
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("without a message");
    let place = info
        .location()
        .map(|place| format!(" (at {}:{})", place.file(), place.line()))
        .unwrap_or_default();
    target.write(&format!("error: the daemon panicked: {message}{place}"));
}

/// `text` as the file holds it: the lines that say something, each scrubbed, at most
/// [`MAX_BYTES`] and, when it was longer, cut at a character with the note that the rest is not
/// kept.
fn render(text: &str, scrub: Scrub) -> String {
    let mut body = String::new();
    for line in text.lines().filter_map(kept_line) {
        body.push_str(&scrub(&line));
        body.push('\n');
        if body.len() > MAX_BYTES {
            break;
        }
    }
    if body.len() > MAX_BYTES {
        // the text, a line break, the note and a line break fill the bound exactly
        let mut end = MAX_BYTES - CUT_NOTE.len() - 2;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        body.truncate(end);
        body.push('\n');
        body.push_str(CUT_NOTE);
        body.push('\n');
    }
    body
}

/// What an owner needs to read the last words of the daemon it spawned: where, and since when.
#[derive(Clone, Debug)]
pub(crate) struct Since {
    dir: PathBuf,
    started: SystemTime,
}

impl Since {
    /// The daemon is about to be spawned: a file older than this moment is an earlier run's.
    pub(crate) fn now(log_dir: &Path) -> Self {
        Self {
            dir: log_dir.to_path_buf(),
            started: SystemTime::now(),
        }
    }

    /// The headline of the last words, when there are some of this run: the file is a regular file
    /// (a link is not followed), was written after the spawn, and its first [`MAX_BYTES`] are read.
    /// `None` otherwise.
    pub(crate) fn reason(&self) -> Option<String> {
        reason_since(&self.dir, self.started)
    }
}

fn reason_since(dir: &Path, started: SystemTime) -> Option<String> {
    let file = read_regular(&dir.join(FILE_NAME)).ok()?;
    if file.metadata().ok()?.modified().ok()? <= started {
        return None;
    }
    let mut bytes = Vec::new();
    // a longer file is cut: its headline is its first line
    file.take(MAX_BYTES as u64).read_to_end(&mut bytes).ok()?;
    headline_of(&bytes)
}

#[cfg(test)]
mod tests;
