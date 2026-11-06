//! What the gateway does when the other side misbehaves: a backend that refuses or drops the
//! connection, a client that sends nonsense or too much, and the routes it answers itself. The
//! stalled and abandoned requests, the cap on connections and the rest of the limits of
//! `limits` are in `hardening_tests`.
//!
//! Each test runs the real accept loop over a `FakeHost` and talks to it over loopback. A
//! backend that must sit on the gateway's private port is written by hand here, as the module
//! doc of `testkit` says of a server that cannot be `serve_once`.

use super::core_tests::{
    backend_says_ok, host_fixture, host_fixture_with, make_sleeping, post_completion, read_request,
};
use super::limits::Limits;
use crate::hibernation::{BlockReason, Hibernation, Phase};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_for, wait_until};
use crate::units::Port;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

const LIFECYCLE_REFUSAL: &str = "model lifecycle is owned by the Inference Brain control socket";

/// Appends to `received` everything the gateway sends until it closes the connection. A reset
/// ends the answer like a close does: a gateway that rejects a request early may close with
/// bytes of it unread.
pub(super) fn read_until_closed(client: &mut TcpStream, received: &mut Vec<u8>) {
    let mut chunk = [0u8; 4096];
    loop {
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == ErrorKind::ConnectionReset => break,
            Err(error) => panic!("the gateway did not end the connection: {error}"),
        }
    }
}

/// Appends to `received` until it contains `needle`; the connection staying open is the point.
pub(super) fn read_until_seen(client: &mut TcpStream, received: &mut Vec<u8>, needle: &[u8]) {
    let mut chunk = [0u8; 4096];
    while !received
        .windows(needle.len())
        .any(|window| window == needle)
    {
        match client.read(&mut chunk) {
            Ok(0) => panic!("the gateway closed the connection before {needle:?} arrived"),
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) => panic!("{needle:?} did not arrive: {error}"),
        }
    }
}

/// A client socket to the gateway. Its read and write timeouts are ceilings that only a broken
/// gateway reaches, as the gate runs at `nice 19` next to builds: a healthy answer comes at
/// once, and a regression fails the test instead of hanging it.
pub(super) fn connect(public: Port) -> TcpStream {
    let client = TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    client.set_write_timeout(Some(PATIENCE)).unwrap();
    client
}

/// Sends `request` as it is and returns the answer.
pub(super) fn exchange(public: Port, request: &[u8]) -> String {
    let mut client = connect(public);
    // best effort: a gateway that rejects the request early may close before it read all of it
    let _ = client.write_all(request);
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    String::from_utf8_lossy(&received).into_owned()
}

pub(super) fn get(public: Port, path: &str) -> String {
    exchange(
        public,
        format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes(),
    )
}

pub(super) fn body_of(response: &str) -> serde_json::Value {
    let (_, body) = response
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("no response head in {response:?}"));
    serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {response}"))
}

/// The gateway's own error answer: `status`, a JSON body, and `{"error":{"message":..,
/// "type":"inference_gateway"}}` with a message that starts with `message`.
pub(super) fn assert_gateway_error(response: &str, status: u16, message: &str) {
    assert!(
        response.starts_with(&format!("HTTP/1.1 {status} ")),
        "{response}"
    );
    assert!(
        response
            .to_ascii_lowercase()
            .contains("content-type: application/json"),
        "{response}"
    );
    let body = body_of(response);
    assert_eq!(body["error"]["type"], "inference_gateway", "{response}");
    let text = body["error"]["message"].as_str().unwrap_or_default();
    assert!(text.starts_with(message), "{response}");
}

/// How many requests the gate holds: the queued and the running. The gate's leaf read of the
/// number its status publishes as `admitted_requests`, so a wait on it builds no document.
pub(super) fn admitted(admission: &Hibernation) -> u64 {
    admission.admitted_requests()
}

pub(super) fn wait_for_release(admission: &Hibernation, what: &str) {
    wait_until(what, PATIENCE, || admitted(admission) == 0);
}

/// A listener on the gateway's private port that nothing serves. A request that reached the
/// backend would wait in its queue, and `assert_untouched` finds it there.
pub(super) fn unserved_backend(private: Port) -> TcpListener {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

pub(super) fn assert_untouched(listener: &TcpListener) {
    match listener.accept() {
        Err(error) if error.kind() == ErrorKind::WouldBlock => {}
        Ok(_) => panic!("the gateway contacted the backend"),
        Err(error) => panic!("{error}"),
    }
}

/// A backend on the private port that hands its one connection to `behave`. A gateway that
/// never dials fails the thread after `PATIENCE`, so a join cannot hang.
pub(super) fn scripted_backend(
    private: Port,
    behave: impl FnOnce(TcpStream) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let stream = wait_for("the gateway to dial the backend", PATIENCE, || {
            listener.accept().ok().map(|(stream, _)| stream)
        });
        // Some platforms hand the accepted socket the listener's non-blocking mode.
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        behave(stream);
    })
}

/// Reads one byte of the request, writes `answer`, runs `before_reset`, then closes `stream`.
/// The rest of the request is still unread, and closing a socket with unread data resets the
/// connection instead of ending it.
fn read_a_byte_then_reset(mut stream: TcpStream, answer: &[u8], before_reset: impl FnOnce()) {
    let mut first = [0u8; 1];
    stream.read_exact(&mut first).unwrap();
    // One write, so the answer is on its way before the reset that follows.
    stream.write_all(answer).unwrap();
    before_reset();
}

#[test]
fn upstream_connection_refused_returns_502_with_a_gateway_error_body() {
    let (_host, admission, _clock, public, _private, _gateway) = host_fixture();

    // The model is loaded as far as the gateway knows, but nothing listens on its port.
    let response = post_completion(public, "", "{}");

    assert_gateway_error(&response, 502, "backend connection: ");
    wait_for_release(&admission, "the refused request to release admission");
    // Nothing was dispatched, so nothing about the backend's state is in doubt.
    assert!(admission.snapshot()["blocked_reason"].is_null());
}

#[test]
fn upstream_reset_before_headers_returns_502() {
    let (_host, admission, clock, public, private, _gateway) = host_fixture();
    let backend = scripted_backend(private, |stream| {
        read_a_byte_then_reset(stream, b"", || ());
    });

    let response = post_completion(public, "", "{}");

    // Not "backend connection: ..": the connect worked, the answer never came.
    assert_gateway_error(&response, 502, "the backend closed the connection");
    assert!(!response.contains("backend connection:"), "{response}");
    backend.join().unwrap();
    wait_for_release(&admission, "the reset request to release admission");
    // The request had been sent, so the backend may have started on it: no idle unload.
    assert!(
        admission.snapshot()["blocked_reason"]
            .as_str()
            .unwrap()
            .contains("backend request failed after dispatch")
    );
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(admission.reserve_sleep().is_none());
}

#[test]
fn upstream_reset_mid_stream_ends_the_response_and_releases_the_admission_permit() {
    let (_host, admission, clock, public, private, _gateway) = host_fixture();
    let (client_has_the_chunk, release) = std::sync::mpsc::channel();
    let backend = scripted_backend(private, move |stream| {
        read_a_byte_then_reset(
            stream,
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n9\r\ndata: x\n\n\r\n",
            || release.recv_timeout(PATIENCE).unwrap(),
        );
    });
    let mut client = connect(public);
    client
        .write_all(b"POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
        .unwrap();
    let mut received = Vec::new();

    // The backend resets only once the client holds the chunk, so the test does not depend on
    // the order in which the server connection flushes a chunk and a body error.
    read_until_seen(&mut client, &mut received, b"data: x");
    client_has_the_chunk.send(()).unwrap();
    read_until_closed(&mut client, &mut received);

    // The client got what arrived, and then the connection ended without the closing chunk.
    let response = String::from_utf8_lossy(&received);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(!response.ends_with("0\r\n\r\n"), "{response}");
    backend.join().unwrap();
    wait_for_release(&admission, "the broken stream to release admission");
    assert!(
        admission.snapshot()["blocked_reason"]
            .as_str()
            .unwrap()
            .contains("transport error")
    );
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(admission.reserve_sleep().is_none());
}

#[test]
fn malformed_request_line_is_rejected_without_contacting_the_backend() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();
    let backend = unserved_backend(private);

    // Not a request line, no version, an unknown version, a doubled space, control bytes as the
    // method: hyper refuses each before the gateway's service runs, so none is ever admitted.
    // The answer is hyper's 400, in the gateway's JSON error shape.
    for request in [
        "GARBAGE\r\n\r\n",
        "POST /completion\r\nHost: localhost\r\n\r\n",
        "POST /completion HTTP/9.9\r\nHost: localhost\r\n\r\n",
        "POST  /completion HTTP/1.1\r\nHost: localhost\r\n\r\n",
        "\u{0}\u{1}\u{2} /completion HTTP/1.1\r\nHost: localhost\r\n\r\n",
    ] {
        let response = exchange(public, request.as_bytes());
        assert_gateway_error(&response, 400, "the request could not be parsed");
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

/// hyper's default size for the head of a request, `8192 + 4096 * 100` bytes. The gateway sets
/// neither it nor hyper's limit of 100 headers.
const HYPER_HEAD_BUFFER: usize = 417_792;

/// Sends `request` whole, reads the answer down to the last byte its `Content-Length` promises,
/// and closes. The bytes sent are then the bytes the gateway reads: a request with bytes the
/// gateway never reads is closed with them in the socket, which is a reset and not an end, and
/// a read that ends in a reset holds whatever the kernel chose to leave of the answer.
/// `exchange` reads to the end of the connection, and the end of a reset connection is not a
/// promise.
pub(super) fn exchange_head(public: Port, request: &[u8]) -> String {
    let mut client = connect(public);
    client.write_all(request).unwrap();
    let (head, body) = crate::testkit::read_head_and_body(&mut std::io::BufReader::new(&client));
    drop(client);
    format!("{head}\r\n{}", String::from_utf8_lossy(&body))
}

#[test]
fn oversized_request_headers_are_rejected() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();
    let backend = unserved_backend(private);
    // More headers than hyper's limit of 100. The request is that head and nothing behind it:
    // the gateway reads every byte it is sent, so the answer goes out over a connection that
    // ends, and the test reads the 431 and closes.
    let many = (0..150).fold(String::new(), |mut headers, index| {
        headers.push_str(&format!("X-Filler-{index}: 1\r\n"));
        headers
    });
    let many =
        format!("POST /completion HTTP/1.1\r\nHost: localhost\r\n{many}Connection: close\r\n\r\n");
    // A head that fills hyper's buffer and is still not complete: exactly the bound hyper stops
    // at, that many bytes and no more, so the gateway has read all of it when it answers.
    let prefix = "POST /completion HTTP/1.1\r\nHost: localhost\r\nX-Filler: ";
    let large = format!("{prefix}{}", "a".repeat(HYPER_HEAD_BUFFER - prefix.len()));

    for request in [many, large] {
        let response = exchange_head(public, request.as_bytes());
        assert_gateway_error(&response, 431, "the request headers are too large");
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn chunked_request_body_reaches_the_backend_intact() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();
    // The rule this test pins is the whole upload handed to the backend at its own length, byte for
    // byte. The body is bytes of no content type at all: the port reads no name out of a body that
    // is not JSON, and sends it on as it came.
    let sent: Vec<u8> = (0..100_000u32).map(|index| (index % 251) as u8).collect();
    let (received_tx, received) = std::sync::mpsc::channel();
    let backend = scripted_backend(private, move |mut stream| {
        let (headers, body) = read_request(&mut stream);
        received_tx.send((headers, body)).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let mut request =
        b"POST /completion HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
            .to_vec();
    for piece in sent.chunks(10_000) {
        request.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
        request.extend_from_slice(piece);
        request.extend_from_slice(b"\r\n");
    }
    request.extend_from_slice(b"0\r\n\r\n");

    let response = exchange(public, &request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    let (headers, body) = received.recv_timeout(PATIENCE).unwrap();
    // The gateway reads the whole body before it dispatches, and sends it on with a length.
    assert_eq!(body, sent);
    let headers = headers.to_ascii_lowercase();
    assert!(headers.contains("content-length: 100000\r\n"), "{headers}");
    assert!(!headers.contains("transfer-encoding"), "{headers}");
    wait_for_release(&admission, "the chunked request to release admission");
}

/// The limits of a gateway that reads at most 64 bytes of body.
fn tiny_bodies() -> Limits {
    Limits {
        body_bytes: 64,
        ..Limits::DEFAULT
    }
}

/// Sends the head of a request and `sent` of its body, as `Content-Length: declared` promises.
pub(super) fn post_with_length(public: Port, declared: usize, sent: &[u8]) -> TcpStream {
    let mut client = connect(public);
    let mut request = format!(
        "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
    )
    .into_bytes();
    request.extend_from_slice(sent);
    client.write_all(&request).unwrap();
    client
}

#[test]
fn request_over_the_body_limit_is_rejected() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(tiny_bodies());
    let backend = backend_says_ok(private);

    // A body of exactly the limit is read and proxied.
    let response = post_completion(public, "", &"a".repeat(64));
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    wait_for_release(&admission, "the request at the limit to release admission");

    // One byte more is refused: 413, not the 502 that a request on to the (now closed) backend
    // port would meet.
    let response = post_completion(public, "", &"a".repeat(65));

    assert_gateway_error(&response, 413, "request body exceeds 64.0 B");
    wait_for_release(&admission, "the refused request to release admission");
    assert!(admission.snapshot()["blocked_reason"].is_null());
}

#[test]
fn a_declared_length_over_the_limit_is_refused_before_a_byte_of_the_body_is_sent() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(tiny_bodies());
    let backend = unserved_backend(private);
    // The head promises 65 bytes and the client sends none of them, nor ever will: the gateway
    // answers from the head alone.
    let mut client = post_with_length(public, 65, b"");
    let mut received = Vec::new();

    read_until_closed(&mut client, &mut received);

    assert_gateway_error(
        &String::from_utf8_lossy(&received),
        413,
        "request body exceeds 64.0 B",
    );
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn a_chunked_body_over_the_limit_is_refused_as_it_arrives() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture_with(tiny_bodies());
    let backend = unserved_backend(private);
    // Two chunks of 40 bytes: nothing is declared, so only the bytes themselves can show it.
    let chunk = format!("28\r\n{}\r\n", "a".repeat(40));
    let request = format!(
        "POST /completion HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{chunk}{chunk}0\r\n\r\n"
    );

    let response = exchange(public, request.as_bytes());

    assert_gateway_error(&response, 413, "request body exceeds 64.0 B");
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn a_stalled_upload_holds_no_admission_slot() {
    let (_host, admission, clock, public, private, _gateway) = host_fixture();
    let backend = scripted_backend(private, |mut stream| {
        let (_head, body) = read_request(&mut stream);
        assert_eq!(body.len(), 100);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    // The head promises 100 body bytes; ten arrive and the client goes quiet.
    let mut client = post_with_length(public, 100, b"0123456789");

    // negative assertion: bounded observation window. A gateway that admits a request when it
    // has its head would show the slot at once; only the end of the body admits this one.
    std::thread::sleep(Duration::from_millis(30));
    let snapshot = admission.snapshot();
    assert_eq!(snapshot["admitted_requests"], 0);
    assert_eq!(snapshot["queued_requests"], 0);
    // The idle policy is not held off by an upload that has not been received: the model may go to
    // sleep under it.
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(admission.reserve_sleep().is_some());
    assert!(admission.finish_capture());
    assert_eq!(admission.phase(), Phase::Sleeping);

    // The rest of the body arrives: now the request is admitted, wakes the model, is proxied and
    // answered.
    client.write_all(&[b'x'; 90]).unwrap();
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    assert!(
        String::from_utf8_lossy(&received).starts_with("HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&received)
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the finished upload to release its slot");
    assert_eq!(admission.phase(), Phase::Loaded);
}

pub(super) fn post_json(public: Port, path: &str) -> String {
    exchange(
        public,
        format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
            .as_bytes(),
    )
}

#[test]
fn lifecycle_routes_are_not_proxied_to_the_backend() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();
    let backend = unserved_backend(private);

    // The route and everything under it, and the llama.cpp router's own: refused by prefix.
    for path in [
        "/load",
        "/unload",
        "/unload?force=1",
        "/unload/",
        "/unload/x",
        "/models/load",
        "/models/unload",
        "/models/unload/x",
        "/models/unload?model=x",
        // Another spelling of the same route does not get past either: another path, another
        // case, a backslash, an escape.
        "/models/../unload",
        "/%75nload",
        "/models/%75nload",
        "/models/./unload",
        "/UNLOAD",
        "/Unload",
        "/%55nload",
        "/MODELS/UNLOAD",
        "/Models/Unload",
        "/Load",
        "/MODELS/LOAD",
        "/\\unload",
        "/models\\unload",
        "/models%5Cunload",
    ] {
        assert_gateway_error(&post_json(public, path), 409, LIFECYCLE_REFUSAL);
    }
    // Nor does another method.
    for method in ["GET", "PUT", "DELETE", "PATCH", "OPTIONS"] {
        let response = exchange(
            public,
            format!(
                "{method} /models/unload HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        );
        assert_gateway_error(&response, 409, LIFECYCLE_REFUSAL);
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
    assert_eq!(admission.phase(), Phase::Loaded);
}

#[test]
fn a_near_miss_of_a_lifecycle_route_is_proxied() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();

    // Whole segments decide: a longer word, or the same word elsewhere, is another route.
    for path in [
        "/unloaded",
        "/loader",
        "/models/unloaded",
        "/models/reload",
        "/models",
        // `/v1/models/unload` is not on this list any more: under the list is the port's own
        // subtree, and it answers the 404 — pinned by `a_path_below_a_model_is_not_proxied`.
        "/v1/unload",
    ] {
        let backend = backend_says_ok(private);

        let response = post_json(public, path);

        assert!(response.starts_with("HTTP/1.1 200"), "{path}: {response}");
        backend.join().unwrap();
        wait_for_release(&admission, "the proxied request to release admission");
    }
}

#[test]
fn models_and_health_are_answered_without_a_backend() {
    let (_host, admission, clock, public, _private, gateway) = host_fixture();
    let none = serde_json::json!([]);

    // BC-05: the list is the gateway's own answer in every phase, and the phase decides nothing
    // about it — the rows are the published view's, and a gateway nobody has published to knows
    // no model, so its list is empty. The backend's own list is not proxied: in the `Loaded`
    // phase the port answers the list itself, and health is the read that still goes to the
    // backend, which with nothing listening is a 502.
    assert_gateway_error(&get(public, "/health"), 502, "backend connection: ");
    assert_list(public, &none);

    // Asleep: the same list, and a health answer that says the model can wake.
    make_sleeping(&admission, &clock);
    assert_health(public, true);
    assert_list(public, &none);
    assert_unavailable(&get(public, "/props"), "sleeping");

    // Loading: health offers no wake, and the list is unchanged.
    admission.loading(admission.target().unwrap());
    assert_health(public, false);
    assert_list(public, &none);

    // After a manual stop the remembered model is gone. The list never named a remembered
    // launch's metadata, so it does not change with the stop either.
    admission.block(
        Phase::Stopped,
        BlockReason::Other("manual unload".into()),
        true,
    );
    assert_health(public, false);
    assert_list(public, &none);
    assert_unavailable(&get(public, "/props"), "stopped");

    // What the daemon published is the answer in every one of these phases: the stopped port
    // lists the catalog it was told about, and asks for no place in the queue to do it.
    gateway.publish_routing_view(super::identity_tests::list_view(admission.epoch()));
    let listing = get(public, "/v1/models");
    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    assert_eq!(
        body_of(&listing)["data"]
            .as_array()
            .unwrap_or_else(|| panic!("no list in {listing}"))
            .len(),
        5,
        "the published rows (three served ids, two role names), in the stopped phase as in every \
         other: {listing}"
    );
    assert_eq!(admitted(&admission), 0);
}

/// BC-05, in every phase and with rows: the port whose model is **not** loaded answers
/// `GET /v1/models` with its own 200 and the published rows. This is the meaning the renamed
/// `serve_answers_health_itself_while_the_model_is_not_loaded` test carried in its name — the list
/// is the port's own read in the phases a switch, a sleep and a stop put the port in, not only in
/// the `Loaded` phase, and the rows of a stale cache are the answer while the refresh runs behind
/// it (R-M3-26).
#[test]
fn the_published_rows_answer_the_list_in_every_phase() {
    let (_host, admission, clock, public, _private, gateway) = host_fixture();
    gateway.publish_routing_view(super::identity_tests::list_view(admission.epoch()));
    let ids = |body: &serde_json::Value| -> Vec<String> {
        body["data"]
            .as_array()
            .unwrap_or_else(|| panic!("no list in {body}"))
            .iter()
            .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let rows = || {
        vec![
            "served-alpha".to_owned(),
            "served-beta".to_owned(),
            "served-gamma".to_owned(),
            "role-alpha".to_owned(),
            "role-beta".to_owned(),
        ]
    };

    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fixture launch is loaded"
    );
    assert_eq!(ids(&body_of(&get(public, "/v1/models"))), rows());

    make_sleeping(&admission, &clock);
    assert_eq!(admission.phase(), Phase::Sleeping, "the port is asleep");
    assert_eq!(ids(&body_of(&get(public, "/v1/models"))), rows());
    assert_eq!(
        admission.phase(),
        Phase::Sleeping,
        "the port's own list woke nothing"
    );

    admission.loading(admission.target().unwrap());
    assert_eq!(admission.phase(), Phase::Loading, "a launch is coming up");
    assert_eq!(ids(&body_of(&get(public, "/v1/models"))), rows());

    admission.block(
        Phase::Stopped,
        BlockReason::Other("manual unload".into()),
        true,
    );
    assert_eq!(admission.phase(), Phase::Stopped, "the launch stopped");
    let listing = get(public, "/v1/models");
    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    assert_eq!(ids(&body_of(&listing)), rows());

    assert_eq!(
        admitted(&admission),
        0,
        "no phase's list asked for a place in the queue"
    );
}

/// `/health` as the gateway answers it itself while no model is loaded.
fn assert_health(public: Port, can_wake: bool) {
    let health = get(public, "/health");
    assert!(health.starts_with("HTTP/1.1 200 "), "{health}");
    let body = body_of(&health);
    assert_eq!(body["status"], "ok", "{health}");
    assert_eq!(body["loaded"], false, "{health}");
    assert_eq!(body["ready"], false, "{health}");
    assert_eq!(body["can_wake"], can_wake, "{health}");
}

/// `GET /v1/models` as the gateway answers it: its own rows, in the shape the list has always had.
fn assert_list(public: Port, models: &serde_json::Value) {
    let listing = get(public, "/v1/models");
    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    assert_eq!(
        body_of(&listing),
        serde_json::json!({"object": "list", "data": models}),
        "{listing}"
    );
}

/// The answer for any other GET while no model is loaded: a 503 in the gateway's JSON error
/// shape, with the keys it had before beside the error.
fn assert_unavailable(response: &str, state: &str) {
    assert!(response.starts_with("HTTP/1.1 503 "), "{response}");
    let body = body_of(response);
    assert_eq!(body["error"]["type"], "inference_gateway", "{response}");
    assert_eq!(
        body["error"]["message"],
        format!("the model is not loaded ({state})"),
        "{response}"
    );
    // The keys this answer had before it had an `error`, which probes of the port read as they
    // read them in the answer of `/health`.
    assert_eq!(body["status"], "unavailable", "{response}");
    assert_eq!(body["ready"], false, "{response}");
    assert_eq!(body["hibernation"]["state"], state, "{response}");
    assert!(
        !response.to_ascii_lowercase().contains("retry-after:"),
        "{response}"
    );
}
