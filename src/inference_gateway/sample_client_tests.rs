//! The app's own Test button against the real public port: the request the product service
//! sends (`product::sample_over_port`) meets the gateway's real token check, the same one every
//! other client meets (R-8).
//!
//! Without the token the port turns the test away from its head and the product words it (a
//! sentence and the code, no JSON); with the token the test is served, and the gateway strips its
//! own token before the backend sees the request.

use super::auth_tests::{TOKEN, auth_fixture, head_reading_backend, token_auth};
use super::failure_tests::{assert_untouched, unserved_backend};
use super::routing_tests::json_answer;
use crate::product::{ProductError, sample_over_port};
use crate::testkit::PATIENCE;

/// The answer of a backend that serves the fixture model, in the shape of a chat completion.
fn chat_answer() -> String {
    json_answer(
        r#"{"id":"chatcmpl-1","object":"chat.completion","model":"fixture","choices":[{"index":0,"message":{"role":"assistant","content":"pong"}}]}"#,
    )
}

#[test]
fn the_test_without_the_token_is_turned_away_at_the_door_in_plain_words() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);

    let error = sample_over_port(public.get(), "fixture", "ping", None).unwrap_err();

    assert!(
        matches!(&error, ProductError::GatewayRefused { code, .. } if code == "not_authorised"),
        "{error}"
    );
    let words = error.to_string();
    for raw in ["{", "inference_gateway", "not_authorised", "bearer token"] {
        assert!(!words.contains(raw), "raw `{raw}` in {words}");
    }
    assert_untouched(&backend);
}

#[test]
fn a_wrong_key_is_the_same_refusal_in_the_same_words() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let backend = unserved_backend(private);

    let error =
        sample_over_port(public.get(), "fixture", "ping", Some("not-the-gateway-key")).unwrap_err();

    assert!(
        matches!(&error, ProductError::GatewayRefused { code, .. } if code == "not_authorised"),
        "{error}"
    );
    assert_untouched(&backend);
}

#[test]
fn the_test_with_the_token_is_served_and_the_backend_never_sees_the_token() {
    let (_host, _gateway, _admission, public, private) = auth_fixture(token_auth());
    let heads = head_reading_backend(private, &chat_answer(), 1);

    let answer = sample_over_port(public.get(), "fixture", "ping", Some(TOKEN)).unwrap();

    assert_eq!(answer, "pong");
    let head = heads.recv_timeout(PATIENCE).unwrap();
    assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
    assert!(
        !head.contains(TOKEN),
        "the gateway strips its own token: {head}"
    );
}

/// The lines the Recent list shows when the port turns a client away are words for a person: no
/// rule number (`R-8`), no catalog key (`gateway_auth = token`), no code word, and no value.
#[test]
fn the_lines_of_the_recent_list_are_words_without_rule_numbers_or_keys() {
    use super::auth::AuthRefusal;
    use crate::units::Port;

    let peer = std::net::IpAddr::from([127, 0, 0, 1]);
    for refusal in [
        AuthRefusal::Token,
        AuthRefusal::Host,
        AuthRefusal::TokenUnavailable,
    ] {
        let line = refusal.message(Port::from(8081), peer);
        for jargon in [
            "R-8",
            "R-M3",
            "gateway_auth",
            "gateway_token",
            "bearer",
            "keyring",
            "DNS-rebinding",
            "Origin",
        ] {
            assert!(!line.contains(jargon), "`{jargon}` in: {line}");
        }
        assert!(line.contains("8081"), "{line}");
    }
    assert_eq!(
        AuthRefusal::Token.message(Port::from(8081), peer),
        "An app was turned away: it sent no valid key. (from 127.0.0.1 to inference port 8081)"
    );
}
