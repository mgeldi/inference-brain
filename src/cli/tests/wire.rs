//! The bytes the command-line client puts on the control socket.
use crate::cli::client::{client_get, client_mode, client_post, client_switch};
use crate::cli::health::daemon_json_body;
use crate::cli::session::{
    SHUTDOWN_TIMEOUT, request_daemon_shutdown, request_daemon_shutdown_within,
};
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply, serve_with};
use crate::protocol::client::ControlClient;
use crate::testkit::TempDir;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

/// The request bytes a daemon sees when `call` talks to it.
fn sent(call: impl FnOnce(PathBuf)) -> String {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);
    call(socket);
    String::from_utf8(server.join().unwrap()).unwrap()
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

#[test]
fn switch_posts_json_with_its_length() {
    let request = sent(|socket| client_switch(socket, args(&["--preset", "deep", "m"])).unwrap());

    let body = r#"{"model":"m","preset":"deep"}"#;
    assert_eq!(
        request,
        format!(
            "POST /switch HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    );
}

#[test]
fn switch_adds_the_port_to_its_body() {
    let request = sent(|socket| {
        client_switch(socket, args(&["--port", "8081", "--preset", "deep", "m"])).unwrap()
    });

    assert!(
        request.ends_with("\r\n\r\n{\"model\":\"m\",\"preset\":\"deep\",\"port\":8081}"),
        "{request}"
    );
}

#[test]
fn mode_posts_json_with_its_length() {
    let request = sent(|socket| client_mode(socket, args(&["coding"])).unwrap());

    assert_eq!(
        request,
        "POST /mode HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 17\r\n\r\n{\"mode\":\"coding\"}"
    );
}

#[test]
fn shutdown_posts_a_zero_length() {
    let request = sent(|socket| request_daemon_shutdown(&socket).unwrap());

    assert_eq!(
        request,
        "POST /shutdown HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn a_refused_shutdown_quotes_the_status_line() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = serve_reply(
        &dir,
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\n\r\n{}",
    );

    let error = request_daemon_shutdown(&socket).unwrap_err();
    server.join().unwrap();

    assert_eq!(error.to_string(), "HTTP/1.1 503 Service Unavailable");
}

#[test]
fn ib_shutdown_keeps_its_two_minute_deadline() {
    // A daemon stops its model before it answers; the tray's five seconds would cut that short.
    assert_eq!(SHUTDOWN_TIMEOUT, Duration::from_secs(120));
}

/// A daemon that answers `/shutdown` after `delay`.
fn slow_daemon(dir: &TempDir, delay: Duration) -> (PathBuf, std::thread::JoinHandle<()>) {
    serve_with(dir, move |mut stream| {
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        std::thread::sleep(delay);
        // best effort: an impatient client has gone by now
        let _ = stream.write_all(OK_EMPTY);
    })
}

#[test]
fn a_shutdown_waits_for_a_slow_answer_within_its_deadline() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = slow_daemon(&dir, Duration::from_millis(300));

    let result = request_daemon_shutdown_within(&socket, Duration::from_secs(5));

    server.join().unwrap();
    result.unwrap();
}

#[test]
fn a_shutdown_gives_up_at_its_deadline() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = slow_daemon(&dir, Duration::from_millis(300));

    let result = request_daemon_shutdown_within(&socket, Duration::from_millis(50));

    server.join().unwrap();
    assert_eq!(result.unwrap_err().to_string(), "request deadline exceeded");
}

#[test]
fn the_liveness_probe_sends_a_get_with_a_zero_length() {
    let request = sent(|socket| assert!(ControlClient::new(socket).ping()));

    assert_eq!(request, "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn a_read_command_sends_a_get_with_a_zero_length() {
    let request = sent(|socket| client_get(socket, "/status").unwrap());

    assert_eq!(request, "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn a_lifecycle_command_posts_a_zero_length() {
    let request = sent(|socket| client_post(socket, "/stop").unwrap());

    assert_eq!(request, "POST /stop HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn health_reads_send_a_get_with_a_zero_length() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);

    let body = daemon_json_body(&socket, "/gpu").unwrap();
    let request = server.join().unwrap();

    assert_eq!(body, "{}");
    assert_eq!(request, b"GET /gpu HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn health_reads_quote_the_status_line_of_a_refusal() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = serve_reply(
        &dir,
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}",
    );

    let error = daemon_json_body(&socket, "/gpu").unwrap_err();
    server.join().unwrap();

    assert_eq!(error.to_string(), "HTTP/1.1 404 Not Found");
}

#[test]
fn a_refused_command_fails_with_the_reply_body() {
    let dir = TempDir::new("cli-wire");
    let (socket, server) = serve_reply(
        &dir,
        b"HTTP/1.1 409 Conflict\r\nContent-Length: 19\r\n\r\n{\"error\":\"running\"}",
    );

    let error = client_post(socket, "/start").unwrap_err();
    server.join().unwrap();

    assert_eq!(error.to_string(), r#"{"error":"running"}"#);
}
