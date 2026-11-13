//! What the daemon answers when it refuses a request, and why a client call fails.
use super::{CAPACITY_REJECTION_BODY, DAEMON_BUSY_MESSAGE};
use crate::http_lite::{HttpError, StatusReply};
use serde::{Deserialize, Serialize};

/// The `error_code` of a refused switch whose model lacks a file of its folder that its engine
/// needs (`control_protocol::member_missing`).
pub(crate) const MEMBER_MISSING: &str = "member_missing";

/// The `error_code` of a refused start whose public port another program holds
/// (`control_protocol::port_in_use`); the reply names the `port` beside it.
pub(crate) const PORT_IN_USE: &str = "port_in_use";

/// The `error_code` of the `409` that refuses a switch whose weights cannot fit the machine
/// (`docs/control-api.md`, "Memory preflight"). The daemon writes it and the clients branch on
/// it, so both name this one spelling; the words beside it are for people.
pub(crate) const PREFLIGHT_BLOCKED: &str = "preflight_blocked";

/// The error JSON of the control API: `{"ok":false,"error":"<text>"}`, with an `error_code`
/// beside the text on the routes that have one, and the typed `preflight_facts` object on the
/// refusal of a switch the memory preflight blocked. `ok` is not kept; an error is an error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ErrorBody {
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// The figures behind a `preflight_blocked` refusal, read leniently: an object this build
    /// cannot read costs the numbers and not the words.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::preflight::facts_field"
    )]
    pub preflight_facts: Option<super::preflight::PreflightFacts>,
    /// The public port of a `port_in_use` refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl ErrorBody {
    /// The error a response body carries, or `None` when the body is not error JSON.
    pub(crate) fn parse(body: &str) -> Option<Self> {
        // A struct would also be read from a JSON array; error JSON is an object.
        match serde_json::from_str::<serde_json::Value>(body).ok()? {
            object @ serde_json::Value::Object(_) => serde_json::from_value(object).ok(),
            _ => None,
        }
    }
}

/// Why a call to the daemon failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ClientError {
    /// The call did not complete: no connection, a deadline, a malformed or oversized reply.
    #[error(transparent)]
    Transport(#[from] HttpError),
    /// The daemon answered with something other than 2xx: its status code, the first line of
    /// the reply (`HTTP/1.1 503 Service Unavailable`) and its body as received, which is
    /// `http_lite`'s one description of such a reply. The `Display` text is
    /// `HTTP <code>: <body>`, or the busy message for the reply a daemon at its connection cap
    /// gives.
    #[error("{}", status_text(.0))]
    Status(StatusReply),
    /// The request body could not be serialized.
    #[error("encode the request for {path}: {source}")]
    Encode {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    /// A 2xx reply whose body is not the JSON the caller asked for.
    #[error("decode the reply of {path}: {source}")]
    Decode {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

impl ClientError {
    /// Whether the daemon refused because it is at its connection cap, which reads as
    /// [`DAEMON_BUSY_MESSAGE`] instead of `HTTP <code>: <body>`.
    pub(crate) fn is_daemon_busy(&self) -> bool {
        matches!(self, Self::Status(reply) if is_capacity_rejection(reply))
    }

    /// The daemon's own error text when it refused with error JSON.
    pub(crate) fn daemon_message(&self) -> Option<String> {
        match self {
            Self::Status(reply) => ErrorBody::parse(&reply.body).map(|body| body.error),
            Self::Transport(_) | Self::Encode { .. } | Self::Decode { .. } => None,
        }
    }
}

/// The reply a daemon at its connection cap gives every call.
fn is_capacity_rejection(reply: &StatusReply) -> bool {
    reply.code == 503 && reply.body == CAPACITY_REJECTION_BODY
}

fn status_text(reply: &StatusReply) -> String {
    if is_capacity_rejection(reply) {
        DAEMON_BUSY_MESSAGE.to_string()
    } else {
        format!("HTTP {}: {}", reply.code, reply.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_body_keeps_the_existing_json_shape() {
        // What the daemon sends today, from `control_error::error_json` and the routes with a code.
        let plain = ErrorBody::parse(r#"{"ok":false,"error":"transition already running"}"#);
        let coded = ErrorBody::parse(
            r#"{"ok":false,"error":"another model is loaded","error_code":"not_current"}"#,
        );
        let capacity = ErrorBody::parse(CAPACITY_REJECTION_BODY);

        assert_eq!(
            plain,
            Some(ErrorBody {
                error: "transition already running".into(),
                error_code: None,
                preflight_facts: None,
                port: None,
            })
        );
        assert_eq!(
            coded,
            Some(ErrorBody {
                error: "another model is loaded".into(),
                error_code: Some("not_current".into()),
                preflight_facts: None,
                port: None,
            })
        );
        assert_eq!(
            capacity.map(|body| body.error),
            Some("too many connections".into())
        );
        // It serializes to the same keys in the same order, and without a code when there is none.
        assert_eq!(
            serde_json::to_string(&ErrorBody {
                error: "x".into(),
                error_code: None,
                preflight_facts: None,
                port: None,
            })
            .unwrap(),
            r#"{"error":"x"}"#
        );
        assert_eq!(
            serde_json::to_string(&ErrorBody {
                error: "x".into(),
                error_code: Some("y".into()),
                preflight_facts: None,
                port: None,
            })
            .unwrap(),
            r#"{"error":"x","error_code":"y"}"#
        );
        // Anything else is not error JSON.
        for body in ["", "not json", "{}", r#"{"error":5}"#, r#"["error"]"#] {
            assert_eq!(ErrorBody::parse(body), None, "{body:?}");
        }
    }

    #[test]
    fn status_errors_read_as_the_clients_have_always_shown_them() {
        let refused = ClientError::Status(StatusReply {
            code: 409,
            body: r#"{"ok":false,"error":"running"}"#.into(),
            status_line: "HTTP/1.1 409 Conflict".into(),
        });
        let busy = ClientError::Status(StatusReply {
            code: 503,
            body: CAPACITY_REJECTION_BODY.into(),
            status_line: "HTTP/1.1 503 Service Unavailable".into(),
        });
        let other_503 = ClientError::Status(StatusReply {
            code: 503,
            body: r#"{"error":"daemon is shutting down"}"#.into(),
            status_line: "HTTP/1.1 503 Service Unavailable".into(),
        });

        assert_eq!(
            refused.to_string(),
            r#"HTTP 409: {"ok":false,"error":"running"}"#
        );
        assert_eq!(busy.to_string(), "daemon busy: too many connections");
        assert!(busy.is_daemon_busy());
        assert!(!other_503.is_daemon_busy());
        assert!(!refused.is_daemon_busy());
        assert_eq!(
            other_503.to_string(),
            r#"HTTP 503: {"error":"daemon is shutting down"}"#
        );
        assert_eq!(refused.daemon_message(), Some("running".into()));
        assert_eq!(
            ClientError::Transport(HttpError::Timeout).daemon_message(),
            None
        );
    }
}
