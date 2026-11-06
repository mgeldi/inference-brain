//! HTTP framing on the control socket.
use crate::config;
use crate::daemon::connection::handle_connection;
use crate::daemon::http::read_http_request;
use crate::platform::ipc::UnixStream;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn read_http_request_waits_for_declared_body_length() {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let handle = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        read_http_request(&mut server, &mut buffer).unwrap();
        String::from_utf8(buffer).unwrap()
    });
    client
        .write_all(b"POST /switch HTTP/1.1\r\nContent-Length: 14\r\n\r\n{\"model\":\"q")
        .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    client.write_all(b"5\"}").unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let request = handle.join().unwrap();

    assert!(request.ends_with("{\"model\":\"q5\"}"));
}

#[test]
fn every_control_response_closes_the_connection() {
    // The handler serves one request and drops the socket. A reply that does
    // not say so lets a pooling client (Node's default agent, Go's
    // http.Client) reuse a dead socket and fail with ECONNRESET.
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));

    for request in [
        "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
        "POST /switch HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
        "GET /nope HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
    ] {
        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(request.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();

        handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        let header = response.split("\r\n\r\n").next().unwrap_or_default();
        assert!(
            header.contains("Connection: close"),
            "{request} answered without a close: {header}"
        );
    }
    supervisor.lock_recover().shutdown();
}
