//! `GET /gateway`: the local read that names where the public port stands, and how it guards
//! itself — address, port, auth mode, LAN exposure. **Never the token**: the read is the shape
//! an operator shows a peer, and the secret stays in the keyring and in memory. It also holds the
//! daemon-level test of the counts the public port makes of the requests it proxies, which
//! `GET /status` carries beside the backend kind's telemetry declaration (T-094).
//!
//! The plane's fixture keeps the pool's **claimed pair** for its public port: the number goes
//! into the config the daemon publishes a launch with, the backend child binds the port derived
//! from it, and the gateway binds the public one. The world bind of the DTO test takes a port
//! the kernel chose and bound (`testkit::Bound`), which the gateway serves as it stands.

use super::ControlPlane;
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::{Auth, GatewayPorts, GatewayToken, Limits};
use crate::protocol::to_value;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::testkit::{Bound, TempDir};
use crate::units::Port;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// A plane over a supervisor that has a gateway configured with `auth`, listening on a fresh
/// loopback port. The gateway, the plane and the snapshot are the daemon's own, not test
/// stand-ins: the read answers from what the real publish put there.
fn gateway_plane(auth: Arc<Auth>) -> (TempDir, Arc<Mutex<Supervisor>>, Arc<ControlPlane>, Port) {
    gateway_plane_running(auth, "#!/bin/sh\nexec sleep 120\n")
}

/// The same over a fake backend that runs `script`.
fn gateway_plane_running(
    auth: Arc<Auth>,
    script: &str,
) -> (TempDir, Arc<Mutex<Supervisor>>, Arc<ControlPlane>, Port) {
    let dir = TempDir::new("gateway-read");
    let mut config = crate::testkit::backend::config_with_fake_server(&dir, script);
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let gateway = gateway_for(&supervisor, auth);
    supervisor
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            dir.join("prefs.json"),
        )
        .expect("the fixture gateway configures");
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    (dir, supervisor, plane, public)
}

/// A gateway over `supervisor` with the auth policy `auth`, listening on nothing yet.
fn gateway_for(supervisor: &Arc<Mutex<Supervisor>>, auth: Arc<Auth>) -> Arc<GatewayPorts> {
    let admission = supervisor.lock_recover().sleep.admission();
    let events = supervisor.lock_recover().event_log();
    GatewayPorts::with_auth(supervisor, events, admission, Limits::DEFAULT, auth).unwrap()
}

/// The new read of the day figures (T-09L): `GET /gateway/usage` answers what the port counted —
/// the requests of every name it routed, of the day and since the start, and the routed switches
/// with the last one and the refusals of a rule. The plane, the supervisor and the gateway are the
/// daemon's own, and the counts come from the port's leaf, so the route is proven against the
/// document the gateway really keeps and not against a stand-in.
#[test]
fn the_usage_read_answers_what_the_port_counted_of_the_day() {
    let (_dir, supervisor, plane, _public) = gateway_plane(Auth::open());
    // The notes go in under the lifecycle lock, the way the supervisor reads the port's leaf:
    // the lock is outermost, the day leaf is a leaf taken for one statement.
    {
        let guard = supervisor.lock_recover();
        let gateway = guard
            .sleep
            .gateway()
            .expect("the fixture daemon has a gateway");
        gateway.note_request_for_test("worker");
        gateway.note_request_for_test("worker");
        gateway.note_request_for_test("orchestrator");
        gateway.note_switch_for_test("aster-7b", "borealis-35b", "orchestrator");
        gateway.note_refusal_for_test();
    }

    plane.publish(&supervisor);
    let (status, body) = plane.read("/gateway/usage").expect("the route exists");

    assert_eq!(status, 200, "{body}");
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["requests"]["worker"], json!(2), "{body}");
    assert_eq!(doc["requests"]["orchestrator"], json!(1), "{body}");
    assert_eq!(
        doc["requests_total"]["worker"],
        json!(2),
        "the totals ride beside the day: {body}"
    );
    assert_eq!(doc["switches"]["today"], json!(1), "{body}");
    assert_eq!(doc["switches"]["refused"], json!(1), "{body}");
    assert_eq!(doc["switches"]["last"]["from"], json!("aster-7b"), "{body}");
    assert_eq!(
        doc["switches"]["last"]["to"],
        json!("borealis-35b"),
        "{body}"
    );
    assert_eq!(
        doc["switches"]["last"]["role"],
        json!("orchestrator"),
        "the role that caused the switch is named: {body}"
    );
    assert!(
        doc["switches"]["last"]["at_ms"].is_number(),
        "the switch has a moment: {body}"
    );
    assert!(
        !body.contains("token"),
        "the read speaks of the port and never of its secret: {body}"
    );
}

/// A daemon whose port counted nothing answers the empty day: every count zero, no name in the
/// map and no last switch. A window reads that as "today has asked nothing of this port", and the
/// Roles screen draws the dash, not a zero it invented.
#[test]
fn the_usage_read_of_a_port_that_counted_nothing_is_the_empty_document() {
    let (_dir, _supervisor, plane, _public) = gateway_plane(Auth::open());

    let (status, body) = plane.read("/gateway/usage").expect("the route exists");

    assert_eq!(status, 200, "{body}");
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["requests"], json!({}), "{body}");
    assert_eq!(doc["requests_total"], json!({}), "{body}");
    assert_eq!(doc["switches"]["today"], json!(0), "{body}");
    assert_eq!(doc["switches"]["since_start"], json!(0), "{body}");
    assert_eq!(doc["switches"]["refused"], json!(0), "{body}");
    assert_eq!(doc["switches"]["last"], json!(null), "{body}");
}

/// The read of a daemon that has no public port at all: the supervisor publishes the idle
/// document, and the route answers it. A window over such a daemon has no counts to show, and the
/// page says what it cannot tell.
#[test]
fn a_daemon_without_a_gateway_answers_the_idle_document() {
    let dir = TempDir::new("usage-no-gateway");
    let config =
        crate::testkit::backend::config_with_fake_server(&dir, "#!/bin/sh\nexec sleep 120\n");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (plane, _receiver) = ControlPlane::new(
        &supervisor,
        None,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    plane.publish(&supervisor);

    let (status, body) = plane.read("/gateway/usage").expect("the route exists");

    assert_eq!(status, 200, "{body}");
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["requests"], json!({}), "{body}");
    assert_eq!(doc["switches"]["today"], json!(0), "{body}");
    assert_eq!(doc["switches"]["last"], json!(null), "{body}");
}

/// The named test: the read carries the address, the port and the auth mode of the gateway,
/// says the bind is not on the world, and carries no token.
#[test]
fn the_gateway_read_names_the_address_and_the_auth_mode() {
    const TOKEN: &str = "synthetic-gateway-read-token";
    let (_dir, _supervisor, plane, public) =
        gateway_plane(Auth::token(GatewayToken::new(TOKEN.into()), vec![]));

    let (status, body) = plane.read("/gateway").expect("the route exists");

    assert_eq!(status, 200);
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["listening"], json!(true));
    assert_eq!(doc["address"], json!("127.0.0.1"));
    assert_eq!(doc["port"], json!(public.get()));
    assert_eq!(doc["auth"], json!("token"));
    assert_eq!(doc["lan_exposed"], json!(false));
    assert!(
        !body.contains(TOKEN),
        "the read names the mode, never the token: {body}"
    );
    assert_eq!(
        doc.as_object().expect("an object").keys().len(),
        5,
        "the document is exactly the five stated keys: {doc}"
    );
}

/// `gateway_auth = off` on a loopback bind: the read says `off`, and `lan_exposed` stays false.
#[test]
fn the_gateway_read_says_off_for_a_loopback_bind_without_a_token() {
    let (_dir, _supervisor, plane, _public) = gateway_plane(Auth::open());

    let (_status, body) = plane.read("/gateway").expect("the route exists");

    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["auth"], json!("off"));
    assert_eq!(doc["lan_exposed"], json!(false));
}

/// The DTO of a gateway that listens nowhere says so, and a gateway bound to the world says
/// that — the exposure fact, not the token, is what the read carries.
#[test]
fn the_dto_names_the_exposure_and_the_gateway_that_listens_nowhere_says_so() {
    let dir = TempDir::new("gateway-dto");
    let mut config =
        crate::testkit::backend::config_with_fake_server(&dir, "#!/bin/sh\nexec sleep 120\n");
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    const TOKEN: &str = "synthetic-gateway-dto-token";
    let gateway = gateway_for(
        &supervisor,
        Auth::token(GatewayToken::new(TOKEN.into()), vec![]),
    );

    let idle = to_value(&gateway.dto(None));
    assert_eq!(idle["listening"], json!(false));
    assert_eq!(idle["address"], json!(""));
    assert_eq!(idle["auth"], json!("token"));
    assert_eq!(idle["lan_exposed"], json!(false));
    for key in ["token", "secret", "bearer"] {
        assert!(
            idle.get(key).is_none(),
            "the DTO has no key `{key}`: {idle}"
        );
    }

    // D-003 with a token: the world bind stands, and the read says the port is exposed. The
    // public port is one the kernel chose and bound on `0.0.0.0`, handed over standing.
    let standing = Bound::on("0.0.0.0");
    let public = standing.port();
    let bound = gateway.serve_on(standing.into_listener(), "0.0.0.0", public);
    assert!(bound.is_ok(), "a token publishes the world bind: {bound:?}");
    let doc = to_value(&gateway.dto(None));
    assert_eq!(doc["listening"], json!(true));
    assert_eq!(doc["address"], json!("0.0.0.0"));
    assert_eq!(doc["port"], json!(public.get()));
    assert_eq!(doc["lan_exposed"], json!(true));
    assert!(!doc.to_string().contains(TOKEN), "{doc}");
}

/// A fake llama.cpp that reports ready and then idles.
const READY_SERVER: &str = "#!/usr/bin/env bash\necho 'main: starting the main loop...' >&2\n\
    echo 'srv  update_slots: all slots are idle' >&2\nexec sleep 60\n";

/// `GET /status` of a daemon whose model is up: the backend kind's declaration (its source), and
/// the public port's counts of the requests it proxied to the model, which start at zero, move to
/// started and in flight while the backend holds the answer, and end finished. The numbers are
/// the real ones: the request goes through the daemon's own gateway to a backend on its private
/// port.
#[test]
fn the_status_counts_the_requests_the_public_port_proxied_to_the_loaded_model() {
    use std::io::{Read, Write};
    let (_dir, supervisor, plane, public) = gateway_plane_running(Auth::open(), READY_SERVER);
    let request_telemetry = || {
        plane.publish(&supervisor);
        let (_code, body) = plane.read("/status").expect("the route exists");
        let status: Value = serde_json::from_str(&body).expect("the daemon answers JSON");
        status["request_telemetry"].clone()
    };
    supervisor.lock_recover().start_fallback().unwrap();
    let before = crate::testkit::wait_for_describing(
        "the model to be ready",
        crate::testkit::PATIENCE,
        || {
            let seen = request_telemetry();
            (seen["model"].is_string())
                .then_some(seen.clone())
                .ok_or(seen.to_string())
        },
    );
    assert_eq!(before["source"], json!("llama-cpp-metrics"));
    assert_eq!(before["gap"], Value::Null);
    assert_eq!(before["gateway"]["started"], json!(0), "{before}");

    let backend = std::net::TcpListener::bind((
        std::net::Ipv4Addr::LOCALHOST,
        crate::inference_gateway::private_port(public)
            .unwrap()
            .get(),
    ))
    .unwrap();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = backend.accept().unwrap();
        let _ = crate::testkit::read_head_and_body(&mut std::io::BufReader::new(&mut stream));
        released.recv_timeout(crate::testkit::PATIENCE).unwrap();
        let body = r#"{"usage":{"prompt_tokens":3,"completion_tokens":4}}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let client = std::thread::spawn(move || {
        let mut client = std::net::TcpStream::connect(("127.0.0.1", public.get())).unwrap();
        client
            .set_read_timeout(Some(crate::testkit::PATIENCE))
            .unwrap();
        let body = r#"{"prompt":"hi"}"#;
        write!(
            client,
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        answer
    });

    let busy = crate::testkit::wait_for_describing(
        "the request to be in flight",
        crate::testkit::PATIENCE,
        || {
            let seen = request_telemetry();
            (seen["gateway"]["in_flight"] == json!(1))
                .then_some(seen.clone())
                .ok_or(seen.to_string())
        },
    );
    assert_eq!(busy["gateway"]["started"], json!(1), "{busy}");
    assert_eq!(busy["gateway"]["started_1m"], json!(1), "{busy}");
    assert_eq!(busy["gateway"]["finished"], json!(0), "{busy}");
    release.send(()).unwrap();
    assert!(client.join().unwrap().starts_with("HTTP/1.1 200"));
    server.join().unwrap();

    let done = crate::testkit::wait_for_describing(
        "the request to finish",
        crate::testkit::PATIENCE,
        || {
            let seen = request_telemetry();
            (seen["gateway"]["finished"] == json!(1))
                .then_some(seen.clone())
                .ok_or(seen.to_string())
        },
    );
    assert_eq!(done["gateway"]["in_flight"], json!(0), "{done}");
    assert_eq!(done["gateway"]["failed"], json!(0), "{done}");
    assert_eq!(done["gateway"]["prompt_tokens"], json!(3), "{done}");
    assert_eq!(done["gateway"]["completion_tokens"], json!(4), "{done}");
    assert_eq!(done["gateway"]["usage_answers"], json!(1), "{done}");
}
