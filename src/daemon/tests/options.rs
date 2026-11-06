//! Daemon options from the command line and for a one-shot session. The options take their
//! places from the test's own arguments: a test process is refused the person's own ones.
use crate::daemon::options::{daemon_options, one_shot_daemon_options};
use std::path::PathBuf;

#[test]
fn one_shot_daemon_options_disable_terminal_output() {
    let socket = PathBuf::from("/tmp/inference-brain-test.sock");
    let config_path = PathBuf::from("/tmp/inference-brain.models.toml");
    let last_model_file = PathBuf::from("/tmp/inference-brain-test-last-model");
    let log_dir = PathBuf::from("/tmp/inference-brain-test-logs");
    let options = one_shot_daemon_options(
        socket.clone(),
        config_path.clone(),
        Some(last_model_file.clone()),
        Some(log_dir.clone()),
    );

    assert_eq!(options.socket, socket);
    assert_eq!(options.config_path, Some(config_path));
    assert_eq!(options.last_model_file, Some(last_model_file));
    assert_eq!(options.log_dir, Some(log_dir));
    assert!(!options.terminal_output);
}

#[test]
fn idle_flag_is_parsed_and_removed() {
    let named_places = || {
        vec![
            "--socket".to_string(),
            "/tmp/inference-brain-test.sock".to_string(),
            "--last-model-file".to_string(),
            "/tmp/inference-brain-test-last-model".to_string(),
            "--log-dir".to_string(),
            "/tmp/x".to_string(),
        ]
    };
    let mut args = std::iter::once("--idle".to_string())
        .chain(named_places())
        .collect();
    let options = daemon_options(&mut args, PathBuf::from("c.toml")).unwrap();
    assert!(options.idle);
    // The same arguments without the flag: the options still need the places a test may name,
    // and the flag is the only difference the absence of makes.
    let mut args = named_places();
    assert!(
        !daemon_options(&mut args, PathBuf::from("c.toml"))
            .unwrap()
            .idle
    );
}
