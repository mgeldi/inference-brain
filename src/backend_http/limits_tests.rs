//! `fetch_body_quickly`: the one bounded read for where waiting is not an option.
use super::*;
use crate::testkit::{http_ok, serve_once};
use std::net::TcpListener;
use std::time::Instant;

#[test]
fn a_quick_fetch_returns_the_body_of_a_prompt_answer() {
    let server = serve_once(vec![http_ok("{\"slots\":1}")]);
    let body = fetch_body_quickly(Port::from(server.port), "/slots").unwrap();
    assert_eq!(body, "{\"slots\":1}");
    assert!(server.requests()[0].starts_with(b"GET /slots "));
}

#[test]
fn a_quick_fetch_gives_up_on_a_backend_that_never_answers_within_about_a_quarter_second() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let started = Instant::now();

    let error = fetch_body_quickly(Port::from(port), "/slots").unwrap_err();

    assert!(error.to_string().contains("deadline"), "{error}");
    let waited = started.elapsed();
    assert!(waited >= QUICK_FETCH_TIMEOUT, "{waited:?}");
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    drop(listener);
}
