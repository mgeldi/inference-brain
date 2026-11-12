//! The memory preflight's refusal on its way to the window (T-09P): the `409` of the daemon becomes
//! `ProductError::MemoryPreflightBlocked`, a failed job carries its body as `result`, and the
//! window's "Start anyway" is the `override` key of `ControlAction::StartModel`.
//!
//! The daemon's own golden (`tests/fixtures/protocol/switch-preflight-blocked.json`, written by
//! `control_protocol::outcome`) is the oracle for the body: the job's `result` must equal it, and
//! the window's schema (`desktop/ui/src/api/preflight.ts`) reads that same file in its own test, so
//! the two ends meet on one file and neither is free to drift. What a refusal of any other kind
//! looks like is pinned beside it, because it must not change.
use super::refusal::{PreflightRefusal, control_error};
use crate::http_lite::StatusReply;
use crate::product::jobs::JobStore;
use crate::product::{ControlAction, JobStatus, ProductError};
use crate::protocol::error::ClientError;
use crate::protocol::requests::SwitchRequest;
use serde_json::{Value, json};
use std::path::PathBuf;

const BLOCKED_GOLDEN: &str =
    include_str!("../../../tests/fixtures/protocol/switch-preflight-blocked.json");

fn golden() -> Value {
    serde_json::from_str(BLOCKED_GOLDEN).expect("the golden is JSON")
}

/// The sentence of the golden: the words the daemon wrote and the product has always shown.
fn golden_words() -> String {
    golden()["error"].as_str().expect("words").to_owned()
}

fn refused_with(code: u16, body: &str) -> ProductError {
    control_error(ClientError::Status(StatusReply {
        code,
        body: body.to_owned(),
        status_line: format!("HTTP/1.1 {code} Conflict"),
    }))
}

#[test]
fn the_daemons_409_keeps_its_words_and_its_figures() {
    let error = refused_with(409, BLOCKED_GOLDEN);

    assert!(
        matches!(error, ProductError::MemoryPreflightBlocked(_)),
        "{error:?}"
    );
    assert_eq!(error.to_string(), golden_words());
    // The job's body is the daemon's body, key for key.
    assert_eq!(error.job_result(), Some(golden()));
}

#[test]
fn the_words_are_the_words_every_other_refusal_has_always_had() {
    // The same sentence in a plain refusal (no figures) is `Control`, and reads byte-equal.
    let plain = json!({"ok": false, "error": golden_words()}).to_string();

    let with_figures = refused_with(409, BLOCKED_GOLDEN);
    let without = refused_with(409, &plain);

    assert!(
        matches!(without, ProductError::Control { .. }),
        "{without:?}"
    );
    assert_eq!(with_figures.to_string(), without.to_string());
}

#[test]
fn a_block_without_readable_figures_stays_words() {
    let words = golden_words();
    for (what, facts) in [
        ("no object", None),
        ("a number", Some(json!(5))),
        ("a string", Some(json!("30000 MiB"))),
        (
            "an object that names no model",
            Some(json!({"weights_mib": 5})),
        ),
        (
            "an empty model",
            Some(json!({"model": "", "weights_mib": 5})),
        ),
        (
            "a figure of the wrong type",
            Some(json!({"model": "m", "weights_mib": "five"})),
        ),
    ] {
        let mut body = json!({"ok": false, "error": words, "error_code": "preflight_blocked"});
        if let Some(facts) = facts {
            body["preflight_facts"] = facts;
        }

        let error = refused_with(409, &body.to_string());

        assert!(
            matches!(error, ProductError::Control { .. }),
            "{what}: {error:?}"
        );
        assert_eq!(error.to_string(), words, "{what}");
        assert_eq!(error.job_result(), None, "{what}");
    }
}

#[test]
fn every_other_refusal_keeps_its_old_shape() {
    let facts = golden()["preflight_facts"].clone();
    for (what, code, body, text) in [
        (
            "another coded 409",
            409,
            r#"{"ok":false,"error":"another model is loaded","error_code":"not_current"}"#.to_owned(),
            "another model is loaded".to_owned(),
        ),
        (
            "a figure object under another code",
            409,
            json!({"ok": false, "error": "busy", "error_code": "conflict", "preflight_facts": facts})
                .to_string(),
            "busy".to_owned(),
        ),
        (
            "the object without any code",
            409,
            json!({"ok": false, "error": "busy", "preflight_facts": facts}).to_string(),
            "busy".to_owned(),
        ),
        (
            "an error that is no text",
            500,
            r#"{"error":5}"#.to_owned(),
            r#"{"error":5}"#.to_owned(),
        ),
        (
            "a body that is no JSON",
            502,
            "boom".to_owned(),
            r#"{"response":"boom"}"#.to_owned(),
        ),
    ] {
        let error = refused_with(code, &body);

        assert!(matches!(error, ProductError::Control { .. }), "{what}: {error:?}");
        assert_eq!(error.to_string(), text, "{what}");
        assert_eq!(error.job_result(), None, "{what}");
    }
}

#[test]
fn a_missing_member_keeps_the_daemons_words_and_its_own_kind() {
    let body = json!({
        "ok": false,
        "error": "the projector of aster is not there",
        "error_code": crate::protocol::error::MEMBER_MISSING,
    })
    .to_string();
    let error = refused_with(409, &body);

    assert!(
        matches!(&error, ProductError::ModelMemberMissing { message } if message == "the projector of aster is not there"),
        "{error:?}"
    );
}

#[test]
fn a_call_that_did_not_complete_is_not_a_refusal() {
    let error = control_error(ClientError::Transport(crate::http_lite::HttpError::Timeout));

    assert!(matches!(error, ProductError::ControlCall(_)), "{error:?}");
    assert_eq!(error.job_result(), None);
}

#[test]
fn the_refusal_is_read_from_the_body_alone() {
    // Not from the status line: the code is what makes it the preflight's, as for every client.
    assert!(PreflightRefusal::read(BLOCKED_GOLDEN).is_some());
    assert!(PreflightRefusal::read("").is_none());
    assert!(PreflightRefusal::read("[]").is_none());
}

fn failed_job(error: &ProductError) -> crate::product::JobSnapshot {
    let store = JobStore::default();
    let handle = store.create("start", PathBuf::from("job.log"));
    handle.running(crate::product::JobStage::Preflight, "Preparing operation");
    handle.fail(error);
    store.snapshots().remove(0)
}

#[test]
fn a_job_that_failed_on_the_block_carries_the_body_beside_the_words() {
    let job = failed_job(&refused_with(409, BLOCKED_GOLDEN));

    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.as_deref(), Some(golden_words().as_str()));
    assert_eq!(job.message, golden_words());
    assert_eq!(job.result, Some(golden()));
}

#[test]
fn a_job_that_failed_in_words_has_no_result() {
    for error in [
        refused_with(409, r#"{"ok":false,"error":"another model is loaded"}"#),
        ProductError::NoSupervisor,
    ] {
        let job = failed_job(&error);

        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error, Some(error.to_string()));
        assert_eq!(job.result, None, "{error}");
    }
}

#[test]
fn the_job_snapshot_reaches_the_window_in_the_shape_it_reads() {
    // What the window's store holds: the snapshot as JSON. `result` is the body, `error` the words.
    let job = failed_job(&refused_with(409, BLOCKED_GOLDEN));

    let wire = serde_json::to_value(&job).expect("a snapshot serializes");

    assert_eq!(wire["status"], "failed");
    assert_eq!(wire["error"], golden()["error"]);
    assert_eq!(wire["result"]["error_code"], "preflight_blocked");
    assert_eq!(
        wire["result"]["preflight_facts"],
        golden()["preflight_facts"]
    );
}

fn start(override_preflight: bool) -> ControlAction {
    ControlAction::StartModel {
        model: "m".into(),
        preset: "balanced".into(),
        port: None,
        override_preflight,
    }
}

#[test]
fn start_anyway_is_the_override_key_of_the_window_and_defaults_to_false() {
    // What the window sends today (`api/types.ts`), with and without the key.
    let anyway: ControlAction = serde_json::from_value(json!(
        {"action": "start_model", "model": "m", "preset": "balanced", "port": null, "override": true}
    ))
    .expect("the window's start anyway");
    let plain: ControlAction = serde_json::from_value(json!(
        {"action": "start_model", "model": "m", "preset": "balanced", "port": 8081}
    ))
    .expect("a start from before the key");

    assert!(matches!(
        anyway,
        ControlAction::StartModel {
            override_preflight: true,
            ..
        }
    ));
    assert!(matches!(
        plain,
        ControlAction::StartModel {
            override_preflight: false,
            port: Some(8081),
            ..
        }
    ));
}

#[test]
fn the_override_is_written_only_when_it_is_set() {
    assert_eq!(
        serde_json::to_value(start(false)).unwrap(),
        json!({"action": "start_model", "model": "m", "preset": "balanced", "port": null})
    );
    assert_eq!(
        serde_json::to_value(start(true)).unwrap(),
        json!({"action": "start_model", "model": "m", "preset": "balanced", "port": null, "override": true})
    );
}

#[test]
fn only_a_boolean_is_an_override() {
    for not_a_flag in [json!(null), json!("true"), json!(1)] {
        let parsed = serde_json::from_value::<ControlAction>(json!(
            {"action": "start_model", "model": "m", "preset": "balanced", "port": null, "override": not_a_flag}
        ));

        assert!(parsed.is_err(), "{not_a_flag}");
    }
}

#[test]
fn a_null_port_is_not_a_port_the_daemon_reads() {
    // Why the product writes the switch with `SwitchRequest` and not as `{"port": null}`: the
    // daemon refuses the null, so a start with no port must leave the key out.
    let error = SwitchRequest::parse(r#"{"model":"m","preset":"balanced","port":null}"#)
        .expect_err("a null port");

    assert_eq!(error.to_string(), "invalid switch port: null");
    assert!(SwitchRequest::parse(r#"{"model":"m","preset":"balanced"}"#).is_ok());
}
