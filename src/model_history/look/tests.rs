//! `read_profiles`: the document the daemon wrote, read by a reader that only looks. The same
//! profiles `all_profiles` shows, no writer lock taken, no directory made, and the loader's own
//! answer for a file that is not a history.

use super::read_profiles;
use crate::model_history::{ModelHistory, PersistenceStatus, history_path};
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;

/// The counters of one profile of a model that answered a lot, as the history file keeps them.
const PROFILE: &str = "11111111111111111111111111111111";

/// A version 1 document, as the daemon wrote it: one model, one launch profile of it.
fn document() -> String {
    json!({
        "schema_version": 1,
        "saved_at_ms": 1_793_491_200_000_u64,
        "profiles": [{
            "model": "alpha",
            "profile_id": PROFILE,
            "label": "llama-cpp · ctx 32768 · K q8_0 · V q8_0",
            "prompt_tokens": 2_000,
            "decode_tokens": 4_000,
            "prompt_seconds": 10.0,
            "decode_seconds": 100.0,
            "sessions": 3,
            "last_used_ms": 1_793_491_200_000_u64,
            "peak_vram_mib": 30_000,
        }],
    })
    .to_string()
}

/// The history file of a log directory of the test's own.
fn history_in(temp: &TempDir) -> PathBuf {
    history_path(&temp.join("logs"))
}

#[test]
fn a_history_that_is_not_there_reads_as_no_profiles() {
    let temp = TempDir::new("history-look-none");
    assert_eq!(
        read_profiles(&history_in(&temp)).expect("no file is no evidence"),
        Vec::new()
    );
}

#[test]
fn the_stored_document_is_read_as_the_open_history_shows_it() {
    let temp = TempDir::new("history-look-document");
    let path = history_in(&temp);
    temp.write("logs/telemetry/model-speeds.json", document());
    let looked = read_profiles(&path).expect("the document validates");
    let opened = ModelHistory::open(Some(path)).all_profiles();
    assert_eq!(
        looked, opened,
        "the reader that only looks sees the same profiles"
    );
    let one = looked.first().expect("the document holds one profile");
    assert_eq!(
        (one.model.as_str(), one.profile_id.as_str()),
        ("alpha", PROFILE)
    );
    assert_eq!(
        (one.history.decode_tokens, one.history.sessions),
        (4_000, 3)
    );
    assert_eq!(
        one.history.decode_tps,
        Some(40.0),
        "the tokens over the seconds they took"
    );
    assert_eq!(one.peak_vram_mib, Some(30_000));
}

#[test]
fn the_read_needs_no_writer_lock() {
    let temp = TempDir::new("history-look-lock");
    let path = history_in(&temp);
    temp.write("logs/telemetry/model-speeds.json", document());
    // The running daemon's history: `open` took the writer lock and keeps it.
    let daemon = ModelHistory::open(Some(path.clone()));
    assert_eq!(
        daemon.persistence().status,
        PersistenceStatus::Writable,
        "the open history holds the writer lock"
    );
    let looked = read_profiles(&path).expect("a reader that only looks does not wait for the lock");
    assert_eq!(looked, daemon.all_profiles());
    assert_eq!(
        daemon.persistence().status,
        PersistenceStatus::Writable,
        "the writer still holds it after the look"
    );
}

#[test]
fn a_directory_that_is_not_there_is_no_history_and_stays_not_there() {
    let temp = TempDir::new("history-look-no-directory");
    let path = history_path(&temp.join("logs/not/made/yet"));
    assert_eq!(
        read_profiles(&path).expect("no directory is no evidence"),
        Vec::new()
    );
    assert!(
        !temp.join("logs").exists(),
        "the reader that only looks makes no directory"
    );
}

#[test]
fn a_file_that_is_not_a_history_is_the_loaders_own_error() {
    let temp = TempDir::new("history-look-unparseable");
    let path = history_in(&temp);
    temp.write("logs/telemetry/model-speeds.json", "this is not JSON");
    assert!(
        read_profiles(&path).is_err(),
        "a file that is not a document says so"
    );
    temp.write(
        "logs/telemetry/model-speeds.json",
        json!({"schema_version": 2, "saved_at_ms": 1, "profiles": []}).to_string(),
    );
    assert!(
        read_profiles(&path).is_err(),
        "a schema this build does not read is no evidence"
    );
}
