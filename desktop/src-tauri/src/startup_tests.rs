//! A start that fails ends in words and a status, never in the toolkit's panic.

use std::path::PathBuf;

use inference_brain::desktop::DesktopError;
use inference_brain::product::Cause;

use crate::commands::ShellError;
use crate::startup::{outcome, tray_outcome};
use crate::text::Lang;

fn failed(error: &DesktopError) -> (i32, String, String) {
    let leave = outcome(error, Lang::En);
    let (title, body) = leave.words.expect("a failed start has words");
    (leave.code, title, body)
}

#[test]
fn a_lock_held_by_another_app_says_who_owns_the_daemon_and_leaves_with_a_failure() {
    let (code, title, body) = failed(&DesktopError::AlreadyRunning {
        path: PathBuf::from("~/state/app.lock"),
    });

    assert_eq!(code, 1);
    assert!(!title.is_empty());
    assert!(
        body.contains("Another Inference Brain owns the daemon"),
        "the words say what is wrong: {body}"
    );
    assert!(
        body.contains("app.lock"),
        "and name the file that decides it: {body}"
    );
}

#[test]
fn a_foreign_owner_of_the_socket_a_missing_binary_and_a_missing_daemon_keep_the_cores_words() {
    let rows = [
        DesktopError::Daemon {
            source: Cause::message("the socket belongs to another user's process"),
        },
        DesktopError::LocateBinary {
            source: Cause::message("no such file"),
        },
        DesktopError::NothingToAttach {
            socket: PathBuf::from("~/run/control.sock"),
        },
    ];

    for error in rows {
        let words = error.to_string();
        let (code, _, body) = failed(&error);
        assert_eq!(code, 1, "{words}");
        assert_eq!(body, words, "the core's own sentence reaches the owner");
    }
}

#[test]
fn the_german_words_are_german_and_still_name_the_lock() {
    let error = DesktopError::AlreadyRunning {
        path: PathBuf::from("~/state/app.lock"),
    };

    let (_, body) = outcome(&error, Lang::De).words.expect("words");

    assert!(
        body.contains("Ein anderes Inference Brain besitzt den Daemon"),
        "{body}"
    );
    assert!(body.contains("app.lock"), "{body}");
}

#[test]
fn a_session_start_that_the_toggle_refuses_is_a_plain_leave_with_nothing_to_say() {
    let leave = outcome(&DesktopError::AutostartDisabled, Lang::En);

    assert_eq!(leave.code, 0);
    assert_eq!(leave.words, None);
}

#[test]
fn a_tray_that_cannot_be_made_is_a_failure_with_words() {
    let leave = tray_outcome(&ShellError::tray("no host"), Lang::En);

    assert_eq!(leave.code, 1);
    let (_, body) = leave.words.expect("words");
    assert!(body.contains("no host"), "{body}");
}

#[test]
fn a_daemon_that_died_while_it_started_says_why_and_where_to_look() {
    let error = DesktopError::DaemonExitedDuringStart {
        status: "exit status: 1".to_owned(),
        reason: Some("bind ~/run/control.sock: path must be shorter than SUN_LEN".to_owned()),
        log: Some(PathBuf::from("~/logs/daemon-start.log")),
    };

    let (code, title, body) = failed(&error);

    assert_eq!(code, 1);
    assert_eq!(title, "Inference Brain could not start");
    assert_eq!(
        body,
        "The background service (daemon) stopped while starting.\n\
         bind ~/run/control.sock: path must be shorter than SUN_LEN\n\
         Details are in the logs."
    );
    let (_, body) = outcome(&error, Lang::De).words.expect("words");
    assert_eq!(
        body,
        "Der Hintergrunddienst (Daemon) wurde beim Start beendet.\n\
         bind ~/run/control.sock: path must be shorter than SUN_LEN\n\
         Details stehen in den Logs."
    );
}

#[test]
fn a_daemon_that_died_without_a_word_is_still_a_sentence_and_the_pointer() {
    let error = DesktopError::DaemonExitedDuringStart {
        status: "exit status: 1".to_owned(),
        reason: None,
        log: None,
    };

    let (_, _, body) = failed(&error);

    assert_eq!(
        body,
        "The background service (daemon) stopped while starting.\nDetails are in the logs."
    );
}

#[test]
fn a_socket_path_that_is_too_long_names_the_limit_and_the_setting_to_change() {
    let error = DesktopError::SocketPathTooLong {
        path: PathBuf::from("~/run/control.sock"),
        bytes: 140,
        limit: 107,
    };

    let (_, _, body) = failed(&error);
    assert_eq!(
        body,
        "The socket path is too long: ~/run/control.sock (140 bytes, at most 107 are allowed). \
         Set a shorter path as socket in app.toml or in INFERENCE_BRAIN_SOCKET."
    );
    let (_, body) = outcome(&error, Lang::De).words.expect("words");
    assert_eq!(
        body,
        "Der Socket-Pfad ist zu lang: ~/run/control.sock (140 Bytes, erlaubt sind höchstens 107). \
         In der app.toml bei socket oder in INFERENCE_BRAIN_SOCKET einen kürzeren Pfad eintragen."
    );
}

#[test]
fn a_tray_click_whose_daemon_died_while_it_started_is_told_in_the_shells_words_without_the_path() {
    use crate::text::click_failure;
    let died = ShellError::Core(DesktopError::DaemonExitedDuringStart {
        status: "exit status: 1".to_owned(),
        reason: Some("the catalog has no default model".to_owned()),
        log: Some(PathBuf::from("/home/someone/logs/daemon-start.log")),
    });

    let english = click_failure(&died, Lang::En);
    let german = click_failure(&died, Lang::De);

    assert!(
        english.starts_with("The background service (daemon) stopped while starting."),
        "{english}"
    );
    assert!(
        english.contains("the catalog has no default model"),
        "{english}"
    );
    assert!(
        german.starts_with("Der Hintergrunddienst (Daemon) wurde beim Start beendet."),
        "{german}"
    );
    for body in [&english, &german] {
        assert!(
            !body.contains("/home/someone"),
            "a notification names no path: {body}"
        );
    }
    // any other failure keeps the sentence of the core
    let other = ShellError::Core(DesktopError::AlreadyStopping);
    assert_eq!(click_failure(&other, Lang::En), other.to_string());
}
