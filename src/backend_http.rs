//! The facade for calls to a local backend: its `GET` and `POST` requests over the loopback
//! port, made through [`crate::http_lite`] and used by telemetry, readiness, shutdown and
//! slot-cache operations, and the one `POST` that carries the public port's bearer token
//! ([`post_json_bearer`]).
//!
//! Every call here expects a `200`: any other answer is [`HttpError::Status`] with the status
//! line. What a call may take and read is the caller's [`Limits`]; [`fetch_body`] uses the
//! defaults below.

use crate::http_lite::{self, HttpError, Limits, Request, Response, Transport};
use crate::units::Port;
use std::net::SocketAddr;
use std::time::Duration;

pub(crate) const BACKEND_HTTP_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const BACKEND_HTTP_MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// How long a read made while a lock is held, or while a model is stopping, may take.
const QUICK_FETCH_TIMEOUT: Duration = Duration::from_millis(250);

/// The body of `GET path` on the backend at `port`, within the default limits.
pub(crate) fn fetch_body(port: Port, path: &str) -> Result<String, HttpError> {
    fetch_body_with(
        port,
        path,
        &Limits::new(BACKEND_HTTP_TIMEOUT, BACKEND_HTTP_MAX_RESPONSE_BYTES),
    )
}

/// The body of `GET path` on the backend at `port`, within a quarter of a second and the default
/// size: for a reading taken where waiting is not an option.
pub(crate) fn fetch_body_quickly(port: Port, path: &str) -> Result<String, HttpError> {
    fetch_body_with(
        port,
        path,
        &Limits::new(QUICK_FETCH_TIMEOUT, BACKEND_HTTP_MAX_RESPONSE_BYTES),
    )
}

/// The body of `GET path` on the backend at `port`, within `limits`.
pub(crate) fn fetch_body_with(
    port: Port,
    path: &str,
    limits: &Limits,
) -> Result<String, HttpError> {
    let call = Call {
        method: "GET",
        path,
        body: b"",
        bearer: None,
    };
    exchange(port, &call, limits)?.text().map(str::to_owned)
}

/// `POST path` with a JSON `body` to the backend at `port`; the `200` answer.
pub(crate) fn post_json(
    port: Port,
    path: &str,
    body: &[u8],
    limits: &Limits,
) -> Result<Response, HttpError> {
    let call = Call {
        method: "POST",
        path,
        body,
        bearer: None,
    };
    exchange(port, &call, limits)
}

/// [`post_json`] to a port that demands a bearer token (the public inference port): the token
/// goes out as `Authorization: Bearer <token>` and nowhere else. The header text is built here and
/// overwritten once the request is sent (the encoded request `http_lite` writes is a copy that is
/// freed as it is); it appears in no error, no log line and no `Debug`.
pub(crate) fn post_json_bearer(
    port: Port,
    path: &str,
    body: &[u8],
    bearer: &str,
    limits: &Limits,
) -> Result<Response, HttpError> {
    let call = Call {
        method: "POST",
        path,
        body,
        bearer: Some(bearer),
    };
    exchange(port, &call, limits)
}

/// One call of this module: what differs between a read, a post and a post with a token.
struct Call<'a> {
    method: &'a str,
    path: &'a str,
    body: &'a [u8],
    bearer: Option<&'a str>,
}

/// One request to `127.0.0.1:port`, with the headers every backend call has always carried.
fn exchange(port: Port, call: &Call<'_>, limits: &Limits) -> Result<Response, HttpError> {
    let host = format!("127.0.0.1:{port}");
    let length = call.body.len().to_string();
    let mut authorization = call.bearer.map(|token| format!("Bearer {token}"));
    let mut headers: Vec<(&str, &str)> = vec![
        ("Host", &host),
        ("Content-Type", "application/json"),
        ("Content-Length", &length),
        ("Connection", "close"),
    ];
    if let Some(value) = authorization.as_deref() {
        headers.push(("Authorization", value));
    }
    let request = Request {
        method: call.method,
        path: call.path,
        headers: &headers,
        body: call.body,
    };
    let transport = Transport::Tcp(SocketAddr::from(([127, 0, 0, 1], port.get())));
    let response = http_lite::send(&transport, &request, limits);
    if let Some(value) = authorization.take() {
        // The header text held the token: overwrite it before it is freed.
        let mut bytes = value.into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
    let response = response?;
    if response.status == 200 {
        Ok(response)
    } else {
        Err(HttpError::Status(response.into_status_reply()))
    }
}

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::{http_ok, serve_once};
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Instant;

    fn read_backend_request_headers(stream: &TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                return;
            }
        }
    }

    #[test]
    fn backend_body_fetch_rejects_response_over_configured_byte_limit() {
        let server = serve_once(vec![http_ok(&"x".repeat(128))]);

        let error = fetch_body_with(
            Port::from(server.port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 64),
        )
        .unwrap_err();

        // Was `backend response exceeds 64 bytes`; the transport's wording now.
        assert!(
            matches!(error, HttpError::TooLarge { limit: 64 }),
            "{error:?}"
        );
        assert_eq!(error.to_string(), "response exceeds byte limit (64)");
        assert!(server.requests()[0].starts_with(b"GET /metrics "));
    }

    /// One byte every 10 ms, until the reader hangs up or 100 have gone.
    fn trickle(stream: &mut std::net::TcpStream) {
        for _ in 0..100 {
            if stream.write_all(b"x").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn backend_body_fetch_enforces_total_deadline_against_trickle_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let responder = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request_line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut request_line)
                .unwrap();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
            trickle(&mut stream);
        });
        let started_at = Instant::now();

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_millis(60), 2048),
        )
        .unwrap_err();

        assert!(started_at.elapsed() < Duration::from_millis(300));
        assert!(error.to_string().contains("deadline"), "{error}");
        responder.join().unwrap();
    }

    #[test]
    fn backend_body_fetch_rejects_early_eof_for_declared_content_length() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nshort".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(error.to_string().contains("Content-Length"), "{error}");
    }

    #[test]
    fn backend_body_fetch_rejects_transfer_encoding_case_insensitively() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\ntRaNsFeR-EnCoDiNg: chunked\r\n\r\n2\r\nOK\r\n0\r\n\r\n".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(
            error.to_string().contains("unsupported Transfer-Encoding"),
            "{error}"
        );
    }

    #[test]
    fn backend_body_fetch_rejects_malformed_transfer_encoding_header() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding : chunked\r\n\r\n0\r\n\r\n".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(
            error.to_string().contains("malformed HTTP response header"),
            "{error}"
        );
    }

    #[test]
    fn backend_body_fetch_uses_case_insensitive_content_length_without_waiting_for_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release_tx, release_rx) = mpsc::channel();
        let responder = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_backend_request_headers(&stream);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncOnTeNt-LeNgTh: 2\r\n\r\nOK")
                .unwrap();
            release_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        });

        let result = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_millis(100), 128),
        );
        release_tx.send(()).unwrap();
        responder.join().unwrap();

        assert_eq!(result.unwrap(), "OK");
    }

    #[test]
    fn backend_body_fetch_rejects_conflicting_content_lengths() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\ncontent-length: 3\r\n\r\nOK".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(
            error.to_string().contains("conflicting Content-Length"),
            "{error}"
        );
    }

    #[test]
    fn backend_body_fetch_rejects_duplicate_content_length() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\ncontent-length: 2\r\n\r\nOK".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(
            error.to_string().contains("duplicate Content-Length"),
            "{error}"
        );
    }

    #[test]
    fn backend_body_fetch_rejects_invalid_content_length() {
        let server = serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: nope\r\n\r\nOK".to_vec(),
        ]);
        let port = server.port;

        let error = fetch_body_with(
            Port::from(port),
            "/metrics",
            &Limits::new(Duration::from_secs(1), 128),
        )
        .unwrap_err();

        assert!(
            error.to_string().contains("invalid Content-Length"),
            "{error}"
        );
    }
}
