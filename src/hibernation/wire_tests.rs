//! `policy` and `cache_usage` of the `hibernation` document (`GET /hibernation`, and `/status`)
//! are typed: the text they serialize to equals, byte for byte, what the `Value`s they replaced
//! carried (the policy serialized as it is persisted, and the usage document the supervisor's
//! look at the archive used to build).
use super::*;
use crate::hibernation_policy::UnsupportedBackendPolicy;
use serde_json::json;

fn policies() -> Vec<HibernationPolicy> {
    vec![
        HibernationPolicy::default(),
        HibernationPolicy {
            enabled: true,
            idle_minutes: 1,
            max_contexts: 1,
            max_cache_bytes: 1,
            unsupported_backend: UnsupportedBackendPolicy::KeepLoaded,
        },
        HibernationPolicy {
            enabled: true,
            idle_minutes: u64::MAX,
            max_contexts: usize::MAX,
            max_cache_bytes: u64::MAX,
            unsupported_backend: UnsupportedBackendPolicy::Unload,
        },
    ]
}

#[test]
fn the_policy_matches_the_old_text() {
    for policy in policies() {
        let hibernation = Hibernation::new(policy.clone());
        let old = serde_json::to_string(&policy).unwrap();
        assert_eq!(
            serde_json::to_string(&hibernation.status().policy).unwrap(),
            old
        );
    }
    let default = Hibernation::new(HibernationPolicy::default()).status();
    assert_eq!(
        serde_json::to_string(&default.policy).unwrap(),
        r#"{"enabled":false,"idle_minutes":10,"max_contexts":4,"max_cache_bytes":68719476736,"unsupported_backend":"unload"}"#
    );
}

#[test]
fn a_policy_that_is_set_later_is_served_as_it_is_persisted() {
    let hibernation = Hibernation::new(HibernationPolicy::default());
    for policy in policies().into_iter().take(2) {
        hibernation.set_policy(policy.clone()).unwrap();
        assert_eq!(
            serde_json::to_string(&hibernation.status().policy).unwrap(),
            serde_json::to_string(&policy).unwrap()
        );
    }
}

/// The usages `supervisor/hibernation.rs` gives `Hibernation::usage` (`archive_usage`), each
/// with the text the daemon has always served of it: the counts of the archive and the state of
/// its quota (`update_conversation_usage`), and of an archive whose quota is still pending with
/// the reason (`ensure_conversation_archive`).
fn usages() -> Vec<(ArchiveUsage, serde_json::Value)> {
    let usage =
        |contexts: u64, bytes: u64, enforcement: ArchiveEnforcement, error: Option<&str>| {
            (
                ArchiveUsage {
                    contexts,
                    bytes,
                    enforcement: Some(enforcement),
                    error: error.map(str::to_owned),
                },
                json!({
                    "contexts": contexts,
                    "bytes": bytes,
                    "error": error,
                    "enforcement": match enforcement {
                        ArchiveEnforcement::Enforced => "enforced",
                        ArchiveEnforcement::Pending => "pending",
                    }
                }),
            )
        };
    use ArchiveEnforcement::{Enforced, Pending};
    vec![
        usage(0, 0, Enforced, None),
        usage(3, 123_456_789, Enforced, None),
        usage(2, 8192, Enforced, Some("disk \"full\"")),
        usage(2, 8192, Pending, Some("quota enforcement pending: x")),
        usage(u64::MAX, u64::MAX, Pending, None),
    ]
}

#[test]
fn the_cache_usage_before_any_archive_matches_the_old_text() {
    let status = Hibernation::new(HibernationPolicy::default()).status();
    assert_eq!(
        serde_json::to_string(&status.cache_usage).unwrap(),
        json!({"contexts": 0, "bytes": 0}).to_string()
    );
}

#[test]
fn every_usage_document_is_served_as_it_was_handed_over() {
    let hibernation = Hibernation::new(HibernationPolicy::default());
    for (usage, document) in usages() {
        hibernation.usage(usage);
        let status = hibernation.status();
        assert_eq!(
            serde_json::to_string(&status.cache_usage).unwrap(),
            document.to_string()
        );
    }
}

/// Documents the daemon does not write, kept as they came by the reader that serves them
/// (`CacheUsageDto`'s `Other`), so a client of an older daemon loses nothing.
#[test]
fn a_document_that_is_not_a_usage_is_served_as_it_came() {
    for document in [
        json!("nonsense"),
        json!({"contexts": "x", "bytes": 1}),
        json!({"contexts": 1, "bytes": 2, "tier": "cold"}),
        json!({"contexts": 1, "bytes": 2, "error": null, "enforcement": "lazy"}),
        json!([]),
        json!(null),
    ] {
        let read: CacheUsageDto =
            serde_json::from_value(document.clone()).expect("a document reads as a usage");
        assert_eq!(serde_json::to_string(&read).unwrap(), document.to_string());
    }
}

#[test]
fn the_snapshot_keeps_the_keys_in_their_order() {
    let hibernation = Hibernation::new(HibernationPolicy::default());
    hibernation.usage(usages()[1].0.clone());
    let snapshot = hibernation.snapshot();
    let keys: Vec<&str> = snapshot
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "policy",
            "state",
            "remembered_model",
            "public_port",
            "restore_mode",
            "queued_requests",
            "running_requests",
            "admitted_requests",
            "idle_ms",
            "cache_usage",
            "blocked_reason",
        ]
    );
}

/// WIN-245: the status says whether the sleep kept a conversation, so a model that comes back by
/// loading again is never called one whose memory was saved.
#[test]
fn the_status_says_whether_the_sleep_kept_the_conversation() {
    let (state, clock) = super::tests::fixture();
    let sleep = |at: u64, kept: bool| {
        *clock.lock_recover() = Duration::from_secs(at);
        assert!(state.reserve_sleep().is_some());
        assert!(state.finish_capture());
        state.kept_conversation(kept);
    };
    assert!(
        !state.status().conversation_kept,
        "a loaded model has nothing kept"
    );
    sleep(3600, true);
    assert!(state.status().conversation_kept);
    assert_eq!(
        serde_json::to_value(state.status()).unwrap()["conversation_kept"],
        json!(true)
    );
    state.loading(super::tests::remembered_target());
    assert!(!state.status().conversation_kept, "a start clears it");
    state.mark_ready();
    sleep(7200, false);
    assert_eq!(state.phase(), Phase::Sleeping);
    assert!(!state.status().conversation_kept);
}
