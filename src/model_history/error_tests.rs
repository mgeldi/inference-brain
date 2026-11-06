//! Every message the history has ever reported, with the code it reports it under, and the shape
//! the status document gives it.
use super::error::{Counter, HistoryError};
use serde_json::json;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn parse_error() -> serde_json::Error {
    serde_json::from_str::<serde_json::Value>("{").unwrap_err()
}

#[test]
fn every_variant_keeps_its_code_and_its_text() {
    let parse = parse_error();
    let parse_text = parse.to_string();
    let cases: Vec<(HistoryError, &str, String)> = vec![
        (
            HistoryError::io("open history", Path::new("/h/m.json"), io::Error::other("denied")),
            "history_io",
            "failed to open history /h/m.json: denied".into(),
        ),
        (
            HistoryError::ProfileLabelChanged { profile: "p1".into() },
            "profile_identity_conflict",
            "profile p1 changed label".into(),
        ),
        (
            HistoryError::ProfileLabelConflict {
                model: "m".into(),
                profile: "p1".into(),
                existing: "old".into(),
                requested: "new".into(),
            },
            "profile_identity_conflict",
            r#"model m profile p1 has conflicting labels "old" and "new""#.into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::PromptTokens),
            "history_counter_overflow",
            "prompt token history overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::DecodeTokens),
            "history_counter_overflow",
            "decode token history overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::Sessions),
            "history_counter_overflow",
            "history session count overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::Electricity),
            "history_counter_overflow",
            "history electricity counter overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::Seconds),
            "history_counter_overflow",
            "history seconds overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::RequestEnergy),
            "history_counter_overflow",
            "history request energy overflow".into(),
        ),
        (
            HistoryError::CounterOverflow(Counter::Revision),
            "history_counter_overflow",
            "history revision overflow".into(),
        ),
        (
            HistoryError::ReadOnly,
            "history_writer_locked",
            "model speed history is read-only because another daemon owns the writer lock".into(),
        ),
        (
            HistoryError::WriterLocked,
            "history_writer_locked",
            "another daemon owns the model speed history writer lock".into(),
        ),
        (
            HistoryError::Unavailable,
            "history_unavailable",
            "model speed history is unavailable".into(),
        ),
        (
            HistoryError::InvalidSeconds,
            "invalid_history_value",
            "history seconds must be finite and non-negative".into(),
        ),
        (
            HistoryError::InvalidElectricity,
            "invalid_history_value",
            "history electricity must have finite non-negative joules and consistent request/token counters"
                .into(),
        ),
        (
            HistoryError::ProfileLimit,
            "history_profile_limit",
            "model speed history profile limit reached".into(),
        ),
        (
            HistoryError::StoredProfileLimit,
            "history_profile_limit",
            "history contains more than 1024 profiles".into(),
        ),
        (
            HistoryError::InvalidText { field: "profile label" },
            "invalid_history_profile",
            "profile label must be non-empty, bounded UTF-8 without control characters".into(),
        ),
        (
            HistoryError::InvalidProfileId,
            "invalid_history_profile",
            "profile id must be exactly 32 lowercase hexadecimal characters".into(),
        ),
        (
            HistoryError::PathHasNoParent,
            "history_path_invalid",
            "history path has no parent".into(),
        ),
        (
            HistoryError::NotRegularFile { path: PathBuf::from("/h/m.json") },
            "history_file_unsafe",
            "history path /h/m.json is not a regular file".into(),
        ),
        (
            HistoryError::FileTooLarge,
            "history_too_large",
            "history file exceeds 4194304 bytes".into(),
        ),
        (
            HistoryError::SerializedTooLarge,
            "history_too_large",
            "serialized history exceeds 4194304 bytes".into(),
        ),
        (
            HistoryError::Unparseable {
                path: PathBuf::from("/h/m.json"),
                source: Arc::new(parse),
            },
            "history_corrupt",
            format!("failed to parse /h/m.json: {parse_text}"),
        ),
        (
            HistoryError::StoredSeconds,
            "history_corrupt",
            "history contains invalid non-finite or negative seconds".into(),
        ),
        (
            HistoryError::StoredElectricity,
            "history_corrupt",
            "history electricity must have finite non-negative joules and consistent request/token counters"
                .into(),
        ),
        (
            HistoryError::UnpairedCounters,
            "history_corrupt",
            "history contains counters without paired work evidence".into(),
        ),
        (
            HistoryError::DuplicateRecord,
            "history_corrupt",
            "history contains a duplicate model/profile record".into(),
        ),
        (
            HistoryError::UnsupportedVersion { version: 7 },
            "history_version_unsupported",
            "unsupported model speed history version 7".into(),
        ),
        (
            HistoryError::Serialize { source: Arc::new(parse_error()) },
            "history_serialize",
            format!("failed to serialize history: {parse_text}"),
        ),
    ];
    for (error, code, text) in &cases {
        assert_eq!(error.code(), *code, "{text}");
        assert_eq!(&error.to_string(), text, "{code}");
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({"code": code, "message": text}),
            "the status document is the code and the message and nothing else"
        );
    }
}

#[test]
fn a_cause_is_a_source_and_never_part_of_the_status_document() {
    let io = HistoryError::io(
        "lock history writer",
        Path::new("/h/l"),
        io::Error::other("busy"),
    );
    assert_eq!(io.source().unwrap().to_string(), "busy");
    let parse = HistoryError::Unparseable {
        path: PathBuf::from("/h/m.json"),
        source: Arc::new(parse_error()),
    };
    assert!(parse.source().is_some());
    for plain in [
        HistoryError::ReadOnly,
        HistoryError::CounterOverflow(Counter::Sessions),
        HistoryError::NotRegularFile {
            path: PathBuf::from("/h"),
        },
    ] {
        assert!(plain.source().is_none(), "{plain}");
    }
}

#[test]
fn two_errors_are_the_same_when_they_say_the_same() {
    let again = || {
        HistoryError::io(
            "write history",
            Path::new("/h/m.json"),
            io::Error::other("full"),
        )
    };
    assert_eq!(again(), again());
    assert_ne!(again(), HistoryError::Unavailable);
    // The same code under another message is another error.
    assert_ne!(HistoryError::ReadOnly, HistoryError::WriterLocked);
    assert_eq!(HistoryError::ReadOnly.clone(), HistoryError::ReadOnly);
}

#[test]
fn only_the_two_writer_lock_variants_are_a_lock_held_by_another_daemon() {
    assert!(HistoryError::ReadOnly.is_writer_locked());
    assert!(HistoryError::WriterLocked.is_writer_locked());
    for other in [
        HistoryError::Unavailable,
        HistoryError::io(
            "lock history writer",
            Path::new("/h/l"),
            io::Error::other("x"),
        ),
        HistoryError::CounterOverflow(Counter::Revision),
    ] {
        assert!(!other.is_writer_locked(), "{other}");
    }
}
