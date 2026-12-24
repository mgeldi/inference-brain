//! The gateway's counters, end to end over a real listener: what a proxied request, a
//! routed answer, a stream, a connect that failed, a cut answer and a refusal leave in the counts.
//! The subject is a process and a socket, so this module is gated to Unix; the counts, the windows
//! and the usage reader as plain logic are in `counters_unit_tests`.
//!
//! The exit paths are pinned one by one: a request the port refused **after** it admitted it
//! is failed exactly once, a client that walks away while queued is failed, a client that walks
//! away mid-stream is finished at the backend's end, an answer that names another model is
//! failed, and a request the port refused **before** admitting it — at the head (401) or for its
//! declared body (413) — is not counted at all.
use super::auth::{Auth, GatewayToken};
use super::core_tests::{
    FakeHost, backend_says_ok, host_fixture, host_fixture_holding, host_fixture_with,
    post_completion, state_holding,
};
use super::failure_tests::{
    get, post_with_length, read_until_closed, read_until_seen, scripted_backend,
};
use super::limits::Limits;
use super::routing_tests::{CREATED, alpha_row, json_answer, post, routing_fixture};
use super::*;
use crate::hibernation::RestoreMode;
use crate::protocol::request_telemetry::GatewayRequestsDto;
use crate::protocol::routing::RoutingView;
use crate::testkit::{Bound, PATIENCE, wait_until};
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};

/// The counts of the gate's model as the gateway reports them now.
fn gateway_counts(gateway: &Arc<GatewayPorts>) -> GatewayRequestsDto {
    gateway.request_counts("fixture")
}

/// The counts of one model, as the gateway reports them now.
fn counts_of(gateway: &Arc<GatewayPorts>, model: &str) -> GatewayRequestsDto {
    gateway.request_counts(model)
}

#[test]
fn a_proxied_request_is_counted_started_and_finished_with_no_usage() {
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let backend = backend_says_ok(private);

    let response = post_completion(public, "", r#"{"prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    wait_until("the request to be counted finished", PATIENCE, || {
        gateway_counts(&gateway).finished == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!(
        (seen.started, seen.finished, seen.failed, seen.in_flight),
        (1, 1, 0, 0)
    );
    assert_eq!(seen.started_1m, 1);
    assert_eq!(seen.usage_answers, 0, "the answer `ok` carries no usage");
}

#[test]
fn a_routed_non_stream_answer_gives_its_tokens_to_the_count() {
    let (_host, _admission, public, private, gateway) = routing_fixture();
    let answer = r#"{"id":"c1","object":"chat.completion","model":"served-alpha","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":34,"total_tokens":46}}"#;
    let (_arrived, backend) = super::routing_tests::answering(private, &json_answer(answer));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    wait_until("the answer to be counted", PATIENCE, || {
        counts_of(&gateway, "fixture").finished == 1
    });
    let seen = counts_of(&gateway, "fixture");
    assert_eq!(
        (
            seen.usage_answers,
            seen.prompt_tokens,
            seen.completion_tokens
        ),
        (1, 12, 34)
    );
}

/// The one branch that counts an answer by **not** calling `count_answer`: an answer that names a
/// model other than the routed one is a 502 to the client, the meter is dropped unfinished, and
/// the request is failed. Moving `count_answer` above the identity check would make this a
/// finished request, and this test is what catches that.
#[test]
fn an_answer_that_names_another_model_is_a_failed_request() {
    let (_host, _admission, public, private, gateway) = routing_fixture();
    let answer = r#"{"id":"chatcmpl-1","object":"chat.completion","model":"served-somewhere-else","choices":[]}"#;
    let backend = scripted_backend(private, move |mut stream| {
        let (_head, _body) = super::core_tests::read_request(&mut stream);
        stream
            .write_all(json_answer(answer).as_bytes())
            .expect("the backend writes its answer");
        stream.flush().unwrap();
    });

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 502"), "{response}");
    assert_eq!(
        super::failure_tests::body_of(&response)["error"]["code"],
        "identity_mismatch",
        "{response}"
    );
    backend.join().unwrap();
    wait_until("the mismatch to be counted failed", PATIENCE, || {
        gateway_counts(&gateway).failed == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!(
        (seen.started, seen.finished, seen.in_flight),
        (1, 0, 0),
        "the 502 of a mismatched answer is one failed request, and the client got it"
    );
}

#[test]
fn a_streamed_answer_is_in_flight_until_the_backend_ends_it_and_then_gives_its_final_usage() {
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (started, started_rx) = std::sync::mpsc::channel::<()>();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        let first = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}],\"usage\":null}\n\n";
        let last = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":6}}\n\ndata: [DONE]\n\n";
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        stream.write_all(first.as_bytes()).unwrap();
        stream.flush().unwrap();
        started.send(()).unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream.write_all(last.as_bytes()).unwrap();
    });
    let client =
        std::thread::spawn(move || post_completion(public, "", r#"{"prompt":"hi","stream":true}"#));

    started_rx.recv_timeout(PATIENCE).unwrap();
    wait_until("the request to be in flight", PATIENCE, || {
        gateway_counts(&gateway).in_flight == 1
    });
    assert_eq!(gateway_counts(&gateway).finished, 0);
    release.send(()).unwrap();

    let response = client.join().unwrap();
    assert!(response.contains("[DONE]"), "{response}");
    backend.join().unwrap();
    wait_until("the stream to be counted finished", PATIENCE, || {
        gateway_counts(&gateway).finished == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!((seen.in_flight, seen.failed), (0, 0));
    assert_eq!(
        (
            seen.prompt_tokens,
            seen.completion_tokens,
            seen.usage_answers
        ),
        (5, 6, 1)
    );
}

/// A client may close on the last chunk it needs, a moment before the backend's end. The backend
/// has a short grace for that end, and the answer is **finished**, with its tokens.
#[test]
fn a_client_that_hangs_up_just_before_the_backends_end_is_finished() {
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let (answer_on_its_way, answering) = std::sync::mpsc::channel::<()>();
    let (gone_tx, gone_rx) = std::sync::mpsc::channel::<()>();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"a\"}}],\"usage\":null}\n\n",
            )
            .unwrap();
        stream.flush().unwrap();
        answer_on_its_way.send(()).unwrap();
        // The client is gone; the answer ends at once, inside the grace.
        gone_rx.recv_timeout(PATIENCE).unwrap();
        stream
            .write_all(b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4}}\n\ndata: [DONE]\n\n")
            .unwrap();
    });
    let body = r#"{"prompt":"hi","stream":true}"#;
    let client = std::thread::spawn(move || {
        let mut stream = super::failure_tests::connect(public);
        write!(
            stream,
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut received = Vec::new();
        read_until_seen(&mut stream, &mut received, b"data: ");
        drop(stream);
        // best effort: the test that watches the counts needs no report of the client's end
        let _ = gone_tx.send(());
        received
    });

    answering.recv_timeout(PATIENCE).unwrap();
    let answer = client.join().unwrap();
    backend.join().unwrap();
    assert!(
        String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"),
        "{answer:?}"
    );
    wait_until(
        "the stream the client left to be counted finished",
        PATIENCE,
        || gateway_counts(&gateway).finished == 1,
    );
    let seen = gateway_counts(&gateway);
    assert_eq!(
        (seen.started, seen.failed, seen.in_flight),
        (1, 0, 0),
        "the backend's answer reached its end, so the request is finished and not failed"
    );
}

/// A client that closes its connection cancels its request, also before the backend answered at
/// all: the backend's connection is closed, and the request is failed once.
#[test]
fn a_client_that_hangs_up_before_the_answer_closes_the_backend() {
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let (arrived, arriving) = std::sync::mpsc::channel::<()>();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        arrived.send(()).unwrap();
        // No answer: the model is still reading the prompt when the client leaves.
        std::io::Read::read(&mut stream, &mut [0_u8; 1])
    });
    let client = post_with_length(public, 2, b"{}");
    arriving.recv_timeout(PATIENCE).unwrap();
    drop(client);

    let read = backend.join().unwrap();
    assert!(
        matches!(&read, Ok(0))
            || matches!(&read, Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset),
        "the backend sees its connection closed: {read:?}"
    );
    wait_until("the cancelled request to be counted", PATIENCE, || {
        gateway_counts(&gateway).failed == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!((seen.started, seen.finished, seen.in_flight), (1, 0, 0));
}

/// A client that walks away while its request stands in the gate's queue: the request never gets
/// an answer, its future ends with the connection, and it settles failed and leaves the in-flight
/// count.
#[test]
fn a_client_that_hangs_up_while_queued_is_a_failed_request() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    // The model serves one request at a time: the second stands behind the first.
    let mut target = admission.target().expect("the fixture's gate has a target");
    target.restore_mode = RestoreMode::NativeCache;
    admission.retarget(target);
    let (first_seen, seen) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        first_seen.send(()).unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });

    let mut running = post_with_length(public, 2, b"{}");
    seen.recv_timeout(PATIENCE).unwrap();
    // The queued one: sent, received by the port, and its client gone before its turn came.
    let queued = post_with_length(public, 2, b"{}");
    wait_until("the second request to be queued", PATIENCE, || {
        admission.snapshot()["queued_requests"] == 1
    });
    drop(queued);

    release.send(()).unwrap();
    let mut answer = Vec::new();
    read_until_closed(&mut running, &mut answer);
    backend.join().unwrap();
    assert!(
        String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"),
        "{answer:?}"
    );
    wait_until(
        "the queued client that went away to be counted failed",
        PATIENCE,
        || gateway_counts(&gateway).failed == 1,
    );
    let seen = gateway_counts(&gateway);
    assert_eq!(
        (seen.started, seen.finished, seen.in_flight),
        (2, 1, 0),
        "the queued request is failed once, and the one that ran is finished"
    );
}

/// The slot ledger's line is downstream of the gate's admission: a request that got past the gate
/// and is turned away for a full line is refused **after** admission, so it counts, as failed,
/// exactly once.
#[test]
fn a_refusal_after_admission_is_a_failed_request_exactly_once() {
    let limits = Limits {
        slot_queue: 0,
        ..Limits::DEFAULT
    };
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(limits, "alpha", None);
    let epoch = admission.epoch();
    gateway.publish_routing_view(Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_row(true)],
    }));
    let (first_seen, seen) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        // A stream of no declared length: its slot stands until this connection ends.
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n")
            .unwrap();
        stream.flush().unwrap();
        first_seen.send(()).unwrap();
        released.recv_timeout(PATIENCE).unwrap();
    });

    let body = r#"{"model":"quick","prompt":"first","stream":true}"#;
    let running = std::thread::spawn(move || post(public, "/v1/chat/completions", body));
    seen.recv_timeout(PATIENCE).unwrap();
    // The line has no place: this one is refused at once, after the gate admitted it.
    let answer = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","prompt":"over","stream":true}"#,
    );
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        super::failure_tests::body_of(&answer)["error"]["code"],
        "slots_full",
        "{answer}"
    );
    let seen = counts_of(&gateway, "alpha");
    assert_eq!(
        (seen.started, seen.failed, seen.in_flight),
        (2, 1, 1),
        "the refusal after admission is failed once, and the stream it refused is in flight"
    );

    release.send(()).unwrap();
    let first = running.join().unwrap();
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    backend.join().unwrap();
    wait_until("the stream to be counted finished", PATIENCE, || {
        counts_of(&gateway, "alpha").finished == 1
    });
    let seen = counts_of(&gateway, "alpha");
    assert_eq!(
        (seen.started, seen.failed, seen.finished, seen.in_flight),
        (2, 1, 1, 0),
        "one refusal, one answer: each counted exactly once"
    );
}

#[test]
fn a_backend_that_refuses_the_connection_is_a_failed_request_and_nothing_stays_in_flight() {
    let (_host, _admission, _clock, public, _private, gateway) = host_fixture();

    let response = post_completion(public, "", r#"{"prompt":"hi"}"#);

    assert!(!response.starts_with("HTTP/1.1 200"), "{response}");
    wait_until("the request to be counted failed", PATIENCE, || {
        gateway_counts(&gateway).failed == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!((seen.started, seen.finished, seen.in_flight), (1, 0, 0));
}

#[test]
fn a_backend_error_answer_is_counted_failed_and_a_client_error_is_not() {
    for (status, failed) in [(500, 1), (503, 1), (404, 0)] {
        let (_host, _admission, _clock, public, private, gateway) = host_fixture();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
        let backend = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = super::core_tests::read_request(&mut stream);
            write!(
                stream,
                "HTTP/1.1 {status} Whatever\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno"
            )
            .unwrap();
        });

        let response = post_completion(public, "", r#"{"prompt":"hi"}"#);

        assert!(
            response.starts_with(&format!("HTTP/1.1 {status}")),
            "{response}"
        );
        backend.join().unwrap();
        wait_until("the answer to be counted", PATIENCE, || {
            let seen = gateway_counts(&gateway);
            seen.finished + seen.failed == 1
        });
        assert_eq!(gateway_counts(&gateway).failed, failed, "status {status}");
    }
}

#[test]
fn an_answer_cut_short_is_a_failed_request() {
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = super::core_tests::read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\nConnection: close\r\n\r\nshort")
            .unwrap();
    });

    let _ = post_completion(public, "", r#"{"prompt":"hi"}"#);

    backend.join().unwrap();
    wait_until("the cut answer to be counted failed", PATIENCE, || {
        gateway_counts(&gateway).failed == 1
    });
    let seen = gateway_counts(&gateway);
    assert_eq!((seen.finished, seen.in_flight), (0, 0));
}

/// Refused **before** admission: the port never had the request as a request for a model, so it
/// counts nothing. The head refusal (401 in token mode) is checked before the body is read,
/// and the 413 before the body is admitted.
#[test]
fn a_request_refused_before_it_is_admitted_is_not_counted() {
    // 401: a port that demands a bearer token, and a request that presents none.
    let bound = Bound::bind();
    let public = bound.port();
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let auth = Auth::token(
        GatewayToken::new("a-synthetic-token".into()),
        vec!["localhost".to_owned()],
    );
    let tokened = GatewayPorts::with_auth(&host, events, admission, Limits::DEFAULT, auth)
        .expect("the fixture gateway binds");
    tokened
        .serve_on(bound.into_listener(), "127.0.0.1", public)
        .expect("the fixture gateway listens");

    let response = post_completion(public, "", r#"{"prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    assert_eq!(
        tokened.request_counts("fixture"),
        GatewayRequestsDto::default(),
        "a 401 at the head is no request to count"
    );

    // 413: a body over the port's limit, refused from its declared length.
    let limits = Limits {
        body_bytes: 64,
        ..Limits::DEFAULT
    };
    let (_host, _admission, _clock, public, _private, gateway) = host_fixture_with(limits);
    let response = post_completion(public, "", &"a".repeat(65));

    assert!(response.starts_with("HTTP/1.1 413"), "{response}");
    assert_eq!(
        gateway_counts(&gateway),
        GatewayRequestsDto::default(),
        "a body the port will not read is no request to count"
    );
}

/// The port's own routes — its model list and the document of one model — are no request for a
/// model and are never counted. (this is the test that used to be named for a refusal before
/// a model was chosen; `GET /v1/models` is an own route, and the refusals — a route's 404, the
/// head's 401, a 413 — are pinned by their own tests above and below.)
#[test]
fn the_port_s_own_routes_are_not_counted() {
    let (_host, _admission, _clock, public, _private, gateway) = host_fixture();

    let list = get(public, "/v1/models");
    let one = get(public, "/v1/models/fixture");

    assert!(list.starts_with("HTTP/1.1 200"), "{list}");
    assert!(list.contains(r#""object":"list""#), "{list}");
    // The list is the port's own, in every phase: `/v1/models/{id}` is its one row, and a name
    // the view has no row for is the port's 404 beside the list — never a proxied request.
    assert!(
        one.starts_with("HTTP/1.1 200") || one.starts_with("HTTP/1.1 404"),
        "{one}"
    );
    assert_eq!(
        gateway_counts(&gateway),
        GatewayRequestsDto::default(),
        "the port answered its own routes: it proxied no request"
    );
}

/// A model the port has no row for is refused by the route, before the gate admits the request:
/// not counted.
#[test]
fn a_route_refusal_is_not_counted() {
    let (_host, _admission, public, _private, gateway) = routing_fixture();

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"no-such-model","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    assert_eq!(
        gateway_counts(&gateway),
        GatewayRequestsDto::default(),
        "a name the port has no row for is refused before admission"
    );
}

/// N3: the key a request is counted under is the model the gate admitted it for. A gate with no
/// model on the endpoint admits nothing, so no request is ever counted under an empty key, and a
/// request the gate admitted is counted under its model's key and under no other.
#[test]
fn no_request_is_ever_counted_under_an_empty_key() {
    // A gate that never loaded a model: it refuses, and the counters hold no row at all.
    let bound = Bound::bind();
    let public = bound.port();
    let admission = Hibernation::with_clock(
        crate::hibernation_policy::HibernationPolicy {
            enabled: true,
            ..Default::default()
        },
        Arc::new(|| std::time::Duration::ZERO),
    );
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let empty = GatewayPorts::with_limits(&host, events, admission, Limits::DEFAULT)
        .expect("the fixture gateway binds");
    empty
        .serve_on(bound.into_listener(), "127.0.0.1", public)
        .expect("the fixture gateway listens");

    let response = post_completion(public, "", r#"{"prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert_eq!(
        empty.counters.counted_models(),
        Vec::<String>::new(),
        "a request the gate refused for want of a model is counted under no key"
    );
    assert_eq!(empty.request_counts(""), GatewayRequestsDto::default());

    // A gate with a model: the one admitted request is counted under that model's key.
    let (_host, _admission, _clock, public, private, gateway) = host_fixture();
    let backend = backend_says_ok(private);
    let response = post_completion(public, "", r#"{"prompt":"hi"}"#);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    wait_until("the request to be counted finished", PATIENCE, || {
        gateway_counts(&gateway).finished == 1
    });
    assert_eq!(gateway.counters.counted_models(), ["fixture"]);
}
