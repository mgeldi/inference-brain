//! The categories at the lifecycle and control boundary, and the error JSON they become.
//!
//! A route answers with one of five [`ControlError`] categories; the status code is a function
//! of the category ([`ControlError::status`]), never of the message. The error each category
//! carries is a lower layer's own typed error, kept whole as a [`Cause`]: its `Display` text is
//! the `error` field of the reply, and its `source()` chain stays reachable.

use std::error::Error;

/// An error a lower layer raised, kept whole behind the category an upper layer gives it. The
/// product keeps the errors of other layers the same way and re-exports it (`product::Cause`), so
/// its public API names no type that is private to the crate.
///
/// It forwards `Display` and `source()` to the error inside, so wrapping changes no text.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct Cause(Box<dyn Error + Send + Sync + 'static>);

impl Cause {
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }

    /// The typed error inside: a reader that must know *which* error a category carries reads
    /// it here and downcasts, because a `transparent` category keeps its cause out of the
    /// `source()` chain (this is the one door to the type behind the words).
    pub(crate) fn get(&self) -> &(dyn Error + 'static) {
        &*self.0
    }

    /// A cause that is only a text, for a caller that has nothing more than words.
    pub fn message(text: impl Into<String>) -> Self {
        Self::new(Message(text.into()))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Message(String);

/// Stable categories at the lifecycle/control boundary. The message is diagnostic only.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ControlError {
    /// 400: the request itself is wrong.
    #[error(transparent)]
    RequestValidation(Cause),
    /// 409: the request is fine, but the lifecycle cannot take it now.
    #[error(transparent)]
    LifecycleConflict(Cause),
    /// 503: the daemon is going down.
    #[error("daemon is shutting down")]
    ShuttingDown,
    /// 502: starting or stopping the backend failed.
    #[error(transparent)]
    Launch(Cause),
    /// 500: the daemon's own files or processes failed.
    #[error(transparent)]
    Io(Cause),
}

impl ControlError {
    /// The typed error the category carries, `None` for the categories with no cause.
    pub(crate) fn inner(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::RequestValidation(cause)
            | Self::LifecycleConflict(cause)
            | Self::Launch(cause)
            | Self::Io(cause) => Some(cause.get()),
            Self::ShuttingDown => None,
        }
    }

    pub(crate) fn request_validation(error: impl Error + Send + Sync + 'static) -> Self {
        Self::RequestValidation(Cause::new(error))
    }

    pub(crate) fn lifecycle_conflict(error: impl Error + Send + Sync + 'static) -> Self {
        Self::LifecycleConflict(Cause::new(error))
    }

    pub(crate) fn launch(error: impl Error + Send + Sync + 'static) -> Self {
        Self::Launch(Cause::new(error))
    }

    pub(crate) fn io(error: impl Error + Send + Sync + 'static) -> Self {
        Self::Io(Cause::new(error))
    }

    /// The HTTP status of the reply for this category.
    pub(crate) fn status(&self) -> u16 {
        match self {
            Self::RequestValidation(_) => 400,
            Self::LifecycleConflict(_) => 409,
            Self::ShuttingDown => 503,
            Self::Launch(_) => 502,
            Self::Io(_) => 500,
        }
    }

    /// The status and the JSON body of the reply.
    pub(crate) fn reply(&self) -> (u16, String) {
        error_json(self.status(), &self.to_string())
    }

    /// [`Self::reply`] plus the machine-readable `error_code` that callers branch on instead of
    /// the message.
    pub(crate) fn coded_reply(&self, code: &str) -> (u16, String) {
        let body = serde_json::json!({"ok": false, "error": self.to_string(), "error_code": code});
        (self.status(), body.to_string())
    }

    /// [`Self::coded_reply`] plus the typed `preflight_facts` object of the refusal: the figures
    /// the words were written from, so that a client reads numbers and not a sentence. The
    /// status, the words and the code are what they were; the object is added beside them, last.
    pub(crate) fn coded_reply_with_facts(
        &self,
        code: &str,
        facts: &impl serde::Serialize,
    ) -> (u16, String) {
        let body = serde_json::json!({
            "ok": false,
            "error": self.to_string(),
            "error_code": code,
            "preflight_facts": facts,
        });
        (self.status(), body.to_string())
    }
}

impl From<std::io::Error> for ControlError {
    fn from(error: std::io::Error) -> Self {
        Self::io(error)
    }
}

pub(crate) fn error_json(status: u16, error: &str) -> (u16, String) {
    (
        status,
        serde_json::json!({"ok": false, "error": error}).to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn status_is_a_function_of_the_category() {
        let cases = [
            (ControlError::RequestValidation(Cause::message("a")), 400),
            (ControlError::LifecycleConflict(Cause::message("a")), 409),
            (ControlError::ShuttingDown, 503),
            (ControlError::Launch(Cause::message("a")), 502),
            (ControlError::Io(Cause::message("a")), 500),
            // The message says nothing about the status: an old conflict text under another
            // category is that category's status.
            (
                ControlError::Launch(Cause::message("primary lifecycle is reserved")),
                502,
            ),
            (
                ControlError::Io(Cause::message("daemon is shutting down")),
                500,
            ),
        ];
        for (error, status) in cases {
            assert_eq!(error.status(), status, "{error}");
            assert_eq!(error.reply().0, status);
        }
    }

    #[test]
    fn a_cause_keeps_its_text_and_its_source_chain_without_repeating_either() {
        #[derive(Debug, thiserror::Error)]
        #[error("spawn /bin/serve: {source}")]
        struct Spawn {
            #[source]
            source: io::Error,
        }
        let error = ControlError::launch(Spawn {
            source: io::Error::other("denied"),
        });

        assert_eq!(error.to_string(), "spawn /bin/serve: denied");
        let source = std::error::Error::source(&error).expect("the I/O error stays reachable");
        assert_eq!(source.to_string(), "denied");
        assert!(source.source().is_none());
    }

    #[test]
    fn an_io_error_converts_into_the_io_category() {
        let error = ControlError::from(io::Error::other("disk full"));

        assert!(matches!(error, ControlError::Io(_)));
        assert_eq!(error.to_string(), "disk full");
    }
}
