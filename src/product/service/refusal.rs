//! What a failed call to the supervisor becomes as a [`ProductError`], and the one refusal that
//! says more than words: the memory preflight's.
//!
//! Every refusal of the daemon reaches the product as the text it has always shown (the `error`
//! the reply carries, else the reply as JSON) in `ProductError::Control`. The `409` that
//! `POST /switch` answers when the weights of a launch cannot fit the machine
//! (`error_code: "preflight_blocked"`, `docs/control-api.md` "Memory preflight") also carries the
//! figures of the check as `preflight_facts`. The body is read **once, here, at the edge**, with
//! the daemon's own reader (`protocol::error::ErrorBody`): when it names that code and carries
//! readable figures it becomes `ProductError::MemoryPreflightBlocked`, whose words are the
//! daemon's `error` byte for byte and whose [`PreflightRefusal::result`] is the body a failed job
//! hands the window, so that the window draws the measured situation and never parses a sentence.
//! A `409` of that code without readable figures (a daemon that predates them), and every other
//! refusal, stay plain words: the window then shows the sentence, as it always has.

use super::reply_value;
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::protocol::error::{ClientError, ErrorBody, MEMBER_MISSING, PREFLIGHT_BLOCKED};
use crate::protocol::preflight::PreflightFacts;
use crate::protocol::to_value;
use serde::Serialize;
use serde_json::Value;

/// A failed call as the text the product has always shown: the `error` a refusal carries, else
/// the refusal as JSON text; a call that did not complete reads as the client's message. The
/// memory preflight's `409` keeps its figures too (see the module header).
pub(super) fn control_error(error: ClientError) -> ProductError {
    match error {
        ClientError::Status(reply) => status_error(&reply.body),
        other => ProductError::ControlCall(Cause::new(other)),
    }
}

/// The refusal a reply `body` is, read once: the preflight's `409` with its figures, a member of
/// the model that is missing, or the daemon's words (the body as JSON text when it is no error
/// JSON).
fn status_error(body: &str) -> ProductError {
    let Some(parsed) = ErrorBody::parse(body) else {
        return ProductError::Control {
            message: reply_value(body).to_string(),
        };
    };
    match PreflightRefusal::of(parsed) {
        Ok(refusal) => ProductError::MemoryPreflightBlocked(Box::new(refusal)),
        Err(parsed) if parsed.error_code.as_deref() == Some(MEMBER_MISSING) => {
            ProductError::ModelMemberMissing {
                message: parsed.error,
            }
        }
        Err(parsed) => ProductError::Control {
            message: parsed.error,
        },
    }
}

/// The memory preflight's `409`, as the product keeps it: the daemon's sentence and the figures
/// of the check that refused the launch. Its `Display` is the sentence alone. The figures are
/// private to the crate (the only reader is [`PreflightRefusal::result`]), and the only way to
/// get one is to read a reply body (`PreflightRefusal::of`, `read` in a test), so
/// `ProductError::MemoryPreflightBlocked` never exists without them.
#[derive(Debug, thiserror::Error)]
#[error("{words}")]
pub struct PreflightRefusal {
    words: String,
    facts: PreflightFacts,
}

/// The body of the refusal as a failed job carries it: the daemon's own `409` body (`ok`,
/// `error`, `error_code`, `preflight_facts`), which the window reads with one schema.
#[derive(Serialize)]
struct RefusalBody<'a> {
    ok: bool,
    error: &'a str,
    error_code: &'static str,
    preflight_facts: &'a PreflightFacts,
}

impl PreflightRefusal {
    /// The refusal a reply body is, or `None` for any other body: not error JSON, another (or
    /// no) `error_code`, or a code without figures this build can read.
    #[cfg(test)]
    pub(crate) fn read(body: &str) -> Option<Self> {
        Self::of(ErrorBody::parse(body)?).ok()
    }

    /// The refusal the parsed error body `parsed` is, or `parsed` back when it is another one:
    /// another (or no) `error_code`, or the code without figures this build can read.
    fn of(parsed: ErrorBody) -> Result<Self, ErrorBody> {
        match parsed {
            ErrorBody {
                error,
                error_code: Some(code),
                preflight_facts: Some(facts),
            } if code == PREFLIGHT_BLOCKED => Ok(Self {
                words: error,
                facts,
            }),
            other => Err(other),
        }
    }

    /// The `result` of the failed job: the `409` body as the daemon wrote it.
    pub(crate) fn result(&self) -> Value {
        to_value(&RefusalBody {
            ok: false,
            error: &self.words,
            error_code: PREFLIGHT_BLOCKED,
            preflight_facts: &self.facts,
        })
    }
}
