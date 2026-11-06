//! HTTP framing on the control socket: reading one request, writing one reply.

use super::error::ConnectionError;
use crate::control_http::{self, RequestReadError};
use crate::platform::ipc::UnixStream;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) fn read_http_request(
    stream: &mut UnixStream,
    buffer: &mut Vec<u8>,
) -> Result<(), RequestReadError> {
    control_http::read_request(stream, buffer, Duration::from_secs(10))
}

/// How a request is entered in the request history once it has been answered.
pub(super) struct HistoryEntry<'a> {
    pub(super) method: &'a str,
    pub(super) path: &'a str,
    pub(super) started_at: Instant,
    /// Requests that observe the history (a status poll, the history itself) leave it unchanged.
    pub(super) skip_request_history: bool,
}

pub(super) fn write_http_response(
    stream: &mut UnixStream,
    (status, response): (u16, String),
    entry: &HistoryEntry<'_>,
    request_history: &Arc<Mutex<RequestHistory>>,
) -> Result<(), ConnectionError> {
    // The handler owns one request and drops the socket on return, so the reply
    // has to say so. Without it an HTTP/1.1 client is entitled to treat the
    // connection as persistent: Node's default agent pools the closed socket and
    // every second request on it fails with ECONNRESET.
    let http = http_response(status, &response);
    if !entry.skip_request_history {
        request_history.lock_recover().record(
            entry.method,
            entry.path,
            status,
            entry.started_at.elapsed().as_millis(),
        );
    }
    stream
        .write_all(http.as_bytes())
        .map_err(ConnectionError::WriteResponse)
}

/// One complete JSON reply on a connection that closes afterwards.
pub(super) fn http_response(status: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        http_status_reason(status),
        body.len()
    )
}

fn http_status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    }
}
