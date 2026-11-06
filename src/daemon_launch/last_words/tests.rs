//! Tests of the daemon's last words: what is written (bounded, scrubbed, private, replaced), what
//! the owner reads (this run's, bounded, no link followed) and the panic hook.

use super::*;
use crate::product::scrub_line;
use crate::testkit::TempDir;
use std::fs;
use std::time::Duration;

/// No scrubbing, for the tests that are not about it.
fn plain_text(line: &str) -> String {
    line.to_owned()
}

/// A moment well after the start of any test, for the clock of the file system is coarse: a file
/// written the instant after `Since::now` can carry a time before it.
fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(60)
}

/// Gives the file at `path` the modification time `when`.
fn stamp(path: &Path, when: SystemTime) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn an_error_is_written_as_the_files_one_headline_and_replaced_by_the_next() {
    let dir = TempDir::new("last-words");
    let words = LastWords::in_dir(dir.path(), plain_text);

    words.record(&"gateway: the port is gone");
    assert_eq!(
        fs::read_to_string(dir.join(FILE_NAME)).unwrap(),
        "error: gateway: the port is gone\n"
    );

    words.record(&"model history save failed during shutdown");
    assert_eq!(
        fs::read_to_string(dir.join(FILE_NAME)).unwrap(),
        "error: model history save failed during shutdown\n",
        "the file is replaced as a whole"
    );
}

#[cfg(unix)]
#[test]
fn the_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("last-words-mode");
    LastWords::in_dir(dir.path(), plain_text).record(&"stopped");

    let mode = fs::metadata(dir.join(FILE_NAME))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_credential_and_a_quoted_source_line_are_not_in_the_file() {
    let dir = TempDir::new("last-words-secret");
    let words = LastWords::in_dir(dir.path(), scrub_line);

    words.record(
        &"parse /x/catalog.toml: TOML parse error at line 3\n\
          3 | hf_note = abc_SECRETVALUE_123\n  | ^^^\n\
          upstream said: Authorization: Bearer abc_SECRETVALUE_456",
    );

    let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(!text.contains("SECRETVALUE"), "{text}");
    assert!(text.starts_with("error: parse /x/catalog.toml"), "{text}");
    assert!(!text.contains("3 |"), "{text}");
}

#[test]
fn control_characters_and_empty_lines_do_not_reach_the_file() {
    let dir = TempDir::new("last-words-clean");
    LastWords::in_dir(dir.path(), plain_text).record(&"first\x1b[31m red\x1b[0m\n\n\x07second");

    assert_eq!(
        fs::read_to_string(dir.join(FILE_NAME)).unwrap(),
        "error: first red\nsecond\n"
    );
}

#[test]
fn a_long_text_is_cut_to_the_bound_at_a_character_and_says_so() {
    let dir = TempDir::new("last-words-long");
    let words = LastWords::in_dir(dir.path(), plain_text);

    words.record(&"ä".repeat(MAX_BYTES));

    let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(
        (MAX_BYTES - 3..=MAX_BYTES).contains(&text.len()),
        "the bound is filled to the character, not passed: {}",
        text.len()
    );
    assert!(text.starts_with("error: äää"), "the headline stays first");
    assert!(text.ends_with("[the rest is not kept]\n"), "{text:?}");

    // many short lines: the same bound
    let lines: String = (0..2000).map(|n| format!("line {n}\n")).collect();
    words.record(&lines);
    let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(text.len() <= MAX_BYTES, "{}", text.len());
    assert!(text.ends_with("[the rest is not kept]\n"), "{text:?}");
}

#[test]
fn arming_removes_the_file_of_an_earlier_run_and_a_missing_file_is_no_failure() {
    let dir = TempDir::new("last-words-arm");
    let words = LastWords::in_dir(dir.path(), plain_text);
    words.record(&"an earlier run");
    assert!(dir.join(FILE_NAME).exists());

    words.arm();
    assert!(!dir.join(FILE_NAME).exists(), "the old words are gone");
    words.arm();
    words.disarm();
}

#[test]
fn the_owner_reads_the_headline_of_a_file_written_after_the_start() {
    let dir = TempDir::new("last-words-read");
    let started = SystemTime::now();
    let path = dir.write(
        FILE_NAME,
        "error: the model server closed its port\nsecond line\n",
    );
    stamp(&path, later());

    assert_eq!(
        reason_since(dir.path(), started).as_deref(),
        Some("the model server closed its port")
    );
}

#[test]
fn a_file_from_before_the_start_is_ignored() {
    let dir = TempDir::new("last-words-stale");
    let path = dir.write(FILE_NAME, "error: said by an earlier run\n");
    stamp(&path, SystemTime::now() - Duration::from_secs(3600));

    assert_eq!(reason_since(dir.path(), SystemTime::now()), None);
}

#[test]
fn no_file_is_no_reason() {
    let dir = TempDir::new("last-words-none");

    assert_eq!(reason_since(dir.path(), SystemTime::now()), None);
}

#[test]
fn a_file_longer_than_the_bound_is_cut_and_its_headline_still_read() {
    let dir = TempDir::new("last-words-big");
    let started = SystemTime::now();
    let body = format!(
        "error: the head of a long file\n{}",
        "x".repeat(8 * 1024 * 1024)
    );
    let path = dir.write(FILE_NAME, body);
    stamp(&path, later());

    assert_eq!(
        reason_since(dir.path(), started).as_deref(),
        Some("the head of a long file")
    );

    // the read stops at the bound: a line past it is not read
    let path = dir.write(
        FILE_NAME,
        format!("{}error: beyond the bound\n", "\n".repeat(MAX_BYTES)),
    );
    stamp(&path, later());
    assert_eq!(reason_since(dir.path(), started), None);

    // one first line that is itself longer than the bound: the reason is cut at its own bound
    let path = dir.write(FILE_NAME, format!("error: {}", "y".repeat(MAX_BYTES * 2)));
    stamp(&path, later());
    let reason = reason_since(dir.path(), started).unwrap();
    assert!(reason.chars().count() <= 301, "{}", reason.chars().count());
}

#[cfg(unix)]
#[test]
fn a_link_where_the_file_belongs_is_not_followed() {
    let dir = TempDir::new("last-words-link");
    let elsewhere = TempDir::new("last-words-target");
    let started = SystemTime::now();
    let target = elsewhere.write("words", "error: planted through a link\n");
    stamp(&target, later());
    std::os::unix::fs::symlink(&target, dir.join(FILE_NAME)).unwrap();

    assert_eq!(reason_since(dir.path(), started), None);
}

#[test]
fn something_that_is_no_file_is_no_reason() {
    let dir = TempDir::new("last-words-dir");
    fs::create_dir(dir.join(FILE_NAME)).unwrap();

    assert_eq!(reason_since(dir.path(), SystemTime::now()), None);
}

/// A child process of this test binary (the hook is process-wide): the parent names the log folder
/// in `CHILD`, and the mode in `MODE` (`main`: the panic is on a thread named `main`).
#[cfg(unix)]
mod hook {
    use super::*;
    use std::process::{Command, Stdio};

    const CHILD: &str = "IB_TEST_LAST_WORDS_DIR";
    const MODE: &str = "IB_TEST_LAST_WORDS_THREAD";

    /// In the plain run this is nothing; as the child it arms the hook for the folder and panics
    /// on a thread of the named kind.
    #[test]
    fn child_body() {
        let Some(dir) = std::env::var_os(CHILD) else {
            return;
        };
        let name = std::env::var(MODE).unwrap();
        LastWords::in_dir(Path::new(&dir), plain_text).arm();
        let panicking = std::thread::Builder::new()
            .name(name)
            .spawn(|| panic!("the table is gone"))
            .unwrap();
        assert!(panicking.join().is_err());
    }

    fn panic_on_thread_named(dir: &TempDir, name: &str) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "daemon_launch::last_words::tests::hook::child_body",
                "--nocapture",
            ])
            .env(CHILD, dir.path())
            .env(MODE, name)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{status:?}");
    }

    #[test]
    fn a_panic_on_the_main_thread_is_written() {
        let dir = TempDir::new("last-words-panic");

        panic_on_thread_named(&dir, "main");

        let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        assert!(
            text.starts_with("error: the daemon panicked: the table is gone (at src/daemon_launch/last_words/tests.rs:"),
            "{text}"
        );
    }

    #[test]
    fn a_panic_on_another_thread_is_not_the_last_word_of_a_daemon_that_goes_on() {
        let dir = TempDir::new("last-words-worker");

        panic_on_thread_named(&dir, "a-worker");

        assert!(!dir.join(FILE_NAME).exists());
    }
}
