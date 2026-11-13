//! WIN-191 through a real gateway over a fake host: a chat completion whose `messages` are empty,
//! not a list, or hold a message without a known role is the client's mistake, answered 400
//! `invalid_request` in the gateway's error shape; the backend is never dialled. A valid chat body
//! is forwarded as the client sent it.

use super::super::failure_tests::{admitted, assert_untouched, body_of, unserved_backend};
use super::super::routing_tests::{post, routing_fixture};

#[test]
fn a_chat_completion_with_messages_an_engine_cannot_answer_is_refused() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);

    for body in [
        r#"{"model":"alpha","messages":[]}"#,
        r#"{"model":"alpha","messages":[{"role":"bogus","content":"hi"}]}"#,
        r#"{"model":"alpha","messages":"hi"}"#,
        r#"{"messages":[{"content":"hi"}]}"#,
    ] {
        let response = post(public, "/v1/chat/completions", body);
        assert!(response.starts_with("HTTP/1.1 400 "), "{body}: {response}");
        let error = &body_of(&response)["error"];
        assert_eq!(error["code"], "invalid_request", "{response}");
        assert!(error["message"].is_string(), "{response}");
        assert!(error["type"].is_string(), "{response}");
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}
