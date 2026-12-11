//! The gate's Switch set: a request naming a routable model this port does not answer for
//! switches the endpoint to it (R-6). The switch is **fence then drain** (
//! R-M3-18): the gateway takes the fence first (the endpoint admits no new request), the drain
//! runs on the gateway's own leaf reads with no host call, and the host is asked once per round,
//! on the quiet fenced endpoint, while the joiners of one attempt ask
//! nothing. A switch that cannot start in its bound is
//! the 503 `model_switching` with `Retry-After: 30`, and every request the fenced endpoint
//! turns away while a switch runs answers that word.
//!
//! The anti-thrash rules are pinned here: the **dwell** — a model that became
//! ready less than `gateway_switch_dwell_secs` (30 s) ago is not switched away while it is not
//! idle, and the answer is 503 `switch_dwell` with the seconds left — and the **backoff** —
//! after a failed routed switch to a model, routed switches to that model are refused for 30 s
//! with 503 `switch_backoff`. The client's `x-inference-brain-override` header is ignored on
//! the public port, and a routed switch's refusal names the model and not the
//! failure's paths: the detail goes to the event log.
//!
//! The fence's own rules are pinned here too. It is released only when the host's switch
//! attempt has finished, never while the blocking call is in flight, and a leader that walks
//! away mid-call leaves the attempt to the task that carries it. **The host call has a
//! deadline**: `limits.switch_deadline` is the most the one call may stand; past it the
//! requests that wait for it — the leader and every joiner of its attempt — are answered with the
//! 503 `model_switching` and the 30 s, the deadline's seconds reach the log as
//! `gateway_switch_failed`, and **nothing is taken back**: the call owns the fence, the registry
//! entry and the settlement, so the endpoint stays closed under it, no second host call opens at
//! the target, and the call's own return settles the fence as it always did. **An attempt is
//! never kept without an owner**: a round the host answered `Waiting` to, with the
//! leader's
//! future gone, is settled by that task — the fence handed back, the answer landed, the registry
//! entry removed — and the next request for that target opens an attempt of its own. **Which of
//! the two guards settles is one atomic decision**: the handoff of a round moves
//! `ATTACHED` → `DETACHED` (the leader walked away) or `ATTACHED` → `KEPT` (the task handed the
//! round back) by compare-exchange alone, and the side that finds it moved settles the attempt;
//! the interleaving where the client disconnects between the task's check and the leader's next
//! poll leaves no ghost entry. Both orders are pinned at the guard level in `switching::tests`. A round the
//! host answers `Waiting` to is bounded by the switch's deadline and separated from the next by
//! `limits.switch_retry`, clamped to what the deadline has left, so the endpoint is fenced and
//! reopened at the attempt's pace and not at the poll's, and a round at the bound asks the host
//! nothing. And the fence cancels nothing: it advances no epoch, a request
//! queued under it waits for the switch's outcome and answers with the routing table's code,
//! and a stream that outlives a handed-back fence keeps its `complete_context`. Every
//! writer of the endpoint's state is fence-aware: the activity a running request
//! settles between the fence and the hand-back is recorded for the hand-back, which opens the
//! endpoint the fence found — with no `stopped_by_user` word left on the port and no stale token
//! in the state. The fact is **stamped with the fence that recorded it** and applied by that
//! hand-back only: a launch that takes the endpoint over — the fallback of a switch
//! whose named model failed — drops it, so the port switches again instead of answering the old
//! endpoint's `activity_unknown` for the rest of the daemon's life. At the gate's own level these
//! rules are `hibernation::tests`.
//!
//! The rules that do not move are pinned here too: a GPU lease is refused before the body is
//! read and asks for no switch (R-5), a stop answers `stopped_by_user` with no `Retry-After`,
//! the queue and readiness bound ends in 504 `queue_timeout` (R-5), and the memory preflight's
//! 409 reaches the client in the control API's own words.
//!
//! The host of these tests is `FakeHost` (`core_tests`): the flow fences the shared
//! `Hibernation` on the async side and the Fake's switch installs the launch it is asked for —
//! it no longer fences. The gateway, the listener and the wire are the real ones, so the
//! bounds of `limits` are exercised, not simulated.

use super::accept_tests::recorded;
use super::core_tests::{HostFixture, host_fixture_holding, host_fixture_with, read_request};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, connect, exchange, get,
    post_with_length, read_until_closed, read_until_seen, unserved_backend, wait_for_release,
};
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing_tests::{
    CREATED, SERVED_ANSWER, alpha_row, answering, beta_row, json_answer, post,
    role_mode_switched_view, role_mode_view_running, routable_view, stopped_fixture, switched_view,
};
use super::*;
use crate::control_error::Cause;
use crate::hibernation::{AdmissionError, BlockReason, Phase, RestoreMode, SwitchFence};
use crate::protocol::routing::{RoutingModel, RoutingView};
use crate::testkit::{PATIENCE, wait_until};
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};

/// The head of a streamed answer: chunked, and never read whole by the gateway.
const SSE_HEAD: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
/// The closing chunk of a streamed answer. A stream that reaches it was answered to its end by
/// the backend, which is what the gateway's permit waits for.
const STREAM_EOF: &str = "0\r\n\r\n";
/// The streaming request for the model the switch installs.
const BETA_STREAM: &str =
    r#"{"model":"beta","stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
/// The streaming request for the model the port is serving when a switch is asked for.
const ALPHA_STREAM: &str =
    r#"{"model":"alpha","stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
/// The routed request for `beta`, in the shape every test of this file sends.
const BETA_REQUEST: &str = r#"{"model":"beta","prompt":"hi"}"#;

/// The streamed answer naming the model `id`: one chunk, and the closing chunk. A gateway that
/// cuts a stream mid-answer loses the closing chunk, which is what the tests of the fence look
/// for, and a gateway that never reads a stream passes a frame naming any model through.
pub(super) fn stream_answer(id: &str) -> Vec<u8> {
    let one = format!("data: {id}\n\n");
    format!("{SSE_HEAD}{:x}\r\n{one}\r\n{STREAM_EOF}", one.len()).into_bytes()
}

/// The severities of the events of one kind, in the log's order. The message text alone cannot
/// show that the deadline's event is recorded **at error** past the throttle (C2, c1-review M-1),
/// and `recorded` answers the messages.
fn recorded_severity(gateway: &GatewayPorts, kind: &str) -> Vec<String> {
    let log: serde_json::Value =
        serde_json::from_str(&gateway.events.lock_recover().json()).expect("the event log is json");
    log["events"]
        .as_array()
        .expect("an array of events")
        .iter()
        .filter(|event| event["kind"] == kind)
        .map(|event| event["severity"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The answer of a backend that serves the id `id`: JSON of a declared length, in the shape the
/// verified path reads whole.
pub(super) fn served_answer(id: &str) -> String {
    json_answer(&format!(
        r#"{{"id":"chatcmpl-1","object":"text_completion","model":"{id}","choices":[]}}"#
    ))
}

/// A gateway that knows the fixture catalog — `alpha` loaded, `beta` routable and not loaded —
/// over a host whose switch installs the model the request named and publishes a view of the
/// launch it installed.
fn switch_fixture(limits: Limits) -> HostFixture {
    let fixture = host_fixture_with(limits);
    fixture
        .5
        .publish_routing_view(routable_view(fixture.1.epoch()));
    fixture.0.switch_publishes(switched_view("beta"));
    fixture
}

/// The routable row of `gamma`: a third model, so a test can name a target that is not the one
/// a concurrent switch fences the endpoint for.
fn gamma_row() -> RoutingModel {
    RoutingModel {
        key: "gamma".to_owned(),
        aliases: vec![],
        served_model_id: "served-gamma".to_owned(),
        roles: vec![],
        modes: vec![],
        mode: None,
        context_window: 1024,
        parallel_slots: Some(1),
        slot_context: Some(1024),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded: false,
        vision: None,
        is_default: false,
    }
}

/// The fixture catalog with a third routable model: `alpha` loaded, `beta` and `gamma` not.
fn gamma_view(epoch: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_row(true), beta_row(false), gamma_row()],
    })
}

/// The same fixture as [`switch_fixture`], with `gamma` routable too.
fn gamma_fixture(limits: Limits) -> HostFixture {
    let fixture = host_fixture_with(limits);
    fixture
        .5
        .publish_routing_view(gamma_view(fixture.1.epoch()));
    fixture.0.switch_publishes(switched_view("beta"));
    fixture
}

/// Sends `body` with the header lines `headers`, and reads the answer to the end of the
/// connection.
fn post_with(public: Port, headers: &str, body: &str) -> String {
    exchange(
        public,
        format!(
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
}

/// A client of the public port that sends a streaming request for `alpha` and reads its answer to
/// the end. A thread of the test, because the answer only ends when the backend lets it.
pub(super) fn stream_on_alpha(public: Port) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut client = connect(public);
        client
            .write_all(
                format!(
                    "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ALPHA_STREAM}",
                    ALPHA_STREAM.len()
                )
                .as_bytes(),
            )
            .unwrap();
        let mut received = Vec::new();
        read_until_closed(&mut client, &mut received);
        String::from_utf8_lossy(&received).into_owned()
    })
}

/// The routed request for `beta`, in a thread of its own: the switch's fence-and-drain parks the
/// connection's task, and the test releases the stream that holds the port from beside it.
fn ask_for_beta(public: Port) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || post(public, "/completion", BETA_REQUEST))
}

/// The backend of a running stream: it reports the request it has read, writes its whole answer
/// only when the test releases it, and then answers the next connection — the request the switch
/// brings — with the answer of the id `switched_to` (no second connection when nothing switched).
pub(super) fn stream_then_switch(
    private: Port,
    switched_to: Option<&str>,
) -> (Sender<()>, Receiver<()>, std::thread::JoinHandle<()>) {
    let (release, released) = std::sync::mpsc::channel();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let answer = switched_to.map(|id| served_answer(id).into_bytes());
    let whole = stream_answer("served-alpha");
    let backend = std::thread::spawn(move || {
        let (mut held, _) = listener.accept().unwrap();
        let _ = read_request(&mut held);
        // best effort: a test that already has its answer needs no report
        let _ = seen_tx.send(());
        released.recv_timeout(PATIENCE).unwrap();
        held.write_all(&whole).unwrap();
        held.flush().unwrap();
        drop(held);
        let Some(answer) = answer else { return };
        let (mut stream, _) = listener.accept().unwrap();
        let (_head, _body) = read_request(&mut stream);
        stream.write_all(&answer).unwrap();
        stream.flush().unwrap();
    });
    (release, seen, backend)
}

/// A backend that answers `count` connections on the private port with `answer`, one request
/// each, and reports the moment it listens: the served half of a test whose requests all run
/// on the switched model.
pub(super) fn answer_many(
    private: Port,
    count: usize,
    answer: &str,
) -> (Receiver<()>, std::thread::JoinHandle<()>) {
    let answer = answer.to_owned();
    let (listening, listed) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    // best effort: a test that stops waiting needs no report
    let _ = listening.send(());
    let backend = std::thread::spawn(move || {
        for _ in 0..count {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_request(&mut stream);
            stream.write_all(answer.as_bytes()).unwrap();
            stream.flush().unwrap();
        }
    });
    (listed, backend)
}

/// The backend of one stream: it reports the request it read, writes the first chunk of `answer`,
/// and ends the body only when the test releases it. The end is the upstream EOF the gateway's
/// permit waits for, and the moment a test that pins the lease is watching for.
fn one_stream(
    private: Port,
    answer: Vec<u8>,
) -> (Sender<()>, Receiver<()>, std::thread::JoinHandle<()>) {
    let (release, released) = std::sync::mpsc::channel();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_request(&mut stream);
        // best effort: a test that has its chunk needs no report
        let _ = seen_tx.send(());
        let cut = answer.len() - STREAM_EOF.len();
        stream.write_all(&answer[..cut]).unwrap();
        stream.flush().unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream.write_all(STREAM_EOF.as_bytes()).unwrap();
        stream.flush().unwrap();
    });
    (release, seen, backend)
}

/// The switch, end to end: the request that named a model the port did not answer for is answered
/// by that model, the body the backend read names the id the switched launch serves, the answer's
/// `model` is that id, the host was asked once for `beta` (one attempt: BC-24), the switch is in
/// the event log, and the endpoint now answers for the model the request named.
#[test]
fn a_request_for_an_unloaded_model_switches_and_serves() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    let (arrived, _backend) = answering(private, &served_answer("served-beta"));

    let response = post(public, "/completion", BETA_REQUEST);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the model the request named answers: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-beta","prompt":"hi"}"#,
        "the body the backend reads names the id the switched launch serves"
    );
    let asked = host.switches();
    assert_eq!(
        asked.len(),
        1,
        "one host call for one routed request: {asked:?}"
    );
    assert_eq!(asked[0].model_key, "beta");
    assert_eq!(asked[0].public, public);
    assert!(!asked[0].overridden, "the public port ignores the override");
    assert!(
        !recorded(&gateway, "gateway_switched").is_empty(),
        "a switch that landed is a lifecycle fact in the log"
    );
    assert_eq!(admission.phase(), Phase::Loaded, "the launch is up");
    assert_eq!(
        admission.target().unwrap().command.model_key,
        "beta",
        "the endpoint answers for the model the request named"
    );
    wait_for_release(&admission, "the switched request to release admission");
}

#[test]
fn paused_model_loading_keeps_the_loaded_model_serving_without_switching() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    admission.set_model_loading_paused(true, Some(crate::units::Pid::from(1)));

    let refused = post(public, "/completion", BETA_REQUEST);

    assert!(refused.starts_with("HTTP/1.1 503"), "{refused}");
    assert_eq!(body_of(&refused)["error"]["code"], "model_loading_paused");
    assert_eq!(header_of(&refused, "retry-after"), None);
    assert!(host.switches().is_empty());
    assert_eq!(admission.phase(), Phase::Loaded);

    let (received, backend) = answering(private, &served_answer("served-alpha"));
    let served = post(public, "/completion", ALPHA_REQUEST);

    assert!(served.starts_with("HTTP/1.1 200"), "{served}");
    assert_eq!(body_of(&served)["model"], "served-alpha");
    received.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
}

/// Eight concurrent requests for one model behind a host whose switch is
/// parked. The first to be routed leads the one attempt and the rest join it: the host is
/// called exactly once, no keyring read and no launch per waiter; when the switch lands every
/// request is served by `served-beta`, and `gateway_switched` stands recorded once.
#[test]
fn many_requests_for_one_model_make_one_host_call() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    let release = host.park_switch();
    let (listening, backend) = answer_many(private, 8, &served_answer("served-beta"));
    listening
        .recv_timeout(PATIENCE)
        .expect("the backend is listening");
    let requests: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(move || post(public, "/completion", BETA_REQUEST)))
        .collect();
    wait_until("the one attempt to reach the host", PATIENCE, || {
        host.switch_calls() == 1
    });

    release.send(()).unwrap();
    let answers: Vec<String> = requests
        .into_iter()
        .map(|request| request.join().unwrap())
        .collect();

    for response in &answers {
        assert!(
            response.starts_with("HTTP/1.1 200"),
            "the one switch serves every waiter: {response}"
        );
        assert_eq!(body_of(response)["model"], "served-beta", "{response}");
    }
    assert_eq!(
        host.switch_calls(),
        1,
        "concurrent waiters for one target cost one host call"
    );
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "one switch, one lifecycle fact"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the eight served requests to release admission");
}

/// One request for `beta` fences the endpoint and the host is parked mid-switch; a concurrent
/// request for `gamma` is answered by the fence the endpoint is under — 503 `model_switching`
/// with the 30 s — and asks the host nothing: the endpoint is fenced for `beta`
/// the whole time.
#[test]
fn a_switch_for_another_model_is_refused_with_the_switching_word() {
    let (host, admission, _clock, public, private, _gateway) = gamma_fixture(Limits::DEFAULT);
    let release = host.park_switch();
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let beta = ask_for_beta(public);
    wait_until("the fence for beta to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".into(),
            })
    });

    let gamma = post(public, "/completion", r#"{"model":"gamma","prompt":"hi"}"#);

    assert_gateway_error(&gamma, 503, "the model is switching to beta");
    assert_eq!(
        body_of(&gamma)["error"]["code"],
        "model_switching",
        "{gamma}"
    );
    assert_eq!(
        header_of(&gamma, "retry-after").as_deref(),
        Some("30"),
        "the switching word says when to ask again: {gamma}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the refused target asked the host nothing: only the leader did"
    );
    assert_eq!(
        admission.blocked_reason(),
        Some(BlockReason::Switching {
            model: "beta".into()
        }),
        "the endpoint is fenced for beta the whole time"
    );
    assert_eq!(admission.phase(), Phase::Stopped, "and fenced means closed");

    release.send(()).unwrap();
    let response = beta.join().unwrap();
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the leader is served by the model it named: {response}"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "both requests to release admission");
}

/// BC-16 clause 2: while a switch's fence stands, every request the endpoint turns away answers
/// 503 `model_switching` with `Retry-After: 30` — the inference route naming the loaded model,
/// and the 503 that carries `status`/`ready`/`hibernation` — and `GET /health` stays the 200 it
/// is. The fence is taken on the gate by the test, with no host at all.
#[test]
fn the_fenced_endpoint_turns_a_new_request_away_with_the_switching_word() {
    let (_host, admission, _clock, public, _private, _gateway) = switch_fixture(Limits::DEFAULT);
    let SwitchFence::Fenced(fence) = admission.reserve_switch(public, "beta", None, Duration::ZERO)
    else {
        panic!("a quiet endpoint fences at once");
    };

    let inference = post(public, "/completion", r#"{"model":"alpha","prompt":"hi"}"#);
    let read = get(public, "/props");
    let health = get(public, "/health");

    assert_gateway_error(&inference, 503, "the model is switching to beta");
    assert_eq!(
        body_of(&inference)["error"]["code"],
        "model_switching",
        "{inference}"
    );
    assert_eq!(
        header_of(&inference, "retry-after").as_deref(),
        Some("30"),
        "the fence ends, so the answer names the half minute: {inference}"
    );
    assert_gateway_error(&read, 503, "the model is not loaded (stopped)");
    assert_eq!(body_of(&read)["error"]["code"], "model_switching", "{read}");
    assert_eq!(body_of(&read)["status"], "unavailable", "{read}");
    assert_eq!(body_of(&read)["ready"], false, "{read}");
    assert!(
        body_of(&read).get("hibernation").is_some(),
        "the hibernation keys stay beside the error: {read}"
    );
    assert_eq!(
        header_of(&read, "retry-after").as_deref(),
        Some("30"),
        "the same word and the same 30 s on the read: {read}"
    );
    assert!(
        health.starts_with("HTTP/1.1 200"),
        "health is health: {health}"
    );

    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "handing the fence back reopens the endpoint"
    );
}

/// A switch never cuts a running stream. With a bound the stream outlasts: the fence lands
/// **while** the stream runs, the drain polls it alone (no host call, C-1), and at the bound the
/// request is the 503 `model_switching` with the 30 s, the fence is handed back (the endpoint is
/// open again: `admit` answers), the stream is answered whole beside it, and the port still
/// answers for the model it was serving.
#[test]
fn a_switch_waits_for_a_running_stream_to_end() {
    let (_host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_millis(100),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    let (release, seen, backend) = stream_then_switch(private, None);
    let stream = stream_on_alpha(public);
    seen.recv_timeout(PATIENCE).unwrap();

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_switching",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("30"),
        "the answer says when to ask again: {response}"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fence was handed back at the bound"
    );
    assert!(
        admission.admit(public).is_ok(),
        "and admission is open again while the stream finishes"
    );
    assert_eq!(
        gateway.routing_view().serving.as_deref(),
        Some("alpha"),
        "the port answers for the model it was serving"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        "fixture",
        "and the launch gate remembers the same one: the switch did not start"
    );
    release.send(()).unwrap();
    backend.join().unwrap();
    let stream_answer = stream.join().unwrap();
    assert!(
        stream_answer.starts_with("HTTP/1.1 200") && stream_answer.ends_with("0\r\n\r\n"),
        "the switch that gave up left the stream whole: {stream_answer}"
    );
    wait_for_release(&admission, "the answered stream to release admission");
}

/// The queued stream on the old model is not cut by a switch: the fence lands with the stream
/// admitted (`switch_fences` last `== 1`) and the host is called only when the endpoint is
/// quiet (`switch_starts` last `== 0`); the stream is answered complete and the routed
/// request is served by the switched model.
#[test]
fn the_queued_stream_on_the_old_model_is_not_cut_by_a_switch() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    let (release, seen, backend) = stream_then_switch(private, Some("served-beta"));
    let stream = stream_on_alpha(public);
    seen.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        admitted(&admission),
        1,
        "the stream holds its place on the model"
    );

    let beta = ask_for_beta(public);
    wait_until("the fence to land on the running stream", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".into(),
            })
    });
    assert_eq!(
        admitted(&admission),
        1,
        "the fence does not cut the stream: it only stops new admissions"
    );
    assert_eq!(
        gateway.switch_fences().last().copied(),
        Some(1),
        "the fence was taken with the stream admitted: {:?}",
        gateway.switch_fences()
    );
    assert_eq!(host.switch_calls(), 0, "the drain asks the host nothing");

    release.send(()).unwrap();
    backend.join().unwrap();
    let stream_answer = stream.join().unwrap();
    let response = beta.join().unwrap();

    assert!(
        stream_answer.ends_with("0\r\n\r\n") && stream_answer.contains("data: served-alpha"),
        "the queued stream was answered whole: {stream_answer}"
    );
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the switch waited the stream out and served the request: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        gateway.switch_starts().last().copied(),
        Some(0),
        "the host was called only when the endpoint was quiet: {:?}",
        gateway.switch_starts()
    );
    wait_for_release(&admission, "both requests to release admission");
}

/// The request that triggered the switch keeps its lease across the stream: after the switch, and
/// while the backend is still streaming, the request counts as admitted and the idle policy
/// cannot put the model to sleep. The permit goes back at upstream EOF, not when the client has
/// read the bytes.
#[test]
fn the_request_that_triggered_a_switch_keeps_its_lease_across_the_stream() {
    let (host, admission, clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    let answer = stream_answer("served-beta");
    let (release, seen, backend) = one_stream(private, answer);
    let streaming = std::thread::spawn(move || {
        let mut client = connect(public);
        client
            .write_all(
                format!(
                    "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BETA_STREAM}",
                    BETA_STREAM.len()
                )
                .as_bytes(),
            )
            .unwrap();
        let mut received = Vec::new();
        read_until_seen(&mut client, &mut received, b"data: served-beta");
        read_until_closed(&mut client, &mut received);
        String::from_utf8_lossy(&received).into_owned()
    });
    seen.recv_timeout(PATIENCE).unwrap();
    *clock.lock_recover() = Duration::from_secs(1000);

    assert_eq!(
        admitted(&admission),
        1,
        "the request that triggered the switch holds its place on the switched model"
    );
    assert!(
        admission.reserve_sleep().is_none(),
        "the idle policy cannot take the model under a stream it admitted"
    );
    release.send(()).unwrap();
    backend.join().unwrap();
    let response = streaming.join().unwrap();
    assert!(
        response.starts_with("HTTP/1.1 200") && response.ends_with(STREAM_EOF),
        "the switched model answered the whole stream: {response}"
    );
    assert_eq!(host.switches().len(), 1, "the switch is what made it so");
    wait_for_release(&admission, "the lease to end at upstream EOF");
}

/// A stopped model says its own word: 503 `stopped_by_user` with no `Retry-After` — asking again
/// does not bring a model the operator stopped back — and the port asks its host for no switch.
/// The read the gateway answers itself carries the same word.
#[test]
fn a_stopped_model_says_stopped_by_user_without_retry_after() {
    let (host, admission, public, private, _gateway) = stopped_fixture();
    let backend = unserved_backend(private);

    let inference = post(public, "/completion", BETA_REQUEST);
    let read = get(public, "/props");

    assert_gateway_error(&inference, 503, "model is explicitly stopped");
    assert_eq!(
        body_of(&inference)["error"]["code"],
        "stopped_by_user",
        "{inference}"
    );
    assert_gateway_error(&read, 503, "the model is not loaded (stopped)");
    assert_eq!(body_of(&read)["error"]["code"], "stopped_by_user", "{read}");
    for response in [&inference, &read] {
        assert_eq!(
            header_of(response, "retry-after"),
            None,
            "a stop says no time to wait for: {response}"
        );
    }
    assert_eq!(admitted(&admission), 0);
    assert_eq!(host.switch_calls(), 0, "a stop asks for no switch");
    assert_untouched(&backend);
}

/// A GPU lease is refused at once, from the head: the body is never read, the request asks for no
/// place in the queue, the backend is never dialled, and the answer is 503 `gpu_lease_active`
/// with the 30 s. The lease is not a switch and the port asks its host for none (R-5).
#[test]
fn a_lease_is_refused_at_once_with_a_thirty_second_hint() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    admission.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
    let backend = unserved_backend(private);

    // The head promises a body and the client sends none of it: only a gateway that reads the
    // request before it refuses can fail this.
    let mut client = post_with_length(public, 40, b"");
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    let response = String::from_utf8_lossy(&received).into_owned();

    assert_gateway_error(&response, 503, "GPU lease is active");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "gpu_lease_active",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("30"),
        "the lease ends, and the answer says so: {response}"
    );
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
    assert_eq!(host.switch_calls(), 0, "a lease asks for no switch");
    assert_untouched(&backend);
}

/// The queue and readiness bound keeps its 504 and its word (R-5): the switch landed, the launch
/// it installed never became ready, and the request gave up waiting inside `limits.queue_timeout`.
/// No `Retry-After` comes with a timeout, and the request releases the admission it took.
#[test]
fn the_queue_timeout_still_ends_in_504() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        queue_timeout: Duration::from_millis(100),
        ..Limits::DEFAULT
    });
    host.switch_never_ready();
    let backend = unserved_backend(private);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 504, "request queue/readiness wait timed out");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "queue_timeout",
        "the timeout keeps its own word, not the state of the launch: {response}"
    );
    assert_eq!(
        header_of(&response, "retry-after"),
        None,
        "a timeout names no time to ask again: {response}"
    );
    assert_eq!(
        host.switches().len(),
        1,
        "the switch was made; it is the readiness that did not come"
    );
    assert_untouched(&backend);
    wait_for_release(&admission, "the timed-out request to release admission");
}

/// The memory preflight of the switch surfaces the control API's own 409: the sentence that names
/// `ib switch --override` reaches the client verbatim, beside the `conflict` code, and the
/// refusal is in the log. The flow fenced the endpoint and its guard handed it back — the
/// endpoint is serving and open to a new request — and the backend is never dialled.
#[test]
fn the_preflight_409_surfaces_the_override_words() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    let words = "model beta cannot fit: its weights alone are 999999 MiB and the machine has \
                 1 MiB of VRAM and RAM together; send \"override\": true (ib switch --override) \
                 to start it anyway";
    host.switch_refused_once(GatewayError::Conflict(Cause::message(words)));
    let backend = unserved_backend(private);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 409, "model beta cannot fit");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "conflict",
        "{response}"
    );
    assert_eq!(
        body_of(&response)["error"]["message"],
        words,
        "the control API's sentence, word for word, names the override to the client of the port"
    );
    assert!(
        recorded(&gateway, "gateway_switch_failed")
            .iter()
            .any(|line| line.contains("beta") && line.contains("cannot fit")),
        "the log says which switch failed, and why: {:?}",
        recorded(&gateway, "gateway_switch_failed")
    );
    // A refusal is not a start that failed, so the next request is asked again and hears
    // the same refusal, never `switch_backoff` "failed to start … recently".
    assert!(
        gateway.switch_windows().is_empty(),
        "the preflight's refusal arms no backoff window: {:?}",
        gateway.switch_windows()
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "a launch refused after the fence left the old model serving"
    );
    assert!(
        admission.admit(public).is_ok(),
        "and the fence of the refused switch is handed back"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        "fixture",
        "the switch that refused changed nothing"
    );
    assert_untouched(&backend);
    wait_for_release(&admission, "the refused request to release admission");
}

/// The `x-inference-brain-override` header is ignored on the public port — the
/// door to the preflight override is `ib switch --override` on the control socket, until Task 8
/// adds token scopes. The host is asked with `overridden: false` even with the header, the switch
/// goes ahead, and the head the backend read carries no `x-inference-brain-override` line: the
/// strip of the gateway's own control header does not move.
#[test]
fn the_override_header_is_ignored_on_the_public_port() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let answer = served_answer("served-beta");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (head, _body) = read_request(&mut stream);
        // best effort: a test that has its report needs no answer
        let _ = seen_tx.send(head);
        stream.write_all(answer.as_bytes()).unwrap();
        stream.flush().unwrap();
    });

    let response = post_with(
        public,
        "x-inference-brain-override: preflight\r\n",
        BETA_REQUEST,
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the ignored header changes nothing: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        !asked[0].overridden,
        "the public port ignores the override header: {asked:?}"
    );
    let head = seen.recv_timeout(PATIENCE).unwrap();
    let written = head.to_ascii_lowercase();
    assert!(
        !written.contains("x-inference-brain-override"),
        "the gateway's control header is stripped before the backend: {head}"
    );
    assert!(
        written.contains("host: localhost"),
        "and the strip removes nothing the backend needs: {head}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the switched request to release admission");

    // Any other value is ignored the same way: no header content reaches the host.
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let response = post_with(
        public,
        "x-inference-brain-override: everything\r\n",
        BETA_REQUEST,
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    drop(arrived);
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        !asked[0].overridden,
        "no value of the header overrides on the public port: {asked:?}"
    );
    drop(admission.admit(public).unwrap());
}

/// A routed switch that fails arms a 30 s backoff for its target. The first
/// request gets the host's refusal; the second for the same target is 503 `switch_backoff` with
/// a `Retry-After` and asks the host nothing; a request for a **different** target is not
/// refused by the backoff; and with the window lowered to a millisecond the same target is asked
/// for again.
#[test]
fn a_switch_that_fails_backs_off_the_same_target() {
    let (host, admission, _clock, public, private, _gateway) = gamma_fixture(Limits::DEFAULT);
    let failure = GatewayError::SwitchFailed {
        model: "beta".to_owned(),
        cause: "the synthetic start failed".to_owned(),
    };
    host.switch_refused_once(failure);

    let first = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&first, 503, "this port could not start beta");
    assert_eq!(
        body_of(&first)["error"]["code"],
        "model_unavailable",
        "{first}"
    );

    let second = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&second, 503, "this port failed to start beta recently");
    assert_eq!(
        body_of(&second)["error"]["code"],
        "switch_backoff",
        "{second}"
    );
    assert!(
        header_of(&second, "retry-after").is_some(),
        "the backoff says when to ask again: {second}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the backed-off request asked the host nothing"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the refused switch left the endpoint open"
    );

    // A different target is not inside this target's window.
    let (arrived, backend) = answering(private, &served_answer("served-gamma"));
    let gamma = post(public, "/completion", r#"{"model":"gamma","prompt":"hi"}"#);
    assert!(
        gamma.starts_with("HTTP/1.1 200"),
        "the backoff is per target, not per port: {gamma}"
    );
    assert_eq!(host.switch_calls(), 2, "{gamma}");
    backend.join().unwrap();
    drop(arrived);
    drop(admission.admit(public).unwrap());

    // The window ends: a millisecond of backoff lets the same target through.
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        switch_backoff: Duration::from_millis(1),
        ..Limits::DEFAULT
    });
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "beta".to_owned(),
        cause: "the synthetic start failed".to_owned(),
    });
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let first = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&first, 503, "this port could not start beta");
    // The window is a millisecond: watch it pass, then ask for the same target again.
    let window = Instant::now();
    wait_until("the millisecond window to pass", PATIENCE, || {
        window.elapsed() > Duration::from_millis(1)
    });
    let second = post(public, "/completion", BETA_REQUEST);
    assert!(
        second.starts_with("HTTP/1.1 200"),
        "the window is over, the target is asked for again: {second}"
    );
    assert_eq!(host.switch_calls(), 2, "{second}");
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");
}
/// A model that became ready less than the dwell ago is not switched away
/// while it is not idle: the routed request is 503 `switch_dwell` with a `Retry-After` of the
/// seconds left and asks the host nothing. Past the dwell the same request switches; and with the
/// endpoint **idle** inside the dwell the switch goes ahead — the dwell guards a model at work,
/// not a quiet one.
#[test]
fn a_model_that_just_became_ready_is_not_switched_away_while_busy() {
    let (host, admission, clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    let target = admission
        .target()
        .expect("the fixture launch is remembered");
    *clock.lock_recover() = Duration::from_secs(5);
    admission.loading(target);
    admission.mark_ready();
    let mut permit = admission.admit(public).expect("the stream's ticket");
    permit
        .try_start()
        .expect("the endpoint is up")
        .expect("it runs");
    let backend = unserved_backend(private);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(
        &response,
        503,
        "this port will not switch to beta for another 30 s",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "switch_dwell",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("30"),
        "the dwell says how long to keep the model it has: {response}"
    );
    assert_eq!(host.switch_calls(), 0, "the dwell asks the host nothing");
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the dwell fences nothing: the model keeps serving"
    );
    assert_untouched(&backend);
    drop(permit);
    drop(backend);

    // Past the dwell, the quiet endpoint switches and serves.
    *clock.lock_recover() = Duration::from_secs(40);
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the dwell is over: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");

    // Idle inside the dwell: the switch goes ahead at once.
    let (host, admission, clock, public, private, _gateway) = switch_fixture(Limits::DEFAULT);
    let target = admission
        .target()
        .expect("the fixture launch is remembered");
    *clock.lock_recover() = Duration::from_secs(5);
    admission.loading(target);
    admission.mark_ready();
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let response = post(public, "/completion", BETA_REQUEST);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "a quiet model inside the dwell is no use to keep: {response}"
    );
    assert_eq!(host.switch_calls(), 1, "{response}");
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the idle-dwell switch to release admission");
}

/// R-M3-34 with review I2: the dwell is read on the **pair**. A mode change of the model that
/// became ready less than `gateway_switch_dwell_secs` ago, while that endpoint runs requests, is a
/// switch away from it, and the dwell holds it: 503 `switch_dwell` with the seconds left, no host
/// call and no fence, and the launch that runs keeps its mode. Past the dwell the same request is
/// the switch the role asked for: one fence, one host call, and the mode rides it. The pair of
/// clients that alternates two modes of one model is what this brake exists for (R-7).
#[test]
fn a_mode_switch_of_the_ready_model_waits_for_its_dwell() {
    let (host, admission, clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(role_mode_view_running(admission.epoch(), None));
    host.switch_publishes(role_mode_switched_view());
    let target = admission
        .target()
        .expect("the fixture launch runs the model the view resolves");
    *clock.lock_recover() = Duration::from_secs(5);
    admission.loading(target);
    admission.mark_ready();
    let mut permit = admission.admit(public).expect("the stream's ticket");
    permit
        .try_start()
        .expect("the endpoint is up")
        .expect("it runs");
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(
        &response,
        503,
        "this port will not switch to alpha for another 30 s",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "switch_dwell",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("30"),
        "the dwell says how long to keep the mode it has: {response}"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "the dwell of a mode change asks the host nothing"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the dwell fences nothing: the model keeps serving"
    );
    assert_eq!(
        admission.target().expect("alpha runs").mode,
        None,
        "and the launch keeps the mode it was in"
    );
    assert_untouched(&backend);
    drop(permit);
    drop(backend);

    // Past the dwell, the quiet endpoint takes the mode: one fence, one host call carrying it.
    *clock.lock_recover() = Duration::from_secs(40);
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#,
    );
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the dwell is over: {response}"
    );
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the request is served by the model in the mode its role asks"
    );
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{response}");
    assert_eq!(asked[0].model_key, "alpha", "the role names its model");
    assert_eq!(
        asked[0].mode.as_deref(),
        Some("thinking"),
        "and the switch carries the mode"
    );
    drop(arrived);
    wait_for_release(
        &admission,
        "the mode switch past the dwell to release admission",
    );
}

/// A routed switch's refusal names the model, never the host's paths. The host
/// fails the launch with a sentence that carries a program path; the client's body carries the
/// `model_unavailable` code and the gateway's own words and **no path**, and the event log carries
/// the cause.
#[test]
fn a_refusal_of_a_switch_names_no_local_path_on_the_public_port() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    let cause = "backend executable missing or not executable: /synthetic/dir/program-name";
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "beta".to_owned(),
        cause: cause.to_owned(),
    });
    let backend = unserved_backend(private);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 503, "this port could not start beta");
    let body = response
        .split("\r\n\r\n")
        .nth(1)
        .expect("an answer body")
        .to_owned();
    assert!(
        body.contains("model_unavailable"),
        "the code is the launch's word: {body}"
    );
    assert!(body.contains("this port could not start beta"), "{body}");
    assert!(!body.contains('/'), "the refusal names no path: {body}");
    assert!(
        recorded(&gateway, "gateway_switch_failed")
            .iter()
            .any(|line| line.contains(cause)),
        "the log carries the cause the client is not given: {:?}",
        recorded(&gateway, "gateway_switch_failed")
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the failed switch handed its fence back"
    );
    assert_eq!(host.switch_calls(), 1, "one attempt, one refusal");
    assert_untouched(&backend);
    drop(admission.admit(public).unwrap());
}

/// BC-18, driven (I-4): the switch's named model fails after the stop and the fallback starts.
/// The answer is 503 `model_unavailable` naming the model asked for and the fallback serving —
/// and no path — the fence is handed back, and the endpoint is left serving the fallback: the
/// port answers for what runs, not for what the request named.
#[test]
fn the_driven_fallback_answers_the_fallback_and_hands_the_fence_back() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    host.switch_falls_back("fixture");
    let backend = unserved_backend(private);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(
        &response,
        503,
        "beta did not start; this port answers for the fallback fixture",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_unavailable",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after"),
        None,
        "a fallback is not a state a request cures by asking again: {response}"
    );
    let body = response
        .split("\r\n\r\n")
        .nth(1)
        .expect("an answer body")
        .to_owned();
    assert!(!body.contains('/'), "the refusal names no path: {body}");
    assert!(!body.contains("the spawn failed"), "{body}");
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the port is left serving, not fenced"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        "fixture",
        "and it answers for the fallback"
    );
    assert!(
        admission.admit(public).is_ok(),
        "the fence of the switch that fell back is handed back"
    );
    assert!(
        !recorded(&gateway, "gateway_switch_failed").is_empty(),
        "the fallback is a failure of this switch, in the log"
    );
    assert_untouched(&backend);
    drop(admission.admit(public).unwrap());
}

/// A stop that lands **during the drain** is answered by the gate, not by the
/// switch: the fence is handed back to the stop's state (the phase is the stop's, not the
/// fence's), the request is 503 `stopped_by_user` with no `Retry-After`, and the host is asked
/// nothing.
#[test]
fn a_stop_that_lands_during_the_drain_is_answered_by_the_gate() {
    let (host, admission, _clock, public, _private, _gateway) = switch_fixture(Limits::DEFAULT);
    let mut permit = admission.admit(public).expect("the stream's ticket");
    permit
        .try_start()
        .expect("the endpoint is up")
        .expect("it runs");
    let draining = ask_for_beta(public);
    wait_until(
        "the fence to land while the stream drains",
        PATIENCE,
        || {
            admission.blocked_reason()
                == Some(BlockReason::Switching {
                    model: "beta".into(),
                })
        },
    );

    admission.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);
    let response = draining.join().unwrap();

    assert_gateway_error(&response, 503, "manually unloaded");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "stopped_by_user",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "retry-after"),
        None,
        "the stop's answer keeps its shape: {response}"
    );
    assert_eq!(
        admission.phase(),
        Phase::Stopped,
        "the phase is the stop's, not the fence's"
    );
    assert_eq!(
        admission.blocked_reason(),
        Some(BlockReason::ManuallyUnloaded),
        "the fence was handed back to the stop, and opens nothing"
    );
    assert_eq!(host.switch_calls(), 0, "the gate answered, not the host");
    drop(permit);
    wait_for_release(&admission, "the drained stream to release admission");
}

/// R-M3-15 and M-6, at the arming door: a host asked on a fenced endpoint that has become a state
/// a switch never starts from answers with **that state's words**, and a state is not a switch
/// that failed. No backoff window is armed for the target, and no `gateway_switch_failed` event is
/// written: a 30 s `switch_backoff` here would answer the next request for a model whose switch
/// never was refused, for a lease the switch did not touch.
#[test]
fn the_gate_own_refusal_of_a_switch_arms_no_backoff() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    host.switch_refused_once(GatewayError::Admission(AdmissionError::Blocked(
        BlockReason::GpuLeaseActive,
    )));

    let first = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&first, 503, "GPU lease is active");
    assert_ne!(
        body_of(&first)["error"]["code"],
        serde_json::json!("switch_backoff"),
        "the lease's own words, not the backoff's: {first}"
    );
    assert!(
        recorded(&gateway, "gateway_switch_failed").is_empty(),
        "a state is not a switch failure in the log"
    );
    assert!(
        gateway.switch_windows().is_empty(),
        "the lease armed no window for beta: {:?}",
        gateway.switch_windows()
    );

    // No window stands: the next request for the same target asks the host again, and is served
    // once the host can start the launch.
    host.will_route(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let second = post(public, "/completion", BETA_REQUEST);

    assert!(
        second.starts_with("HTTP/1.1 200"),
        "the lease armed no backoff for beta: {second}"
    );
    assert_eq!(body_of(&second)["model"], "served-beta", "{second}");
    assert_eq!(
        host.switch_calls(),
        2,
        "the target is asked for again: {second}"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");
}

/// A target the port answers for is askable: the window of a switch that failed bounds a
/// **switch**, and there is no switch to bound when the model the request named came up under it
/// — by the control socket's switch, a fallback, a wake. The gateway's own peek at the gate ends
/// the attempt there and ends the window with it, and the request is served: a 503
/// `switch_backoff` naming a model this port is serving is the refusal of a switch nobody needs.
#[test]
fn a_model_that_came_up_under_a_backoff_window_is_served_and_its_window_ends() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "beta".to_owned(),
        cause: "the synthetic start failed".to_owned(),
    });

    let failed = post(public, "/completion", BETA_REQUEST);
    assert_eq!(
        body_of(&failed)["error"]["code"],
        serde_json::json!("model_unavailable"),
        "the switch failed: {failed}"
    );
    let armed = post(public, "/completion", BETA_REQUEST);
    assert_eq!(
        body_of(&armed)["error"]["code"],
        serde_json::json!("switch_backoff"),
        "and the window stands for the target that failed: {armed}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the window asks the host nothing: {armed}"
    );
    assert!(
        !gateway.switch_windows().is_empty(),
        "the failed switch armed a window for its target: {:?}",
        gateway.switch_windows()
    );

    // Beta comes up on this endpoint by another door, while the port's own reading of the catalog
    // still names alpha: the request routes to a switch the endpoint does not need.
    let mut target = admission
        .target()
        .expect("the fixture launch is remembered");
    target.command.model_key = "beta".to_owned();
    admission.loading(target);
    admission.mark_ready();
    host.will_route(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let response = post(public, "/completion", BETA_REQUEST);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the port answers for beta, so its window refuses nothing: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        host.switch_calls(),
        1,
        "the served target asked the host nothing: {response}"
    );
    assert!(
        gateway.switch_windows().is_empty(),
        "the switch that failed ended with the model that came up: {:?}",
        gateway.switch_windows()
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");
}

/// R-M3-21, the guard's side of the flow: a client that walks away **during** the host call drops
/// the request at its `.await`, and the fence is not the leader's to hand back — the attempt
/// carried it into the blocking task, and only that task releases it, when the host has returned.
/// The real host stops the model the port serves inside that call, so an endpoint reopened under
/// it admits a request the lifecycle step in flight cuts (R-6). The attempt runs to its end: one
/// host call, one launch, the switch in the log, and a second request for the same target joins
/// the detached attempt instead of opening a second one.
#[test]
fn a_walked_away_leader_hands_its_fence_back_only_when_the_host_returns() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits::DEFAULT);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let release = host.park_switch();

    // The leader: routed to `beta`, it fences the endpoint and stands at the parked host call.
    let leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the attempt asked the host once");

    // The client is gone: hyper drops the request, and the `Leader` guard with it. The host call
    // is in flight, so the fence, the answer and the registry entry stand with the task.
    drop(leader);
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        admission.blocked_reason(),
        Some(BlockReason::Switching {
            model: "beta".to_owned(),
        }),
        "the fence outlives the client that walked away: it is released with the host call"
    );
    assert_eq!(
        admission.phase(),
        Phase::Stopped,
        "and the endpoint stays closed under it, with a lifecycle step in flight"
    );
    assert!(
        admission.admit(public).is_err(),
        "nothing is admitted under a switch that is stopping the model it serves"
    );

    // A request for the same target joins the detached attempt: no second attempt opens, and the
    // one host call that stands is the one that will answer it.
    let joiner = std::thread::spawn(move || post(public, "/completion", BETA_REQUEST));
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        host.switch_calls(),
        1,
        "the walked-away attempt is the only host call: no second launch was started"
    );

    // The backend of both served requests listens **before** the parked call answers: the joiner
    // of the detached attempt is forwarded the moment the switch lands.
    let (listed, backend) = answer_many_bounded(private, 2, &served_answer("served-beta"));
    listed
        .recv_timeout(PATIENCE)
        .expect("the backend is listening");

    // The parked call answers: the host's switch installs the launch of that one attempt, the
    // task commits the fence, lands the answer every waiter reads, and unregisters the entry.
    release.send(()).expect("the parked host call is waiting");
    let serving_beta = || {
        admission.phase() == Phase::Loaded
            && admission
                .target()
                .is_some_and(|remembered| remembered.command.model_key == "beta")
    };
    wait_until("the parked switch to land", PATIENCE, serving_beta);
    assert_eq!(
        host.switch_calls(),
        1,
        "the walked-away leader's attempt is the only host call: no launch was started twice"
    );

    let answer = joiner
        .join()
        .expect("the joiner of a detached attempt is answered");
    assert!(
        answer.starts_with("HTTP/1.1 200"),
        "the joiner waited for the attempt that walked away, and the switch it made: {answer}"
    );
    assert_eq!(body_of(&answer)["model"], "served-beta", "{answer}");

    // The endpoint is open: the next request naming beta is admitted and served, and the switch
    // the detached attempt finished is in the log once.
    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the fence did not outlive the host call it was carried into: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "the switch that landed is one lifecycle fact, recorded by the attempt that ran it"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the served requests to release admission");
}

/// The routed switch's **host call has a deadline**. A call that stands past it answers
/// the requests that wait for it — the leader's own request and every joiner of its attempt — with
/// the 503 `model_switching` and the `Retry-After: 30`, and the deadline's seconds reach the event
/// log through `gateway_switch_failed`. It takes **nothing** back: the blocking call owns the
/// fence, the attempt's registry entry, the window's place and the settlement (R-6), so
/// the endpoint stays closed under it, no second host call opens at the target, and a request for
/// that target joins the attempt the deadline answered. The call's own return settles the fence
/// exactly as it always did: the switch it made lands, its fence commits, and the endpoint is the
/// launch's.
#[test]
fn a_host_call_past_its_deadline_answers_the_waiters_and_keeps_the_fence_until_it_returns() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_deadline: Duration::from_millis(400),
        ..Limits::DEFAULT
    });
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let release = host.park_switch();

    // The leader: routed to `beta`, it fences the endpoint and stands at the parked host call.
    let mut leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the attempt asked the host once");

    // The deadline: the leader's own request gets the switching word, with the 30 s.
    let mut received = Vec::new();
    read_until_closed(&mut leader, &mut received);
    let answered = String::from_utf8_lossy(&received).into_owned();
    assert_gateway_error(&answered, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&answered)["error"]["code"],
        "model_switching",
        "the deadline is the switching word: {answered}"
    );
    assert_eq!(
        header_of(&answered, "retry-after").as_deref(),
        Some("30"),
        "and it says when to ask again: {answered}"
    );

    // A request for the same target joins the attempt the deadline answered: the same 503 at
    // once, and **no second host call** — the entry stands while the call runs, which is the
    // point of R-6: the endpoint is not reopened under a lifecycle step that is stopping it.
    let joiner = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&joiner, 503, "this port is switching to beta");
    assert_eq!(body_of(&joiner)["error"]["code"], "model_switching");
    assert_eq!(header_of(&joiner, "retry-after").as_deref(), Some("30"));
    assert_eq!(
        host.switch_calls(),
        1,
        "the deadline opens no second host call at the target: {joiner}"
    );

    // The fence is NOT handed back: the call still owns it, and the endpoint stays closed.
    assert_eq!(
        admission.blocked_reason(),
        Some(BlockReason::Switching {
            model: "beta".to_owned(),
        }),
        "the fence stands with the call that outlived its deadline"
    );
    assert_eq!(
        admission.phase(),
        Phase::Stopped,
        "and the endpoint is closed under it"
    );
    assert!(
        admission.admit(public).is_err(),
        "nothing is admitted while the call runs"
    );

    // The event names the deadline: the port and the model's catalog key, in the deadline's own
    // sentence. Nothing of a client and no host detail is in it. **One** event, at **error** and
    // past the throttle; and the attempt's entry and its window place stand with the call,
    // which is the half of "released exactly once" the first version of this test never read.
    let events = recorded(&gateway, "gateway_switch_failed");
    assert_eq!(events.len(), 1, "the deadline is one event: {events:?}");
    assert_eq!(
        recorded_severity(&gateway, "gateway_switch_failed"),
        vec!["error".to_owned()],
        "the deadline is a fault of the deployment, not a throttled notice (M-1)"
    );
    let event = events.join("; ");
    assert!(
        event.contains("switch deadline"),
        "the event names the deadline: {event}"
    );
    assert!(
        event.contains("beta") && event.contains(&public.to_string()),
        "and the port and the model it is switching to: {event}"
    );
    assert_eq!(
        gateway.switch_attempts(),
        vec![format!("{public}:beta:-")],
        "the registry entry stands while the call runs: a later request joins it and asks nothing"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the place is the attempt's and the call holds it: the deadline gave it back to nobody"
    );

    // The backend of the request that arrives after the switch lands, bound the moment the
    // parked call is released.
    let (listed, backend) = answer_many_bounded(private, 1, &served_answer("served-beta"));
    listed
        .recv_timeout(PATIENCE)
        .expect("the backend is listening");

    // The parked call returns: its own settlement is the fence's — the switch lands, its fence
    // commits, the entry leaves, and the endpoint is the launch's.
    release.send(()).expect("the parked host call is waiting");
    let serving_beta = || {
        admission.phase() == Phase::Loaded
            && admission
                .target()
                .is_some_and(|remembered| remembered.command.model_key == "beta")
    };
    wait_until(
        "the parked call to settle the fence it owns",
        PATIENCE,
        serving_beta,
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "one host call for one attempt: the deadline started no second launch"
    );
    assert_eq!(
        admission.blocked_reason(),
        None,
        "the fence left with the call, and not before it"
    );
    assert!(
        gateway.switch_attempts().is_empty(),
        "the call's own settlement removed **its** registry entry, and the target is left with \
         nothing to join: {:?}",
        gateway.switch_attempts()
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the switch that moved the endpoint keeps its place for the width of the window (R-M3-46)"
    );

    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the endpoint the deadline kept closed is open for the launch that landed: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "the switch the parked call made is one lifecycle fact"
    );
    backend.join().unwrap();
    drop(leader);
    wait_for_release(&admission, "the served request to release admission");
}

/// The deadline is armed **beside the call**, and a leader's bound is not the only way to
/// its deadline. The client walks away mid-call, the leader's future dies with its timer, and the
/// wedged lifecycle step runs on: the request that joins the detached attempt is answered the
/// switching word with its 30 s, and the one `gateway_switch_failed` that names the deadline is
/// recorded — at **error**, past the throttle — with no leader left to write it. Before this
/// rule the same wedged call was silent: the version that armed the timer in the leader's future
/// cancelled it when the client timed out below the deadline, the log said nothing, and the waiters
/// were answered only by their own 60 s. What the call owns is unchanged: the fence, the
/// registry entry, the window's place and the settlement, and its return settles the fence as it
/// always did.
#[test]
fn a_deadline_past_a_departed_leader_still_records_the_event() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_deadline: Duration::from_millis(400),
        ..Limits::DEFAULT
    });
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let release = host.park_switch();

    // The leader: routed to `beta`, it fences the endpoint and stands at the parked host call.
    let leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the attempt asked the host once");

    // The client is gone, and its bound dies with its future. A request for the same target joins
    // the detached attempt: the entry stands, the host is asked nothing.
    drop(leader);
    let joiner = std::thread::spawn(move || post(public, "/completion", BETA_REQUEST));

    // The deadline lands on the task that carries the call, not on the request that started it:
    // the waiter is answered the switching word, with the 30 s.
    let answered = joiner
        .join()
        .expect("the joiner of a deadline's attempt is answered");
    assert_gateway_error(&answered, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&answered)["error"]["code"],
        "model_switching",
        "the deadline is the switching word: {answered}"
    );
    assert_eq!(
        header_of(&answered, "retry-after").as_deref(),
        Some("30"),
        "and it says when to ask again: {answered}"
    );

    // The event: one, at error, naming the deadline, the port and the model. Nobody is left who
    // asked for the switch, and the operator still reads it.
    let events = recorded(&gateway, "gateway_switch_failed");
    assert_eq!(
        events.len(),
        1,
        "the deadline of a leader that walked away is one event: {events:?}"
    );
    assert_eq!(
        recorded_severity(&gateway, "gateway_switch_failed"),
        vec!["error".to_owned()],
        "recorded past the throttle, at error (M-1)"
    );
    let event = events.join("; ");
    assert!(
        event.contains("switch deadline"),
        "the event names the deadline: {event}"
    );
    assert!(
        event.contains("beta") && event.contains(&public.to_string()),
        "and the port and the model it is switching to: {event}"
    );

    // Nothing moved: the call owns the endpoint, its entry and the window's place, and the
    // deadline opened no second host call at the target.
    assert_eq!(
        admission.blocked_reason(),
        Some(BlockReason::Switching {
            model: "beta".to_owned(),
        }),
        "the fence stands with the call that outlived its leader"
    );
    assert_eq!(
        admission.phase(),
        Phase::Stopped,
        "and the endpoint is closed under it"
    );
    assert!(
        admission.admit(public).is_err(),
        "nothing is admitted while the call runs"
    );
    assert_eq!(
        gateway.switch_attempts(),
        vec![format!("{public}:beta:-")],
        "the registry entry stands: a later request for the target joins it"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the attempt's place is held by the call, and the deadline gave it back to nobody"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the wedged call is the one host call"
    );

    // A request of the same target after the answer joins the answered attempt: the 503 at once,
    // and the host is asked nothing.
    let late = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&late, 503, "this port is switching to beta");
    assert_eq!(
        host.switch_calls(),
        1,
        "the answered attempt is the whole of the target's story: {late}"
    );

    // The parked call returns: the switch it made lands, its fence commits, and the entry leaves
    // with the settlement — the endpoint is the launch's and the next request is served by it.
    let (listed, backend) = answer_many_bounded(private, 1, &served_answer("served-beta"));
    listed
        .recv_timeout(PATIENCE)
        .expect("the backend is listening");
    release.send(()).expect("the parked host call is waiting");
    let serving_beta = || {
        admission.phase() == Phase::Loaded
            && admission
                .target()
                .is_some_and(|remembered| remembered.command.model_key == "beta")
    };
    wait_until(
        "the parked call to settle the fence it owns",
        PATIENCE,
        serving_beta,
    );
    assert!(
        gateway.switch_attempts().is_empty(),
        "the late settlement removed the entry the deadline left standing: {:?}",
        gateway.switch_attempts()
    );
    assert_eq!(
        admission.blocked_reason(),
        None,
        "the fence left with the call, and not before it"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the switch that moved the endpoint keeps its place, deadline or no deadline"
    );

    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the endpoint the wedged call kept closed is open for the launch that landed: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "the switch the parked call made is one lifecycle fact"
    );
    assert_eq!(
        recorded(&gateway, "gateway_switch_failed").len(),
        1,
        "and the deadline is one event, not one per round of the settlement"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the served request to release admission");
}

/// A stop answers 503 with `stopped_by_user` and no `Retry-After`: asking again does not
/// bring a model the operator stopped back. Both the inference route and a read the gateway
/// answers itself carry the word. (Moved here from `routing_tests` unchanged: the gate's Switch
/// set is where the stop's answer is pinned from Task 4 on.)
#[test]
fn a_stop_answers_stopped_by_user_without_retry_after() {
    let (host, admission, public, _private, _gateway) = stopped_fixture();

    let inference = post(public, "/completion", r#"{"prompt":"hi"}"#);
    let read = get(public, "/props");

    assert_gateway_error(&inference, 503, "model is explicitly stopped");
    assert_eq!(body_of(&inference)["error"]["code"], "stopped_by_user");
    assert_gateway_error(&read, 503, "the model is not loaded (stopped)");
    assert_eq!(body_of(&read)["error"]["code"], "stopped_by_user");
    for response in [&inference, &read] {
        assert_eq!(
            header_of(response, "retry-after"),
            None,
            "a stop says no time to wait for: {response}"
        );
    }
    assert_eq!(admitted(&admission), 0);
    assert_eq!(host.switch_calls(), 0, "a stop asks for no switch");
}

/// A backend on the gateway's private port that answers `count` connections and **stops looking**
/// when a connection has not come: `accept` is waited for with `PATIENCE` on a nonblocking
/// listener, so a test whose gateway dials fewer requests fails on its own assertion at a known
/// moment instead of keeping the test process alive in a blocking `accept` forever. The same
/// reason gives [`stream_then_switch_bounded`] and [`one_stream_bounded`] their shape: one red
/// test must never be able to hang the suite.
fn answer_many_bounded(
    private: Port,
    count: usize,
    answer: &str,
) -> (Receiver<()>, std::thread::JoinHandle<()>) {
    let answer = answer.to_owned();
    let (listening, listed) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    // best effort: a test that stops waiting needs no report
    let _ = listening.send(());
    let backend = std::thread::spawn(move || {
        for _ in 0..count {
            let mut stream = accept_a_client(&listener, "a request to reach the backend");
            let _ = read_request(&mut stream);
            stream.write_all(answer.as_bytes()).unwrap();
            stream.flush().unwrap();
        }
    });
    (listed, backend)
}

/// The backend of one held stream and of the request a switch brings, on a listener whose
/// `accept` is bounded: see [`answer_many_bounded`].
fn stream_then_switch_bounded(
    private: Port,
    switched_to: Option<&str>,
) -> (Sender<()>, Receiver<()>, std::thread::JoinHandle<()>) {
    let (release, released) = std::sync::mpsc::channel();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    let answer = switched_to.map(|id| served_answer(id).into_bytes());
    let whole = stream_answer("served-alpha");
    let backend = std::thread::spawn(move || {
        let mut held = accept_a_client(&listener, "the stream to reach the backend");
        let _ = read_request(&mut held);
        // best effort: a test that already has its answer needs no report
        let _ = seen_tx.send(());
        released.recv_timeout(PATIENCE).unwrap();
        held.write_all(&whole).unwrap();
        held.flush().unwrap();
        drop(held);
        let Some(answer) = answer else { return };
        let mut stream = accept_a_client(&listener, "the switched request to reach the backend");
        let _head: (String, Vec<u8>) = read_request(&mut stream);
        stream.write_all(&answer).unwrap();
        stream.flush().unwrap();
    });
    (release, seen, backend)
}

/// The backend of one stream that ends only when the test releases it, on a listener whose
/// `accept` is bounded: see [`answer_many_bounded`].
fn one_stream_bounded(
    private: Port,
    answer: Vec<u8>,
) -> (Sender<()>, Receiver<()>, std::thread::JoinHandle<()>) {
    let (release, released) = std::sync::mpsc::channel();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    let backend = std::thread::spawn(move || {
        let mut stream = accept_a_client(&listener, "the stream to reach the backend");
        let _ = read_request(&mut stream);
        // best effort: a test that has its chunk needs no report
        let _ = seen_tx.send(());
        let cut = answer.len() - STREAM_EOF.len();
        stream.write_all(&answer[..cut]).unwrap();
        stream.flush().unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream.write_all(STREAM_EOF.as_bytes()).unwrap();
        stream.flush().unwrap();
    });
    (release, seen, backend)
}

/// One accepted client, waited for with `PATIENCE`: the ceiling is the test helper's, not
/// `std`'s, so a gateway that dials nothing ends the thread with a named timeout instead of
/// parking it in `accept` for the life of the process.
fn accept_a_client(listener: &TcpListener, what: &str) -> std::net::TcpStream {
    crate::testkit::wait_for(what, PATIENCE, || match listener.accept() {
        Ok((stream, _)) => Some(stream),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(error) => panic!("the listener failed: {error}"),
    })
}

/// The routed request for the model the port is serving: the one a second request queues behind
/// when the fixture's launch is serial.
const ALPHA_REQUEST: &str = r#"{"model":"alpha","prompt":"hi"}"#;

/// A request in a thread of its own, reported over a channel the test reads **without** waiting
/// for the answer: `try_recv` is how a test sees that a request has not been answered yet, which
/// is the shape of a rule that says an answer must not come.
pub(super) fn ask(
    public: Port,
    body: &'static str,
) -> (
    std::sync::mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        // best effort: a test that stopped reading took the answer already
        let _ = tx.send(post(public, "/completion", body));
    });
    (rx, handle)
}

/// R-M3-23, the retry itself: a host that answers `Waiting` twice — the endpoint is not its
/// quiet fenced self, a lifecycle step is moving, the lock budget ran out — is asked for **again**,
/// and the third round's switch lands and serves the request. The count is exact: three rounds,
/// three calls, one `gateway_switched`. The pause between the rounds is `switch_retry` and the
/// bound is `switch_wait`, and neither has to be waited for here: the attempt ends when the host
/// stops saying `Waiting`, so the shape is the flow's, not the machine's.
#[test]
fn the_attempt_asks_the_host_again_after_a_waiting_answer_and_serves() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_retry: Duration::from_millis(50),
        switch_wait: Duration::from_secs(10),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    host.switch_waits_for(2);
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let response = post(public, "/completion", BETA_REQUEST);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the round after the host stopped answering `Waiting` is the switch: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        host.switch_calls(),
        3,
        "two `Waiting` rounds and the round that landed: one call each"
    );
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "one attempt, one switch, one lifecycle fact"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");
}

/// R-M3-23, the pace: the host answers `Waiting` and never gives up, and the attempt's rounds
/// inside its own bound are the **pause's to count**, not the drain's. Over a 1 s bound at a
/// 500 ms pause the attempt asks the host at most six times; at the drain's 5 ms poll — the flap
/// this ruling ends — it would ask two hundred times, each one fencing and reopening the
/// endpoint, spawning a blocking task and paying the host's cheap checks. The count is a
/// one-sided ceiling on purpose: a machine that is slow loses rounds, it cannot gain them, and
/// the rounds the pause costs are the test's exposure to the client's read ceiling. At the bound
/// the answer is the switching word, and the last round's fence is handed back: the endpoint is
/// open.
#[test]
fn a_host_that_answers_waiting_is_asked_at_the_pace_of_the_attempt() {
    let (host, admission, _clock, public, _private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_secs(1),
        switch_retry: Duration::from_millis(500),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    // Rounds no window can outlast: the attempt is ended by its bound, not by the host giving up.
    host.switch_waits_for(usize::MAX);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_switching",
        "{response}"
    );
    let calls = host.switch_calls();
    assert!(
        calls <= 6,
        "the rounds of a 1 s bound at a 500 ms pause are the pause's to count, not the drain's \
         5 ms poll: {calls} calls"
    );
    assert_eq!(
        host.switches().len(),
        calls,
        "every round of the attempt is one call to this host"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the last round handed its fence back"
    );
    assert!(
        admission.admit(public).is_ok(),
        "and the endpoint the attempt left is open"
    );
    wait_for_release(&admission, "the attempt's own ticket to be gone");
}

/// A request queued when the fence lands is not cancelled by the fence. It waits for the
/// switch's outcome — the launch that lands ends its wait, and the routing table's word with a
/// `code` is what the client reads — and the fence itself leaves its authority where it found it:
/// the same epoch, the same place in the queue. A fence that advanced the epoch answered every
/// waiting request the moment it landed, which is the cancellation this ruling ends.
#[test]
fn a_request_queued_under_a_fence_waits_for_the_switch_and_answers_with_a_code() {
    // The drain's bound is a tenth of the shipped 60 s: the stream is released a moment after the
    // fence lands, and a starved machine must not be able to push the attempt past its bound into
    // the client's read ceiling. The quietness rule the test pins is the same at any bound.
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_secs(10),
        ..Limits::DEFAULT
    });
    // A serial endpoint: a request that arrives while a stream runs waits its turn in the queue.
    let mut target = admission
        .target()
        .expect("the fixture launch is remembered");
    target.restore_mode = RestoreMode::NativeCache;
    admission.retarget(target);
    let (release, seen, backend) = stream_then_switch_bounded(private, Some("served-beta"));
    let stream = stream_on_alpha(public);
    seen.recv_timeout(PATIENCE).unwrap();
    let (queued, queued_thread) = ask(public, ALPHA_REQUEST);
    wait_until(
        "the second request to queue behind the stream",
        PATIENCE,
        || admitted(&admission) == 2,
    );
    let epoch = admission.epoch();

    let beta = ask_for_beta(public);
    wait_until("the fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".into(),
            })
    });
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        admission.epoch(),
        epoch,
        "the fence advances no epoch (R-M3-24)"
    );
    assert_eq!(
        admitted(&admission),
        2,
        "the queued ticket is still queued: the fence cancelled nothing"
    );
    assert!(
        matches!(queued.try_recv(), Err(TryRecvError::Empty)),
        "the fence answered nothing: {:?}",
        queued.try_recv()
    );

    // The stream ends, the endpoint goes quiet, the switch lands. The launch is the authority
    // that ends the queue's wait, and the answer is the table's word with its code.
    release.send(()).unwrap();
    backend.join().unwrap();
    let stream_answer = stream.join().unwrap();
    assert!(
        stream_answer.starts_with("HTTP/1.1 200") && stream_answer.ends_with("0\r\n\r\n"),
        "the stream the fence drained was answered whole: {stream_answer}"
    );
    let beta_answer = beta.join().unwrap();
    assert!(
        beta_answer.starts_with("HTTP/1.1 200"),
        "the request that triggered the switch is served by it: {beta_answer}"
    );
    assert_eq!(
        body_of(&beta_answer)["model"],
        "served-beta",
        "{beta_answer}"
    );
    let answer = queued.recv_timeout(PATIENCE).unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 503"),
        "the queued request is answered by the switch's outcome: {answer}"
    );
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "stale_authority",
        "the routing table's word, with the code a client acts on: {answer}"
    );
    queued_thread.join().unwrap();
    assert_eq!(
        admission
            .target()
            .expect("the switch's launch is remembered")
            .command
            .model_key,
        "beta",
        "and the port answers for the model the switch brought"
    );
    assert!(host.switch_calls() == 1, "one attempt, one host call");
    wait_for_release(&admission, "both served requests to release admission");
}

/// R-M3-24, at the archive door: the stream that outlives a fence handed back is the same permit
/// it always was. The switch drained the endpoint, gave up at its bound, and handed its fence
/// back; the request's answer is relayed on, its place on the model is released at upstream EOF,
/// and `complete_context` runs for the epoch it was admitted under. A fence that advanced the
/// epoch made `is_current` false for every stream it drained, and the conversation of a whole,
/// served answer never reached the archive.
#[test]
fn a_stream_that_outlives_a_handed_back_fence_is_archived() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_millis(150),
        poll_interval: Duration::from_millis(5),
        switch_retry: Duration::from_millis(10),
        ..Limits::DEFAULT
    });
    let temp = crate::testkit::TempDir::new("switch-archive");
    host.prepares_a_conversation(temp.path());
    let (release, seen, backend) = one_stream_bounded(private, stream_answer("served-alpha"));
    let stream = stream_on_alpha(public);
    seen.recv_timeout(PATIENCE).unwrap();

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 503, "this port is switching to beta");
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fence of the switch that gave up is handed back"
    );
    assert!(
        admission.admit(public).is_ok(),
        "and admission is open again with the stream still running"
    );
    release.send(()).unwrap();
    backend.join().unwrap();
    let stream_answer = stream.join().unwrap();
    assert!(
        stream_answer.starts_with("HTTP/1.1 200") && stream_answer.ends_with("0\r\n\r\n"),
        "the stream outlived the fence and was answered whole: {stream_answer}"
    );

    wait_until("the answered stream to reach the archive", PATIENCE, || {
        !host.completions().is_empty()
    });
    assert_eq!(
        host.completions(),
        [admission.epoch()],
        "the completion carries the epoch of the stream, the one the fence left standing"
    );
    assert_eq!(host.switch_calls(), 0, "the drain asked the host nothing");
    drop(admission.admit(public).expect("the endpoint is open"));
    wait_for_release(&admission, "the archived stream to release admission");
}

/// An attempt is never kept without an owner. The leader that walks away **during** a
/// host call that answers `Waiting` has no round left to continue — the round was the leader's
/// loop, and its future is gone. The guard that carried the attempt into the host call settles it
/// as terminal: the switching word for whoever watches it, the fence handed back, and the registry
/// entry removed, so the next request for that target opens a fresh attempt and is served by it.
/// A `Waiting` answer that left the entry `Running` with nobody to continue it made every later
/// request of that target join a ghost, wait out `switch_wait` and answer 503 `model_switching`
/// until the daemon restarted.
#[test]
fn a_walked_away_leader_whose_host_answers_waiting_leaves_no_attempt_behind() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_secs(10),
        switch_retry: Duration::from_millis(100),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    let release = host.park_switch();
    host.switch_waits_for(1);

    // The leader: fenced, and stood inside the host call, which answers `Waiting` when it is let go.
    let leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the round is stood at the host");

    // The client walks away mid-call. The window is the leader's future being gone: hyper's
    // connection task notices the closed socket and drops the request, and the `Leader` guard's
    // `Drop` is what says so to the task that carries the attempt.
    drop(leader);
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(250));
    release.send(()).expect("the parked host call is waiting");
    wait_until(
        "the walked-away attempt's fence to be handed back",
        PATIENCE,
        || admission.phase() == Phase::Loaded,
    );
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        gateway.switch_fences().len(),
        1,
        "the walked-away leader took no second fence: there is no owner left to run a round"
    );

    // The entry is gone, so the next request leads its own attempt and asks the host again. A
    // joiner of a stranded attempt asks nothing and waits out the bound.
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the next request switches on an attempt of its own: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        host.switch_calls(),
        2,
        "the fresh attempt asked the host again"
    );
    assert_eq!(
        recorded(&gateway, "gateway_switched").len(),
        1,
        "and the switch that landed is one lifecycle fact"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the served request to release admission");
}

/// The other outcome of a detached attempt: the host **refused** the switch. The guard
/// that carried the attempt lands the refusal to its watchers, arms the target's window, writes
/// the failure once, hands the fence back and removes the entry: the endpoint is open over the
/// model it never stopped serving, and the next request reads the window — not a 60 s join of an
/// attempt that had already ended.
#[test]
fn a_walked_away_leader_whose_host_refuses_hands_the_fence_back() {
    let (host, admission, _clock, public, _private, gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_secs(10),
        switch_retry: Duration::from_millis(100),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    let release = host.park_switch();
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "beta".into(),
        cause: "the synthetic start failed".into(),
    });

    let leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    drop(leader);
    release.send(()).expect("the parked host call is waiting");
    wait_until(
        "the refused attempt's fence to be handed back",
        PATIENCE,
        || admission.phase() == Phase::Loaded,
    );
    assert_eq!(
        admission.blocked_reason(),
        None,
        "the endpoint the fence found is open again, with its own reason"
    );
    assert!(
        admission.admit(public).is_ok(),
        "the model the port serves was never stopped by a switch that walked away"
    );
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        gateway.switch_fences().len(),
        1,
        "and no round ran after the host returned"
    );
    assert_eq!(
        recorded(&gateway, "gateway_switch_failed").len(),
        1,
        "the detached attempt's refusal is in the log once"
    );

    let response = post(public, "/completion", BETA_REQUEST);
    assert_eq!(
        body_of(&response)["error"]["code"],
        "switch_backoff",
        "the next request reads the window the settled attempt armed: {response}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the settled attempt is the only host call: no second attempt opened at the target"
    );
}

/// R-M3-29, at the port: the host's `prepare_context` reaches the gate's `State` — the real host's
/// generation path confirms the endpoint's activity, its other paths declare it unknown — and the
/// request stood at that door is **running**, which is exactly what a fence drains. A writer that
/// cleared the fence's token there left the endpoint `Stopped` with no owner: the switch was
/// answered 503 `stopped_by_user`, and nothing reopened the port before an explicit launch. The
/// writer records its fact under the fence and the hand-back applies it, so the endpoint that
/// opens is the one the fence found.
#[test]
fn a_confirmed_activity_under_the_fence_hands_the_endpoint_back_open() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_millis(400),
        switch_retry: Duration::from_millis(10),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    host.confirms_activity_when_asked();
    let gate = host.park_prepare();
    let (release, seen, backend) = one_stream_bounded(private, stream_answer("served-alpha"));
    let stream = stream_on_alpha(public);
    wait_until("the stream to stand at the host's door", PATIENCE, || {
        host.prepare_calls() == 1
    });

    let beta = ask_for_beta(public);
    wait_until("the fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    // The parked context call answers — and confirms the activity **under** the standing fence.
    drop(gate);
    seen.recv_timeout(PATIENCE)
        .expect("the stream reached the backend");

    let answer = beta.join().expect("the switch's client is answered");
    assert_gateway_error(&answer, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "model_switching",
        "the drain's bound answers the switching word, not a stop: {answer}"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fence of the switch that gave up is handed back"
    );
    assert_eq!(
        admission.blocked_reason(),
        None,
        "and no `stopped_by_user` word is left on the port"
    );
    assert!(
        admission.admit(public).is_ok(),
        "the endpoint admits again over the stream it drained"
    );
    assert!(
        matches!(
            admission.reserve_switch(public, "beta", None, Duration::ZERO),
            SwitchFence::Fenced(_)
        ),
        "no stale token stands after the hand-back"
    );

    release.send(()).unwrap();
    backend.join().unwrap();
    let stream_answer = stream.join().unwrap();
    assert!(
        stream_answer.starts_with("HTTP/1.1 200") && stream_answer.ends_with("0\r\n\r\n"),
        "the stream the fence drained was answered whole: {stream_answer}"
    );
    assert_eq!(host.switch_calls(), 0, "the drain asked the host nothing");
    drop(admission.admit(public).expect("the endpoint is open"));
    wait_for_release(&admission, "the drained stream to release admission");
}

/// R-M3-32, at the port, on the path that takes a fence over with a **launch**: BC-18's driven
/// shape — the named model's start fails after the stop and the fallback comes up. The activity a
/// running request declared unknown between the fence and that take-over belongs to the endpoint
/// that is gone. Landed on the fallback it is a sticky refusal: the gate says it cannot name what
/// runs, and every later routed switch of that port is answered 503 for the life of the daemon,
/// until an explicit launch. The hand-back of a fence a launch took over drops the fact.
#[test]
fn a_fact_recorded_under_a_fallen_back_fence_leaves_the_port_switchable() {
    let (host, admission, _clock, public, private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_secs(10),
        switch_retry: Duration::from_millis(10),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    host.declares_activity_unknown_when_asked();
    host.switch_falls_back("fixture");
    let gate = host.park_prepare();
    let (release, seen, backend) = one_stream_bounded(private, stream_answer("served-alpha"));
    let stream = stream_on_alpha(public);
    wait_until("the stream to stand at the host's door", PATIENCE, || {
        host.prepare_calls() == 1
    });

    // The fence lands over the running stream; the stream's `prepare_context` answers, and declares
    // its activity unknown **under** that fence (recorded, not written over the word).
    let beta = ask_for_beta(public);
    wait_until("the fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    drop(gate);
    seen.recv_timeout(PATIENCE)
        .expect("the stream reached the backend");
    release.send(()).unwrap();
    backend.join().unwrap();
    let drained = stream
        .join()
        .expect("the drained stream's client is answered");
    assert!(
        drained.starts_with("HTTP/1.1 200"),
        "the stream that wrote the fact was served whole: {drained}"
    );

    // Quiet under the fence, the host is asked once: the named model fails after the stop and the
    // fallback's launch takes the endpoint over. The client reads the fallback's words.
    let answer = beta.join().expect("the fallback's client is answered");
    assert_gateway_error(
        &answer,
        503,
        "beta did not start; this port answers for the fallback fixture",
    );
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "model_unavailable",
        "{answer}"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fallback is serving, and the fence is handed back"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        "fixture",
        "the port answers for the launch that took the fence over"
    );

    // The routed request that follows asks for a switch: the state must be the launch's, with no
    // fact of the gone endpoint left on it.
    let (arrived, served) = answering(private, &served_answer("served-alpha"));
    let response = post(public, "/completion", r#"{"model":"alpha","prompt":"hi"}"#);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the port switches after a take-over, and does not answer the old endpoint's activity: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-alpha", "{response}");
    assert_eq!(
        host.switch_calls(),
        2,
        "the fallback's round and this attempt, one host call each"
    );
    served.join().unwrap();
    drop(arrived);
    drop(admission.admit(public).expect("the endpoint is open"));
    wait_for_release(&admission, "the served request to release admission");
}

/// R-M3-23, the pacing rule: the pause between the rounds of one attempt is clamped to
/// what the switch's own bound has left, and a round whose bound is out asks the host **nothing**
/// — the real host reads the keyring and measures the machine before its `lock_budget` of zero
/// gives up. A bound of 200 ms with a 500 ms pause is one round, one host call, and the endpoint
/// open at the bound.
#[test]
fn the_pacing_never_runs_a_round_past_the_switch_bound() {
    let (host, admission, _clock, public, _private, _gateway) = switch_fixture(Limits {
        switch_wait: Duration::from_millis(200),
        switch_retry: Duration::from_millis(500),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    // A host that never lets the attempt land: only the bound ends it.
    host.switch_waits_for(usize::MAX);

    let response = post(public, "/completion", BETA_REQUEST);

    assert_gateway_error(&response, 503, "this port is switching to beta");
    assert_eq!(
        host.switch_calls(),
        1,
        "the clamped pause leaves no room for a round past the bound"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the last round's fence is handed back at the bound"
    );
    drop(admission.admit(public).expect("the endpoint is open"));
    wait_for_release(&admission, "the attempt's own ticket to be gone");
}

/// R-M3-57, the late **failure**: a host call that returns past its deadline with a refusal the
/// host gave before it stopped anything. The deadline answered the attempt with the switching
/// word and wrote its one event; the call's own return settles the rest exactly once — the fence
/// handed back, the place given back (the refusal stopped nothing), the attempt's own entry
/// removed — and arms the target's window, so the next request for the target is refused with
/// the backoff's word instead of joining the settled attempt or asking the host again.
#[test]
fn a_host_call_that_fails_past_its_deadline_settles_once_and_arms_the_window() {
    let (host, admission, _clock, public, _private, gateway) = switch_fixture(Limits {
        switch_deadline: Duration::from_millis(400),
        ..Limits::DEFAULT
    });
    // The call stands at the host until it is released, and then returns a refusal that stopped
    // nothing: the keyring would not give the credential, so the launch never moved the endpoint.
    let release = host.park_switch();
    host.switch_refused_once(GatewayError::CredentialRefused {
        model: "beta".to_owned(),
        cause: "the keyring would not give it".to_owned(),
    });

    // The leader: routed to `beta`, it fences the endpoint and stands at the parked host call.
    let mut leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the attempt asked the host once");

    // The deadline: the leader's own request gets the switching word, with the 30 s.
    let mut received = Vec::new();
    read_until_closed(&mut leader, &mut received);
    let answered = String::from_utf8_lossy(&received).into_owned();
    assert_gateway_error(&answered, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&answered)["error"]["code"],
        "model_switching",
        "the deadline is the switching word: {answered}"
    );
    assert_eq!(
        header_of(&answered, "retry-after").as_deref(),
        Some("30"),
        "and it says when to ask again: {answered}"
    );

    // The call returns past its deadline with the refusal: the attempt the deadline answered
    // settles the rest once — the fence is handed back to the endpoint the call found.
    release.send(()).expect("the parked call is released");
    wait_until("the fence to be handed back", PATIENCE, || {
        admission.blocked_reason().is_none()
    });

    // The events: the deadline's one, at error past the throttle, and the failure's one of its
    // own — not a second deadline, and not the failure in place of it.
    let events = recorded(&gateway, "gateway_switch_failed");
    assert_eq!(
        events.len(),
        2,
        "one deadline event and one failure event, and nothing else: {events:?}"
    );
    assert_eq!(
        recorded_severity(&gateway, "gateway_switch_failed"),
        vec!["error".to_owned(), "warn".to_owned()],
        "the deadline is the error the arming records, and the failure is the warn the \
         settlement records"
    );
    assert!(
        events.iter().any(|event| event.contains("switch deadline")),
        "one of them names the deadline: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event.contains("could not switch to beta")),
        "and one names the failure: {events:?}"
    );

    // The settlement of the late answer: the refusal stopped nothing, so the place is given
    // back, the attempt's own entry leaves, and the window of the failed target is armed.
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "the refusal stopped nothing: the attempt's place is given back"
    );
    assert_eq!(
        gateway.switch_attempts(),
        Vec::<String>::new(),
        "the settled attempt removed its own entry"
    );
    assert_eq!(
        gateway.switch_windows(),
        vec![format!("{public}:beta")],
        "the failed target's window is armed for the backoff"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the refusal moved no endpoint: the port answers for the model it found"
    );

    // And the next request for the target is refused with the backoff's word: it neither joins
    // the settled attempt nor asks the host again.
    let refused = post(public, "/completion", BETA_REQUEST);
    assert_gateway_error(&refused, 503, "this port failed to start beta recently");
    assert_eq!(
        body_of(&refused)["error"]["code"],
        "switch_backoff",
        "the window the late failure armed answers the next request: {refused}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the backoff refuses before the host is asked again"
    );
    wait_for_release(&admission, "the fence to hold nothing");
}

/// R-M3-57, the late **`Waiting`**: a host call that answers `Waiting` past its deadline. The
/// deadline answered the attempt with the switching word and wrote its one event, and the
/// attempt is settled there — so the late answer settles nothing: no event, no window, the
/// fence handed back, the attempt's own entry removed, and the place given back (a `Waiting`
/// started nothing). The endpoint is open for a request of its own: the next one for the target
/// opens a fresh attempt of its own and is not answered by the settled one.
#[test]
fn a_host_call_that_waits_past_its_deadline_hands_back_and_opens_a_fresh_attempt() {
    let (host, admission, _clock, public, private, gateway) = switch_fixture(Limits {
        switch_deadline: Duration::from_millis(400),
        ..Limits::DEFAULT
    });
    // The call stands at the host until it is released, and then answers `Waiting` once.
    let release = host.park_switch();
    host.switch_waits_for(1);

    // The leader: routed to `beta`, it fences the endpoint and stands at the parked host call.
    let mut leader = post_with_length(public, BETA_REQUEST.len(), BETA_REQUEST.as_bytes());
    wait_until("the leader's fence to land", PATIENCE, || {
        admission.blocked_reason()
            == Some(BlockReason::Switching {
                model: "beta".to_owned(),
            })
    });
    assert_eq!(host.switch_calls(), 1, "the attempt asked the host once");

    // The deadline: the leader's own request gets the switching word, with the 30 s.
    let mut received = Vec::new();
    read_until_closed(&mut leader, &mut received);
    let answered = String::from_utf8_lossy(&received).into_owned();
    assert_gateway_error(&answered, 503, "this port is switching to beta");
    assert_eq!(
        body_of(&answered)["error"]["code"],
        "model_switching",
        "the deadline is the switching word: {answered}"
    );
    assert_eq!(
        header_of(&answered, "retry-after").as_deref(),
        Some("30"),
        "and it says when to ask again: {answered}"
    );

    // The call returns past its deadline with the `Waiting`: the attempt the deadline answered
    // settles nothing of it — the fence is handed back to the endpoint the call found.
    release.send(()).expect("the parked call is released");
    wait_until("the fence to be handed back", PATIENCE, || {
        admission.blocked_reason().is_none()
    });

    // The events: the deadline's one, and nothing else — a `Waiting` is no failure.
    let events = recorded(&gateway, "gateway_switch_failed");
    assert_eq!(
        events.len(),
        1,
        "the deadline is one event, and the late `Waiting` writes none: {events:?}"
    );
    assert_eq!(
        recorded_severity(&gateway, "gateway_switch_failed"),
        vec!["error".to_owned()],
        "the deadline's event is the error past the throttle"
    );
    assert!(
        events[0].contains("switch deadline"),
        "the event names the deadline: {events:?}"
    );

    // The settlement of the late answer: the place is given back (a `Waiting` started nothing),
    // the attempt's own entry leaves, and no window is armed.
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "a `Waiting` started nothing: the attempt's place is given back"
    );
    assert_eq!(
        gateway.switch_attempts(),
        Vec::<String>::new(),
        "the settled attempt removed its own entry"
    );
    assert_eq!(
        gateway.switch_windows(),
        Vec::<String>::new(),
        "a `Waiting` is no failure: no window is armed"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the port answers for the model it found"
    );

    // And the next request for the target opens a fresh attempt of its own: fenced, asked of
    // the host, and served by the switch it made — not answered by the settled one.
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let response = post(public, "/completion", BETA_REQUEST);
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "a fresh attempt switched the endpoint, and the request that named it was served: \
         {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        host.switch_calls(),
        2,
        "the fresh attempt asked the host of its own"
    );
    drop(arrived);
    backend.join().unwrap();
    wait_for_release(&admission, "the served request to release admission");
}
