//! The sample request goes through the one loopback client for backends (`backend_http`): what a
//! served answer, a refusal, a body that is not JSON and a port nobody listens on become.
//!
//! The loopback server is portable, so these run on Windows too; only the unbound port comes from
//! the Unix half of `testkit` (`reserve_port`).
use super::*;
use crate::testkit::{http_ok, serve_once};
use serde_json::json;

fn target(port: u16) -> SampleTarget {
    SampleTarget {
        port,
        model: "served-name".into(),
        backend: None,
    }
}

fn reply(status_line: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

#[test]
fn the_text_of_the_first_choice_is_the_sample_and_the_request_names_the_model() {
    let server = serve_once(vec![http_ok(
        r#"{"choices":[{"message":{"content":"hello there"}}]}"#,
    )]);

    let sample = request(&target(server.port), "say hi", None).unwrap();

    assert_eq!(sample, "hello there");
    let request = String::from_utf8(server.requests().remove(0)).unwrap();
    assert!(
        request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"),
        "{request}"
    );
    let (_, body) = request.split_once("\r\n\r\n").unwrap();
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["model"], "served-name");
    assert_eq!(body["messages"][0]["content"], "say hi");
    assert_eq!(body["max_tokens"], 128);
    assert_eq!(body["stream"], false);
}

#[test]
fn an_answer_without_chat_content_says_so() {
    let server = serve_once(vec![http_ok(r#"{"choices":[]}"#)]);

    let error = request(&target(server.port), "hi", None).unwrap_err();
    assert!(matches!(error, ProductError::SampleNoContent));
}

#[test]
fn a_refusal_is_the_error_the_backend_gave_or_its_whole_body() {
    let server = serve_once(vec![
        reply("503 Service Unavailable", r#"{"error":"model busy"}"#),
        reply("400 Bad Request", r#"{"detail":"bad prompt"}"#),
    ]);

    let busy = request(&target(server.port), "hi", None).unwrap_err();
    let bad = request(&target(server.port), "hi", None).unwrap_err();

    assert!(
        matches!(&busy, ProductError::BackendRefused(error) if error == &json!("model busy")),
        "{busy}"
    );
    assert!(
        matches!(&bad, ProductError::BackendRefused(error) if error == &json!({"detail": "bad prompt"})),
        "{bad}"
    );
}

#[test]
fn a_body_that_is_not_json_is_a_response_that_cannot_be_parsed() {
    let server = serve_once(vec![http_ok("not json")]);

    let error = request(&target(server.port), "hi", None).unwrap_err();

    assert!(matches!(error, ProductError::LocalResponse(_)), "{error}");
    assert!(
        error
            .to_string()
            .starts_with("parse local model response: ")
    );
}

#[cfg(unix)]
#[test]
fn a_port_nobody_listens_on_is_a_request_that_did_not_complete() {
    let error = request(&target(crate::testkit::reserve_port()), "hi", None).unwrap_err();

    assert!(matches!(error, ProductError::LocalRequest(_)), "{error}");
    assert!(error.to_string().starts_with("local inference request: "));
}

#[test]
fn a_model_servers_refusal_is_its_sentence_and_json_only_when_it_said_nothing_else() {
    for (said, words) in [
        (json!("model busy"), "model busy"),
        (
            json!({"code": 500, "message": "out of memory", "type": "server_error"}),
            "out of memory",
        ),
        (
            json!({"detail": "bad prompt"}),
            r#"{"detail":"bad prompt"}"#,
        ),
        (json!({"message": 5}), r#"{"message":5}"#),
        (json!(7), "7"),
    ] {
        assert_eq!(
            ProductError::BackendRefused(said.clone()).to_string(),
            words,
            "{said}"
        );
    }
}
