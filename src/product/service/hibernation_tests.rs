//! `ControlAction::SetHibernation` against a fake daemon on a Unix socket: the policy it reads, the
//! policy it sends back, and the refusals that send nothing.
use super::*;
use crate::hibernation_policy::{GIB_BYTES, HibernationPolicy};
use crate::platform::ipc::UnixListener;
use crate::product::{ControlAction, HibernationEdit, ProductAction};
use crate::testkit::TempDir;
use serde_json::json;
use std::io::{Read, Write};
use std::thread::JoinHandle;

fn reply(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A daemon that answers `answers.len()` requests in turn and hands back the requests it saw.
fn daemon_answering(
    tmp: &TempDir,
    answers: Vec<Vec<u8>>,
) -> (ProductService, JoinHandle<Vec<String>>) {
    let socket = tmp.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            stream.write_all(&answer).unwrap();
            seen.push(String::from_utf8(request).unwrap());
        }
        seen
    });
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    (
        ProductService::open(paths, "unused-control-binary".into()).unwrap(),
        server,
    )
}

fn running_policy() -> serde_json::Value {
    json!({
        "policy": {
            "enabled": true, "idle_minutes": 15, "max_contexts": 8,
            "max_cache_bytes": 40 * GIB_BYTES, "unsupported_backend": "keep_loaded"
        }
    })
}

fn set(
    service: &ProductService,
    edit: HibernationEdit,
) -> Result<(serde_json::Value, String), ProductError> {
    service.control_action(
        ControlAction::SetHibernation(edit),
        &service
            .inner
            .jobs
            .create("test", service.inner.paths.logs.join("jobs/t.log")),
    )
}

#[test]
fn an_edit_changes_its_fields_and_sends_the_rest_as_the_daemon_runs_it() {
    let tmp = TempDir::new("product-hibernation");
    let (service, server) = daemon_answering(
        &tmp,
        vec![
            reply(&running_policy().to_string()),
            reply(r#"{"ok":true}"#),
        ],
    );

    let (result, message) = set(
        &service,
        HibernationEdit {
            idle_minutes: Some(30),
            ..HibernationEdit::default()
        },
    )
    .unwrap();

    let seen = server.join().unwrap();
    assert!(
        seen[0].starts_with("GET /hibernation HTTP/1.1\r\n"),
        "{}",
        seen[0]
    );
    assert!(
        seen[1].starts_with("POST /hibernation HTTP/1.1\r\n"),
        "{}",
        seen[1]
    );
    let sent: HibernationPolicy =
        serde_json::from_str(seen[1].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        (
            sent.enabled,
            sent.idle_minutes,
            sent.max_contexts,
            sent.max_cache_bytes
        ),
        (true, 30, 8, 40 * GIB_BYTES)
    );
    assert_eq!(
        serde_json::to_value(&sent).unwrap()["unsupported_backend"],
        "keep_loaded",
        "a word the edit does not carry is the daemon's"
    );
    assert_eq!(result["policy"]["idle_minutes"], 30);
    assert_eq!(message, "Hibernation policy saved");
}

#[test]
fn a_policy_the_daemon_would_refuse_is_refused_before_anything_is_written() {
    let tmp = TempDir::new("product-hibernation-refused");
    let (service, server) = daemon_answering(&tmp, vec![reply(&running_policy().to_string())]);

    let error = set(
        &service,
        HibernationEdit {
            max_contexts: Some(0),
            ..HibernationEdit::default()
        },
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Saved conversations must be at least one"
    );
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1, "only the read went out: {seen:?}");
}

#[test]
fn an_edit_that_names_nothing_sends_nothing() {
    let tmp = TempDir::new("product-hibernation-empty");
    let service = ProductService::open(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
    )
    .unwrap();

    let error = set(&service, HibernationEdit::default()).unwrap_err();

    assert_eq!(
        error.to_string(),
        "the edit names no field of the hibernation policy"
    );
}

#[test]
fn a_policy_this_build_cannot_edit_is_not_overwritten() {
    let tmp = TempDir::new("product-hibernation-newer");
    let (service, server) = daemon_answering(
        &tmp,
        vec![reply(
            r#"{"policy":{"enabled":true,"a_key_of_a_newer_daemon":1}}"#,
        )],
    );

    let error = set(
        &service,
        HibernationEdit {
            enabled: Some(false),
            ..HibernationEdit::default()
        },
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the daemon reports a hibernation policy this build cannot edit"
    );
    assert_eq!(server.join().unwrap().len(), 1);
}

#[test]
fn the_service_does_not_restart_the_shells_daemon() {
    let tmp = TempDir::new("product-restart");
    let service = ProductService::open(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
    )
    .unwrap();
    let job = service
        .inner
        .jobs
        .create("test", service.inner.paths.logs.join("jobs/t.log"));

    let error = service
        .run_action(
            ProductAction::Control {
                command: ControlAction::RestartDaemon,
            },
            &job,
        )
        .unwrap_err();

    assert!(
        matches!(error, ProductError::RestartNeedsShell),
        "{error:?}"
    );
}
