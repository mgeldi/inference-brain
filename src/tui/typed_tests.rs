//! The status and the model list as the protocol's types: how a snapshot reads them, what a
//! row of the list may carry, and which parts of the dashboard fail on their own.

use super::data::model_rows;
use super::*;
use serde_json::json;

const RUNNING: &str = include_str!("../../tests/fixtures/tui/running.json");

/// A row whose recorded speeds are `history`, on a profile that matches.
fn rows_with_history(history: &Value) -> Vec<ModelRow> {
    let models = json!({"models": [{
        "key": "m",
        "performance_history": {
            "status": "measured",
            "profile": {"id": "p", "label": "P", "source": "active"},
            "history": history,
        },
    }]});
    model_rows(&Fetch::from_body(&models.to_string()))
}

fn history() -> Value {
    json!({
        "prompt_tps": 1234.5, "decode_tps": 87.6,
        "prompt_tokens": 12_000, "decode_tokens": 800,
        "prompt_seconds": 9.72, "decode_seconds": 9.13,
        "sessions": 4, "last_used_ms": 1_750_000_000_000u64,
    })
}

fn edited(edit: impl FnOnce(&mut Value)) -> Value {
    let mut value = history();
    edit(&mut value);
    value
}

fn without(key: &str) -> Value {
    let mut value = history();
    value.as_object_mut().expect("an object").remove(key);
    value
}

#[test]
fn models_row_with_negative_rate_is_rejected_like_before() {
    let measured = rows_with_history(&history());
    let speeds = measured[0].performance_history.history.as_ref().unwrap();
    assert_eq!(measured[0].performance_history.status, "measured");
    assert_eq!(
        (speeds.prompt_tps, speeds.decode_tps),
        (Some(1234.5), Some(87.6))
    );
    assert_eq!(speeds.last_used_ms, Some(1_750_000_000_000));

    // A rate the daemon could not measure is null, and zero is a figure.
    let unmeasured_rates = rows_with_history(&edited(|value| {
        value["prompt_tps"] = Value::Null;
        value["decode_seconds"] = json!(0);
        value.as_object_mut().unwrap().remove("last_used_ms");
    }));
    let speeds = unmeasured_rates[0]
        .performance_history
        .history
        .as_ref()
        .expect("null rates and zero seconds are readable");
    assert_eq!((speeds.prompt_tps, speeds.decode_seconds), (None, 0.0));
    assert_eq!(speeds.last_used_ms, None);

    // One figure that cannot be right leaves the whole record untrusted: the row reads as
    // unmeasured, with no profile and no history, as it always did.
    let rejected = [
        (
            "a negative prompt rate",
            edited(|v| v["prompt_tps"] = json!(-1.0)),
        ),
        (
            "a negative decode rate",
            edited(|v| v["decode_tps"] = json!(-0.5)),
        ),
        (
            "negative prompt seconds",
            edited(|v| v["prompt_seconds"] = json!(-2)),
        ),
        (
            "negative decode seconds",
            edited(|v| v["decode_seconds"] = json!(-2)),
        ),
        (
            "a rate that is text",
            edited(|v| v["prompt_tps"] = json!("fast")),
        ),
        (
            "seconds that are null",
            edited(|v| v["prompt_seconds"] = Value::Null),
        ),
        ("negative sessions", edited(|v| v["sessions"] = json!(-1))),
        ("no rate at all", without("decode_tps")),
        ("no prompt seconds", without("prompt_seconds")),
        ("no token count", without("decode_tokens")),
    ];
    for (name, history) in rejected {
        let rows = rows_with_history(&history);
        let record = &rows[0].performance_history;
        assert_eq!(record.status, "unmeasured", "{name}");
        assert!(
            record.history.is_none() && record.profile.is_none(),
            "{name}"
        );
    }
}

#[test]
fn a_null_in_the_status_leaves_the_snapshot_readable() {
    let mut dashboard: Value = serde_json::from_str(RUNNING).unwrap();
    dashboard["status"]["fallback_model"] = Value::Null;
    dashboard["status"]["lease"] = Value::Null;
    dashboard["models"]["models"][0]["display_name"] = Value::Null;
    dashboard["models"]["models"][0]["capabilities"] = Value::Null;

    let data = DashboardData::from_dashboard(&dashboard.to_string());

    let Fetch::Loaded(status) = &data.status else {
        panic!("{:?}", data.status);
    };
    assert_eq!(status.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(status.fallback_model, "");
    let rows = model_rows(&data.models);
    assert_eq!(
        rows[0].display_name(),
        rows[0].key,
        "no name reads as the key"
    );
    assert!(rows[0].capabilities.is_empty());
    assert!(rows.len() > 1, "the other rows are read");
}

#[test]
fn a_part_that_is_missing_or_wrong_fails_alone_and_says_which() {
    let mut dashboard: Value = serde_json::from_str(RUNNING).unwrap();
    dashboard.as_object_mut().unwrap().remove("gpu");
    dashboard["events"] = json!("not a document");
    dashboard["status"]["startup"]["elapsed_ms"] = json!("slow");

    let data = DashboardData::from_dashboard(&dashboard.to_string());

    // The daemon answered with a dashboard: what is wrong is the part, not the daemon.
    assert_eq!(
        data.gpu,
        Fetch::Unreadable("missing dashboard gpu".to_string())
    );
    assert_eq!(
        data.events,
        Fetch::Unreadable("missing dashboard events".to_string())
    );
    let Fetch::Unreadable(why) = &data.status else {
        panic!("{:?}", data.status);
    };
    assert!(why.starts_with("decode the status: "), "{why}");
    // The parts that are fine are still read.
    assert!(matches!(data.models, Fetch::Loaded(_)));
    assert!(matches!(data.telemetry, Fetch::Loaded(_)));
    assert!(matches!(data.runtime, Fetch::Loaded(_)));
}

#[test]
fn only_the_marker_the_daemon_writes_is_an_unchanged_list() {
    let with_models = |models: Value| {
        let mut dashboard: Value = serde_json::from_str(RUNNING).unwrap();
        dashboard["models"] = models;
        DashboardData::from_dashboard(&dashboard.to_string())
    };

    let unchanged = with_models(json!({"unchanged": true}));
    assert!(unchanged.models_unchanged);
    assert_eq!(unchanged.models, Fetch::NotFetched);

    for not_a_marker in [
        json!({"unchanged": false}),
        json!({"unchanged": true, "models": []}),
        json!({"models": []}),
        json!({}),
    ] {
        let data = with_models(not_a_marker.clone());
        assert!(!data.models_unchanged, "{not_a_marker}");
        assert!(matches!(data.models, Fetch::Loaded(_)), "{not_a_marker}");
    }
}

#[test]
fn a_reply_that_is_not_a_document_fails_with_its_own_words() {
    assert_eq!(
        Fetch::<StatusDto>::from_body("  upstream timed out \n"),
        Fetch::Failed("upstream timed out".to_string())
    );
    assert_eq!(
        Fetch::<StatusDto>::from_body("[1]"),
        Fetch::Failed("[1]".to_string())
    );
    assert!(matches!(
        Fetch::<StatusDto>::from_body("{}"),
        Fetch::Loaded(status) if status == StatusDto::default()
    ));
}
