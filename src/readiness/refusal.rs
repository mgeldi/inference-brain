//! A start the engine refused, read from its own line.
//!
//! An engine that declares a refusal prefix (`BackendKind::refusal_prefix`) says why a start cannot
//! go on in one line of its output before it ends. `StartupProgress::observe_refusal` takes the
//! first such line of a launch that is not ready yet: the text behind the prefix becomes the
//! start's `last_error` (the status document's `startup`) and the transition's error, and the
//! launch reads as failed. The same text is carried into the events of the exit
//! (`Supervisor::start_refusal`), so a person who finds the model stopped is told why.
//!
//! A line after the model is ready is no refusal of a start and is left alone: an engine may use
//! the same prefix for a request it could not serve.

use super::StartupProgress;
use crate::backend_kind::refusal::refusal_reason;
use crate::protocol::status::TransitionPhase;

impl StartupProgress {
    /// The reason `line` states when it is the engine's refusal of this launch's start; `Some`
    /// once, for the first such line, and `None` for every other line.
    pub(crate) fn observe_refusal(&mut self, line: &str) -> Option<String> {
        let prefix = self.refusal_prefix?;
        if self.cancelled || self.ready_ms.is_some() || self.refusal.is_some() {
            return None;
        }
        let reason = refusal_reason(prefix, line)?;
        self.last_marker = Some(prefix.to_owned());
        self.refusal = Some(reason.clone());
        self.publish(TransitionPhase::Failed, Some(reason.clone()));
        Some(reason)
    }

    /// The reason the engine gave for refusing the start, when it gave one.
    pub(crate) fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }
}
