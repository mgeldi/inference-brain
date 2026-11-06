//! `ControlClient` against a fake daemon on a Unix socket: deadlines, limits and what a daemon
//! at its connection cap makes of a call. The transport rules themselves are pinned in
//! `http_lite`; these are the client's view of them.
use super::CAPACITY_REJECTION_BODY;
use super::client::{ControlClient, MUTATION_TIMEOUT, READ_TIMEOUT};
use super::error::ClientError;
use super::status::StartupState;
use crate::http_lite::{HttpError, StatusReply};
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::supervisor::DAEMON_SHUTTING_DOWN_ERROR;
use crate::testkit::TempDir;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

fn serve(dir: &TempDir, response: Vec<u8>, delay: Duration) -> (PathBuf, thread::JoinHandle<()>) {
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut input = Vec::new();
        stream.read_to_end(&mut input).unwrap();
        thread::sleep(delay);
        // best effort: a client that gave up has nothing left to read
        let _ = stream.write_all(&response);
    });
    (socket, handle)
}

fn capacity_reply() -> Vec<u8> {
    format!(
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{CAPACITY_REJECTION_BODY}",
        CAPACITY_REJECTION_BODY.len()
    )
    .into_bytes()
}

#[test]
fn full_listener_backlog_obeys_the_connection_deadline() {
    let dir = TempDir::new("tui-backlog");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    crate::testkit::zero_backlog(&listener);
    let _pending = UnixStream::connect(&socket).unwrap();
    let server = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(listener);
    });
    let started = Instant::now();

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .get_text("/status", Duration::from_millis(60));

    assert!(result.is_err());
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "connect waited for full listener backlog"
    );
    server.join().unwrap();
}

#[test]
fn http_error_status_is_an_error() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(
        &dir,
        b"HTTP/1.1 409 Conflict\r\nContent-Length: 19\r\n\r\n{\"error\":\"running\"}".to_vec(),
        Duration::ZERO,
    );

    let result =
        ControlClient::new(&socket).post_text("/switch", &serde_json::json!({}), MUTATION_TIMEOUT);

    server.join().unwrap();
    let error = result.unwrap_err();
    assert!(
        matches!(error, ClientError::Status(StatusReply { code: 409, .. })),
        "{error:?}"
    );
    assert!(error.to_string().contains("409"));
    assert!(error.to_string().contains("running"));
}

#[test]
fn capacity_503_renders_as_daemon_busy() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(&dir, capacity_reply(), Duration::ZERO);

    let result = ControlClient::new(&socket).get_text("/status", READ_TIMEOUT);

    server.join().unwrap();
    assert_eq!(
        result.unwrap_err().to_string(),
        "daemon busy: too many connections"
    );
}

/// A daemon at its connection cap answers and closes without reading the
/// request. The reply still counts; the write failure is only reported
/// when nothing came back.
#[test]
fn peer_close_during_the_write_still_yields_the_reply() {
    let dir = TempDir::new("tui-cap");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let response = capacity_reply();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        // Let the client block on its oversized request first.
        thread::sleep(Duration::from_millis(100));
        stream.write_all(&response).unwrap();
        drop(stream);
    });

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .post_text(
            "/switch",
            &"x".repeat(8 * 1024 * 1024),
            Duration::from_secs(5),
        );

    server.join().unwrap();
    assert_eq!(
        result.unwrap_err().to_string(),
        "daemon busy: too many connections"
    );
}

#[test]
fn peer_close_with_no_reply_reports_the_write_failure() {
    let dir = TempDir::new("tui-noreply");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_millis(100));
        drop(stream);
    });

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .post_text(
            "/switch",
            &"x".repeat(8 * 1024 * 1024),
            Duration::from_secs(5),
        );

    server.join().unwrap();
    let error = result.unwrap_err().to_string();
    assert!(error.starts_with("write request: "), "{error}");
}

#[test]
fn response_deadline_bounds_delayed_server() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(
        &dir,
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".to_vec(),
        Duration::from_millis(250),
    );
    let started = Instant::now();

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .get_text("/status", Duration::from_millis(50));

    assert!(result.is_err(), "delayed response was accepted");
    assert!(started.elapsed() < Duration::from_millis(200));
    server.join().unwrap();
}

#[test]
fn slow_drip_cannot_extend_total_deadline() {
    let dir = TempDir::new("tui-drip");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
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

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .get_text("/status", Duration::from_millis(75));

    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_millis(300));
    server.join().unwrap();
}

/// A server that reads nothing and lets go only once the client is back: the connection stays
/// open while the call runs, so the only thing that can end the write is the call's own 60 ms
/// deadline. A server that closed after a 300 ms sleep left the outcome to the clock, which a
/// loaded machine turns against the test.
#[test]
fn stalled_reader_cannot_hold_a_write_forever() {
    let dir = TempDir::new("tui-write");
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let (let_go, client_returned) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        // A stalled reader: nothing is read, and the peer is still there when the call ends.
        client_returned.recv().unwrap();
        drop(stream);
    });

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .post_text(
            "/switch",
            &"x".repeat(8 * 1024 * 1024),
            Duration::from_millis(60),
        );

    // The server let go only now, so a write that gave up did so on its deadline.
    let_go.send(()).unwrap();
    server.join().unwrap();
    let error = result.unwrap_err();
    assert!(
        matches!(&error, ClientError::Transport(HttpError::Timeout)),
        "the write must end on the call's deadline, not on a close: {error:?}"
    );
}

#[test]
fn response_byte_budget_rejects_large_body() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(
        &dir,
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: 2000\r\n\r\n{}",
            "x".repeat(2000)
        )
        .into_bytes(),
        Duration::ZERO,
    );

    let result = ControlClient::new(&socket)
        .with_max_response_bytes(1024)
        .get_text("/logs", Duration::from_secs(1));

    server.join().unwrap();
    assert!(result.unwrap_err().to_string().contains("limit"));
}

#[test]
fn daemon_responds_only_to_a_serving_or_saturated_daemon() {
    let temp = TempDir::new("daemon");
    for (status, body, expected) in [
        (200, r#"{"ok":true}"#, true),
        (503, CAPACITY_REJECTION_BODY, true),
        (
            503,
            &format!(r#"{{"error":"{DAEMON_SHUTTING_DOWN_ERROR}"}}"#),
            false,
        ),
        (500, r#"{"error":"boom"}"#, false),
    ] {
        let socket = temp.join(format!("{status}-{}.sock", body.len()));
        let listener = UnixListener::bind(&socket).unwrap();
        let response = format!(
            "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            stream.write_all(response.as_bytes()).unwrap();
        });
        assert_eq!(
            ControlClient::new(&socket).ping(),
            expected,
            "{status} {body}"
        );
        server.join().unwrap();
    }
}

#[test]
fn a_daemon_that_is_not_there_does_not_answer_a_ping() {
    let dir = TempDir::new("daemon");

    assert!(!ControlClient::new(dir.join("nobody-listens.sock")).ping());
}

fn ok_reply(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// What the daemon served in one of the situations pinned under `tests/fixtures/protocol/`.
fn served_document(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/protocol")
        .join(format!("{name}.json"));
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn status_reads_the_served_document_as_a_type() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(
        &dir,
        ok_reply(&served_document("status-ready")),
        Duration::ZERO,
    );

    let status = ControlClient::new(&socket).status().unwrap();

    server.join().unwrap();
    assert_eq!(status.model.as_deref(), Some("vision-test"));
    assert_eq!(status.startup_state(), Some(StartupState::Ready));
}

#[test]
fn models_reads_the_served_document_as_a_type() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(
        &dir,
        ok_reply(&served_document("models-slots")),
        Duration::ZERO,
    );

    let models = ControlClient::new(&socket).models().unwrap();

    server.join().unwrap();
    assert_eq!(models.default_model, "llama-pool-test");
    assert_eq!(models.models.len(), 4);
}

#[test]
fn a_status_reply_that_is_not_a_status_document_is_a_decode_error() {
    let dir = TempDir::new("tui-client");
    let (socket, server) = serve(&dir, ok_reply("[1,2]"), Duration::ZERO);

    let error = ControlClient::new(&socket).status().unwrap_err();

    server.join().unwrap();
    assert!(matches!(&error, ClientError::Decode { path, .. } if path == "/status"));
}
