//! The bytes `ControlClient` puts on the control socket. The daemon reads `Content-Length` and
//! `X-Inference-Brain-Client` from a request and nothing else, so these are the whole contract.
use super::client::{ControlClient, MUTATION_TIMEOUT, READ_TIMEOUT};
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply};
use crate::testkit::TempDir;
use std::time::Duration;

/// The request bytes a daemon sees when `call` talks to it.
fn sent(call: impl FnOnce(ControlClient)) -> String {
    let dir = TempDir::new("protocol-wire");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);
    call(ControlClient::new(&socket));
    String::from_utf8(server.join().unwrap()).unwrap()
}

#[test]
fn a_read_sends_a_zero_length() {
    let request = sent(|client| {
        assert_eq!(client.get_text("/gpu", READ_TIMEOUT).unwrap(), "{}");
    });

    assert_eq!(request, "GET /gpu HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn a_tagged_read_puts_the_marker_before_the_length() {
    let request = sent(|client| {
        client
            .with_client_tag("tui-poll")
            .get_text("/status", READ_TIMEOUT)
            .unwrap();
    });

    assert_eq!(
        request,
        "GET /status HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn a_body_is_json_with_its_length() {
    let request = sent(|client| {
        client
            .post_text(
                "/mode",
                &serde_json::json!({"mode": "coding"}),
                MUTATION_TIMEOUT,
            )
            .unwrap();
    });

    assert_eq!(
        request,
        "POST /mode HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 17\r\n\r\n{\"mode\":\"coding\"}"
    );
}

#[test]
fn a_tagged_body_goes_marker_type_length() {
    let request = sent(|client| {
        client
            .with_client_tag("probe")
            .post_text("/mode", &serde_json::json!({}), MUTATION_TIMEOUT)
            .unwrap();
    });

    assert_eq!(
        request,
        "POST /mode HTTP/1.1\r\nX-Inference-Brain-Client: probe\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}"
    );
}

#[test]
fn a_call_without_a_body_posts_a_zero_length_and_no_type() {
    let request = sent(|client| {
        client
            .post_empty("/lease/revoke", MUTATION_TIMEOUT)
            .unwrap();
    });

    assert_eq!(
        request,
        "POST /lease/revoke HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn shutdown_and_ping_are_ordinary_requests() {
    let shutdown = sent(|client| client.shutdown(Duration::from_secs(5)).unwrap());
    let ping = sent(|client| assert!(client.ping()));

    assert_eq!(
        shutdown,
        "POST /shutdown HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
    );
    assert_eq!(ping, "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}
