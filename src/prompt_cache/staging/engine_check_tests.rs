//! `check_engine`: a capture is staged only from the engine the checkout qualified, serving
//! exactly one request, with a model loaded. Every negative case answers `/v1/status` with the
//! recorded 0.1.44 document changed in one field, so a refusal can only come from that field.

use super::*;
use crate::config::PromptCacheSettings;
use crate::prompt_cache::prepare;
use crate::testkit::{TempDir, http_ok, serve_once};
use crate::units::Port;
use serde_json::{Value, json};

/// The recorded `/v1/status` answer of Strata 0.1.44.
const STATUS: &str = include_str!("../../backends/fixtures/strata-v1-status-0.1.44.json");
/// The activity status of Strata 0.1.41, before `/v1/status` carried the engine version.
const LEGACY_STATUS: &str =
    include_str!("../../backends/fixtures/strata-legacy-status-0.1.41.json");
/// The version `STATUS` reports, and the version of the checkout in every case but one.
const ENGINE: &str = "0.1.44";

fn status_with(change: impl FnOnce(&mut Value)) -> String {
    let mut status: Value = serde_json::from_str(STATUS).unwrap();
    change(&mut status);
    status.to_string()
}

/// Runs `check_engine` for a checkout at `checkout_engine` against a backend that answers
/// `/v1/status` with `body`. Returns the result and the request line the backend saw.
fn check(body: &str, checkout_engine: &str) -> (Result<(), CacheError>, String) {
    let scratch = TempDir::new("stage-engine-check");
    let server = serve_once(vec![http_ok(body)]);
    let command = crate::launch::LaunchCommand {
        program: "/nonexistent/python".into(),
        args: vec![],
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(server.port),
        backend: crate::backend_kind::BackendKind::Strata,
        backend_label: "strata".into(),
    };
    let launch = prepare(
        PromptCacheSettings {
            enabled: true,
            dir: scratch.join("durable"),
            timeout: Duration::from_secs(5),
            max_entries: 1,
            max_bytes: 16 * GIB,
        },
        &crate::testkit::plan_of(&command),
    );
    let stage = StageDirectory {
        path: PathBuf::new(),
        bound: 0,
        disk_reserve: 0,
        context: 1_048_576,
        engine: checkout_engine.into(),
    };
    let result = check_engine(&launch, &stage);
    let request = String::from_utf8(server.requests().remove(0)).unwrap();
    (
        result,
        request.lines().next().unwrap_or_default().to_owned(),
    )
}

fn assert_unqualified(label: &str, body: &str, checkout_engine: &str) {
    let (result, _) = check(body, checkout_engine);
    assert!(
        matches!(
            result,
            Err(CacheError::Staging(StagingError::EngineUnqualified))
        ),
        "{label}: {result:?}"
    );
}

#[test]
fn the_recorded_status_of_the_checkout_engine_qualifies() {
    let (result, request) = check(STATUS, ENGINE);

    result.unwrap();
    assert_eq!(request, "GET /v1/status HTTP/1.1");
}

#[test]
fn running_engine_version_must_match_checkout() {
    let report = |version: Value| status_with(|status| status["engine"] = version);
    for (label, body) in [
        ("older engine", report(json!("0.1.43"))),
        ("newer engine", report(json!("0.1.45"))),
        ("longer version", report(json!("0.1.44.1"))),
        ("empty version", report(json!(""))),
        ("null version", report(Value::Null)),
        ("numeric version", report(json!(0.144))),
        (
            "no engine field",
            status_with(|status| {
                status.as_object_mut().unwrap().remove("engine");
            }),
        ),
        ("the legacy activity status", LEGACY_STATUS.to_owned()),
    ] {
        assert_unqualified(label, &body, ENGINE);
    }
    // The other way round: the engine is the qualified one, the checkout is not.
    assert_unqualified("older checkout", STATUS, "0.1.43");
    assert_unqualified("checkout with no version", STATUS, "");
}

#[test]
fn serving_other_than_one_is_rejected() {
    let serving = |value: Value| status_with(|status| status["concurrency"]["serving"] = value);
    for (label, body) in [
        ("none", serving(json!(0))),
        ("two", serving(json!(2))),
        ("negative", serving(json!(-1))),
        ("one as text", serving(json!("1"))),
        ("one as a float", serving(json!(1.5))),
        ("null", serving(Value::Null)),
        (
            "no serving field",
            status_with(|status| {
                status["concurrency"]
                    .as_object_mut()
                    .unwrap()
                    .remove("serving");
            }),
        ),
        (
            "no concurrency block",
            status_with(|status| {
                status.as_object_mut().unwrap().remove("concurrency");
            }),
        ),
    ] {
        assert_unqualified(label, &body, ENGINE);
    }
}

#[test]
fn loaded_false_is_rejected() {
    let loaded = |value: Value| status_with(|status| status["loaded"] = value);
    for (label, body) in [
        ("not loaded", loaded(json!(false))),
        ("true as text", loaded(json!("true"))),
        ("one", loaded(json!(1))),
        ("null", loaded(Value::Null)),
        (
            "no loaded field",
            status_with(|status| {
                status.as_object_mut().unwrap().remove("loaded");
            }),
        ),
    ] {
        assert_unqualified(label, &body, ENGINE);
    }
}
