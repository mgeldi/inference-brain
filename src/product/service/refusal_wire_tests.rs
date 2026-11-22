//! T-09P end to end against a fake supervisor on a Unix socket: a start the daemon's memory
//! preflight refuses ends as a failed job whose `result` is the daemon's `409` body, a start of
//! another refusal keeps today's shape, and "Start anyway" reaches `POST /switch` as the daemon's
//! own request type reads it (`SwitchRequest`), with the `override` key and nothing else changed.
use super::*;
use crate::http_lite::fake_daemon_tests::serve_reply;
use crate::product::{ControlAction, JobSnapshot, JobStatus};
use crate::protocol::requests::SwitchRequest;
use crate::testkit::{PATIENCE, TempDir, wait_for};
use serde_json::{Value, json};
use std::thread::JoinHandle;

const BLOCKED_GOLDEN: &str =
    include_str!("../../../tests/fixtures/protocol/switch-preflight-blocked.json");

fn reply(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A service whose supervisor answers its first request with `response`.
fn supervisor_replying(tmp: &TempDir, response: &[u8]) -> (ProductService, JoinHandle<Vec<u8>>) {
    let (socket, server) = serve_reply(tmp, response);
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    let service = ProductService::open(paths, "unused-control-binary".into()).unwrap();
    (service, server)
}

fn start(override_preflight: bool) -> ProductAction {
    ProductAction::Control {
        command: ControlAction::StartModel {
            model: "example-gguf".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight,
        },
    }
}

/// The one job the service has, once it has ended.
fn ended_job(service: &ProductService) -> JobSnapshot {
    wait_for("the start job to end", PATIENCE, || {
        service
            .snapshot()
            .jobs
            .into_iter()
            .find(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running))
    })
}

/// The body of the request the fake supervisor saw, after the head.
fn body_of(server: JoinHandle<Vec<u8>>) -> (String, String) {
    let request = String::from_utf8(server.join().unwrap()).unwrap();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    (head.to_owned(), body.to_owned())
}

#[test]
fn editor_restart_override_keeps_the_key_and_returns_a_successful_skip() {
    let tmp = TempDir::new("product-restart-if-current");
    let skip = json!({"ok": true, "restarted": false});
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", &skip.to_string()));
    let command = json!({"action":"restart_if_current","model":"edited","override":true});
    let action = serde_json::from_value(json!({"action":"control","command":command})).unwrap();
    service.dispatch(action).unwrap();
    let job = ended_job(&service);
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(job.result, Some(skip));
    let (head, body) = body_of(server);
    assert!(
        head.starts_with("POST /restart-if-current HTTP/1.1\r\n"),
        "{head}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"model":"edited","override":true})
    );
}

#[test]
fn a_start_the_preflight_refuses_ends_as_a_failed_job_with_the_409_as_its_result() {
    let tmp = TempDir::new("product-preflight-blocked");
    let (service, server) = supervisor_replying(&tmp, &reply("409 Conflict", BLOCKED_GOLDEN));

    service.dispatch(start(false)).unwrap();
    let job = ended_job(&service);

    let golden: Value = serde_json::from_str(BLOCKED_GOLDEN).unwrap();
    assert_eq!(job.status, JobStatus::Failed);
    // The sentence is where it has always been, and the figures are new beside it.
    assert_eq!(job.error.as_deref(), golden["error"].as_str());
    assert_eq!(job.message, golden["error"].as_str().unwrap());
    assert_eq!(job.result, Some(golden));
    assert_eq!(service.snapshot().last_error, job.error);
    // And it was a switch with no override: the daemon refused the request as asked.
    let (head, body) = body_of(server);
    assert!(head.starts_with("POST /switch HTTP/1.1\r\n"), "{head}");
    assert!(
        !SwitchRequest::parse(&body).unwrap().override_preflight,
        "{body}"
    );
}

#[test]
fn a_start_refused_for_another_reason_keeps_the_old_shape() {
    let tmp = TempDir::new("product-preflight-other");
    let body = r#"{"ok":false,"error":"another model is loaded","error_code":"not_current"}"#;
    let (service, _server) = supervisor_replying(&tmp, &reply("409 Conflict", body));

    service.dispatch(start(false)).unwrap();
    let job = ended_job(&service);

    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.as_deref(), Some("another model is loaded"));
    assert_eq!(job.result, None);
}

#[test]
fn start_anyway_reaches_the_switch_with_the_override() {
    let tmp = TempDir::new("product-preflight-override");
    let went_ahead = json!({
        "ok": true,
        "requested_model": "example-gguf",
        "active_model": "example-gguf",
        "fallback_cause": null,
        "preflight": "model example-gguf cannot fit: ...; the request overrode it",
    })
    .to_string();
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", &went_ahead));

    service.dispatch(start(true)).unwrap();
    let job = ended_job(&service);

    assert_eq!(job.status, JobStatus::Succeeded);
    let result = job.result.expect("the daemon's reply");
    assert_eq!(result["active_model"], "example-gguf");
    assert!(
        result["preflight"]
            .as_str()
            .unwrap()
            .ends_with("the request overrode it")
    );
    // The body is the daemon's request: it parses as one, and says to override.
    let (head, body) = body_of(server);
    assert!(head.starts_with("POST /switch HTTP/1.1\r\n"), "{head}");
    let request = SwitchRequest::parse(&body).expect("a body the daemon can read");
    assert!(request.override_preflight, "{body}");
    assert_eq!(
        (
            request.model.as_str(),
            request.preset.as_str(),
            request.port
        ),
        ("example-gguf", "balanced", None)
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"model": "example-gguf", "preset": "balanced", "override": true})
    );
}

#[test]
fn a_plain_start_sends_no_override_key_and_no_null_port() {
    let tmp = TempDir::new("product-preflight-plain");
    let (service, server) = supervisor_replying(&tmp, &reply("200 OK", r#"{"ok":true}"#));

    service.dispatch(start(false)).unwrap();
    ended_job(&service);

    // `"port": null` is not a port the daemon reads (`SwitchRequest::parse` refuses it), so the
    // key is left out, as every other client of the route leaves it out.
    let (_, body) = body_of(server);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"model": "example-gguf", "preset": "balanced"})
    );
    assert!(!SwitchRequest::parse(&body).unwrap().override_preflight);
}
