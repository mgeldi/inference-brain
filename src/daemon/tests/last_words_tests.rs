//! The daemon's side of its last words: when they are written, and by which daemon.

use crate::daemon::error::DaemonError;
use crate::daemon::options::DaemonOptions;
use crate::daemon::{last_words_of, leave_last_words};
use crate::daemon_launch::last_words::{FILE_NAME, LastWords};
use crate::testkit::TempDir;
use std::path::PathBuf;

fn plain_text(line: &str) -> String {
    line.to_owned()
}

fn options(log_dir: Option<PathBuf>, release_stderr: bool) -> DaemonOptions {
    DaemonOptions {
        socket: PathBuf::from("/nowhere/control.sock"),
        config_path: None,
        last_model_file: None,
        log_dir,
        terminal_output: false,
        idle: true,
        release_stderr,
    }
}

#[test]
fn an_error_the_run_ends_on_is_the_last_words_and_a_clean_stop_leaves_none() {
    let dir = TempDir::new("daemon-last-words");
    let words = LastWords::in_dir(dir.path(), plain_text);

    leave_last_words(Some(&words), &Ok(()));
    assert!(!dir.join(FILE_NAME).exists(), "a clean stop says nothing");

    leave_last_words(Some(&words), &Err(DaemonError::CollectorPanicked));
    assert_eq!(
        std::fs::read_to_string(dir.join(FILE_NAME)).unwrap(),
        "error: performance collector thread panicked\n"
    );

    // a daemon that leaves no last words writes nothing
    std::fs::remove_file(dir.join(FILE_NAME)).unwrap();
    leave_last_words(None, &Err(DaemonError::WatchdogPanicked));
    assert!(!dir.join(FILE_NAME).exists());
}

#[test]
fn only_a_daemon_that_gave_up_its_standard_error_and_has_a_log_folder_leaves_last_words() {
    let dir = TempDir::new("daemon-last-words-who");

    assert!(last_words_of(&options(Some(dir.path().to_path_buf()), true), plain_text).is_some());
    assert!(
        last_words_of(&options(Some(dir.path().to_path_buf()), false), plain_text).is_none(),
        "a daemon in a terminal says its error there"
    );
    assert!(last_words_of(&options(None, true), plain_text).is_none());
}

/// The order of `begin_serving` proved on a child of this test binary, as the release is proved:
/// the child runs it with a last-words name that cannot be removed, so the arm says so on the
/// standard error the parent still pipes.
mod begin_serving_order {
    use super::*;
    use crate::daemon::begin_serving;
    use std::io::Read;
    use std::process::{Command, Stdio};

    /// Set in the environment of the child run to its log folder.
    const CHILD: &str = "IB_TEST_BEGIN_SERVING_ORDER";

    /// In the plain run this is nothing; as the child it serves with a last-words name that is a
    /// folder: the arm says it could not be removed, and the child waits for its standard input
    /// after the release, so the parent can still read its pipe.
    #[test]
    fn the_child_of_begin_serving() {
        let Some(log_dir) = std::env::var_os(CHILD) else {
            return;
        };
        let log_dir = std::path::Path::new(&log_dir);
        let words = LastWords::in_dir(log_dir, plain_text);
        begin_serving(&options(Some(log_dir.to_path_buf()), true), Some(&words));
        let mut rest = Vec::new();
        std::io::stdin().read_to_end(&mut rest).unwrap();
    }

    /// The release of standard error comes after the arm: the arm's failure line still reaches
    /// the owner's copy of the stream, not the null device.
    #[test]
    fn the_failure_of_the_arm_reaches_the_stream_that_is_still_the_owners() {
        let dir = TempDir::new("daemon-serving-order");
        let log_dir = dir.join("logs");
        std::fs::create_dir(&log_dir).unwrap();
        // the last words' name is a folder: it cannot be removed, so the arm says so
        std::fs::create_dir(log_dir.join(FILE_NAME)).unwrap();

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "daemon::tests::last_words_tests::begin_serving_order::the_child_of_begin_serving",
                "--nocapture",
            ])
            .env(CHILD, log_dir.as_os_str())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = String::new();
        // ends only when the child's descriptor 2 no longer is the pipe: the child is blocked on
        // its standard input, which this test still holds
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "the child lives on after the release"
        );
        drop(child.stdin.take());
        let status = child.wait().unwrap();
        assert!(status.success(), "{status:?}");
        assert!(
            said.contains("the last words of an earlier run could not be removed"),
            "the arm's line reached the stream the owner reads:\n{said}"
        );
    }
}
