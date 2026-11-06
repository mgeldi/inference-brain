//! Which commands die quietly when their output is closed, and which must not.
use crate::cli::restores_sigpipe;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn the_daemon_the_tui_and_the_app_keep_their_stdout_failures() {
    for line in [
        "daemon",
        "daemon --idle",
        "tui",
        "app",
        "app --headless",
        "hibernation settings",
    ] {
        assert!(!restores_sigpipe(&words(line)), "{line}");
    }
}

#[test]
fn every_other_command_dies_quietly_on_a_closed_pipe() {
    for line in [
        "status",
        "events",
        "hibernation",
        "switch qwen",
        "mode coding",
        "stop",
        "start",
        "models",
        "doctor",
        "health",
        "launch qwen",
        "something-unknown",
    ] {
        assert!(restores_sigpipe(&words(line)), "{line}");
    }
}
