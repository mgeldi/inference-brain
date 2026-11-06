//! The log of the desktop shell itself: `desktop.log` in the log folder of the app (`app.log_dir`,
//! the folder the window's "Logs" button opens).
//!
//! The shell says things nobody is at a terminal to read: a command the core rejected, with the
//! socket and the path its sentence names and the window's own words leave out; a notification
//! that did not go out; the render decision; a tray that was not updated. Each such line goes to
//! standard error, as it always did, and is appended here too, so that "Details are in the logs" is
//! true where the button leads.
//!
//! The file is created private (0600, and the folder too when it has to be made), opened for
//! appending without following a link at its name (`platform::fs::private_file`), and bounded: when
//! a line would take it past [`MAX_BYTES`] it is moved to `desktop.log.1` (replacing the one that
//! was there) and a new file starts, so the shell keeps about twice that. A writer on its own never
//! passes the bound; writers at the same moment can, by what they add while a rotation is under way
//! (they do not wait for it, see below), so the bound is a size to stay near and not a guarantee. A
//! file that was there with a wider mode than 0600 is narrowed. A line is cut at [`MAX_LINE_BYTES`]
//! and kept to one line. A write that fails never fails the caller: it is said once on standard
//! error and the lines go on to standard error alone.
//!
//! Lines said before the folder is known (the render decision comes first of all) wait in a short
//! list and are written by [`start`]. No lock is held across file I/O (rule 2): the list is taken
//! out of its lock before it is written, and the one rotation at a time is an atomic flag, not a
//! lock; a thread that finds a rotation under way writes on, and its line lands in the file that is
//! being kept. The lines carry no credential value: a credential's value travels only inside a job,
//! and a command that is rejected before a job exists is rejected with words that name an action, a
//! socket, a path or an id (`shell_log_tests` plants a canary in a refused `StoreCredential`).

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::clock;
use crate::platform::fs::{PrivateOpen, private_directory, private_file, replace};
use crate::sync::LockExt;

/// The name of the log file in the log folder.
pub const FILE_NAME: &str = "desktop.log";
/// The name the full file is moved to; the file before it is gone.
pub const KEPT_NAME: &str = "desktop.log.1";
/// How large the file may grow before it is moved aside: 1 MiB.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// The longest line, in bytes; a longer one is cut and says so.
pub const MAX_LINE_BYTES: usize = 4096;
/// How many lines may wait for the folder to be known.
const EARLY_LINES: usize = 64;

/// One log file and the folder it lives in.
#[derive(Debug)]
pub struct ShellLog {
    dir: PathBuf,
    max_bytes: u64,
    /// A rotation is under way: one at a time.
    rotating: AtomicBool,
    /// A failed write has been said on standard error.
    warned: AtomicBool,
}

impl ShellLog {
    /// A log in `dir` that moves its file aside at `max_bytes`. Nothing is created yet.
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self {
            dir,
            max_bytes,
            rotating: AtomicBool::new(false),
            warned: AtomicBool::new(false),
        }
    }

    /// The file lines are appended to.
    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    /// Appends `line`, stamped with the time, and moves the file aside first when the line would
    /// take it past the bound.
    ///
    /// # Errors
    ///
    /// The folder or the file cannot be made or written, or the name of the file is a link.
    pub fn append(&self, line: &str) -> io::Result<()> {
        self.append_at(clock::unix_seconds(), line)
    }

    /// [`ShellLog::append`] with the time given: the tests' and the early lines'.
    pub(crate) fn append_at(&self, seconds: u64, line: &str) -> io::Result<()> {
        let entry = format!("{seconds} {}\n", clipped(line));
        if !self.dir.is_dir() {
            private_directory(&self.dir)?;
        }
        let path = self.path();
        self.make_room(&path, entry.len())?;
        let mut file = private_file(&path, PrivateOpen::Append)?;
        narrowed(&file)?;
        file.write_all(entry.as_bytes())
    }

    /// [`ShellLog::append`] for a caller that has nothing to do with a failure: it is said once on
    /// standard error, the lines still go there, and the next call tries again.
    pub fn note(&self, line: &str) {
        self.note_at(clock::unix_seconds(), line);
    }

    fn note_at(&self, seconds: u64, line: &str) {
        if let Err(error) = self.append_at(seconds, line)
            && !self.warned.swap(true, Ordering::AcqRel)
        {
            eprintln!(
                "inference-brain: the shell log {} was not written: {error}",
                self.path().display()
            );
        }
    }

    /// Whether `incoming` more bytes would take the file past the bound.
    fn over(&self, path: &Path, incoming: usize) -> bool {
        let incoming = u64::try_from(incoming).unwrap_or(u64::MAX);
        std::fs::metadata(path)
            .is_ok_and(|file| file.len().saturating_add(incoming) > self.max_bytes)
    }

    /// Moves the full file to the kept name, once, whatever number of threads found it full. The
    /// size is read again after the flag is won: a thread that read it before another rotated does
    /// not move the new file over the kept one.
    fn make_room(&self, path: &Path, incoming: usize) -> io::Result<()> {
        if !self.over(path, incoming) || self.rotating.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let moved = if self.over(path, incoming) {
            replace(path, &self.dir.join(KEPT_NAME))
        } else {
            Ok(())
        };
        self.rotating.store(false, Ordering::Release);
        moved
    }
}

/// A file that was made by someone else with a wider mode than 0600 is narrowed to it.
#[cfg(unix)]
fn narrowed(file: &std::fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = file.metadata()?.permissions().mode();
    if mode & 0o077 == 0 {
        return Ok(());
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
}

/// The file of a private folder on Windows is private through its folder's access list.
#[cfg(not(unix))]
fn narrowed(_file: &std::fs::File) -> io::Result<()> {
    Ok(())
}

/// `line` cut to [`MAX_LINE_BYTES`] at a character boundary, with a mark where it was cut, and with
/// control characters (line breaks among them) made spaces so that a line stays one line.
fn clipped(line: &str) -> String {
    let flat: String = line
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if flat.len() <= MAX_LINE_BYTES {
        return flat;
    }
    let mut end = MAX_LINE_BYTES;
    while !flat.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}... [cut]", &flat[..end])
}

/// The log of this process, once [`start`] has said where it is.
static ACTIVE: OnceLock<ShellLog> = OnceLock::new();
/// Lines said before that, with the time they were said.
static EARLY: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

/// Says where the log is: the log folder of the app. The lines said so far are written first. Called
/// once, when the core is up; a second call keeps the first folder.
pub fn start(log_dir: &Path) {
    let log = ACTIVE.get_or_init(|| ShellLog::new(log_dir.to_path_buf(), MAX_BYTES));
    flush(log);
}

/// Writes the lines that were waiting. Taken out of the lock first: no lock is held across a write.
fn flush(log: &ShellLog) {
    let waiting = std::mem::take(&mut *EARLY.lock_recover());
    for (seconds, line) in waiting {
        log.note_at(seconds, &line);
    }
}

/// Says `line` on standard error and in the log file. Before [`start`] it waits for the file.
pub fn note(line: &str) {
    eprintln!("{line}");
    if let Some(log) = ACTIVE.get() {
        log.note(line);
        return;
    }
    {
        let mut early = EARLY.lock_recover();
        if early.len() < EARLY_LINES {
            early.push((clock::unix_seconds(), line.to_owned()));
        }
    }
    // a `start` that ran between the look and the push has already taken the list: take it again
    if let Some(log) = ACTIVE.get() {
        flush(log);
    }
}
