//! A daemon that serves and leaves its last words: the words of an earlier run go when it serves,
//! and a clean stop leaves none.

use crate::cli::session::{join_daemon, request_daemon_shutdown, wait_for_daemon_ready};
use crate::daemon::options::DaemonOptions;
use crate::daemon::run_daemon_with;
use crate::daemon::tests::daemon_test_config;
use crate::daemon_launch::last_words::{FILE_NAME, LastWords};
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn plain_text(line: &str) -> String {
    line.to_owned()
}

#[test]
fn a_serving_daemon_removes_the_words_of_an_earlier_run_and_a_clean_stop_leaves_none() {
    let temp = TempDir::new("daemon-last-words");
    let config = daemon_test_config(config_with_fake_server(
        &temp,
        &ready_script(&temp.join("fake.log")),
    ));
    let logs = temp.join("logs");
    fs::create_dir(&logs).unwrap();
    let words = LastWords::in_dir(&logs, plain_text);
    words.record(&"an earlier run died");
    assert!(logs.join(FILE_NAME).exists());
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        let logs = logs.clone();
        move || {
            run_daemon_with(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: Some(logs),
                    terminal_output: false,
                    idle: true,
                    release_stderr: false,
                },
                &daemon_shutdown,
                Some(&words),
            )
        }
    });

    wait_for_daemon_ready(&socket, PATIENCE).unwrap();
    wait_until("the words of the earlier run to go", PATIENCE, || {
        !logs.join(FILE_NAME).exists()
    });

    request_daemon_shutdown(&socket).unwrap();
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();
    assert!(
        !logs.join(FILE_NAME).exists(),
        "a stop that was asked for says nothing"
    );
}
