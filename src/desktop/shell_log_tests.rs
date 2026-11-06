//! The log of the shell: append, the bound, the private file, a failure that fails nobody, and no
//! secret in what is written.

use super::dispatch::allow;
use super::shell_log::{FILE_NAME, KEPT_NAME, MAX_LINE_BYTES, ShellLog};
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::product::ProductAction;
use crate::testkit::TempDir;
use std::fs;

fn lines(path: &std::path::Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn lines_are_appended_in_order_with_the_time_and_the_folder_is_made() {
    let temp = TempDir::new("shell-log-append");
    let dir = temp.join("state/logs");
    let log = ShellLog::new(dir.clone(), 1024 * 1024);

    log.append_at(100, "first line").expect("written");
    log.append("second line")
        .expect("the folder is made and the line written");

    let written = lines(&dir.join(FILE_NAME));
    assert_eq!(written.len(), 2, "{written:?}");
    assert_eq!(written[0], "100 first line");
    assert!(written[1].ends_with(" second line"), "{}", written[1]);
    let stamp = written[1].split(' ').next().unwrap_or_default();
    assert!(stamp.chars().all(|ch| ch.is_ascii_digit()), "{stamp}");
}

#[cfg(unix)]
#[test]
fn the_file_is_private_and_a_new_folder_is_too() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("shell-log-mode");
    let dir = temp.join("made-here");
    let log = ShellLog::new(dir.clone(), 1024 * 1024);

    log.append("a line").expect("written");

    let file = fs::metadata(dir.join(FILE_NAME)).expect("the file");
    assert_eq!(file.permissions().mode() & 0o777, 0o600);
    let folder = fs::metadata(&dir).expect("the folder");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
}

#[cfg(unix)]
#[test]
fn a_folder_that_was_there_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("shell-log-old-folder");
    let dir = temp.join("logs");
    fs::create_dir(&dir).expect("the daemon's folder");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("shared mode");

    ShellLog::new(dir.clone(), 1024 * 1024)
        .append("a line")
        .expect("written");

    assert_eq!(
        fs::metadata(&dir).expect("the folder").permissions().mode() & 0o777,
        0o755,
        "the folder of the daemon's logs is not the shell's to change"
    );
}

#[test]
fn a_writer_on_its_own_never_passes_the_bound_and_one_old_file_is_kept() {
    let temp = TempDir::new("shell-log-cap");
    let dir = temp.join("logs");
    let log = ShellLog::new(dir.clone(), 300);

    for number in 0..40 {
        log.append(&format!(
            "line number {number:03} with some padding to fill the file"
        ))
        .expect("written");
        let size = fs::metadata(dir.join(FILE_NAME)).expect("the file").len();
        assert!(
            size <= 300,
            "the file passed the bound at line {number}: {size}"
        );
    }

    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("the folder")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [FILE_NAME, KEPT_NAME],
        "the shell keeps this file and one before it"
    );
    let kept = fs::metadata(dir.join(KEPT_NAME))
        .expect("the kept file")
        .len();
    assert!(kept <= 300, "{kept}");
    let newest = lines(&dir.join(FILE_NAME));
    assert!(
        newest
            .last()
            .is_some_and(|line| line.contains("line number 039")),
        "the newest line is in the file that goes on: {newest:?}"
    );
    let before = lines(&dir.join(KEPT_NAME));
    assert!(
        before
            .first()
            .is_some_and(|line| !line.contains("line number 000")),
        "the oldest lines are gone, not kept for ever: {before:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_file_with_a_wider_mode_than_private_is_narrowed() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("shell-log-narrow");
    let dir = temp.join("logs");
    fs::create_dir(&dir).expect("folder");
    let path = temp.write("logs/desktop.log", "an older line\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("wide mode");

    ShellLog::new(dir, 1024 * 1024)
        .append("a line")
        .expect("written");

    assert_eq!(
        fs::metadata(&path).expect("file").permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(lines(&path).len(), 2, "what was there stays");
}

#[cfg(unix)]
#[test]
fn a_link_at_the_name_of_the_file_is_not_followed() {
    let temp = TempDir::new("shell-log-link");
    let dir = temp.join("logs");
    fs::create_dir(&dir).expect("folder");
    let target = temp.write("elsewhere", "untouched\n");
    std::os::unix::fs::symlink(&target, dir.join(FILE_NAME)).expect("link");

    let outcome = ShellLog::new(dir, 1024 * 1024).append("a line");

    assert!(outcome.is_err(), "{outcome:?}");
    assert_eq!(fs::read_to_string(target).expect("target"), "untouched\n");
}

#[test]
fn a_write_that_fails_fails_nobody() {
    let temp = TempDir::new("shell-log-fail");
    // a file where the folder should be: nothing can be made below it
    let blocker = temp.write("logs", "not a folder");
    let log = ShellLog::new(blocker.join("inner"), 1024 * 1024);

    assert!(log.append("a line").is_err());
    log.note("a line");
    log.note("another line");
}

#[test]
fn control_characters_become_spaces_so_a_line_cannot_start_another_or_move_a_terminal() {
    let temp = TempDir::new("shell-log-control");
    let dir = temp.join("logs");

    ShellLog::new(dir.clone(), 1024 * 1024)
        .append_at(7, "one\r\ntwo\u{1b}[31m\tthree")
        .expect("written");

    assert_eq!(lines(&dir.join(FILE_NAME)), ["7 one  two [31m three"]);
}

#[test]
fn a_long_line_is_cut_and_stays_one_line() {
    let temp = TempDir::new("shell-log-clip");
    let dir = temp.join("logs");
    let log = ShellLog::new(dir.clone(), 1024 * 1024);
    let long = format!("{}\n{}", "é".repeat(MAX_LINE_BYTES), "tail");

    log.append(&long).expect("written");

    let written = lines(&dir.join(FILE_NAME));
    assert_eq!(
        written.len(),
        1,
        "a break inside a line does not start another"
    );
    assert!(
        written[0].ends_with("... [cut]"),
        "{}",
        &written[0][written[0].len() - 20..]
    );
    assert!(written[0].len() < MAX_LINE_BYTES + 40);
}

/// One thread's share of the shared-log test: fifty long lines.
#[cfg(unix)]
fn say_fifty_lines(log: &ShellLog, thread: u32) {
    for number in 0..50 {
        log.note(&format!(
            "thread {thread} line {number} {}",
            "x".repeat(200)
        ));
    }
}

// Unix only for now: under Wine one of the 300 concurrent appends now and then fails with
// "Insufficient buffer (os error 122)", which says nothing about Windows itself. The Windows
// behavior of concurrent appends is checked on a real Windows machine (tracker T-063c).
#[cfg(unix)]
#[test]
fn threads_that_write_together_leave_whole_lines() {
    let temp = TempDir::new("shell-log-threads");
    let dir = temp.join("logs");
    let log = ShellLog::new(dir.clone(), 8 * 1024 * 1024);

    std::thread::scope(|scope| {
        for thread in 0..6 {
            scope.spawn({
                let log = &log;
                move || say_fifty_lines(log, thread)
            });
        }
    });

    let written = lines(&dir.join(FILE_NAME));
    assert_eq!(written.len(), 300);
    assert!(
        written.iter().all(|line| line.ends_with(&"x".repeat(200))),
        "a line was torn"
    );
}

#[test]
fn the_lines_said_before_the_folder_was_known_are_written_when_it_is() {
    // The one test that touches the process-wide log: it can be started once.
    let temp = TempDir::new("shell-log-global");
    let dir = temp.join("logs");

    super::shell_log::note("inference-brain: said before the folder was known");
    assert!(
        !dir.exists(),
        "nothing is written before the folder is known"
    );
    super::shell_log::start(&dir);
    super::shell_log::note("inference-brain: said after");

    let written = lines(&dir.join(FILE_NAME));
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(
        written[0].ends_with("said before the folder was known"),
        "{written:?}"
    );
    assert!(written[1].ends_with("said after"), "{written:?}");
}

#[test]
fn a_command_refused_at_the_door_names_no_value_so_none_reaches_the_log() {
    // A credential's value travels only inside a job, which the door has not started when it
    // refuses; the words of the refusal name the action and the reason, never an argument.
    const CANARY: &str = "canary-secret-value-5d1e7b";
    let temp = TempDir::new("shell-log-canary");
    let dir = temp.join("logs");
    let log = ShellLog::new(dir.clone(), 1024 * 1024);

    let refusal = allow(&ProductAction::StoreCredential {
        name: TOKEN_CREDENTIAL.to_owned(),
        value: CANARY.to_owned(),
    })
    .expect_err("the gateway token has its own door");
    let sentence = refusal.to_string();
    log.note(&sentence);

    assert!(!sentence.contains(CANARY), "{sentence}");
    let file = fs::read_to_string(dir.join(FILE_NAME)).expect("the log");
    assert!(
        file.contains("gateway token"),
        "the refusal is in the log: {file}"
    );
    assert!(!file.contains(CANARY), "{file}");
}
