//! The helpers the request, entry and transaction code was split into.
use super::*;
use crate::testkit::TempDir;
use serde_json::json;

#[test]
fn a_conversation_id_is_refused_when_empty_long_or_a_control_character() {
    assert!(explicit_id("A").is_ok());
    assert!(explicit_id(&"x".repeat(1024)).is_ok());
    for refused in ["", "line\nbreak", "tab\there", &"x".repeat(1025)] {
        let error = explicit_id(refused).unwrap_err();
        assert!(
            matches!(
                error,
                CacheError::Request(RequestError::InvalidConversationId)
            ),
            "{refused:?}"
        );
    }
}

#[test]
fn the_same_id_hashes_the_same_and_different_ids_differ() {
    assert_eq!(explicit_id("A").unwrap(), explicit_id("A").unwrap());
    assert_ne!(explicit_id("A").unwrap(), explicit_id("B").unwrap());
}

#[test]
fn a_prefix_chain_extends_without_changing_what_it_covered() {
    let first = prefix_chain(vec![json!("a")], 8).unwrap();
    let both = prefix_chain(vec![json!("a"), json!("b")], 8).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], first[0]);
    assert_ne!(both[1], both[0]);
    assert!(prefix_chain(Vec::new(), 8).unwrap().is_empty());
    assert_ne!(prefix_chain(vec![json!("b")], 8).unwrap(), first);
}

#[test]
fn only_a_conversation_claim_in_flight_is_pending() {
    for phase in ["capturing", "committing"] {
        assert!(is_pending_capture(&json!({"kind": KIND, "phase": phase})));
    }
    assert!(!is_pending_capture(
        &json!({"kind": KIND, "phase": "ready"})
    ));
    assert!(!is_pending_capture(&json!({"kind": KIND})));
    assert!(!is_pending_capture(
        &json!({"kind": "other", "phase": "capturing"})
    ));
}

#[test]
fn the_last_use_falls_back_through_the_metadata_times() {
    assert_eq!(last_use(None, &json!({"accessed": 9, "saved_at_ms": 5})), 9);
    assert_eq!(last_use(None, &json!({"saved_at_ms": 5, "saved_at": 3})), 5);
    assert_eq!(last_use(None, &json!({"saved_at": 3})), 3);
    assert_eq!(last_use(None, &json!({})), 0);
}

#[test]
fn a_measured_set_counts_only_the_files_that_exist() {
    let temp = TempDir::new("measure-files");
    let present = temp.path().join("state");
    fs::write(&present, b"12345").unwrap();
    let missing = temp.path().join("absent");
    let measured = measure_files(vec![present.clone(), missing]).unwrap();
    assert_eq!(measured.files, [present]);
    assert_eq!(measured.bytes, 5);
    assert_eq!(measured.inodes.len(), 1);
    assert_eq!(measured.inodes[0].1, 5);
}

#[test]
fn a_directory_among_the_files_is_an_error() {
    let temp = TempDir::new("measure-dir");
    let error = measure_files(vec![temp.path().to_path_buf()]).unwrap_err();
    assert!(
        matches!(
            error,
            CacheError::Archive(ConversationArchiveError::NotRegularCacheFile { .. })
        ),
        "{error:?}"
    );
}
