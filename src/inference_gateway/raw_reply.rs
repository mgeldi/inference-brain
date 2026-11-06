//! Answers the gateway writes as bytes, because no service call is there to write them: the
//! refusal of a connection over a cap, and the form of hyper's own answer to a request it cannot
//! parse, which `client_socket` replaces.
//!
//! hyper answers a request it cannot parse (a malformed request line, a head over its size or
//! header-count limit, a target that is too long) with a status line and no body, before the
//! service sees the request, and gives no way to change that answer. [`rewrite_parse_error`]
//! recognizes it by what only hyper's own looks like: a 400, 414 or 431 whose headers are exactly
//! `connection: close`, `content-length: 0` and `date`.

use super::reply::error_object;
use crate::protocol::gateway::GatewayCode;

/// hyper's answer to a parse error is about 130 bytes; a write longer than this is not it.
const LONGEST_BARE_ANSWER: usize = 512;

/// The 503 sent to a connection over a cap, ready to write: `code` says which cap, and `message`
/// is the sentence that goes with it.
pub(super) fn over_capacity(retry_after_secs: u32, code: GatewayCode, message: &str) -> Vec<u8> {
    let retry_after = retry_after_secs.to_string();
    assemble(
        "HTTP/1.1 503 Service Unavailable",
        &[("retry-after", &retry_after)],
        code,
        message,
    )
}

/// The status line and headers of an error answer, then its JSON body. The answer closes the
/// connection: it is written to a client whose request was never read.
fn assemble(
    status_line: &str,
    extra_headers: &[(&str, &str)],
    code: GatewayCode,
    message: &str,
) -> Vec<u8> {
    let body = serde_json::json!({"error": error_object(code, message)}).to_string();
    let mut answer = format!("{status_line}\r\ncontent-type: application/json\r\n");
    for (name, value) in extra_headers {
        answer.push_str(&format!("{name}: {value}\r\n"));
    }
    answer.push_str(&format!(
        "connection: close\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    ));
    answer.into_bytes()
}

/// The code and the message the JSON answer takes the place of hyper's bare one: the gateway's
/// shape, with its `code`, for a request that never reached the service.
fn refusal_for(code: &str) -> Option<(GatewayCode, &'static str)> {
    match code {
        "400" => Some((
            GatewayCode::InvalidRequest,
            "the request could not be parsed",
        )),
        "414" => Some((GatewayCode::TargetTooLong, "the request target is too long")),
        "431" => Some((
            GatewayCode::HeadersTooLarge,
            "the request headers are too large",
        )),
        _ => None,
    }
}

/// `write`, when it is exactly hyper's answer to a parse error: the JSON answer that takes its
/// place. `None` for anything else.
pub(super) fn rewrite_parse_error(write: &[u8]) -> Option<Vec<u8>> {
    if write.len() > LONGEST_BARE_ANSWER {
        return None;
    }
    let text = std::str::from_utf8(write).ok()?;
    let head = text.strip_suffix("\r\n\r\n")?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next()?;
    let (code, _reason) = status_line.strip_prefix("HTTP/1.1 ")?.split_once(' ')?;
    let (code, message) = refusal_for(code)?;
    let (mut closes, mut empty, mut date) = (false, false, None);
    for line in lines {
        let (name, value) = line.split_once(':')?;
        match (name.to_ascii_lowercase().as_str(), value.trim()) {
            ("connection", "close") => closes = true,
            ("content-length", "0") => empty = true,
            ("date", value) => date = Some(value),
            _ => return None,
        }
    }
    if !(closes && empty) {
        return None;
    }
    let date = date.map(|date| ("date", date));
    Some(assemble(status_line, date.as_slice(), code, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARE_400: &[u8] = b"HTTP/1.1 400 Bad Request\r\nconnection: close\r\ncontent-length: 0\r\ndate: Sun, 25 Oct 2026 21:46:55 GMT\r\n\r\n";

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn hyper_bare_parse_errors_become_the_gateway_json_error() {
        for (code, reason, message, word) in [
            (
                400,
                "Bad Request",
                "the request could not be parsed",
                "invalid_request",
            ),
            (
                414,
                "URI Too Long",
                "the request target is too long",
                "target_too_long",
            ),
            (
                431,
                "Request Header Fields Too Large",
                "the request headers are too large",
                "headers_too_large",
            ),
        ] {
            let bare = format!(
                "HTTP/1.1 {code} {reason}\r\nconnection: close\r\ncontent-length: 0\r\ndate: Sun, 25 Oct 2026 21:46:55 GMT\r\n\r\n"
            );

            let answer = text(rewrite_parse_error(bare.as_bytes()).unwrap());

            let body = format!(
                r#"{{"error":{{"message":"{message}","type":"inference_gateway","code":"{word}"}}}}"#
            );
            assert_eq!(
                answer,
                format!(
                    "HTTP/1.1 {code} {reason}\r\ncontent-type: application/json\r\ndate: Sun, 25 Oct 2026 21:46:55 GMT\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                )
            );
        }
    }

    #[test]
    fn an_answer_that_is_not_hyper_bare_parse_error_is_left_alone() {
        for write in [
            // The service's own JSON answer.
            &b"HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: 2\r\n\r\n{}"[..],
            // A backend's empty answer with a header of its own.
            b"HTTP/1.1 400 Bad Request\r\nx-backend: 1\r\nconnection: close\r\ncontent-length: 0\r\n\r\n",
            // Not a parse error status.
            b"HTTP/1.1 404 Not Found\r\nconnection: close\r\ncontent-length: 0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 0\r\n\r\n",
            // Keeps the connection, or has a length.
            b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n",
            b"HTTP/1.1 400 Bad Request\r\nconnection: close\r\ncontent-length: 3\r\n\r\n",
            // A piece of a body, or of a larger write.
            b"{\"error\":1}",
            b"",
        ] {
            assert_eq!(rewrite_parse_error(write), None, "{write:?}");
        }
        let mut longer = BARE_400.to_vec();
        longer.extend_from_slice(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n");
        assert_eq!(rewrite_parse_error(&longer), None);
    }

    #[test]
    fn the_answer_without_a_date_is_rewritten_without_one() {
        let bare = b"HTTP/1.1 431 Request Header Fields Too Large\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";

        let answer = text(rewrite_parse_error(bare).unwrap());

        assert!(!answer.contains("date:"), "{answer}");
        assert!(answer.starts_with("HTTP/1.1 431 Request Header Fields Too Large\r\n"));
    }

    #[test]
    fn the_over_capacity_answer_is_a_503_that_asks_to_retry() {
        let answer = text(over_capacity(7, GatewayCode::ConnectionsFull, "too many"));

        assert!(
            answer.starts_with("HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\nretry-after: 7\r\n"),
            "{answer}"
        );
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert!(
            head.contains(&format!("content-length: {}", body.len())),
            "{answer}"
        );
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["error"]["type"], "inference_gateway");
        assert_eq!(body["error"]["code"], "connections_full");
    }
}
