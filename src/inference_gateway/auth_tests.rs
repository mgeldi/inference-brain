//! T-043 core (R-1, R-8): the token, the Host and the Origin of every request of the public
//! port, checked **after the head and before the body is read**, and the gateway's own token
//! never reaching the backend.
//!
//! BC-11: a request the port will not serve is answered 401 `not_authorised` (no token, a foreign
//! token) or 403 `host_forbidden` (a `Host` that names no allowed address, an `Origin` that names
//! one — R-M3-39), and its body is never read: the body budget, the queue and the model see only
//! requests that came through. R-8: every peer of the port presents the token, the clients on this
//! machine included. R-M3-37 (BC-22 unchanged): `x-inference-brain-override` is ignored on the
//! public port **with the token as without it** — the preflight's only door is `ib switch
//! --override` on the control socket — and the gateway strips the header before forwarding. The
//! gateway strips its own `Authorization` value before forwarding; every other value reaches the
//! backend unchanged (pinned beside the 50k upload by `the_gateway_token_never_reaches_the_backend`).
//! A non-loopback bind without a token is not published (D-003), and the rejections reach the
//! event log as `gateway_auth_rejected` and `gateway_host_forbidden`, throttled by the notices
//! gate. No event, answer, log line or document ever carries the token's value.

use super::accept_tests::recorded;
use super::core_tests::{FakeHost, state_holding};
use super::failure_tests::{
    assert_gateway_error, assert_untouched, body_of, connect, exchange, post_with_length,
    read_until_closed, scripted_backend, unserved_backend,
};
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing_tests::{json_answer, routable_view, switched_view};
use super::*;
use crate::telemetry::EventLog;
use crate::testkit::{Bound, PATIENCE};
use std::io::Write;

/// The token of these fixtures: a synthetic value, never a real secret (the whole file is
/// fixture text; a generated token is the daemon's test, `daemon::gateway_token`).
pub(super) const TOKEN: &str = "synthetic-gateway-token-8f3c";
/// The bearer value a client of these fixtures sends when it is authorised.
const BEARER: &str = "Bearer synthetic-gateway-token-8f3c";
/// A catalog model the routed-switch tests ask for.
const BETA_REQUEST: &str = r#"{"model":"beta","prompt":"hi"}"#;

/// One request of these tests: `path`, `Host`, one optional `Authorization`, and any extra
/// headers, with `body` declared after them.
struct Ask<'a> {
    method: &'a str,
    path: &'a str,
    host: &'a str,
    authorization: Option<&'a str>,
    extra: &'a [(&'a str, &'a str)],
    body: &'a str,
}

/// The gateway's answer to one [`Ask`].
fn request(public: Port, ask: &Ask<'_>) -> String {
    let Ask {
        method,
        path,
        host,
        authorization,
        extra,
        body,
    } = ask;
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n");
    if let Some(value) = authorization {
        head.push_str(&format!("Authorization: {value}\r\n"));
    }
    for (name, value) in *extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    exchange(public, head.as_bytes())
}

/// A gateway on a loopback bind over a `FakeHost`, serving the requests of a loaded model with
/// the auth policy `auth`.
pub(super) fn auth_fixture(
    auth: Arc<Auth>,
) -> (Arc<FakeHost>, Arc<GatewayPorts>, Hibernation, Port, Port) {
    auth_fixture_with(Limits::DEFAULT, auth)
}
fn auth_fixture_with(
    limits: Limits,
    auth: Arc<Auth>,
) -> (Arc<FakeHost>, Arc<GatewayPorts>, Hibernation, Port, Port) {
    // The claimed pair, kept on the pool: this fixture's tests bind the backend port the gateway
    // derives from the public one (`head_reading_backend`), so that number is settled at the
    // draw, in a slice this process claims and marked for the rest of its life.
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let private = private_port(public).unwrap();
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway = GatewayPorts::with_auth(&host, events, admission.clone(), limits, auth).unwrap();
    gateway.ensure(public).expect("the fixture gateway listens");
    (host, gateway, admission, public, private)
}
pub(super) fn token_auth() -> Arc<Auth> {
    Auth::token(
        GatewayToken::new(TOKEN.into()),
        vec!["gw.example".to_owned()],
    )
}

/// A backend on `private` that serves `connections` requests: it hands each connection's
/// request head to the returned channel and answers `answer`.
pub(super) fn head_reading_backend(
    private: Port,
    answer: &str,
    connections: usize,
) -> std::sync::mpsc::Receiver<String> {
    let answer = answer.to_owned();
    let (sent, heads) = std::sync::mpsc::channel();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, private.get())).unwrap();
    std::thread::spawn(move || {
        for _ in 0..connections {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(PATIENCE)).unwrap();
            let (head, _body) =
                crate::testkit::read_head_and_body(&mut std::io::BufReader::new(&mut stream));
            // best effort: a test that has the head and stopped looking needs no report
            let _ = sent.send(head);
            stream.write_all(answer.as_bytes()).unwrap();
            stream.flush().unwrap();
        }
    });
    heads
}

/// The answer of a backend that serves the id `served-beta`, in the shape the verified path reads.
fn beta_answer() -> String {
    json_answer(
        r#"{"id":"chatcmpl-1","object":"text_completion","model":"served-beta","choices":[]}"#,
    )
}

/// BC-11, R-8, and the docs' sentence "when a token is required to use the port, it must be
/// checked before the body is read": a request that presents nothing is answered 401
/// `not_authorised` from its head; the declared body is never read, the budget holds nothing,
/// the backend is never dialed, and the answer carries the bearer challenge.
#[test]
fn a_request_without_the_token_is_refused_before_the_body_is_read() {
    let (_host, gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);

    // The shape of the suite's own early refusals (`post_with_length` + `read_until_closed`
    // in `failure_tests`): the head declares 100 kB of body and no byte of it arrives, the
    // connection stays open. A gateway that answered only after the upload ends leaves this
    // read at its deadline; this one answers 401 from the head (BC-11), and the budget, the
    // admission queue and the backend never see the request.
    let mut client = post_with_length(public, 100_000, b"");
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    let response = String::from_utf8_lossy(&received).into_owned();

    assert_gateway_error(&response, 401, "this port demands a bearer token");
    assert_eq!(body_of(&response)["error"]["code"], "not_authorised");
    assert_eq!(
        header_of(&response, "www-authenticate").as_deref(),
        Some("Bearer"),
        "a 401 names the scheme a client answers it with"
    );
    assert!(
        !response.contains(TOKEN),
        "the refusal never prints the token: {response}"
    );
    assert_eq!(
        gateway.body_bytes_held(),
        0,
        "the body of a refused request is not read"
    );
    assert_untouched(&backend);
    let notices = recorded(&gateway, "gateway_auth_rejected");
    assert!(!notices.is_empty(), "the refusal reaches the event log");
}

/// A foreign bearer value is the same refusal: the check is against this port's token, not
/// against "any bearer value".
#[test]
fn a_foreign_token_is_refused_as_a_missing_one_is() {
    let (_host, _gateway, _admission, public, _private) = auth_fixture(token_auth());

    let response = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: Some("Bearer not-the-gateway-token"),
            extra: &[],
            body: "{}",
        },
    );

    assert_gateway_error(&response, 401, "this port demands a bearer token");
    assert_eq!(body_of(&response)["error"]["code"], "not_authorised");
}

/// Every route of the port is behind the token, the reads the gateway answers itself included
/// (R-8: every peer of the public port, loopback included): health, the model list, an inference
/// POST. With the token, the same routes run.
#[test]
fn the_token_is_required_on_every_route_of_the_public_port() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let heads = head_reading_backend(
        private,
        &json_answer(r#"{"id":"x","object":"text_completion","model":"fixture","choices":[]}"#),
        5,
    );

    for (method, path) in [
        ("GET", "/health"),
        ("GET", "/v1/models"),
        // The port's own subtree is a route of the public port too (M-5): the head check is
        // structurally first, and this is the regression insurance that it stays so.
        ("GET", "/v1/models/alpha"),
        ("POST", "/completion"),
    ] {
        let response = request(
            public,
            &Ask {
                method,
                path,
                host: "127.0.0.1",
                authorization: None,
                extra: &[],
                body: "{}",
            },
        );
        assert_eq!(
            response.split_whitespace().next().unwrap_or(""),
            "HTTP/1.1",
            "{method} {path}: {response}"
        );
        assert_gateway_error(&response, 401, "this port demands a bearer token");
    }
    // The same routes with the token run: the POST reaches the backend (the read of `/health`
    // with a loaded model is proxied as it has always been).
    let response = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: Some(BEARER),
            extra: &[],
            body: r#"{"prompt":"hi"}"#,
        },
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    heads.recv_timeout(PATIENCE).unwrap();
}

/// The gateway strips its own token from `Authorization` before forwarding: the backend reads
/// every other value the client sent, unchanged, and never the gateway's.
#[test]
fn the_gateway_token_never_reaches_the_backend() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let heads = head_reading_backend(
        private,
        &json_answer(r#"{"id":"x","object":"text_completion","model":"fixture","choices":[]}"#),
        5,
    );

    let response = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: Some(BEARER),
            extra: &[("Authorization", "Bearer client-key")],
            body: r#"{"prompt":"hi"}"#,
        },
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let head = heads.recv_timeout(PATIENCE).unwrap().to_ascii_lowercase();
    assert!(
        !head.contains(TOKEN.to_ascii_lowercase().as_str()),
        "the gateway's token never reaches the backend: {head}"
    );
    assert!(
        head.contains("authorization: bearer client-key"),
        "the client's own authorization value reaches the backend unchanged: {head}"
    );
}

/// BC-11, DNS-rebinding protection (stated against the HTTP/1.1-only gate): the `Host` of a
/// request must name the bound host, a loopback name, the `host:port` form, or an entry of
/// `gateway_allowed_hosts` — anything else is 403 `host_forbidden`, and the body is not read.
#[test]
fn a_host_header_that_is_not_the_bound_address_is_refused() {
    let (_host, gateway, _admission, public, private) = auth_fixture(token_auth());
    let heads = head_reading_backend(
        private,
        &json_answer(r#"{"id":"x","object":"text_completion","model":"fixture","choices":[]}"#),
        5,
    );

    for foreign in [
        "evil.example",
        "fixture",
        "10.0.0.8",
        "localhost.evil.example",
    ] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: foreign,
                authorization: Some(BEARER),
                extra: &[],
                body: r#"{"prompt":"hi"}"#,
            },
        );
        assert_gateway_error(
            &response,
            403,
            "the Host or Origin of this request names no address of this port",
        );
        assert_eq!(body_of(&response)["error"]["code"], "host_forbidden");
    }
    // The names that pass: the bound host, a loopback name, the host:port form, an allowed
    // host (case-free). The refusal and the accept are each the gateway's own rule.
    for allowed in [
        "127.0.0.1",
        "localhost",
        "gw.example",
        "GW.Example",
        &format!("127.0.0.1:{}", public.get()),
    ] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: allowed,
                authorization: Some(BEARER),
                extra: &[],
                body: r#"{"prompt":"hi"}"#,
            },
        );
        assert!(
            response.starts_with("HTTP/1.1 200"),
            "Host: {allowed} is one of this port's addresses: {response}"
        );
        heads.recv_timeout(PATIENCE).unwrap();
    }
    let notices = recorded(&gateway, "gateway_host_forbidden");
    assert!(!notices.is_empty(), "a foreign Host reaches the event log");
}

/// R-M3-39: a request that carries an `Origin` must name an allowed host — the same rule as
/// `Host` — or it is 403 `host_forbidden`. A request without `Origin` (every non-browser
/// client) is not refused for that. The gateway answers no CORS preflight: `OPTIONS` rides the
/// existing method path (no `Access-Control-*` headers).
/// `gateway_auth = off` drops the token and nothing else: a loopback port without a token is
/// what a DNS-rebinding page aims at, so a foreign `Host` or `Origin` is refused there too,
/// while the loopback names, the bound host and an allowed name pass without a token.
#[test]
fn with_the_token_off_a_foreign_host_or_origin_is_still_refused() {
    let auth = Auth::open_allowing(vec!["gw.example".to_owned()]);
    let (_host, _gateway, _admission, public, private) = auth_fixture(auth);
    let heads = head_reading_backend(
        private,
        &json_answer(r#"{"id":"x","object":"text_completion","model":"fixture","choices":[]}"#),
        2,
    );
    let foreign_host = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "evil.example",
            authorization: None,
            extra: &[],
            body: r#"{"prompt":"hi"}"#,
        },
    );
    assert_gateway_error(
        &foreign_host,
        403,
        "the Host or Origin of this request names no address of this port",
    );
    let foreign_origin = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: None,
            extra: &[("Origin", "http://evil.example")],
            body: r#"{"prompt":"hi"}"#,
        },
    );
    assert_gateway_error(
        &foreign_origin,
        403,
        "the Host or Origin of this request names no address of this port",
    );
    for allowed in ["127.0.0.1", "gw.example"] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: allowed,
                authorization: None,
                extra: &[],
                body: r#"{"prompt":"hi"}"#,
            },
        );
        assert!(
            response.starts_with("HTTP/1.1 200"),
            "{allowed}: {response}"
        );
        heads.recv_timeout(PATIENCE).unwrap();
    }
}

#[test]
fn a_foreign_origin_is_refused() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let heads = head_reading_backend(
        private,
        &json_answer(r#"{"id":"x","object":"text_completion","model":"fixture","choices":[]}"#),
        5,
    );

    for foreign in ["http://evil.example", "http://10.0.0.8:8081", "null"] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: "127.0.0.1",
                authorization: Some(BEARER),
                extra: &[("Origin", foreign)],
                body: r#"{"prompt":"hi"}"#,
            },
        );
        assert_gateway_error(
            &response,
            403,
            "the Host or Origin of this request names no address of this port",
        );
        assert_eq!(body_of(&response)["error"]["code"], "host_forbidden");
    }
    for allowed in [
        "http://127.0.0.1:8081",
        "http://localhost:3000",
        "http://gw.example",
    ] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: "127.0.0.1",
                authorization: Some(BEARER),
                extra: &[("Origin", allowed)],
                body: r#"{"prompt":"hi"}"#,
            },
        );
        assert!(
            response.starts_with("HTTP/1.1 200"),
            "{allowed}: {response}"
        );
        heads.recv_timeout(PATIENCE).unwrap();
    }
    // No Origin at all: not a browser, not refused.
    let response = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: Some(BEARER),
            extra: &[],
            body: r#"{"prompt":"hi"}"#,
        },
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    // A preflight is not a CORS answer: the gateway sends no `Access-Control-*` header.
    let options = request(
        public,
        &Ask {
            method: "OPTIONS",
            path: "/v1/chat/completions",
            host: "127.0.0.1",
            authorization: Some(BEARER),
            extra: &[("Origin", "http://127.0.0.1:3000")],
            body: "",
        },
    );
    let lower = options.to_ascii_lowercase();
    assert!(!lower.contains("access-control"), "{options}");
}

/// D-003 (BC-11): LAN exposure is explicit — a non-loopback bind of the public port without a
/// token is **not published**. The listener is never made, the port stays closed, and the
/// refusal names the key that opens the door. With a token, the same bind is published.
#[test]
fn a_public_bind_without_a_token_is_not_published() {
    // The loopback port the kernel bound, which the gateway takes over after the refused bind.
    let bound = Bound::bind();
    let public = bound.port();
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway =
        GatewayPorts::with_auth(&host, events, admission, Limits::DEFAULT, Auth::open()).unwrap();
    let listen = Listen {
        public_host: "0.0.0.0".to_owned(),
        public_port: public,
    };

    let refused = gateway.ensure_listen(&listen);

    assert!(
        matches!(&refused, Err(ListenError::NotPublished { host }) if host == "0.0.0.0"),
        "an open port on the world is not published: {refused:?}"
    );
    let text = refused
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        text.contains("gateway_auth"),
        "the refusal names the key that opens the door: {text}"
    );
    // A loopback bind of the same open gateway is published: `off` is honoured there.
    let loopback = gateway.serve_on(bound.into_listener(), "127.0.0.1", public);
    assert!(loopback.is_ok(), "the loopback bind stands: {loopback:?}");
}

/// The same gateway, asked for the non-loopback bind with a token, publishes it: the rule is
/// "a token, explicitly", not "never on the world".
#[test]
fn a_public_bind_with_a_token_is_published() {
    // The world bind at a port the kernel chose and bound on `0.0.0.0`.
    let standing = Bound::on("0.0.0.0");
    let public = standing.port();
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway =
        GatewayPorts::with_auth(&host, events, admission, Limits::DEFAULT, token_auth()).unwrap();

    let bound = gateway.serve_on(standing.into_listener(), "0.0.0.0", public);

    assert!(bound.is_ok(), "a token publishes the bind: {bound:?}");
    assert!(
        gateway.dto(None).lan_exposed,
        "the read says the port stands on the world"
    );
}

/// R-M3-37 (BC-22 unchanged): the client's `x-inference-brain-override` header is ignored on
/// the public port **with the token as without it** — the preflight's only door is
/// `ib switch --override` on the control socket — and the header is stripped from the
/// forwarded request.
#[test]
fn the_override_header_is_ignored_even_with_the_token() {
    let (host, gateway, admission, public, private) = auth_fixture(token_auth());
    gateway.publish_routing_view(routable_view(admission.epoch()));
    host.switch_publishes(switched_view("beta"));
    let (sent, heads) = std::sync::mpsc::channel();
    let answer = beta_answer();
    scripted_backend(private, move |mut stream| {
        let (head, body) =
            crate::testkit::read_head_and_body(&mut std::io::BufReader::new(&mut stream));
        assert_eq!(
            String::from_utf8_lossy(&body),
            r#"{"model":"served-beta","prompt":"hi"}"#,
            "the routed body reaches the backend spliced, override header aside"
        );
        // best effort: a test that has the head and stopped looking needs no report
        let _ = sent.send(head);
        stream.write_all(answer.as_bytes()).unwrap();
        stream.flush().unwrap();
    });

    let response = request(
        public,
        &Ask {
            method: "POST",
            path: "/completion",
            host: "127.0.0.1",
            authorization: Some(BEARER),
            extra: &[("x-inference-brain-override", "true")],
            body: BETA_REQUEST,
        },
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the override does not change the answer: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    let asked = host.switches();
    assert_eq!(
        asked.len(),
        1,
        "one switch for one routed request: {asked:?}"
    );
    assert!(
        !asked[0].overridden,
        "the public port ignores the override even with the token (BC-22)"
    );
    let head = heads.recv_timeout(PATIENCE).unwrap().to_ascii_lowercase();
    assert!(
        !head.contains("x-inference-brain-override"),
        "the header is stripped before the backend: {head}"
    );
    assert!(
        !head.contains(TOKEN.to_ascii_lowercase().as_str()),
        "the gateway token is stripped too: {head}"
    );
}

/// The auth refusals are client-caused, so they reach the log through the throttle: two
/// refusals of one kind inside the interval put one notice in the log.
#[test]
fn the_auth_rejections_reach_the_event_log_once_a_minute() {
    let (_host, gateway, _admission, public, _private) = auth_fixture(token_auth());

    for _ in 0..3 {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: "127.0.0.1",
                authorization: None,
                extra: &[],
                body: "{}",
            },
        );
        assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    }
    for _ in 0..3 {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: "evil.example",
                authorization: Some(BEARER),
                extra: &[],
                body: "{}",
            },
        );
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    }

    assert_eq!(recorded(&gateway, "gateway_auth_rejected").len(), 1);
    assert_eq!(recorded(&gateway, "gateway_host_forbidden").len(), 1);
    for message in recorded(&gateway, "gateway_auth_rejected") {
        assert!(
            !message.contains(TOKEN),
            "the log prints no token: {message}"
        );
    }
}

/// R-M3-48: the port the daemon built **without a token** — a keyring that could not be read,
/// or a store that failed after a genuine miss (the daemon's `a_failed_store_leaves_no_token_and
/// _one_error_event`) — is bound and unusable: **every** request, with a bearer value and
/// without one, is answered 503 `gateway_token_unavailable`. The words name the keyring and the
/// remedy; no answer carries a token, a `Retry-After`, the body budget is never charged, the
/// queue is never entered, the backend is never dialed, and the `GET /gateway` read still says
/// `auth: token`.
#[test]
fn a_failed_store_leaves_the_port_answering_token_unavailable() {
    let (_host, gateway, _admission, public, private) =
        auth_fixture(Auth::unavailable(vec!["gw.example".to_owned()]));
    let backend = unserved_backend(private);

    for (route, authorization) in [
        ("POST /completion", Some(BEARER)),
        ("POST /completion", None),
        ("GET /health", Some(BEARER)),
        ("GET /v1/models", None),
        // The document route of the port's own subtree (M-5): the head check is structurally
        // first, and a token the store would not give is answered before this route is read.
        ("GET /v1/models/alpha", None),
    ] {
        let (method, path) = route.split_once(' ').unwrap_or((route, "/"));
        let response = request(
            public,
            &Ask {
                method,
                path,
                host: "127.0.0.1",
                authorization,
                extra: &[],
                body: "{}",
            },
        );
        assert_gateway_error(
            &response,
            503,
            "this port has no bearer token to answer with",
        );
        assert_eq!(
            body_of(&response)["error"]["code"],
            "gateway_token_unavailable",
            "{response}"
        );
        assert!(
            header_of(&response, "retry-after").is_none(),
            "asking again cures nothing: {response}"
        );
        assert!(
            !response.contains(TOKEN),
            "the answer carries no token: {response}"
        );
    }
    assert_eq!(
        gateway.body_bytes_held(),
        0,
        "the body of a refused request is never read"
    );
    assert_untouched(&backend);
    assert_eq!(
        gateway.dto(None).auth,
        crate::protocol::gateway::GatewayAuthWord::Token,
        "the read of the port keeps the mode it was built in"
    );
    let notices = recorded(&gateway, "gateway_token_unavailable");
    assert_eq!(
        notices.len(),
        1,
        "the refusals are one throttled line, and they name no value"
    );
    for message in &notices {
        assert!(
            !message.contains(TOKEN),
            "the log prints no token: {message}"
        );
        assert!(
            message.contains("key store"),
            "the line says what is missing: {message}"
        );
    }
    assert!(
        recorded(&gateway, "gateway_auth_rejected").is_empty(),
        "a port without a key is not a client without one"
    );
}

/// M-3 over the wire: a request that carries **two** `Host` values names two addresses, and the
/// second of them is read by no rule and forwarded to the backend. The port refuses the request.
/// A second `Origin` is the same story, and a `Host` with text behind the closing `]`
/// (`[::1]@evil.example`) is not an IPv6 loopback (M-4).
#[test]
fn a_second_host_or_origin_value_is_refused() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);

    for (extra, why) in [
        ("Host: gw.example\r\n", "two Host values"),
        (
            "Origin: http://127.0.0.1:8081\r\nOrigin: http://gw.example\r\n",
            "two Origin values",
        ),
    ] {
        let response = exchange(
            public,
            format!(
                "POST /completion HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}\
                 Authorization: {BEARER}\r\nContent-Length: 2\r\n\r\n{{}}"
            )
            .as_bytes(),
        );
        assert_eq!(
            body_of(&response)["error"]["code"],
            "host_forbidden",
            "{why}: {response}"
        );
        assert!(response.starts_with("HTTP/1.1 403"), "{why}: {response}");
    }
    for smuggled in ["[::1]@evil.example", "[::1].evil.example", "[::1"] {
        let response = request(
            public,
            &Ask {
                method: "POST",
                path: "/completion",
                host: smuggled,
                authorization: Some(BEARER),
                extra: &[],
                body: "{}",
            },
        );
        assert_eq!(
            body_of(&response)["error"]["code"],
            "host_forbidden",
            "a bracketed name with text behind the `]` ({smuggled:?}) names no address: {response}"
        );
    }
    assert_untouched(&backend);
}

/// M-13: an early refusal of the head says **in its answer** that the connection is over. The
/// closure rested on hyper's drain-or-close behaviour, tested only for a body of zero bytes;
/// behind a 100-byte body, and behind a chunked one, a client that pipelined a second request
/// must find the connection ended and its own second request unanswered — bytes the port never
/// read are never parsed as a request.
#[test]
fn an_early_refusal_closes_the_connection_on_a_pipelined_request() {
    let (_host, gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);
    let filler = "x".repeat(100);
    let pipelined = "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n";

    for framing in [
        format!(
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\n\r\n{filler}"
        ),
        format!(
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\
             \r\n64\r\n{filler}\r\n0\r\n\r\n"
        ),
    ] {
        let mut client = connect(public);
        let whole = format!("{framing}{pipelined}");
        client.write_all(whole.as_bytes()).unwrap();
        let mut received = Vec::new();
        read_until_closed(&mut client, &mut received);
        let response = String::from_utf8_lossy(&received).into_owned();

        assert!(
            response.starts_with("HTTP/1.1 401"),
            "the refusal of the head, with {framing} in front: {response}"
        );
        assert_eq!(
            header_of(&response, "connection").as_deref(),
            Some("close"),
            "the answer names the closure: {response}"
        );
        assert_eq!(
            response.matches("HTTP/1.1 ").count(),
            1,
            "the pipelined request behind an unread body is answered by nothing: {response}"
        );
        assert!(
            !response.contains("health"),
            "the second request never reached a route: {response}"
        );
    }
    assert_eq!(
        gateway.body_bytes_held(),
        0,
        "the two bodies the port refused are not held"
    );
    assert_untouched(&backend);
}

/// M-13, the two refusals the closing test left to a shared helper (N-m5b): the 403 of a `Host`
/// that names no address of the port, and the 503 `gateway_token_unavailable` of a port whose
/// keyring gave no token. Both come out of the same `AuthRefusal` door and both must say **in the
/// answer** that the connection is over, and the framing behind them is the pipelined one: a
/// client that queued a second request behind an unread body finds it unanswered.
#[test]
fn the_host_and_the_tokenless_refusals_close_the_connection_too() {
    let filler = "x".repeat(100);
    let pipelined = "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n";
    let refused = |public: Port, head: &str| {
        let mut client = connect(public);
        client
            .write_all(format!("{head}{filler}{pipelined}").as_bytes())
            .unwrap();
        let mut received = Vec::new();
        read_until_closed(&mut client, &mut received);
        String::from_utf8_lossy(&received).into_owned()
    };

    // The 403: this port's token, a `Host` that is not this port's address.
    let (_host, gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);
    let response = refused(
        public,
        &format!(
            "POST /completion HTTP/1.1\r\nHost: evil.example\r\nAuthorization: {BEARER}\r\n\
             Content-Length: 100\r\n\r\n"
        ),
    );
    assert!(
        response.starts_with("HTTP/1.1 403"),
        "the foreign host is refused: {response}"
    );
    assert_eq!(
        header_of(&response, "connection").as_deref(),
        Some("close"),
        "the 403 names the closure: {response}"
    );
    assert_eq!(
        response.matches("HTTP/1.1 ").count(),
        1,
        "the pipelined request behind the refused head is answered by nothing: {response}"
    );
    assert_eq!(gateway.body_bytes_held(), 0, "the refused body is not read");
    assert_untouched(&backend);
    drop(backend);

    // The 503 of a port that has no token: the refusal that reaches every peer of the port.
    let (_host, gateway, _admission, public, private) =
        auth_fixture(Auth::unavailable(vec!["gw.example".to_owned()]));
    let backend = unserved_backend(private);
    let response = refused(
        public,
        &format!(
            "POST /completion HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {BEARER}\r\n\
             Content-Length: 100\r\n\r\n"
        ),
    );
    assert!(
        response.starts_with("HTTP/1.1 503"),
        "the tokenless port answers 503: {response}"
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "gateway_token_unavailable",
        "{response}"
    );
    assert_eq!(
        header_of(&response, "connection").as_deref(),
        Some("close"),
        "and the 503 names the closure: {response}"
    );
    assert_eq!(
        response.matches("HTTP/1.1 ").count(),
        1,
        "nothing behind the refused head is parsed: {response}"
    );
    assert_eq!(gateway.body_bytes_held(), 0, "the refused body is not read");
    assert_untouched(&backend);
}

/// M-12: the publish rule is **one function**, read on the addresses a bind resolved, and
/// `bind_public` asks it at the bind — the path that puts a previous listener back resolves its
/// host a second time, and what that resolution names is held to the rule, not skipped. The unit
/// is the rule's own door: an open port publishes a vector that is all loopback and refuses one
/// that is not, including the mixed answer of a name that resolves to both.
#[test]
fn the_publish_rule_is_read_on_the_addresses_of_every_bind() {
    // The claimed pair, kept: the gateway binds this number itself, so it has to be free at the
    // ask, and the pair draw marks both it and the backend port derived from it.
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let open = GatewayPorts::with_auth(
        &host,
        events,
        admission.clone(),
        Limits::DEFAULT,
        Auth::open(),
    )
    .unwrap();

    let loopback = [SocketAddr::from((Ipv4Addr::LOCALHOST, public.get()))];
    let lan = [SocketAddr::from(([198, 51, 100, 7], public.get()))];

    assert!(
        open.publishable("127.0.0.1", &loopback).is_ok(),
        "a loopback bind of an open port stands"
    );
    assert!(
        matches!(
            open.publishable("198.51.100.7", &lan),
            Err(ListenError::NotPublished { .. })
        ),
        "the world bind of an open port is the refusal that names the key"
    );
    let mixed = [loopback[0], lan[0]];
    assert!(
        open.publishable("gw.example", &mixed).is_err(),
        "a name that resolves to one address beyond the loopback is beyond it"
    );
    // The IPv6 loopback is the loopback: `::1` alone publishes.
    let v6 = [SocketAddr::from((
        std::net::Ipv6Addr::LOCALHOST,
        public.get(),
    ))];
    assert!(
        open.publishable("[::1]", &v6).is_ok(),
        "the IPv6 loopback is this machine"
    );
    // A token-mode port is the same rule with the other answer: it publishes what it is told to.
    let token = GatewayPorts::with_auth(
        &host,
        Arc::new(Mutex::new(EventLog::new(100))),
        admission,
        Limits::DEFAULT,
        token_auth(),
    )
    .unwrap();
    assert!(
        token.publishable("198.51.100.7", &lan).is_ok(),
        "with a token, the LAN bind is published (D-003: exposure is explicit)"
    );

    // The bind site is the door (M-12): `bind_public` asks the rule of the addresses it is
    // handed, so the path that puts a **previous** listener back — which resolved its host a
    // second time, after `ensure_host`'s own read — cannot bind what the rule refuses. The
    // refusal lands before a socket is made; the loopback bind, which is allowed, is aborted
    // by the test that made it.
    let private = private_port(public).unwrap();
    let refused = open.bind_public("198.51.100.7", &lan, public, private);
    assert!(
        matches!(refused, Err(ListenError::NotPublished { .. })),
        "the bind itself refuses the world address for an open port: {refused:?}"
    );
    let bound = open.bind_public("127.0.0.1", &loopback, public, private);
    assert!(bound.is_ok(), "the loopback bind binds: {bound:?}");
    if let Ok(listener) = bound {
        listener.task.abort();
    }
}
