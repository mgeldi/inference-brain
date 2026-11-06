//! What a call returns: a `Response` once the parser has accepted its framing, whatever its status,
//! and `StatusReply`, the one value that names a reply the caller does not accept (code, status
//! line, body).

use super::HttpError;

/// A complete response whose framing the parser accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Response {
    pub status: u16,
    /// The first line as received (`HTTP/1.1 503 Service Unavailable`), for the messages that
    /// quote it.
    pub status_line: String,
    /// Every header in the order received; values are trimmed.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// A reply whose status the caller does not accept: the one place that names such a reply. The
/// control client's refusals and the backend facade's wrong answers both carry it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatusReply {
    pub(crate) code: u16,
    /// The first line as received (`HTTP/1.1 409 Conflict`).
    pub(crate) status_line: String,
    /// The body as received.
    pub(crate) body: String,
}

impl Response {
    /// This response as the refusal it is, for a caller that accepts another status. A body that
    /// is not UTF-8 is read lossily: the status line is what such a caller quotes.
    pub(crate) fn into_status_reply(self) -> StatusReply {
        StatusReply {
            code: self.status,
            status_line: self.status_line,
            body: String::from_utf8_lossy(&self.body).into_owned(),
        }
    }

    /// The value of the first header called `name`, compared without regard to case.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "no control client reads response headers yet")
    )]
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The body as text.
    pub(crate) fn text(&self) -> Result<&str, HttpError> {
        std::str::from_utf8(&self.body).map_err(|_| HttpError::Malformed("response is not UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_response_becomes_the_refusal_with_its_code_line_and_body() {
        let response = Response {
            status: 409,
            status_line: "HTTP/1.1 409 Conflict".into(),
            headers: Vec::new(),
            body: b"busy \xff now".to_vec(),
        };

        let reply = response.into_status_reply();

        assert_eq!(reply.code, 409);
        assert_eq!(reply.status_line, "HTTP/1.1 409 Conflict");
        assert_eq!(reply.body, "busy \u{fffd} now");
    }
}
