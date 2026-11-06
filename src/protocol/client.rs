//! The client of the daemon's control socket, used by the command line, the terminal UI, the tray
//! app and the product services.
//!
//! `ControlClient` makes one request per call on a fresh connection, through `http_lite`. The
//! `*_text` calls return the body of a 2xx reply as text, the typed ones decode it, and any other
//! status is a `ClientError::Status` that carries the reply. Every call takes its timeout from the
//! caller, who passes `READ_TIMEOUT` for reads and `MUTATION_TIMEOUT` for mutations, since a model
//! may have to stop and start. A client can tag its requests (`with_client_tag`), which the daemon
//! uses to keep the terminal UI's polls out of its request history, and cap the size of a reply.
//! `ping` asks whether a daemon is there to attach to.

use super::CAPACITY_REJECTION_BODY;
// The header a client names itself with; the daemon keeps a request tagged with a poll tag
// (`super::POLL_TAGS`) out of its request history.
use super::CLIENT_HEADER;
use super::error::ClientError;
use super::models::ModelsDto;
use super::status::StatusDto;
use crate::http_lite::{self, Limits, Request, Response, StatusReply, Transport};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::PathBuf;
use std::time::Duration;

/// The most bytes a reply (head and body) may have.
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// How long a read waits for the daemon.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a mutation waits: a model may have to stop and start.
pub(crate) const MUTATION_TIMEOUT: Duration = Duration::from_secs(120);

/// One request per call, on a fresh connection to the control socket.
///
/// A body is JSON text with a `Content-Type` and a `Content-Length`; a call without one sends
/// `Content-Length: 0`. The optional client tag goes first.
#[derive(Clone, Debug)]
pub(crate) struct ControlClient {
    transport: Transport,
    client_tag: Option<&'static str>,
    max_response_bytes: usize,
}

impl ControlClient {
    pub(crate) fn new(socket: impl Into<PathBuf>) -> Self {
        Self::over(Transport::Unix(socket.into()))
    }

    fn over(transport: Transport) -> Self {
        Self {
            transport,
            client_tag: None,
            max_response_bytes: MAX_RESPONSE_BYTES,
        }
    }

    /// Replies larger than `limit` bytes fail the call.
    pub(crate) fn with_max_response_bytes(mut self, limit: usize) -> Self {
        self.max_response_bytes = limit;
        self
    }

    /// Marks every request with `X-Inference-Brain-Client: <tag>`.
    pub(crate) fn with_client_tag(mut self, tag: &'static str) -> Self {
        self.client_tag = Some(tag);
        self
    }

    /// `GET path`, the body of a 2xx reply as text.
    pub(crate) fn get_text(&self, path: &str, timeout: Duration) -> Result<String, ClientError> {
        into_text(self.exchange("GET", path, None, timeout)?)
    }

    /// `GET path`, the body of a 2xx reply as `T`.
    pub(crate) fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<T, ClientError> {
        decode(path, &self.get_text(path, timeout)?)
    }

    /// `GET /status`.
    pub(crate) fn status(&self) -> Result<StatusDto, ClientError> {
        self.get("/status", READ_TIMEOUT)
    }

    /// `GET /models`.
    pub(crate) fn models(&self) -> Result<ModelsDto, ClientError> {
        self.get("/models", READ_TIMEOUT)
    }

    /// `POST path` with `body` as JSON, the body of a 2xx reply as text.
    pub(crate) fn post_text<B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<String, ClientError> {
        let body = serde_json::to_string(body).map_err(|source| ClientError::Encode {
            path: path.to_string(),
            source,
        })?;
        into_text(self.exchange("POST", path, Some(&body), timeout)?)
    }

    /// `POST path` with `body` as JSON, the body of a 2xx reply as `T`.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used once the product service moves to ControlClient"
        )
    )]
    pub(crate) fn post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<T, ClientError> {
        decode(path, &self.post_text(path, body, timeout)?)
    }

    /// `POST path` without a body, the body of a 2xx reply as text.
    pub(crate) fn post_empty_text(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<String, ClientError> {
        into_text(self.exchange("POST", path, None, timeout)?)
    }

    /// `POST path` without a body; the reply only has to be 2xx.
    pub(crate) fn post_empty(&self, path: &str, timeout: Duration) -> Result<(), ClientError> {
        self.post_empty_text(path, timeout).map(|_| ())
    }

    /// Whether a daemon answers: it serves `/status`, or it is at its connection cap and says
    /// so. Any other reply (a daemon that is shutting down, say) is not a daemon to attach to.
    pub(crate) fn ping(&self) -> bool {
        self.exchange("GET", "/status", None, READ_TIMEOUT)
            .is_ok_and(|response| {
                response.status == 200
                    || (response.status == 503
                        && response.body == CAPACITY_REJECTION_BODY.as_bytes())
            })
    }

    /// Asks the daemon to shut down, waiting up to `timeout` for its answer. A caller that
    /// is about to wait for the daemon to exit anyway keeps this short; one that is not
    /// (`ib shutdown`) leaves room for the daemon to stop its model first.
    pub(crate) fn shutdown(&self, timeout: Duration) -> Result<(), ClientError> {
        self.post_empty("/shutdown", timeout)
    }

    fn exchange(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        timeout: Duration,
    ) -> Result<Response, ClientError> {
        let length = body.map_or(0, str::len).to_string();
        let mut headers = Vec::with_capacity(3);
        if let Some(tag) = self.client_tag {
            headers.push((CLIENT_HEADER, tag));
        }
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        headers.push(("Content-Length", length.as_str()));
        let request = Request {
            method,
            path,
            headers: &headers,
            body: body.unwrap_or_default().as_bytes(),
        };
        let limits = Limits {
            timeout,
            max_response_bytes: self.max_response_bytes,
            cancel: None,
        };
        http_lite::send(&self.transport, &request, &limits).map_err(ClientError::Transport)
    }
}

/// The text of a 2xx reply; any other status is an error that carries the body.
fn into_text(response: Response) -> Result<String, ClientError> {
    let text = response.text()?.to_string();
    if (200..300).contains(&response.status) {
        Ok(text)
    } else {
        // Built here, not with `Response::into_status_reply`: the body was just read as strict
        // UTF-8 (a body that is not text is a `Transport` error), where that one reads lossily
        // for a caller that only quotes the status line.
        Err(ClientError::Status(StatusReply {
            code: response.status,
            status_line: response.status_line,
            body: text,
        }))
    }
}

fn decode<T: DeserializeOwned>(path: &str, text: &str) -> Result<T, ClientError> {
    serde_json::from_str(text).map_err(|source| ClientError::Decode {
        path: path.to_string(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::requests::SwitchRequest;
    use crate::testkit::{http_ok, serve_once};
    use serde::Deserialize;
    use std::net::SocketAddr;

    fn client_for(server: &crate::testkit::LocalServer) -> ControlClient {
        ControlClient::over(Transport::Tcp(SocketAddr::from((
            [127, 0, 0, 1],
            server.port,
        ))))
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Reply {
        ok: bool,
        pid: u32,
    }

    #[test]
    fn client_get_decodes_typed_json() {
        let server = serve_once(vec![http_ok(r#"{"ok":true,"pid":4242}"#)]);

        let reply: Reply = client_for(&server).get("/status", READ_TIMEOUT).unwrap();

        assert_eq!(
            reply,
            Reply {
                ok: true,
                pid: 4242
            }
        );
        assert_eq!(
            server.requests(),
            vec![b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n".to_vec()]
        );
    }

    #[test]
    fn client_get_reports_a_body_that_is_not_the_requested_json() {
        let server = serve_once(vec![http_ok(r#"{"ok":"yes"}"#)]);

        let error = client_for(&server)
            .get::<Reply>("/status", READ_TIMEOUT)
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Decode { path, .. } if path == "/status"),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .starts_with("decode the reply of /status: ")
        );
    }

    #[test]
    fn client_maps_a_503_body_to_status_error() {
        let refusal = r#"{"ok":false,"error":"daemon is shutting down"}"#;
        let server = serve_once(vec![
            format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{refusal}",
                refusal.len()
            )
            .into_bytes(),
            format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{CAPACITY_REJECTION_BODY}",
                CAPACITY_REJECTION_BODY.len()
            )
            .into_bytes(),
        ]);
        let client = client_for(&server);

        let shutting_down = client.get_text("/status", READ_TIMEOUT).unwrap_err();
        let at_capacity = client.get_text("/status", READ_TIMEOUT).unwrap_err();

        assert!(
            matches!(&shutting_down, ClientError::Status(StatusReply { code: 503, body, .. }) if body == refusal),
            "{shutting_down:?}"
        );
        assert_eq!(
            shutting_down.daemon_message(),
            Some("daemon is shutting down".into())
        );
        assert_eq!(shutting_down.to_string(), format!("HTTP 503: {refusal}"));
        assert!(matches!(
            &at_capacity,
            ClientError::Status(StatusReply { code: 503, body, .. }) if body == CAPACITY_REJECTION_BODY
        ));
        assert_eq!(at_capacity.to_string(), "daemon busy: too many connections");
    }

    #[test]
    fn client_post_sends_its_body_as_json_and_decodes_the_answer() {
        let server = serve_once(vec![http_ok(r#"{"ok":true,"pid":7}"#)]);
        let switch = SwitchRequest {
            model: "m".into(),
            preset: "deep".into(),
            port: Some(8081),
            override_preflight: false,
        };

        let reply: Reply = client_for(&server)
            .post("/switch", &switch, MUTATION_TIMEOUT)
            .unwrap();

        assert_eq!(reply, Reply { ok: true, pid: 7 });
        let body = r#"{"model":"m","preset":"deep","port":8081}"#;
        assert_eq!(
            server.requests(),
            vec![format!(
                "POST /switch HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .into_bytes()]
        );
    }

    #[test]
    fn a_non_utf8_reply_is_a_transport_error_whatever_its_status() {
        let server = serve_once(vec![
            b"HTTP/1.1 409 Conflict\r\nContent-Length: 2\r\n\r\n\xff\xfe".to_vec(),
        ]);

        let error = client_for(&server)
            .get_text("/status", READ_TIMEOUT)
            .unwrap_err();

        assert!(matches!(error, ClientError::Transport(_)), "{error:?}");
        assert_eq!(error.to_string(), "response is not UTF-8");
    }
}
