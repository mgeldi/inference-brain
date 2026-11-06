//! The hibernation submenu is offered for the policies the tray could edit before the policy was
//! typed, and for no others: a daemon of another version whose policy the persisted type refuses
//! gets no submenu, because every click in it would fail on the strict re-read.
use super::*;
use serde_json::json;

fn policy_of(policy: &Value) -> Option<HibernationPolicy> {
    let status = json!({"state": "running", "model": "qwen", "startup": {"state": "ready"},
        "lease": {"holders": [], "resume": null},
        "hibernation": {"state": "loaded", "policy": policy}});
    from_documents(Some(&status), None, None).hibernation_policy
}

fn complete() -> Value {
    json!({"enabled": true, "idle_minutes": 37, "max_contexts": 7,
        "max_cache_bytes": 9_663_676_416_u64, "unsupported_backend": "keep_loaded"})
}

#[test]
fn a_policy_the_persisted_type_reads_is_offered() {
    let policy = policy_of(&complete()).expect("a policy");
    assert_eq!(policy.idle_minutes, 37);
    // Keys left out are the defaults, as when the persisted file is read.
    let partial = json!({"enabled": true, "idle_minutes": 37});
    assert!(policy_of(&partial).is_some());
}

#[test]
fn a_policy_it_refuses_is_not_offered() {
    for (what, key, value) in [
        ("an unknown key", "new_knob", json!(1)),
        ("a null enabled", "enabled", Value::Null),
        ("a string for a number", "idle_minutes", json!("10")),
        (
            "a word it does not know",
            "unsupported_backend",
            json!("suspend"),
        ),
        ("a zero where a minute count is", "idle_minutes", json!(0)),
    ] {
        let mut policy = complete();
        policy[key] = value;
        assert_eq!(policy_of(&policy), None, "{what}");
    }
    assert_eq!(policy_of(&json!("off")), None, "not an object");
}
