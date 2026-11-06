//! One bounded HTTP/1.1 client for the daemon's control socket and the backends' loopback ports.
//!
//! A call is one request on one connection that the server closes afterwards. [`send`] works
//! to a single deadline for connect, write and read together, reads no more than
//! [`Limits::max_response_bytes`], and can be ended early through [`Limits::cancel`]. The
//! framing of a response is strict: one plain-decimal `Content-Length`, no `Transfer-Encoding`,
//! a body of the declared length; without a length it ends at EOF. How the end of a request is
//! told to the server, and the connect text a readiness poll records, are in `transport`.
//!
//! The daemon splits each request through [`parse_request`]; reading it off the socket stays in
//! `control_http`, which answers to the daemon's per-connection deadline and words its failures
//! as its own `RequestReadError`, not as [`HttpError`]. Both apply one `Content-Length` rule,
//! [`note_content_length`].
//!
//! Leaf module: it depends on `platform::ipc` only.

mod parse;
mod request;
mod response;
mod transport;

/// A fake daemon for the tests of the clients built on this module.
#[cfg(all(test, unix))]
pub(crate) mod fake_daemon_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod request_encode_tests;
#[cfg(test)]
mod request_parse_tests;
#[cfg(all(test, unix))]
mod tests;

/// The host names that stand on this machine: the IPv4 loopback, `localhost`, and the IPv6
/// loopback. A client that only ever speaks to a local port judges a URL's host by this — the hub a
/// test stands (`product::service::hf`) and the release feed's test endpoint
/// (`product::engine_facts::feed::llama`), the two that answer on the loopback.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

pub(crate) use parse::{ContentLengthError, note_content_length, parse_request};
pub(crate) use request::Request;
pub(crate) use response::{Response, StatusReply};
pub(crate) use transport::Transport;

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long a call may take and how much it may read.
#[derive(Clone, Debug)]
pub(crate) struct Limits {
    /// One budget for connect, write and read together.
    pub timeout: Duration,
    /// The most bytes the response (head and body) may have.
    pub max_response_bytes: usize,
    /// A call whose flag becomes `true` ends with [`HttpError::Cancelled`]; it is looked at
    /// every 100 ms while the call waits on the peer.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Limits {
    /// A call that runs to completion: `timeout` and `max_response_bytes`, no cancel flag.
    pub(crate) fn new(timeout: Duration, max_response_bytes: usize) -> Self {
        Self {
            timeout,
            max_response_bytes,
            cancel: None,
        }
    }
}

/// Why a call failed. The `Display` text is what callers show.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HttpError {
    /// The connection could not be made; the text names the address.
    #[error("{0}")]
    Connect(String),
    /// A TCP connect was refused: nothing listens on the port. Reads like [`Self::Connect`];
    /// a client that treats "not running" differently from "unreachable" tells them apart.
    #[error("{0}")]
    Refused(String),
    #[error("write request: {0}")]
    Write(#[source] io::Error),
    #[error("read response: {0}")]
    Read(#[source] io::Error),
    /// The deadline passed.
    #[error("request deadline exceeded")]
    Timeout,
    /// [`Limits::cancel`] was set.
    #[error("request cancelled")]
    Cancelled,
    #[error("{0}")]
    Malformed(&'static str),
    #[error("unsupported Transfer-Encoding: {0}")]
    UnsupportedTransferEncoding(String),
    #[error("invalid Content-Length: {0}")]
    InvalidContentLength(String),
    #[error("conflicting Content-Length headers: {first} and {second}")]
    ConflictingContentLength { first: usize, second: usize },
    #[error("duplicate Content-Length header")]
    DuplicateContentLength,
    #[error("response exceeds byte limit ({limit})")]
    TooLarge { limit: usize },
    /// The peer closed before the declared body was complete.
    #[error("response ended before declared Content-Length was received")]
    ClosedBeforeBody,
    /// The peer answered, but with a status the caller does not accept; the text is the
    /// status line as received. The reply keeps its code and body for diagnostics: no caller
    /// prints them. [`send`] never returns this: any status is a [`Response`].
    /// A client that accepts only `200` makes the error from the response.
    #[error("{}", .0.status_line)]
    Status(StatusReply),
}

/// Sends `request` over `transport` and returns the parsed response.
pub(crate) fn send(
    transport: &Transport,
    request: &Request<'_>,
    limits: &Limits,
) -> Result<Response, HttpError> {
    transport::exchange(transport, &request.encode(), limits)
}
