//! `daemon-start.log`: what the idle daemon writes on standard error, kept in the log folder, and
//! the one line of it that says why the daemon died.
//!
//! The daemon an app starts has no terminal, and a failure of its first moments (a catalog it
//! refuses, a socket path it cannot bind, a program that does not load) happens before its own
//! log writer runs. The owner therefore takes the daemon's standard error itself: a pipe that a
//! thread of the owner copies into a private file of the log folder, so even a failure the daemon
//! never got to log is on disk. This covers what a daemon-side log could not: an `ib` that dies
//! while it reads its arguments or its catalog, a loader error, a panic message, before any log
//! folder is known to the daemon. The owner always knows the folder, because it hands it over.
//!
//! The pipe exists for the start only. The daemon is started with `--release-stderr`: once it
//! serves, it points its own standard error at the null device. On Unix that closes the write end of
//! the pipe and the thread ends; on Windows the old handle stays open until the daemon exits (see
//! `platform::stdio`), so the thread ends with the daemon, and a caller never waits for it after a
//! successful start. Nothing the daemon does afterwards waits for its owner to read, and an owner
//! that dies cannot turn the daemon's next line into an `EPIPE` panic in the middle of its stop.
//! (The daemon's own lines go through `platform::stdio` and cannot panic either.) What a daemon
//! says after it released the stream is not on this pipe: the reason of a death after the start is
//! the daemon's last-words file ([`last_words`](super::last_words)).
//!
//! The file is bounded twice: each start begins a new file and moves the last one to
//! `daemon-start.log.1` (a retry does not erase the failure being looked for), and a file takes
//! [`MAX_FILE_BYTES`] and not a byte more, so a daemon that is chatty while it starts, or one that
//! predates `--release-stderr` and goes on echoing its model servers' lines, never grows it. The
//! pipe is read until the daemon closes it, whatever the file does, because a daemon that blocks
//! on a full pipe is a hung daemon. The last [`TAIL_BYTES`] stay in memory as well, for
//! [`StartCapture::reason`], which does not depend on the file being writable.
//!
//! Start at [`spawn_idle`](super::spawn_idle), which spawns the daemon and calls
//! [`StartCapture::attach`]; the builder pipes the stream, so every start of the idle daemon goes
//! through it.

use crate::platform::fs::{PrivateOpen, private_directory, private_file, replace};
use crate::platform::process::OwnedProcess;
use crate::platform::stdio::error_line;
use crate::sync::LockExt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ExitStatus};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The name of the file in the log folder.
pub(crate) const FILE_NAME: &str = "daemon-start.log";
/// The name the previous start's file is moved to.
pub(crate) const KEPT_NAME: &str = "daemon-start.log.1";
/// The most one start's file takes: 64 KiB.
pub(crate) const MAX_FILE_BYTES: usize = 64 * 1024;
/// How much of the end of the stream is kept in memory for [`StartCapture::reason`].
const TAIL_BYTES: usize = 16 * 1024;
/// The longest reason, in characters; a longer one is cut and says so.
const REASON_CHARS: usize = 300;
/// How many of the last meaningful lines are searched for the `error:` label of a failure.
const RECENT_LINES: usize = 12;
/// How long [`StartCapture::reason`] waits for the copy to reach the end of the stream after the
/// daemon has exited.
const DRAIN_WAIT: Duration = Duration::from_secs(2);
/// What ends a file that reached its bound.
const CUT_NOTE: &[u8] =
    b"\n[daemon-start.log is full: the rest of the daemon's standard error is not kept]\n";

/// The copy of one daemon's standard error that is running.
#[derive(Debug)]
pub(crate) struct StartCapture {
    file: PathBuf,
    tail: Arc<Mutex<Vec<u8>>>,
    /// Gets a message, or is dropped, when the copy has reached the end of the stream.
    ended: mpsc::Receiver<()>,
    /// The copy thread. It ends when the daemon and everything that inherited its standard error
    /// have closed the stream: on Unix the daemon does, once it serves; on Windows it stays open
    /// until the daemon exits. It is joined only after the end was seen, never to wait for it.
    reader: JoinHandle<()>,
}

impl StartCapture {
    /// Starts copying the daemon's standard error into `<log_dir>/daemon-start.log`. `None` when
    /// the command did not pipe it, or it was taken already.
    ///
    /// A file that cannot be made is told on this process's standard error, and the stream is
    /// still read, for the reason's sake.
    ///
    /// # Errors
    ///
    /// The thread that copies could not be started. The stream is then closed, which the daemon
    /// must not outlive: the caller stops it.
    pub(crate) fn attach(
        child: &mut OwnedProcess,
        log_dir: &Path,
    ) -> Result<Option<Self>, io::Error> {
        let Some(stderr) = child.take_stderr() else {
            return Ok(None);
        };
        let path = log_dir.join(FILE_NAME);
        let file = match open_fresh(log_dir) {
            Ok(file) => Some(file),
            Err(error) => {
                error_line!(
                    "[inference-brain] the daemon's start log {} cannot be kept: {error}",
                    path.display()
                );
                None
            }
        };
        let tail = Arc::new(Mutex::new(Vec::new()));
        let (done, ended) = mpsc::channel();
        let shared = Arc::clone(&tail);
        let reader = std::thread::Builder::new()
            .name("daemon-start-log".into())
            .spawn(move || {
                copy(stderr, file, &shared);
                // best effort: a receiver that is gone has nobody left to tell
                let _ = done.send(());
            })?;
        Ok(Some(Self {
            file: path,
            tail,
            ended,
            reader,
        }))
    }

    /// The file this start's standard error goes to.
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    /// Why the daemon said it died: the last meaningful line of its standard error, cleaned
    /// ([`reason_of`]). Waits up to [`DRAIN_WAIT`] for the copy to reach the end of the stream,
    /// so a daemon that has just exited has its last words counted. `None` when it said nothing
    /// that reads as a reason.
    pub(crate) fn reason(self) -> Option<String> {
        let drained = !matches!(
            self.ended.recv_timeout(DRAIN_WAIT),
            Err(RecvTimeoutError::Timeout)
        );
        if drained {
            // best effort: a copy thread that panicked left whatever it had in the tail
            let _ = self.reader.join();
        }
        let tail = self.tail.lock_recover().clone();
        reason_of(&tail)
    }
}

/// How a daemon's exit is told: its status alone when it said nothing, else what it said and the
/// status after it. One wording for the tray's error, the window's and the product service's.
pub(crate) fn exit_account(status: &ExitStatus, reason: Option<&str>) -> String {
    match reason {
        Some(reason) => format!("{reason} ({status})"),
        None => status.to_string(),
    }
}

/// `: <the account>` for a message that ends with the exit of a daemon that died after it
/// answered: the status and, before it, the reason the daemon left. An attached daemon has no
/// status (it left no handle) and no reason (nothing of ours was there to read one), so nothing is
/// added.
pub(crate) fn exit_tail(status: Option<&ExitStatus>, reason: Option<&str>) -> String {
    status.map_or_else(String::new, |status| {
        format!(": {}", exit_account(status, reason))
    })
}

/// A new, empty, private `daemon-start.log` in `log_dir`, made (private) when the folder is not
/// there. The file of the last start is kept as `daemon-start.log.1`.
fn open_fresh(log_dir: &Path) -> io::Result<File> {
    if !log_dir.is_dir() {
        private_directory(log_dir)?;
    }
    let path = log_dir.join(FILE_NAME);
    if std::fs::symlink_metadata(&path).is_ok() {
        replace(&path, &log_dir.join(KEPT_NAME))?;
    }
    private_file(&path, PrivateOpen::CreateNew)
}

/// Reads `stderr` until it ends: the first [`MAX_FILE_BYTES`] go to `file`, the last
/// [`TAIL_BYTES`] stay in `tail`, and the rest is dropped. A file that fails is given up and said
/// once; the stream is read on, for a daemon must never block on it.
fn copy(mut stderr: ChildStderr, mut file: Option<File>, tail: &Mutex<Vec<u8>>) {
    let mut chunk = [0_u8; 4096];
    let mut written = 0_usize;
    loop {
        let read = match stderr.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return, // best effort: a stream that cannot be read has nothing more to give
        };
        keep_tail(tail, &chunk[..read]);
        file = file.and_then(|open| appended(open, &chunk[..read], &mut written));
    }
}

/// `file` after `bytes` were added, as far as the bound has room for them; `None` once a write
/// failed, which is said once.
fn appended(mut file: File, bytes: &[u8], written: &mut usize) -> Option<File> {
    match append_bounded(&mut file, bytes, written) {
        Ok(()) => Some(file),
        Err(error) => {
            error_line!("[inference-brain] the daemon's start log was not written: {error}");
            None
        }
    }
}

/// Writes as much of `bytes` as the bound has room for, and the note once the bound is reached.
fn append_bounded(file: &mut File, bytes: &[u8], written: &mut usize) -> io::Result<()> {
    if *written >= MAX_FILE_BYTES {
        return Ok(());
    }
    let take = bytes.len().min(MAX_FILE_BYTES - *written);
    file.write_all(&bytes[..take])?;
    *written += take;
    if *written >= MAX_FILE_BYTES {
        file.write_all(CUT_NOTE)?;
    }
    Ok(())
}

/// Appends `bytes` to `tail` and drops what is older than [`TAIL_BYTES`].
fn keep_tail(tail: &Mutex<Vec<u8>>, bytes: &[u8]) {
    let mut tail = tail.lock_recover();
    tail.extend_from_slice(bytes);
    if tail.len() > TAIL_BYTES {
        let excess = tail.len() - TAIL_BYTES;
        tail.drain(..excess);
    }
}

/// The line of `captured` that says why, cleaned: the last meaningful line, or, when `ib`'s own
/// `error:` label heads the failure's last lines, that line, because `ib` prints a multi-line
/// error (a TOML parse report) after its label and the headline is the sentence a person needs,
/// not the report's last line. Cleaned means escape sequences and control characters gone,
/// whitespace collapsed, the `error:` label dropped and at most [`REASON_CHARS`] characters.
/// Blank lines, lines without a letter or digit and the trailer of a panic (the backtrace hint and
/// frames) are passed over.
pub(crate) fn reason_of(captured: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(captured);
    let recent: Vec<Line> = text
        .lines()
        .rev()
        .filter_map(meaningful)
        .take(RECENT_LINES)
        .collect();
    recent
        .iter()
        .find(|line| line.labelled)
        .or(recent.first())
        .map(|line| cut(&line.text))
}

/// The first line of `captured` that says something, cleaned: the headline of a text that leads
/// with it (the last words of a daemon, [`last_words`](super::last_words)), where [`reason_of`]
/// reads a stream that ends with it.
pub(crate) fn headline_of(captured: &[u8]) -> Option<String> {
    String::from_utf8_lossy(captured)
        .lines()
        .find_map(meaningful)
        .map(|line| cut(&line.text))
}

/// `line` cleaned (escape sequences and control characters gone, whitespace collapsed) when it
/// says something: not blank, not a rule or a caret line, not a backtrace, and not a quoted line of
/// the source a parser could not read, which can hold what a person pasted. The `error:` label is
/// kept.
pub(crate) fn kept_line(line: &str) -> Option<String> {
    let text = plain(line).split_whitespace().collect::<Vec<_>>().join(" ");
    (!is_noise(&text)).then_some(text)
}

/// A line that can be a reason: cleaned, and whether it carried the `error:` label.
struct Line {
    text: String,
    labelled: bool,
}

fn meaningful(line: &str) -> Option<Line> {
    let text = kept_line(line)?;
    let bare = strip_error_label(&text);
    (!bare.is_empty()).then(|| Line {
        labelled: bare.len() != text.len(),
        text: bare.to_owned(),
    })
}

/// `line` without ANSI escape sequences, and with every other control character a space.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\u{1b}' => skip_escape(&mut chars),
            control if control.is_control() => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Skips what follows an ESC: a CSI sequence up to its final byte, else the one character.
fn skip_escape(chars: &mut std::str::Chars<'_>) {
    if chars.clone().next() != Some('[') {
        chars.next();
        return;
    }
    chars.next();
    for next in chars.by_ref() {
        if ('@'..='~').contains(&next) {
            return;
        }
    }
}

/// Whether a cleaned line says nothing about why: it holds no letter or digit, or it is part of
/// a backtrace or its hint.
fn is_noise(text: &str) -> bool {
    if !text.chars().any(char::is_alphanumeric) {
        return true;
    }
    text.starts_with("stack backtrace:")
        || text.starts_with("note: run with `RUST_BACKTRACE")
        || is_backtrace_location(text)
        || is_backtrace_frame(text)
        || is_source_excerpt(text)
}

/// `at /rustc/abc/library/std/src/panicking.rs:1`: the word and one path with a line number. A
/// sentence that starts with the word ("at most 107 bytes") has more than one word.
fn is_backtrace_location(text: &str) -> bool {
    text.strip_prefix("at ")
        .is_some_and(|place| !place.contains(' ') && place.contains(':'))
}

/// `3 | key = value`: a line of a parser's report that quotes the source it could not read, which
/// is never a reason and may be a value the person pasted.
fn is_source_excerpt(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && text[digits..].starts_with(" | ")
}

/// `12: std::rt::lang_start`: a number, a colon, a space.
fn is_backtrace_frame(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && text[digits..].starts_with(": ")
}

/// `text` without a leading `error:` label (any case): `ib` prints its failures that way, and the
/// sentence is what a person reads.
fn strip_error_label(text: &str) -> &str {
    const LABEL: &str = "error:";
    match text.get(..LABEL.len()) {
        Some(head) if head.eq_ignore_ascii_case(LABEL) => text[LABEL.len()..].trim_start(),
        _ => text,
    }
}

/// `text` cut to [`REASON_CHARS`] characters, with a mark where it was cut.
fn cut(text: &str) -> String {
    if text.chars().count() <= REASON_CHARS {
        return text.to_owned();
    }
    let mut kept: String = text.chars().take(REASON_CHARS).collect();
    kept.push('…');
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(text: &str) -> Option<String> {
        reason_of(text.as_bytes())
    }

    #[test]
    fn the_last_line_is_the_reason_and_the_error_label_is_dropped() {
        assert_eq!(
            reason("loading the catalog\nerror: bind /run/ib/control.sock: path must be shorter than SUN_LEN\n").as_deref(),
            Some("bind /run/ib/control.sock: path must be shorter than SUN_LEN")
        );
        assert_eq!(
            reason("Error:   spaced   out\n").as_deref(),
            Some("spaced out")
        );
        assert_eq!(
            reason("errors: not a label\n").as_deref(),
            Some("errors: not a label")
        );
    }

    #[test]
    fn a_multi_line_error_is_told_by_its_headline_and_not_by_the_last_line_of_its_report() {
        let captured = "error: parse /x/catalog.toml: TOML parse error at line 1, column 1\n  |\n\
                        1 | [settings]\n  | ^^^^^^^^^^\nmissing field `default_preset`\n\n";
        assert_eq!(
            reason(captured).as_deref(),
            Some("parse /x/catalog.toml: TOML parse error at line 1, column 1")
        );
        // an error label that is far behind the last lines is not the failure's headline
        let chatter: String = (0..RECENT_LINES).map(|n| format!("line {n}\n")).collect();
        let old = format!("error: long ago\n{chatter}");
        assert_eq!(
            reason(&old).as_deref(),
            Some(format!("line {}", RECENT_LINES - 1).as_str())
        );
        // the nearest label wins over an older one
        assert_eq!(
            reason("error: first\nerror: second\nand a detail\n").as_deref(),
            Some("second")
        );
    }

    #[test]
    fn a_sentence_that_starts_with_at_is_a_reason_and_a_quoted_source_line_never_is() {
        assert_eq!(
            reason("the socket is refused\nat most 107 bytes fit\n").as_deref(),
            Some("at most 107 bytes fit")
        );
        // the fallback to the last meaningful line, past an old label, must not land on the line
        // of the report that quotes what the person wrote
        let details: String = (0..=RECENT_LINES)
            .map(|n| format!("detail {n}\n"))
            .collect();
        let report = format!("error: parse c.toml\n{details}3 | hf_note = abc_SECRET_123\n");
        let reason = reason(&report).unwrap();
        assert!(!reason.contains("SECRET"), "{reason}");
        assert_eq!(reason, format!("detail {RECENT_LINES}"));
    }

    #[test]
    fn colour_codes_control_characters_and_blank_lines_are_cleaned_away() {
        assert_eq!(
            reason("first\n\x1b[1;31merror\x1b[0m: \x1b[31mthe catalog is bad\x1b[0m\x07\r\n\n  \n---\n").as_deref(),
            Some("the catalog is bad")
        );
        assert_eq!(
            reason("a\x1bb c\n").as_deref(),
            Some("a c"),
            "a lone ESC takes one character"
        );
    }

    #[test]
    fn a_panic_gives_its_message_and_not_the_backtrace_hint() {
        let captured = "thread 'main' panicked at src/x.rs:2:5:\n\
                        the catalog table is gone\n\
                        stack backtrace:\n\
                        \x20  0: std::panicking::begin_panic\n\
                        \x20            at /rustc/abc/library/std/src/panicking.rs:1\n\
                        note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
        assert_eq!(
            reason(captured).as_deref(),
            Some("the catalog table is gone")
        );
    }

    #[test]
    fn nothing_that_reads_as_a_reason_is_none() {
        assert_eq!(reason_of(b""), None);
        assert_eq!(reason("\n\n   \n====\n"), None);
        assert_eq!(reason_of(&[0xff, 0xfe, b'\n']), None);
        assert_eq!(reason("error:\n"), None);
    }

    #[test]
    fn a_long_line_is_cut_at_a_character_boundary_with_a_mark() {
        let long = "ä".repeat(REASON_CHARS + 50);
        let reason = reason(&long).unwrap();
        assert_eq!(reason.chars().count(), REASON_CHARS + 1);
        assert!(reason.ends_with('…'));
    }
}

#[cfg(all(test, unix))]
mod spawn_tests {
    use super::*;
    use crate::platform::process::spawn_owned;
    use crate::testkit::{PATIENCE, TempDir, wait_until};
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    /// `script` run by bash with its standard error piped, as the daemon builder pipes it.
    fn spawn(script: &str) -> OwnedProcess {
        let mut command = Command::new("bash");
        command
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        spawn_owned(&mut command).unwrap()
    }

    fn finished(child: &mut OwnedProcess) {
        wait_until("the script to exit", PATIENCE, || {
            matches!(child.try_wait(), Ok(Some(_)))
        });
    }

    #[test]
    fn the_standard_error_of_a_daemon_that_dies_is_in_a_private_file_and_gives_its_reason() {
        let logs = TempDir::new("start-log");
        let log_dir = logs.join("logs");
        let mut child = spawn("echo 'loading' >&2; echo 'error: no such catalog' >&2; exit 1");
        let capture = StartCapture::attach(&mut child, &log_dir).unwrap().unwrap();
        finished(&mut child);

        assert_eq!(capture.file(), log_dir.join(FILE_NAME));
        assert_eq!(capture.reason().as_deref(), Some("no such catalog"));
        let text = std::fs::read_to_string(log_dir.join(FILE_NAME)).unwrap();
        assert_eq!(text, "loading\nerror: no such catalog\n");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&log_dir.join(FILE_NAME)), 0o600);
        assert_eq!(mode(&log_dir), 0o700, "a folder it makes is private");
    }

    #[test]
    fn a_stream_that_says_nothing_has_no_reason() {
        let logs = TempDir::new("start-log-silent");
        let mut child = spawn("exit 3");
        let capture = StartCapture::attach(&mut child, logs.path())
            .unwrap()
            .unwrap();
        finished(&mut child);

        assert_eq!(capture.reason(), None);
        assert_eq!(std::fs::read(logs.join(FILE_NAME)).unwrap(), b"");
    }

    #[test]
    fn each_start_begins_a_new_file_and_keeps_the_last_one() {
        let logs = TempDir::new("start-log-rotate");
        for line in ["first start", "second start"] {
            let mut child = spawn(&format!("echo '{line}' >&2"));
            let capture = StartCapture::attach(&mut child, logs.path())
                .unwrap()
                .unwrap();
            finished(&mut child);
            capture.reason();
        }
        let read = |name: &str| std::fs::read_to_string(logs.join(name)).unwrap();
        assert_eq!(read(FILE_NAME), "second start\n");
        assert_eq!(read(KEPT_NAME), "first start\n");
    }

    #[test]
    fn a_daemon_that_keeps_writing_never_grows_the_file_past_its_bound_and_is_never_blocked() {
        let logs = TempDir::new("start-log-bound");
        // 400 KiB: far more than the file keeps, and more than a pipe holds unread
        let mut child = spawn(
            "head -c 409600 /dev/zero | tr '\\0' 'x' >&2; echo >&2; echo 'error: the end' >&2",
        );
        let capture = StartCapture::attach(&mut child, logs.path())
            .unwrap()
            .unwrap();
        finished(&mut child);

        assert_eq!(
            capture.reason().as_deref(),
            Some("the end"),
            "the tail outlives the bound"
        );
        let size = std::fs::metadata(logs.join(FILE_NAME)).unwrap().len();
        let limit = (MAX_FILE_BYTES + CUT_NOTE.len()) as u64;
        assert_eq!(size, limit, "the file is full, plus its note");
        let text = std::fs::read_to_string(logs.join(FILE_NAME)).unwrap();
        assert!(
            text.ends_with("is not kept]\n"),
            "{}",
            &text[text.len() - 80..]
        );
    }

    #[test]
    fn a_file_that_cannot_be_made_still_gives_the_reason() {
        let logs = TempDir::new("start-log-nofile");
        // a file where the folder should be
        let blocker = logs.write("blocked", b"");
        let mut child = spawn("echo 'error: still said' >&2; exit 1");
        let capture = StartCapture::attach(&mut child, &blocker).unwrap().unwrap();
        finished(&mut child);

        assert_eq!(capture.reason().as_deref(), Some("still said"));
    }

    #[test]
    fn a_command_whose_standard_error_is_not_piped_has_nothing_to_capture() {
        let logs = TempDir::new("start-log-null");
        let mut command = Command::new("bash");
        command
            .args(["-c", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = spawn_owned(&mut command).unwrap();
        assert!(
            StartCapture::attach(&mut child, logs.path())
                .unwrap()
                .is_none()
        );
        assert!(!logs.join(FILE_NAME).exists(), "no file for no stream");
        finished(&mut child);
    }
}
