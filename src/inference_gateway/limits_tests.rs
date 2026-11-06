//! The routing decisions `serve` makes, now separate functions: what the gateway refuses, what it
//! answers itself while the model is not loaded, who may queue, and what it hands the backend.
//! `classify` and the answers of a model that is not loaded come before the body is read, `admit`
//! after it. The order is pinned end to end by
//! `a_slot_change_is_refused_before_admission_while_no_model_is_loaded` and, for the early
//! refusal of a request admission would turn away, by
//! `a_request_that_is_certain_to_be_refused_is_refused_before_its_body_is_read`.
//! The last six tests are the body budget's peak of one request: what a parse of the body
//! **counts** as, charged on top of the body and given back at the end of each part it pays for
//! — with the tree, with the completion, and with the archive's live context (BC-13, R-M3-52,
//! R-M3-53) — and the rule that the room is asked for only where a tree **will** be built, so a
//! request the archive does not serve is never refused for one (R-M3-54). The fixture host charges
//! what the real one does, and prepares a tree only when a test arms it, so the port's accounting
//! of one request's peak is what these tests read; the real host's own ordering is pinned in
//! `supervisor::gateway_host` (`a_request_whose_counted_peak_has_no_room_is_refused_by_the_host`,
//! `the_counted_charge_leaves_with_the_preparation_that_took_it`,
//! `a_host_that_builds_no_tree_asks_for_no_room`).
use super::accept_tests::recorded;
use super::budget::parse_cost;
use super::core_tests::{
    backend_says_ok, host_fixture, host_fixture_with, make_sleeping, post_completion, state_fixture,
};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, exchange, unserved_backend,
};
use super::hardening_tests::header_of;
use super::*;
use crate::hibernation::{BlockReason, Phase};
use crate::testkit::{PATIENCE, TempDir, wait_until};

fn loaded() -> Hibernation {
    state_fixture(Port::from(18_080)).0
}

fn stopped() -> Hibernation {
    let admission = loaded();
    admission.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);
    assert_eq!(admission.phase(), Phase::Stopped);
    admission
}

#[test]
fn classify_refuses_lifecycle_routes_always_and_slot_changes_unless_loaded() {
    let admission = loaded();
    for path in [
        "/unload",
        "/load",
        "/unload/x",
        "/models/load",
        "/models/unload",
        "/models/unload/x",
        "//unload",
        "/models/../unload",
        "/models/%75nload",
    ] {
        assert!(
            matches!(
                classify(&hyper::Method::POST, path, &admission),
                Err(GatewayError::LifecycleOwned)
            ),
            "{path}"
        );
    }
    // A longer word, or the same word elsewhere, is another route.
    for path in ["/unloaded", "/models/reload", "/v1/models/unload"] {
        assert!(
            classify(&hyper::Method::POST, path, &admission).is_ok(),
            "{path}"
        );
    }
    // Another spelling of the same route, or another method for it, is not another route.
    for path in ["/UNLOAD", "/Models/Unload", "/%55nload", "/models\\unload"] {
        assert!(
            matches!(
                classify(&hyper::Method::POST, path, &admission),
                Err(GatewayError::LifecycleOwned)
            ),
            "{path}"
        );
    }
    for method in [
        hyper::Method::GET,
        hyper::Method::PUT,
        hyper::Method::DELETE,
        hyper::Method::PATCH,
        hyper::Method::OPTIONS,
    ] {
        assert!(
            matches!(
                classify(&method, "/models/unload", &admission),
                Err(GatewayError::LifecycleOwned)
            ),
            "{method}"
        );
    }
    // A slot may be changed while the model is loaded, and not otherwise.
    assert!(classify(&hyper::Method::POST, "/slots/0", &admission).is_ok());
    assert!(matches!(
        classify(&hyper::Method::POST, "/slots/0", &stopped()),
        Err(GatewayError::SlotMutationNeedsLoaded)
    ));
    assert!(classify(&hyper::Method::GET, "/slots", &stopped()).is_ok());
}

#[test]
fn serve_admits_only_inference_requests() {
    let admission = loaded();
    let port = Port::from(18_080);

    let permit = routing::admit(
        &hyper::Method::POST,
        "/v1/chat/completions",
        port,
        &admission,
        None,
    );
    assert!(permit.unwrap().is_some());
    assert!(
        routing::admit(&hyper::Method::POST, "/tokenize", port, &admission, None)
            .unwrap()
            .is_none()
    );
    assert!(
        routing::admit(&hyper::Method::GET, "/v1/models", port, &admission, None)
            .unwrap()
            .is_none()
    );
}

/// The read the gateway answers itself **because the model is not loaded**: its health. The model
/// list is not one of these — BC-05 moved it to `model_list`, which answers in every phase, and
/// `unloaded_reply` has no list in it: a port that answered the list of a launch it remembers
/// would publish a model it is not running.
#[test]
fn serve_answers_health_itself_while_the_model_is_not_loaded() {
    let admission = stopped();

    let health = unloaded_reply(&hyper::Method::GET, "/health", &admission).unwrap();
    assert_eq!(health.status(), 200);
    assert!(
        unloaded_reply(&hyper::Method::GET, "/v1/models", &admission).is_none(),
        "the model list is `model_list`'s answer, in every phase, not this one"
    );
    // Anything else is the backend's, or a 503 when there is none to wait for.
    assert!(unloaded_reply(&hyper::Method::GET, "/props", &admission).is_none());
    assert!(unloaded_reply(&hyper::Method::POST, "/health", &admission).is_none());
    // A loaded model answers for itself.
    assert!(unloaded_reply(&hyper::Method::GET, "/health", &loaded()).is_none());
}

#[test]
fn serve_refuses_with_503_only_when_no_model_is_loading_or_loaded() {
    assert_eq!(unavailable_reply(&stopped()).unwrap().status(), 503);
    assert!(unavailable_reply(&loaded()).is_none());
}

#[test]
fn serve_sends_the_backend_the_origin_form_without_hop_headers() {
    let request = Request::post("http://127.0.0.1:18080/v1/chat/completions?stream=true")
        .header("connection", "keep-alive, x-private")
        .header("x-private", "1")
        .header("transfer-encoding", "chunked")
        .header("authorization", "Bearer key")
        .header("host", "model.local")
        .body(())
        .unwrap();
    let (parts, ()) = request.into_parts();

    let forwarded = super::forward::backend_request(
        parts,
        Held::new(Bytes::from_static(b"{}"), None),
        &Auth::open(),
    )
    .unwrap();

    assert_eq!(
        forwarded.uri().to_string(),
        "/v1/chat/completions?stream=true"
    );
    let headers = forwarded.headers();
    assert!(headers.get("connection").is_none());
    assert!(headers.get("x-private").is_none(), "named by Connection");
    assert!(headers.get("transfer-encoding").is_none());
    assert_eq!(headers["authorization"], "Bearer key");
    assert_eq!(headers["host"], "model.local");
}

/// `POST /slots/..` is an inference request to `admit` (an unknown POST dialect is admitted), so
/// the refusal "a slot is only changed on a loaded model" is only what a client sees when
/// `serve` classifies before it admits. Admission first would answer the phase's own refusal
/// (stopped, blocked) or take a queue ticket (asleep).
#[test]
fn a_slot_change_is_refused_before_admission_while_no_model_is_loaded() {
    type Settle = fn(&Hibernation, &Mutex<Duration>);
    let cases: [(&str, Phase, Settle); 3] = [
        ("stopped", Phase::Stopped, |admission, _| {
            admission.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);
        }),
        ("leased", Phase::Leased, |admission, _| {
            admission.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
        }),
        ("asleep", Phase::Sleeping, |admission, clock| {
            make_sleeping(admission, clock);
        }),
    ];
    for (name, phase, settle) in cases {
        let (_host, admission, clock, public, private, _gateway) = host_fixture();
        let backend = unserved_backend(private);
        settle(&admission, &clock);
        assert_eq!(admission.phase(), phase, "{name}");

        let response = exchange(
            public,
            b"POST /slots/0?action=save HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        );

        assert_gateway_error(
            &response,
            503,
            "native slot mutation requires an already loaded backend",
        );
        assert_eq!(admitted(&admission), 0, "{name}: no request stays admitted");
        assert_eq!(
            admission.phase(),
            phase,
            "{name}: nothing woke or changed the model"
        );
        assert_untouched(&backend);
    }
}

/// BC-13, at the port, with the real ordering of the real host: the body is **counted** and the
/// room for the counted peak is taken **before** the preparation parses, so the budget can be read
/// while the tree stands; the tree's room is given back when the preparation ends; and the room of
/// the identity that outlives the tree rides the request's completion, and leaves only when the
/// response has drained.
///
/// The fixture host charges what the real one does — [`ContextRequest::count`] and
/// [`ContextRequest::room`] on the request's own reservation — so what these tests read is the
/// port's accounting of one request's peak: the body's bytes, and the counted shape of what a
/// parse of them builds.
#[test]
fn the_parse_allowance_is_released_when_the_context_is_prepared() {
    let body = format!(
        r#"{{"messages":[{{"role":"user","content":"{}"}}]}}"#,
        "u".repeat(200)
    );
    let room = 32 * 1024;
    let (host, admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: room,
        body_peer_budget: room,
        ..Limits::DEFAULT
    });
    let temp = TempDir::new("parse-allowance");
    host.prepares_a_conversation(temp.path());
    let gate = host.park_prepare();
    let backend = backend_says_ok(private);
    let counted =
        parse_cost::count(body.as_bytes(), "/completion").expect("the body is one JSON document");
    assert!(
        counted.peak() > body.len(),
        "the peak of a parse is more than the bytes it parses: counted {} for a body of {}",
        counted.peak(),
        body.len()
    );
    let client = std::thread::spawn({
        let body = body.clone();
        move || post_completion(public, "", &body)
    });

    // The host stands at the door with the tree: the body and the whole of its counted peak.
    wait_until("the host to stand at the parse", PATIENCE, || {
        host.prepare_calls() == 1
    });
    assert_eq!(
        gateway.body_bytes_held(),
        2 * body.len() + counted.peak(),
        "the queued body, the host's own copy of the bytes it is parsing, and the counted peak of \
         the parse: one request, on one budget"
    );

    // The preparation ends here: the tree's room goes with the tree, and what is left standing is
    // the identity the request's completion carries, on top of the body the backend has not taken
    // yet. The release is an event on a blocking thread, so it is waited for; the number can only
    // come down from here.
    drop(gate);
    let answer = client.join().expect("the client was answered");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    backend.join().unwrap();
    // The completion is the drain's own step, recorded on a blocking thread **after** the answer
    // reached the client: a test that reads it at once races the hand-back. It can only arrive
    // from here, and it arrives in milliseconds.
    wait_until(
        "the answered request's completion to reach the host",
        PATIENCE,
        || host.completions().len() == 1,
    );
    assert_eq!(
        host.completions(),
        vec![admission.epoch()],
        "the request the host prepared a conversation for, completed at its own epoch"
    );
    // The response has drained, the completion is dropped, and the identity's charge left with it:
    // the last byte this request promised is handed back.
    wait_until(
        "the answered request to give its body and its identity back",
        PATIENCE,
        || gateway.body_bytes_held() == 0,
    );
}

/// A body the budget will not pay for is **refused, not skipped** (R-M3-53): the counted peak has
/// no room, so the request never reaches the backend, the host prepares nothing, and the answer is
/// the 503 of a full budget with the body-budget code and `Retry-After: 1`. Nothing is left
/// standing charged, and the budget's own event is the record.
#[test]
fn a_huge_body_leaves_no_parsed_tree_behind_it() {
    let body = format!(
        r#"{{"messages":[{{"role":"user","content":"{}"}}]}}"#,
        "u".repeat(300)
    );
    // Room for the body and for less than its counted peak: the peak is the part that does not fit.
    let counted =
        parse_cost::count(body.as_bytes(), "/completion").expect("the body is one JSON document");
    let room = body.len() + counted.peak() - 1;
    let (host, _admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: room,
        body_peer_budget: room,
        ..Limits::DEFAULT
    });
    let temp = TempDir::new("parse-allowance");
    host.prepares_a_conversation(temp.path());
    let backend = unserved_backend(private);

    let answer = post_completion(public, "", &body);

    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "body_buffer_full",
        "the counted peak has no room: {answer}"
    );
    assert_eq!(
        header_of(&answer, "retry-after").as_deref(),
        Some("1"),
        "the room is soon free again: {answer}"
    );
    assert_untouched(&backend);
    assert_eq!(
        host.prepare_calls(),
        1,
        "the host was asked, counted the body, and refused the room for it"
    );
    assert!(
        host.completions().is_empty(),
        "and it prepared no conversation: the tree was refused, so it was never built"
    );
    assert_eq!(
        gateway.body_bytes_held(),
        0,
        "the answered request leaves no allowance standing: a tree that was never built charges \
         nothing, and its body leaves with the request"
    );
    assert_eq!(
        recorded(&gateway, "gateway_body_budget_full").len(),
        1,
        "the budget's own event is what the operator sees"
    );
}

/// R-M3-54: the tree room is taken **only when the host will build the tree**. The launch/caching
/// decision — hibernation on, a backend whose context is prepared — comes first, as it did in
/// `b01221f`, and a request the archive does not serve is never refused for a tree it will not
/// stand up: here the fixture host prepares no conversation, which is its mirror of the policy
/// being off (the default) and of a backend without preparation, and a body whose counted peak the
/// budget would not fit is **answered 200** by the backend. Its bytes are still charged as a body:
/// the same request, on a budget one byte under the body alone, is the 503 of a full budget.
#[test]
fn a_request_that_builds_no_tree_is_not_refused_for_tree_room() {
    let body = format!(
        r#"{{"messages":[{{"role":"user","content":"{}"}}]}}"#,
        "u".repeat(300)
    );
    let counted =
        parse_cost::count(body.as_bytes(), "/completion").expect("the body is one JSON document");
    // Room for the body, and for one byte less than the body plus its counted peak: the shape
    // `a_huge_body_leaves_no_parsed_tree_behind_it` refuses when a tree is to be built.
    let room = body.len() + counted.peak() - 1;
    let (host, _admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: room,
        body_peer_budget: room,
        ..Limits::DEFAULT
    });
    let backend = backend_says_ok(private);

    let answer = post_completion(public, "", &body);

    assert!(
        answer.starts_with("HTTP/1.1 200"),
        "no tree, no refusal: {answer}"
    );
    assert_eq!(
        host.prepare_calls(),
        1,
        "the host was asked, and built no tree for the request"
    );
    backend.join().unwrap();
    // The completion, if the host handed one out, is drained; the body leaves with the request.
    wait_until("the served request to give its body back", PATIENCE, || {
        gateway.body_bytes_held() == 0
    });

    // The same request on a budget that will not hold **its body**: the body's own 503, which the
    // parse allowance has nothing to do with.
    let (_host, _admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: body.len() - 1,
        body_peer_budget: body.len() - 1,
        ..Limits::DEFAULT
    });
    let backend = unserved_backend(private);

    let answer = post_completion(public, "", &body);

    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert_eq!(
        body_of(&answer)["error"]["code"],
        "body_buffer_full",
        "a body is still a body: {answer}"
    );
    assert_untouched(&backend);
    wait_until("the refused body to give its bytes back", PATIENCE, || {
        gateway.body_bytes_held() == 0
    });
}

/// The shape that broke a fixed multiplier: two bytes of text behind one node's whole slot. A body of
/// many tiny nodes is charged by its **nodes**, and a budget of a whole MiB — more than eight
/// times this body, the multiplier's arithmetic — turns it away. The same bytes as one long
/// string pass the same budget: the charge is of the shape, not of the length.
#[test]
fn a_body_of_many_tiny_nodes_is_charged_by_its_nodes() {
    let many = format!(r#"{{"messages":[{}]}}"#, vec!["0"; 40_000].join(",")).into_bytes();
    let text = format!(r#"{{"messages":"{}"}}"#, "0".repeat(many.len() - 15)).into_bytes();
    assert_eq!(many.len(), text.len());
    let budget = 1024 * 1024;
    assert!(
        budget > 8 * many.len(),
        "the budget is the one a fixed 8x of this body would have passed"
    );
    assert!(
        parse_cost::count(&many, "/completion")
            .expect("the body is one JSON document")
            .peak()
            > budget - many.len(),
        "the counted peak of 40 000 nodes does not fit beside its body"
    );
    assert!(
        parse_cost::count(&text, "/completion")
            .expect("the body is one JSON document")
            .peak()
            < budget - text.len(),
        "the same bytes as one string do"
    );

    // The node-heavy body is refused at the port; the string body of the same size is served.
    for (body, served) in [(&many, false), (&text, true)] {
        let (host, _admission, _clock, public, private, gateway) = host_fixture_with(Limits {
            body_budget: budget,
            body_peer_budget: budget,
            ..Limits::DEFAULT
        });
        let temp = TempDir::new("counted-shape");
        host.prepares_a_conversation(temp.path());
        let body = String::from_utf8(body.clone()).unwrap();

        if served {
            let backend = backend_says_ok(private);
            let answer = post_completion(public, "", &body);
            assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
            backend.join().unwrap();
        } else {
            let backend = unserved_backend(private);
            let answer = post_completion(public, "", &body);
            assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
            assert_eq!(body_of(&answer)["error"]["code"], "body_buffer_full");
            assert_untouched(&backend);
        }
        wait_until(
            "the request to give the whole budget back",
            PATIENCE,
            || gateway.body_bytes_held() == 0,
        );
    }
}

/// The parse allowance is not a second reservation, and that is the whole of its point: the cap
/// and the share of one address bound a request's body and its counted peak **together**, by one
/// holder, which gives back the parts at the end of what each of them pays for. A second
/// reservation would give one address two allowances to fill and a request two places to be
/// refused at.
#[test]
fn a_queued_body_and_its_allowance_share_one_reservation() {
    let address = IpAddr::from([10, 0, 0, 1]);
    let body = br#"{"messages":[{"role":"user","content":"hi"},{"role":"user","content":"ho"}]}"#;
    let counted = parse_cost::count(body, "/completion").expect("the body is a document");
    let (tree, completion, archive) = counted.parts();
    assert_eq!(
        tree + completion + archive,
        counted.peak(),
        "the peak is the parts, and the parts are what the three owners hand back"
    );

    // A queued body with a share no larger than the body: the counted peak of its parse does not
    // fit on top of it, and the refusal takes nothing — the body keeps what it had, and nobody
    // keeps a second share.
    let tight = BodyBudget::with_share(10_000, body.len());
    let held = tight.reserve_for(body.len(), Some(address)).unwrap();
    let refused = held.allowance().room(&counted);
    assert!(
        matches!(refused, Err(GatewayError::BodyShareFull)),
        "{refused:?}: the peak is charged against the body's own share"
    );
    assert_eq!(
        tight.in_use(),
        body.len(),
        "a refusal of the peak charges no part of it"
    );
    assert_eq!(
        tight.addresses_holding(),
        1,
        "one holder of the address's share, not two"
    );

    // The same request on a budget that has room for the peak of the two: one holder, and the
    // address's share is the sum.
    let roomy =
        BodyBudget::with_share(counted.peak() + body.len() * 2, counted.peak() + body.len());
    let queued = roomy.reserve_for(body.len(), Some(address)).unwrap();
    let mut room = queued.allowance().room(&counted).unwrap();
    assert_eq!(
        roomy.in_use(),
        body.len() + counted.peak(),
        "the body and its counted peak, as one request"
    );
    assert_eq!(roomy.held_by(address), body.len() + counted.peak());
    assert_eq!(roomy.addresses_holding(), 1, "and it is one address");

    // The three parts leave at the ends of the three things they pay for, and the body's own
    // bytes stay with the body until the request is over.
    drop(room.tree().expect("the tree's room, once"));
    assert_eq!(roomy.in_use(), body.len() + completion + archive);
    drop(room.completion().expect("the completion's room, once"));
    assert_eq!(roomy.in_use(), body.len() + archive);
    // Dropping the token is the archive's release: the live context the token paid for is gone.
    drop(room.archive().expect("the archive's room, once"));
    drop(room);
    assert_eq!(
        roomy.in_use(),
        body.len(),
        "the identity's room leaves with it"
    );
    drop(queued);
    assert_eq!(roomy.in_use(), 0, "and the body's with the reservation");
    assert_eq!(roomy.addresses_holding(), 0);

    // The tight budget's request ends the same way, with no part of a peak ever charged.
    drop(held);
    assert_eq!(tight.in_use(), 0);
    assert_eq!(tight.addresses_holding(), 0);
}

/// The host's step owns a clone of the body, and a blocking step is not cancelled by the death of
/// the future that asked for it: a client that resets its connection while the host stands at the
/// lifecycle lock leaves its own reservation behind. So the step carries a guard of the body's
/// bytes, taken before the hop (I-5): the bytes the host is parsing are charged by the thread that
/// holds them, and the charge leaves with the last byte of them — which is what a request the
/// client walked away from ends with, and what keeps a later body from that address out of a
/// budget someone left standing.
#[test]
fn the_body_the_host_holds_is_charged_by_the_step_that_holds_it() {
    let body = format!(
        r#"{{"messages":[{{"role":"user","content":"{}"}}]}}"#,
        "u".repeat(400)
    );
    let room = 64 * 1024;
    let (host, _admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: room,
        body_peer_budget: room,
        ..Limits::DEFAULT
    });
    let temp = TempDir::new("client-gone");
    host.prepares_a_conversation(temp.path());
    let gate = host.park_prepare();
    // Nothing to dial: the request that outlives its client is answered by the port, not by a
    // backend, and its own reservation is the thing that goes away with it.
    let backend = unserved_backend(private);

    use std::io::Write;
    use std::net::Shutdown;
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    write!(
        client,
        "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();

    // The whole body is in and the host is standing at the preparation, with the bytes in its
    // hands. They are charged **twice**: the request's own reservation, and the guard of the step
    // that owns the copy it is parsing — beside the counted peak of the parse itself.
    let counted =
        parse_cost::count(body.as_bytes(), "/completion").expect("the body is one JSON document");
    wait_until("the host to stand at the parse", PATIENCE, || {
        host.prepare_calls() == 1
    });
    assert_eq!(
        gateway.body_bytes_held(),
        2 * body.len() + counted.peak(),
        "the body of a request at the host's door is charged by the step that holds it"
    );

    // The client is gone: the connection ends, the request's future is dropped at its `.await`,
    // and its reservation with it. The step keeps its guard until it has parsed and answered.
    client.shutdown(Shutdown::Write).unwrap();
    drop(client);
    drop(gate);

    // The step ends: its guard is given back with the bytes it paid for, the tree's room with the
    // tree, and the budget is empty again. A request the client abandoned leaves nothing of
    // itself charged.
    assert_untouched(&backend);
    crate::testkit::wait_for_describing(
        "the abandoned request to give everything back",
        PATIENCE,
        || {
            let held = gateway.body_bytes_held();
            (held == 0).then_some(()).ok_or(format!("{held} held"))
        },
    );
}
