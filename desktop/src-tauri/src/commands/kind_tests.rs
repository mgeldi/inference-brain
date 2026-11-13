//! The word a rejected command carries for a page to branch on, and the line it leaves in the log.

use std::cell::RefCell;

use inference_brain::desktop::{CatalogRefusal, DesktopError};
use serde_json::{Value, json};
use std::path::PathBuf;

use super::{ShellError, noted};

fn rejection(error: &ShellError) -> Value {
    serde_json::to_value(error).expect("a ShellError serializes")
}

fn socket() -> PathBuf {
    PathBuf::from("/run/example/control.sock")
}

#[test]
fn each_refusal_of_the_catalog_is_its_own_kind_and_keeps_its_message() {
    let rows = [
        (
            DesktopError::AttachedCatalogUnknown {
                socket: socket(),
                catalog: PathBuf::from("/opt/example/catalog.toml"),
            },
            "catalog_foreign",
        ),
        (
            DesktopError::DaemonWithoutCatalogFile { socket: socket() },
            "catalog_foreign",
        ),
        (
            DesktopError::CatalogReadOnly {
                path: PathBuf::from("/opt/example/catalog.toml"),
            },
            "catalog_file",
        ),
        (
            DesktopError::CatalogNotOurs {
                path: PathBuf::from("/opt/example/catalog.toml"),
            },
            "catalog_file",
        ),
        (
            DesktopError::AttachedDaemonSilent { socket: socket() },
            "daemon_silent",
        ),
        (
            DesktopError::CatalogMoved {
                from: PathBuf::from("/opt/example/a.toml"),
                to: PathBuf::from("/opt/example/b.toml"),
            },
            "catalog_moved",
        ),
        (
            DesktopError::CatalogMissing {
                path: PathBuf::from("/opt/example/catalog.toml"),
            },
            "catalog_missing",
        ),
        (
            DesktopError::CatalogUnconfigured {
                path: PathBuf::from("/opt/example/catalog.toml"),
            },
            "catalog_unconfigured",
        ),
    ];
    for (core, word) in rows {
        let error = ShellError::Core(core);
        let message = error.to_string();

        let sent = rejection(&error);
        assert_eq!(sent["kind"], word, "{sent}");
        assert_eq!(
            sent["message"],
            json!(message),
            "the sentence still travels, for a page that has no words of its own"
        );
    }
}

#[test]
fn the_words_are_the_ones_the_library_names() {
    assert_eq!(CatalogRefusal::Foreign.word(), "catalog_foreign");
    assert_eq!(CatalogRefusal::File.to_string(), "catalog_file");
}

#[test]
fn any_other_refusal_of_the_core_stays_kind_daemon() {
    let sent = rejection(&ShellError::Core(DesktopError::AlreadyStopping));
    assert_eq!(sent["kind"], "daemon", "{sent}");
    assert_eq!(rejection(&ShellError::window("gone"))["kind"], "window");
    assert_eq!(rejection(&ShellError::tray("gone"))["kind"], "tray");
}

#[test]
fn a_refused_crash_path_is_the_one_word_the_two_crash_commands_share() {
    const RULE: &str = "only a folder the product wrote below its own log folder's crashes folder is a crash folder";
    for action in ["crash_summary", "open_crash_folder"] {
        let error = ShellError::Core(DesktopError::Refused {
            action,
            reason: RULE,
        });
        let sent = rejection(&error);
        assert_eq!(sent["kind"], "crash_path", "{action}: {sent}");
        assert_eq!(
            sent["message"],
            json!(error.to_string()),
            "the refusal says which command refused"
        );
    }
    // A refusal of another command is no crash path, and a crash refusal keeps its own sentence.
    let other = ShellError::Core(DesktopError::Refused {
        action: "open_url",
        reason: "only a web address (http or https) is handed to the system browser",
    });
    assert_eq!(
        rejection(&other)["kind"],
        "daemon",
        "the word belongs to the crash commands alone"
    );
    let sentence = ShellError::Core(DesktopError::Refused {
        action: "crash_summary",
        reason: "that crash folder is not there",
    })
    .to_string();
    assert!(
        sentence.contains("crash_summary") && sentence.contains("that crash folder is not there"),
        "{sentence}"
    );
}

#[test]
fn a_rejected_command_leaves_its_whole_sentence_in_the_log_once() {
    let written = RefCell::new(Vec::<String>::new());
    let log = |line: &str| written.borrow_mut().push(line.to_owned());
    let error = ShellError::Core(DesktopError::DaemonWithoutCatalogFile { socket: socket() });
    let sentence = error.to_string();

    let result: Result<u8, ShellError> = noted(Err(error), &log);

    assert!(result.is_err(), "the result goes on unchanged");
    let lines = written.borrow();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(&sentence), "{}", lines[0]);
    assert!(
        lines[0].contains("/run/example/control.sock"),
        "the socket is in the log: {}",
        lines[0]
    );
    assert!(lines[0].contains("catalog_foreign"), "{}", lines[0]);
}

#[test]
fn an_answer_is_not_a_line_of_the_log() {
    let written = RefCell::new(Vec::<String>::new());
    let log = |line: &str| written.borrow_mut().push(line.to_owned());

    let result = noted(Ok(7u8), &log);

    assert_eq!(result.ok(), Some(7));
    assert!(written.borrow().is_empty());
}

#[test]
fn a_raw_argument_the_product_refuses_carries_its_word_and_option() {
    use inference_brain::desktop::preview::PreviewError;
    let error = ShellError::Core(DesktopError::Preview(PreviewError::UnknownOption {
        option: "--gibts-nicht".into(),
    }));
    let sent = rejection(&error);
    assert_eq!(sent["kind"], "raw_unknown_option", "{sent}");
    assert_eq!(sent["option"], "--gibts-nicht", "{sent}");
    assert_eq!(sent["value"], Value::Null, "{sent}");
    assert_eq!(sent["message"], json!(error.to_string()));
}
