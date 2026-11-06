//! `ControlAction::SetTariff` and `ClearTariff` against a fake daemon on a Unix socket: the body
//! the route is sent, the words of a refusal, and the refusals that send nothing.
use super::*;
use crate::platform::ipc::UnixListener;
use crate::product::{ControlAction, TariffApplies, TariffEdit};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::json;
use std::io::{Read, Write};
use std::thread::JoinHandle;

fn reply(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A daemon that answers one request and hands the request back.
fn daemon_answering(tmp: &TempDir, answer: Vec<u8>) -> (ProductService, JoinHandle<String>) {
    let socket = tmp.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        stream.write_all(&answer).unwrap();
        String::from_utf8(request).unwrap()
    });
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    (
        ProductService::open(paths, "unused-control-binary".into()).unwrap(),
        server,
    )
}

fn run(
    service: &ProductService,
    action: ControlAction,
) -> Result<(serde_json::Value, String), ProductError> {
    service.control_action(
        action,
        &service
            .inner
            .jobs
            .create("test", service.inner.paths.logs.join("jobs/t.log")),
    )
}

fn edit(per_kwh: f64) -> TariffEdit {
    TariffEdit {
        per_kwh,
        currency: "eur".to_owned(),
        applies: TariffApplies::WholeHistory,
        if_absent: true,
    }
}

#[test]
fn a_price_is_posted_to_the_daemons_tariff_route_in_the_bodys_own_words() {
    let tmp = TempDir::new("product-tariff-set");
    let answer = reply("200 OK", r#"{"currency":"EUR","steps":[],"applied":true}"#);
    let (service, server) = daemon_answering(&tmp, answer);

    let (result, message) = run(&service, ControlAction::SetTariff(edit(0.32))).unwrap();

    let seen = server.join().unwrap();
    assert!(
        seen.starts_with("POST /energy/tariff HTTP/1.1\r\n"),
        "{seen}"
    );
    let sent: serde_json::Value =
        serde_json::from_str(seen.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        sent,
        serde_json::json!({
            "per_kwh": 0.32, "currency": "EUR", "applies": "whole_history", "if_absent": true
        })
    );
    assert_eq!(result["applied"], true);
    assert_eq!(message, "Electricity price saved");
}

#[test]
fn clearing_posts_the_clear_body() {
    let tmp = TempDir::new("product-tariff-clear");
    let (service, server) = daemon_answering(&tmp, reply("200 OK", r#"{"applied":true}"#));

    let (_, message) = run(&service, ControlAction::ClearTariff).unwrap();

    let seen = server.join().unwrap();
    assert!(seen.ends_with(r#"{"clear":true}"#), "{seen}");
    assert_eq!(message, "Electricity prices removed");
}

#[test]
fn a_price_the_daemon_would_refuse_is_refused_before_anything_is_sent() {
    let tmp = TempDir::new("product-tariff-refused");
    // no listener: a request that went out would fail with another error
    let service = ProductService::open(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
    )
    .unwrap();

    let error = run(&service, ControlAction::SetTariff(edit(-1.0))).unwrap_err();

    assert!(matches!(error, ProductError::Tariff(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        "the price of a kilowatt hour cannot be negative"
    );
}

#[test]
fn a_refusal_of_the_daemon_is_the_jobs_error_in_the_daemons_words() {
    let tmp = TempDir::new("product-tariff-409");
    let body = r#"{"ok":false,"error":"a new currency applies to the whole history","code":"currency_needs_whole_history"}"#;
    let (service, server) = daemon_answering(&tmp, reply("409 Conflict", body));
    let mut from_now = edit(0.3);
    from_now.applies = TariffApplies::FromNow;
    from_now.currency = "CHF".to_owned();

    let error = run(&service, ControlAction::SetTariff(from_now)).unwrap_err();

    server.join().unwrap();
    assert!(
        error
            .to_string()
            .contains("a new currency applies to the whole history"),
        "{error}"
    );
}

#[test]
fn a_daemon_the_window_may_only_read_is_not_told_a_price_nor_to_forget_them() {
    let tmp = TempDir::new("product-tariff-readonly");
    // Nothing listens: a request that went out would fail on the connect, not on the permission.
    let service = ProductService::open(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
    )
    .unwrap();
    // A daemon that answered a status and is not ours, attached read-only.
    service.inner.snapshot.lock_recover().status = Some(json!({}));
    service.update_ownership(SupervisorLink::Attached {
        lifecycle_allowed: false,
    });

    for action in [
        ControlAction::SetTariff(edit(0.32)),
        ControlAction::ClearTariff,
    ] {
        let refused = run(&service, action).unwrap_err();
        assert!(
            matches!(refused, ProductError::ExternallyOwned),
            "{refused:?}"
        );
    }
}

#[test]
fn a_price_does_not_wait_for_the_operations_lock_a_model_start_holds() {
    let tmp = TempDir::new("product-tariff-lock");
    let (service, server) = daemon_answering(&tmp, reply("200 OK", r#"{"applied":true}"#));
    let held = service.lock_operations();
    let (done, finished) = std::sync::mpsc::channel();
    let asking = service.clone();
    let asker = std::thread::spawn(move || {
        // best effort: the receiver is gone only when the test has already failed
        let _ = done.send(run(&asking, ControlAction::SetTariff(edit(0.32))));
    });

    // a request that waited for the lock would not answer until the lock is let go
    let answer = finished.recv_timeout(crate::testkit::PATIENCE);

    drop(held);
    asker.join().unwrap();
    server.join().unwrap();
    let (_, message) = answer
        .expect("the price answered while the lock was held")
        .unwrap();
    assert_eq!(message, "Electricity price saved");
}
