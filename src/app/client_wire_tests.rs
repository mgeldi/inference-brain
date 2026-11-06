//! The bytes the tray app puts on the control socket.
use super::client::{get, save_hibernation_policy};
use crate::hibernation_policy::HibernationPolicy;
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply};
use crate::testkit::TempDir;
use std::path::Path;

/// The request bytes a daemon sees when `call` talks to it.
fn sent(call: impl FnOnce(&Path)) -> String {
    let dir = TempDir::new("app-wire");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);
    call(&socket);
    String::from_utf8(server.join().unwrap()).unwrap()
}

#[test]
fn a_read_sends_a_zero_length() {
    let request = sent(|socket| {
        assert_eq!(get(socket, "/hibernation").unwrap(), serde_json::json!({}));
    });

    assert_eq!(
        request,
        "GET /hibernation HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn a_write_sends_json_with_its_length() {
    let policy = HibernationPolicy::default();
    let request = sent(|socket| save_hibernation_policy(socket, &policy).unwrap());

    let body = serde_json::to_string(&policy).unwrap();
    assert_eq!(
        request,
        format!(
            "POST /hibernation HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    );
}
