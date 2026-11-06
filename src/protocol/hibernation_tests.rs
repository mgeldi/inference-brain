//! The policy and the cache usage of the `hibernation` document stay what they came as when this
//! build cannot read them: the status still reads, a proxy passes them on unchanged, and a client
//! that edits the policy gets the answer it got when the policy was a `Value`. A daemon writes the
//! `Known` forms, in the key order of the types behind them.
use super::hibernation::{CacheEnforcement, CacheUsageDto, HibernationPolicyDto};
use super::status::StatusDto;
use crate::hibernation_policy::HibernationPolicy;
use serde_json::{Value, json};

fn read<T: serde::de::DeserializeOwned>(document: Value) -> T {
    serde_json::from_value(document).unwrap()
}

/// A status whose `hibernation` holds `policy` and `cache_usage`.
fn status_with(policy: &Value, cache_usage: &Value) -> Value {
    json!({"state": "stopped", "hibernation": {
        "policy": policy, "state": "sleeping", "cache_usage": cache_usage}})
}

/// What `product::read_status` does with the reply of a daemon: reads it as the daemon's own
/// type and writes it back.
fn proxied(status: Value) -> Value {
    serde_json::to_value(read::<StatusDto>(status)).unwrap()
}

fn full_policy() -> Value {
    json!({
        "enabled": true, "idle_minutes": 5, "max_contexts": 2, "max_cache_bytes": 1024,
        "unsupported_backend": "keep_loaded",
    })
}

/// Policies as a daemon of another version could write them, and as a damaged reply could be.
fn odd_policies() -> Vec<(&'static str, Value)> {
    let with = |key: &str, value: Value| {
        let mut policy = full_policy();
        policy[key] = value;
        policy
    };
    vec![
        ("an unknown key", with("new_knob", json!({"a": 1}))),
        ("a null enabled", with("enabled", Value::Null)),
        ("a null idle_minutes", with("idle_minutes", Value::Null)),
        (
            "a string where a number is",
            with("idle_minutes", json!("10")),
        ),
        (
            "a float where an integer is",
            with("max_contexts", json!(5.0)),
        ),
        ("a negative number", with("max_cache_bytes", json!(-1))),
        (
            "an object for a word",
            with("unsupported_backend", json!({"x": 1})),
        ),
        (
            "a word it does not know",
            with("unsupported_backend", json!("suspend")),
        ),
        ("a string", json!("off")),
        ("an array", json!([])),
        ("a number", json!(7)),
        ("an empty object", json!({})),
        (
            "a partial policy",
            json!({"enabled": true, "idle_minutes": 37}),
        ),
    ]
}

#[test]
fn a_default_hibernation_still_writes_null_for_both() {
    let value = serde_json::to_value(super::status::HibernationDto::default()).unwrap();
    assert_eq!(value["policy"], Value::Null);
    assert_eq!(value["cache_usage"], Value::Null);
}

#[test]
fn the_policy_a_daemon_writes_is_known_and_written_back_exactly() {
    let policy: HibernationPolicyDto = read(full_policy());
    assert!(matches!(policy, HibernationPolicyDto::Known(_)));
    assert_eq!(
        serde_json::to_string(&policy).unwrap(),
        serde_json::to_string(&full_policy()).unwrap()
    );
    let default = HibernationPolicyDto::from(&HibernationPolicy::default());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        r#"{"enabled":false,"idle_minutes":10,"max_contexts":4,"max_cache_bytes":68719476736,"unsupported_backend":"unload"}"#
    );
}

#[test]
fn a_policy_this_build_cannot_read_leaves_the_status_readable() {
    for (what, policy) in odd_policies() {
        let status: StatusDto = read(status_with(&policy, &json!({"contexts": 0, "bytes": 0})));
        assert!(status.hibernation.policy.is_some(), "{what}");
        assert_eq!(status.hibernation.state.to_string(), "sleeping", "{what}");
    }
}

#[test]
fn a_proxy_passes_every_policy_on_unchanged() {
    for (what, policy) in odd_policies() {
        let passed = proxied(status_with(&policy, &json!({"contexts": 0, "bytes": 0})));
        assert_eq!(passed["hibernation"]["policy"], policy, "{what}");
    }
    let passed = proxied(status_with(
        &full_policy(),
        &json!({"contexts": 0, "bytes": 0}),
    ));
    assert_eq!(
        passed["hibernation"]["policy"].to_string(),
        full_policy().to_string(),
        "and a known one in its own key order"
    );
}

/// The answer a tray got before the policy was typed: the persisted type read from the
/// document.
fn old_answer(policy: &Value) -> Option<HibernationPolicy> {
    serde_json::from_value::<HibernationPolicy>(policy.clone()).ok()
}

#[test]
fn a_client_that_edits_the_policy_gets_the_answer_it_always_got() {
    let mut documents = odd_policies();
    documents.push(("a full policy", full_policy()));
    for (what, policy) in documents {
        let status: StatusDto = read(status_with(&policy, &Value::Null));
        let dto = status.hibernation.policy.expect("a policy");
        assert_eq!(dto.to_policy(), old_answer(&policy), "{what}");
    }
    // The cases that matter, spelled out: a key it does not know, a null and a wrong type are
    // refused; a document that leaves keys out gets their defaults.
    let refused = |policy: Value| read::<HibernationPolicyDto>(policy).to_policy().is_none();
    assert!(refused(json!({"enabled": true, "new_knob": 1})));
    assert!(refused(json!({"enabled": null})));
    assert!(refused(json!({"idle_minutes": "10"})));
    assert!(!refused(json!({"enabled": true})));
}

#[test]
fn a_status_without_either_still_reads() {
    let status: StatusDto = read(json!({"hibernation": {"state": "sleeping"}}));
    assert_eq!(status.hibernation.policy, None);
    assert_eq!(status.hibernation.cache_usage, None);
    let status: StatusDto = read(json!({"hibernation": {"policy": null, "cache_usage": null}}));
    assert_eq!(status.hibernation.policy, None);
    assert_eq!(status.hibernation.cache_usage, None);
}

/// The three documents the supervisor hands over, and what could come in their place.
fn usages() -> Vec<(&'static str, Value)> {
    vec![
        ("before an archive", json!({"contexts": 0, "bytes": 0})),
        (
            "an archive that was looked at",
            json!({"contexts": 3, "bytes": 99, "error": null, "enforcement": "enforced"}),
        ),
        (
            "an archive whose quota is pending",
            json!({"contexts": 3, "bytes": 99, "error": "quota", "enforcement": "pending"}),
        ),
        (
            "an unknown key",
            json!({"contexts": 1, "bytes": 2, "tier": "cold"}),
        ),
        (
            "an unknown key after a look",
            json!({"contexts": 1, "bytes": 2, "error": null, "enforcement": "enforced", "tier": 1}),
        ),
        (
            "a word it does not know",
            json!({"contexts": 1, "bytes": 2, "error": null, "enforcement": "lazy"}),
        ),
        (
            "an error without an enforcement",
            json!({"contexts": 1, "bytes": 2, "error": "x"}),
        ),
        (
            "a string where a count is",
            json!({"contexts": "1", "bytes": 2}),
        ),
        (
            "a float where a count is",
            json!({"contexts": 1.5, "bytes": 2}),
        ),
        ("a missing count", json!({"contexts": 1})),
        ("a string", json!("none")),
        ("an array", json!([1, 2])),
        ("an empty object", json!({})),
    ]
}

#[test]
fn a_usage_is_known_only_in_the_shapes_the_daemon_writes() {
    for (what, usage) in usages().into_iter().take(3) {
        assert!(
            matches!(read_usage(usage), CacheUsageDto::Known(_)),
            "{what}"
        );
    }
    for (what, usage) in usages().into_iter().skip(3) {
        assert_eq!(
            read_usage(usage.clone()),
            CacheUsageDto::Other(usage),
            "{what}"
        );
    }
}

/// A client's read of one usage document; the tolerant reader never fails.
fn read_usage(usage: serde_json::Value) -> CacheUsageDto {
    serde_json::from_value(usage).expect("a document reads as a usage")
}

#[test]
fn every_usage_leaves_the_status_readable_and_is_proxied_unchanged() {
    for (what, usage) in usages() {
        let status = status_with(&full_policy(), &usage);
        let passed = proxied(status);
        assert_eq!(passed["hibernation"]["cache_usage"], usage, "{what}");
        assert_eq!(
            passed["hibernation"]["cache_usage"].to_string(),
            usage.to_string(),
            "{what}"
        );
    }
}

#[test]
fn the_words_are_written_as_the_documents_spell_them() {
    let enforcement: Vec<String> = CacheEnforcement::KNOWN
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(enforcement, ["enforced", "pending"]);
}
