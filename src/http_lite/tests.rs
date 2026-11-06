use super::fake_daemon_tests::{serve_reply, serve_with};
use super::*;
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::protocol::CAPACITY_REJECTION_BODY;
use crate::testkit::{TempDir, http_ok, serve_once};
use crate::units::Port;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

const STATUS: Request<'static> = Request {
    method: "GET",
    path: "/status",
    headers: &[("Content-Length", "0")],
    body: b"",
};

fn limits(timeout: Duration, max_response_bytes: usize) -> Limits {
    Limits {
        timeout,
        max_response_bytes,
        cancel: None,
    }
}

fn generous() -> Limits {
    limits(Duration::from_secs(5), 64 * 1024)
}

fn serve_unix<T: Send + 'static>(
    dir: &TempDir,
    handler: impl FnOnce(UnixStream) -> T + Send + 'static,
) -> (Transport, JoinHandle<T>) {
    let (socket, server) = serve_with(dir, handler);
    (Transport::Unix(socket), server)
}

fn serve_unix_reply(dir: &TempDir, response: &[u8]) -> (Transport, JoinHandle<Vec<u8>>) {
    let (socket, server) = serve_reply(dir, response);
    (Transport::Unix(socket), server)
}

/// What `send` makes of a server that answers `response` verbatim.
fn answer(response: &[u8]) -> Result<Response, HttpError> {
    let dir = TempDir::new("http-lite");
    let (transport, server) = serve_unix_reply(&dir, response);
    let result = send(&transport, &STATUS, &generous());
    server.join().unwrap();
    result
}

#[test]
fn tolerates_peer_close_during_write_when_a_reply_arrived() {
    let dir = TempDir::new("http-lite");
    let reply = format!(
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{CAPACITY_REJECTION_BODY}",
        CAPACITY_REJECTION_BODY.len()
    );
    let (transport, server) = serve_unix(&dir, move |mut stream| {
        // Let the client block on its oversized request first.
        thread::sleep(Duration::from_millis(100));
        stream.write_all(reply.as_bytes()).unwrap();
    });
    let body = vec![b'x'; 8 * 1024 * 1024];
    let length = body.len().to_string();
    let request = Request {
        method: "POST",
        path: "/switch",
        headers: &[("Content-Length", &length)],
        body: &body,
    };

    let response = send(&transport, &request, &limits(Duration::from_secs(5), 1024));
    server.join().unwrap();

    let response = response.unwrap();
    assert_eq!(response.status, 503);
    assert_eq!(response.text().unwrap(), CAPACITY_REJECTION_BODY);
}

#[test]
fn reports_the_write_failure_when_the_peer_closed_without_a_reply() {
    let dir = TempDir::new("http-lite");
    let (transport, server) = serve_unix(&dir, |stream| {
        thread::sleep(Duration::from_millis(100));
        drop(stream);
    });
    let body = vec![b'x'; 8 * 1024 * 1024];
    let length = body.len().to_string();
    let request = Request {
        method: "POST",
        path: "/switch",
        headers: &[("Content-Length", &length)],
        body: &body,
    };

    let error = send(&transport, &request, &limits(Duration::from_secs(5), 1024)).unwrap_err();
    server.join().unwrap();

    assert!(matches!(error, HttpError::Write(_)), "{error:?}");
    assert!(error.to_string().starts_with("write request: "), "{error}");
}

#[test]
fn rejects_transfer_encoding() {
    let error =
        answer(b"HTTP/1.1 200 OK\r\ntRaNsFeR-EnCoDiNg: chunked\r\n\r\n2\r\nOK\r\n0\r\n\r\n")
            .unwrap_err();

    assert!(
        matches!(&error, HttpError::UnsupportedTransferEncoding(value) if value == "chunked"),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "unsupported Transfer-Encoding: chunked");
}

#[test]
fn rejects_an_empty_or_spaced_transfer_encoding_header() {
    let empty = answer(b"HTTP/1.1 200 OK\r\nTransfer-Encoding:\r\n\r\n").unwrap_err();
    assert_eq!(empty.to_string(), "malformed Transfer-Encoding header");

    // A space before the colon is not a header name.
    let spaced =
        answer(b"HTTP/1.1 200 OK\r\nTransfer-Encoding : chunked\r\n\r\n0\r\n\r\n").unwrap_err();
    assert_eq!(spaced.to_string(), "malformed HTTP response header");
}

#[test]
fn rejects_conflicting_content_length() {
    let error =
        answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\ncontent-length: 3\r\n\r\nOK").unwrap_err();

    assert!(
        matches!(
            error,
            HttpError::ConflictingContentLength {
                first: 2,
                second: 3
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "conflicting Content-Length headers: 2 and 3"
    );
}

#[test]
fn rejects_duplicate_content_length() {
    let error =
        answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\ncontent-length: 2\r\n\r\nOK").unwrap_err();

    assert!(
        matches!(error, HttpError::DuplicateContentLength),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "duplicate Content-Length header");
}

#[test]
fn rejects_invalid_content_length() {
    for value in ["nope", "+2", "-2", "2 2", "0x2", "99999999999999999999999"] {
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {value}\r\n\r\nOK");
        let error = answer(reply.as_bytes()).unwrap_err();
        assert!(
            matches!(&error, HttpError::InvalidContentLength(found) if found == value),
            "{value}: {error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("invalid Content-Length: {value}")
        );
    }
    let empty = answer(b"HTTP/1.1 200 OK\r\nContent-Length:\r\n\r\n").unwrap_err();
    assert!(
        matches!(&empty, HttpError::InvalidContentLength(found) if found.is_empty()),
        "{empty:?}"
    );
}

#[test]
fn rejects_a_response_larger_than_the_limit() {
    let dir = TempDir::new("http-lite");

    // Declared up front: refused before the body is read.
    let (transport, server) = serve_unix_reply(&dir, &http_ok(&"x".repeat(128)));
    let error = send(&transport, &STATUS, &limits(Duration::from_secs(5), 64)).unwrap_err();
    server.join().unwrap();
    assert!(
        matches!(error, HttpError::TooLarge { limit: 64 }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "response exceeds byte limit (64)");

    // Undeclared: refused as soon as the bytes pass the limit.
    let dir = TempDir::new("http-lite-stream");
    let mut streamed = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
    streamed.extend(std::iter::repeat_n(b'x', 4096));
    let (transport, server) = serve_unix_reply(&dir, &streamed);
    let error = send(&transport, &STATUS, &limits(Duration::from_secs(5), 1024)).unwrap_err();
    server.join().unwrap();
    assert!(
        matches!(error, HttpError::TooLarge { limit: 1024 }),
        "{error:?}"
    );
}

#[test]
fn a_response_of_exactly_the_limit_is_accepted() {
    let reply = http_ok("12345");
    let dir = TempDir::new("http-lite");
    let (transport, server) = serve_unix_reply(&dir, &reply);

    let response = send(
        &transport,
        &STATUS,
        &limits(Duration::from_secs(5), reply.len()),
    )
    .unwrap();
    server.join().unwrap();

    assert_eq!(response.text().unwrap(), "12345");
}

#[test]
fn deadline_covers_connect_write_and_read() {
    const BUDGET: Duration = Duration::from_millis(60);
    const SLACK: Duration = Duration::from_millis(300);

    // Connect: a listener whose backlog is full never completes the connection.
    let dir = TempDir::new("http-lite-connect");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    crate::testkit::zero_backlog(&listener);
    let _pending = UnixStream::connect(&socket).unwrap();
    let started = Instant::now();
    let error = send(&Transport::Unix(socket), &STATUS, &limits(BUDGET, 1024)).unwrap_err();
    assert!(matches!(error, HttpError::Timeout), "connect: {error:?}");
    assert!(started.elapsed() < BUDGET + SLACK, "connect took too long");
    drop(listener);

    // Write: a server that never reads stalls an oversized request.
    let dir = TempDir::new("http-lite-write");
    let (transport, server) = serve_unix(&dir, |stream| {
        thread::sleep(Duration::from_millis(600));
        drop(stream);
    });
    let body = vec![b'x'; 8 * 1024 * 1024];
    let length = body.len().to_string();
    let request = Request {
        method: "POST",
        path: "/switch",
        headers: &[("Content-Length", &length)],
        body: &body,
    };
    let started = Instant::now();
    let error = send(&transport, &request, &limits(BUDGET, 1024)).unwrap_err();
    assert!(matches!(error, HttpError::Timeout), "write: {error:?}");
    assert!(started.elapsed() < BUDGET + SLACK, "write took too long");
    server.join().unwrap();

    // Read: a server that answers late, and one that drips the body.
    let dir = TempDir::new("http-lite-read");
    let (transport, server) = serve_unix(&dir, |mut stream| {
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        thread::sleep(Duration::from_millis(600));
        // best effort: the client has long gone
        let _ = stream.write_all(&http_ok("{}"));
    });
    let started = Instant::now();
    let error = send(&transport, &STATUS, &limits(BUDGET, 1024)).unwrap_err();
    assert!(matches!(error, HttpError::Timeout), "read: {error:?}");
    assert!(started.elapsed() < BUDGET + SLACK, "read took too long");
    server.join().unwrap();

    let dir = TempDir::new("http-lite-drip");
    let (transport, server) = serve_unix(&dir, |mut stream| {
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n")
            .unwrap();
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(10));
            if stream.write_all(b"x").is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let error = send(
        &transport,
        &STATUS,
        &limits(Duration::from_millis(75), 1024),
    )
    .unwrap_err();
    assert!(matches!(error, HttpError::Timeout), "drip: {error:?}");
    assert!(started.elapsed() < Duration::from_millis(75) + SLACK);
    server.join().unwrap();
}

#[test]
fn cancel_flag_ends_a_pending_read() {
    let dir = TempDir::new("http-lite");
    let (accepted_tx, accepted_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (transport, server) = serve_unix(&dir, move |_stream| {
        accepted_tx.send(()).unwrap();
        // Hold the connection open, silent, until the test is done with it.
        let _ = release_rx.recv_timeout(Duration::from_secs(10));
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let canceller = thread::spawn({
        let cancel = Arc::clone(&cancel);
        move || {
            accepted_rx.recv().unwrap();
            thread::sleep(Duration::from_millis(50));
            cancel.store(true, Ordering::SeqCst);
        }
    });
    let limits = Limits {
        timeout: Duration::from_secs(30),
        max_response_bytes: 1024,
        cancel: Some(cancel),
    };

    let started = Instant::now();
    let error = send(&transport, &STATUS, &limits).unwrap_err();

    assert!(matches!(error, HttpError::Cancelled), "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the read was not woken"
    );
    canceller.join().unwrap();
    release_tx.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn a_flag_that_is_already_set_ends_the_call_before_it_connects() {
    let dir = TempDir::new("http-lite");
    let transport = Transport::Unix(dir.join("nobody-listens.sock"));
    let limits = Limits {
        timeout: Duration::from_secs(5),
        max_response_bytes: 1024,
        cancel: Some(Arc::new(AtomicBool::new(true))),
    };

    let error = send(&transport, &STATUS, &limits).unwrap_err();

    assert!(matches!(error, HttpError::Cancelled), "{error:?}");
}

#[test]
fn unix_and_tcp_transports_return_the_same_response() {
    let reply = b"HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nX-Twice: a\r\nX-Twice: b\r\nContent-Length: 19\r\nConnection: close\r\n\r\n{\"error\":\"running\"}".to_vec();
    let request = Request {
        method: "POST",
        path: "/switch",
        headers: &[
            ("Content-Type", "application/json"),
            ("Content-Length", "2"),
        ],
        body: b"{}",
    };

    let dir = TempDir::new("http-lite");
    let (unix, server) = serve_unix_reply(&dir, &reply);
    let over_unix = send(&unix, &request, &generous()).unwrap();
    let seen_by_unix_server = server.join().unwrap();

    let tcp_server = serve_once(vec![reply]);
    let tcp = Transport::Tcp(std::net::SocketAddr::from((
        [127, 0, 0, 1],
        tcp_server.port,
    )));
    let over_tcp = send(&tcp, &request, &generous()).unwrap();

    assert_eq!(over_unix, over_tcp);
    assert_eq!(over_unix.status, 409);
    assert_eq!(over_unix.status_line, "HTTP/1.1 409 Conflict");
    assert_eq!(over_unix.text().unwrap(), r#"{"error":"running"}"#);
    assert_eq!(over_unix.header("content-type"), Some("application/json"));
    assert_eq!(over_unix.header("X-TWICE"), Some("a"));
    assert_eq!(over_unix.header("missing"), None);
    // Both servers saw the same request bytes.
    assert_eq!(tcp_server.requests(), vec![seen_by_unix_server.clone()]);
    assert_eq!(seen_by_unix_server, request.encode());
}

#[test]
fn a_body_without_content_length_ends_at_eof() {
    let response =
        answer(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nstreamed until close").unwrap();

    assert_eq!(response.text().unwrap(), "streamed until close");
}

/// A tenant that ignores `Connection: close` answers a `204` or `304` and keeps the connection
/// open, which RFC 9112 section 6.3 allows because such a reply has no body, whatever length it
/// names (a `304` carries the length of the `200` it stands for). The call returns at once; it
/// does not wait out its deadline for bytes that never come.
#[test]
fn a_204_or_304_is_complete_at_its_head_while_the_peer_holds_the_connection_open() {
    for (status_line, code) in [
        ("HTTP/1.1 204 No Content", 204),
        ("HTTP/1.1 304 Not Modified", 304),
        ("HTTP/1.1 204 No Content\r\nContent-Length: 5", 204),
        ("HTTP/1.1 304 Not Modified\r\nContent-Length: 5", 304),
        ("HTTP/1.1 304 Not Modified\r\nContent-Length: 99999999", 304),
    ] {
        let dir = TempDir::new("http-lite");
        let (finished, release) = mpsc::channel::<()>();
        let (transport, server) = serve_unix(&dir, move |mut stream| {
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            stream
                .write_all(format!("{status_line}\r\nConnection: keep-alive\r\n\r\n").as_bytes())
                .unwrap();
            // The connection stays open until the client has its answer (or the test is over).
            // best effort: a client that failed has dropped its end, which ends the wait early
            let _ = release.recv_timeout(crate::testkit::PATIENCE);
        });

        // Two seconds are only ever spent when the call regressed to waiting for the close.
        let result = send(&transport, &STATUS, &limits(Duration::from_secs(2), 1024));
        finished.send(()).unwrap();
        server.join().unwrap();

        let response = result.unwrap_or_else(|error| panic!("{status_line}: {error}"));
        assert_eq!(response.status, code);
        assert!(response.body.is_empty(), "{status_line}");
    }
}

#[test]
fn bytes_that_follow_the_head_of_a_bodyless_reply_are_not_its_body() {
    for reply in [
        &b"HTTP/1.1 204 No Content\r\n\r\nstray bytes"[..],
        b"HTTP/1.1 204 No Content\r\nContent-Length: 2\r\n\r\nok",
        b"HTTP/1.1 304 Not Modified\r\nContent-Length: 2\r\n\r\nok",
    ] {
        let response = answer(reply).unwrap();

        assert!(
            response.body.is_empty(),
            "{}",
            String::from_utf8_lossy(reply)
        );
    }
}

/// A malformed length is still refused on a status without a body: the head is read the same.
#[test]
fn a_bodyless_status_does_not_excuse_a_malformed_length() {
    let error = answer(b"HTTP/1.1 304 Not Modified\r\nContent-Length: many\r\n\r\n").unwrap_err();

    assert_eq!(error.to_string(), "invalid Content-Length: many");
}

/// The rule is the status's, not a licence to stop early: a `200` with no length still runs to
/// the close, and a `200` that declares one is framed by it.
#[test]
fn only_a_204_or_304_ends_at_its_head() {
    let eof = answer(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    assert_eq!(eof.status, 200);
    assert!(eof.body.is_empty());

    let declared = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
    assert_eq!(declared.text().unwrap(), "ok");

    let short = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\no").unwrap_err();
    assert!(matches!(short, HttpError::ClosedBeforeBody), "{short:?}");
}

#[test]
fn a_body_shorter_or_longer_than_declared_is_an_error() {
    let short = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nshort").unwrap_err();
    assert!(matches!(short, HttpError::ClosedBeforeBody), "{short:?}");
    assert_eq!(
        short.to_string(),
        "response ended before declared Content-Length was received"
    );

    let long = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK and more").unwrap_err();
    assert_eq!(long.to_string(), "response exceeds declared Content-Length");
}

#[test]
fn malformed_heads_are_refused() {
    for (reply, message) in [
        (&b""[..], "malformed HTTP response"),
        (b"no terminator at all", "malformed HTTP response"),
        (b"\r\n\r\n", "malformed HTTP response"),
        (
            b"SPDY/3 200 OK\r\n\r\n",
            "malformed HTTP response status line",
        ),
        (b"HTTP/1.1 OK\r\n\r\n", "malformed HTTP response status"),
        (
            b"HTTP/1.1 200 OK\r\nno colon here\r\n\r\n",
            "malformed HTTP response header",
        ),
        (
            b"HTTP/1.1 200 OK\r\n: empty name\r\n\r\n",
            "malformed HTTP response header",
        ),
        (
            b"HTTP/1.1 200 OK\r\nBad Name: x\r\n\r\n",
            "malformed HTTP response header",
        ),
        (
            b"HTTP/1.1 200 OK\r\nX: \xff\r\n\r\n",
            "response headers are not UTF-8",
        ),
    ] {
        let error = answer(reply).unwrap_err();
        assert!(
            matches!(error, HttpError::Malformed(_)),
            "{reply:?}: {error:?}"
        );
        assert_eq!(error.to_string(), message, "{reply:?}");
    }
}

#[test]
fn a_body_that_is_not_text_fails_text_but_not_the_call() {
    let response = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n\xff\xfe").unwrap();

    assert_eq!(response.body, b"\xff\xfe");
    assert_eq!(
        response.text().unwrap_err().to_string(),
        "response is not UTF-8"
    );
}

#[test]
fn a_connection_that_cannot_be_made_names_the_target() {
    let dir = TempDir::new("http-lite");
    let socket = dir.join("nobody-listens.sock");

    let error = send(&Transport::Unix(socket.clone()), &STATUS, &generous()).unwrap_err();

    assert!(matches!(error, HttpError::Connect(_)), "{error:?}");
    assert!(
        error.to_string().contains(&socket.display().to_string()),
        "{error}"
    );
}

/// A loopback port that nothing listens on. Binding `127.0.0.1:0` and dropping the listener
/// proves nothing: the kernel may hand the number to a parallel test's outgoing connection. A
/// reserved port is one no other test is given (Windows has no pool, and keeps the old way).
fn closed_port() -> u16 {
    #[cfg(unix)]
    {
        crate::testkit::reserve_port()
    }
    #[cfg(not(unix))]
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }
}

/// A backend's readiness poll records this text while the port is not open yet, and it ends
/// up in `readiness timed out after N ms: <text>`.
#[test]
fn a_refused_tcp_connect_keeps_the_former_text() {
    let port = closed_port();
    let tcp = Transport::Tcp(std::net::SocketAddr::from(([127, 0, 0, 1], port)));

    let error = send(&tcp, &STATUS, &generous()).unwrap_err();
    let through_backend = crate::backend_http::fetch_body_with(
        Port::from(port),
        "/health",
        &limits(Duration::from_secs(5), 1024),
    )
    .unwrap_err();

    assert!(matches!(error, HttpError::Refused(_)), "{error:?}");
    let former = format!("connect :{port}: ");
    assert!(error.to_string().starts_with(&former), "{error}");
    assert!(matches!(through_backend, HttpError::Refused(_)));
    let through_backend = through_backend.to_string();
    assert!(through_backend.starts_with(&former), "{through_backend}");
    assert!(through_backend.contains("refused"), "{through_backend}");
}

/// A Unix request is half-closed (the daemon reads to EOF, as every `serve_reply` test
/// shows); a TCP request must not be, or a backend may take the client for gone.
#[test]
fn a_tcp_request_is_not_half_closed() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let request_len = STATUS.encode().len();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = vec![0_u8; request_len];
        stream.read_exact(&mut request).unwrap();
        // The request is complete. A half-close would read as EOF here; an open connection
        // has nothing to say until the deadline of this observation.
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let mut probe = [0_u8; 1];
        // negative assertion: bounded observation window
        let after_request = stream.read(&mut probe);
        stream.write_all(&http_ok("{}")).unwrap();
        after_request
    });
    let tcp = Transport::Tcp(std::net::SocketAddr::from(([127, 0, 0, 1], port)));

    let response = send(&tcp, &STATUS, &generous()).unwrap();
    let after_request = server.join().unwrap();

    assert_eq!(response.status, 200);
    let error = after_request.expect_err("the connection stays open after the request");
    assert!(
        matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
        "{error:?}"
    );
}

/// The backends see the request bytes they have always seen from the backend facade.
#[test]
fn backend_requests_keep_their_bytes_and_their_answers() {
    let server = serve_once(vec![http_ok("{\"ok\":true}"), http_ok("posted")]);
    let port = server.port;
    let timeout = Duration::from_secs(5);

    let read =
        crate::backend_http::fetch_body_with(Port::from(port), "/metrics", &limits(timeout, 1024));
    let write = crate::backend_http::post_json(
        Port::from(port),
        "/slots/0",
        b"{\"a\":1}",
        &limits(timeout, 1024),
    );

    assert_eq!(read.unwrap(), "{\"ok\":true}");
    assert_eq!(write.unwrap().text().unwrap(), "posted");
    assert_eq!(
        server.requests(),
        vec![
            format!("GET /metrics HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
            format!("POST /slots/0 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{{\"a\":1}}").into_bytes(),
        ]
    );
}

#[test]
fn backend_requests_quote_the_status_line_of_a_refusal() {
    let server = serve_once(vec![
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n".to_vec(),
    ]);

    let error = crate::backend_http::fetch_body_with(
        Port::from(server.port),
        "/health",
        &limits(Duration::from_secs(5), 1024),
    )
    .unwrap_err();

    let HttpError::Status(reply) = &error else {
        panic!("not a status error: {error:?}");
    };
    assert_eq!(reply.code, 503);
    assert_eq!(reply.status_line, "HTTP/1.1 503 Service Unavailable");
    assert_eq!(reply.body, "");
    assert_eq!(error.to_string(), "HTTP/1.1 503 Service Unavailable");
}
