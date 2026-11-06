//! `ib switch --override` sends `"override": true`, the way out of a `409` from the memory
//! preflight; without it the body is the one clients have always sent.
use crate::cli::client::client_switch;
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply};
use crate::testkit::TempDir;
use std::path::PathBuf;

fn body_sent(words: &[&str]) -> String {
    let dir = TempDir::new("cli-switch-override");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);
    let call = |socket: PathBuf| {
        let args = words.iter().map(ToString::to_string).collect();
        client_switch(socket, args).unwrap();
    };
    call(socket);
    let request = String::from_utf8(server.join().unwrap()).unwrap();
    request.split("\r\n\r\n").nth(1).unwrap().to_owned()
}

#[test]
fn override_is_sent_when_asked_for_and_only_then() {
    assert_eq!(
        body_sent(&["--override", "m"]),
        r#"{"model":"m","preset":"balanced","override":true}"#
    );
    // Wherever it stands among the options.
    assert_eq!(
        body_sent(&["--preset", "deep", "--override", "--port", "8081", "m"]),
        r#"{"model":"m","preset":"deep","port":8081,"override":true}"#
    );
    assert_eq!(body_sent(&["m"]), r#"{"model":"m","preset":"balanced"}"#);
}
