//! Why the serial lifecycle worker did not run a command, and what it answers with instead.
//!
//! These are the replies of the transport, not of a route: the status is a function of the
//! variant, the text is the former message, and [`SubmitError::reply`] is the JSON a client
//! reads. A route's own failures are [`crate::control_error::ControlError`]s.

use crate::control_error::error_json;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SubmitError {
    #[error("lifecycle command queue is full")]
    QueueFull,
    #[error("lifecycle worker unavailable")]
    WorkerUnavailable,
    #[error(
        "lifecycle reply deadline exceeded; an already started operation may still be running; check status"
    )]
    DeadlineExceeded,
    /// The command panicked on the worker; `0` is the panic message.
    #[error("lifecycle command panicked: {0}")]
    Panicked(String),
}

impl SubmitError {
    pub(crate) fn status(&self) -> u16 {
        match self {
            Self::QueueFull | Self::WorkerUnavailable | Self::DeadlineExceeded => 503,
            Self::Panicked(_) => 500,
        }
    }

    pub(crate) fn reply(&self) -> (u16, String) {
        error_json(self.status(), &self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_error::ControlError;

    /// The replies the worker gives instead of running a command, with their exact bytes.
    #[test]
    fn submit_error_replies_are_unchanged() {
        let cases = [
            (
                SubmitError::QueueFull,
                503,
                r#"{"ok":false,"error":"lifecycle command queue is full"}"#,
            ),
            (
                SubmitError::WorkerUnavailable,
                503,
                r#"{"ok":false,"error":"lifecycle worker unavailable"}"#,
            ),
            (
                SubmitError::DeadlineExceeded,
                503,
                r#"{"ok":false,"error":"lifecycle reply deadline exceeded; an already started operation may still be running; check status"}"#,
            ),
            (
                SubmitError::Panicked("boom".into()),
                500,
                r#"{"ok":false,"error":"lifecycle command panicked: boom"}"#,
            ),
        ];
        for (error, status, body) in cases {
            assert_eq!(error.reply(), (status, body.to_owned()));
        }
        assert_eq!(
            ControlError::ShuttingDown.reply(),
            (
                503,
                r#"{"ok":false,"error":"daemon is shutting down"}"#.to_owned()
            )
        );
    }
}
