//! What the supervisor writes into the model history: observed performance, the electricity
//! checkpoint taken from it, and the history error reported once per distinct failure. The
//! observation hand-off in `views` calls the writers; they are kept apart from the read-only
//! projections there.
//!
//! [`HistoryErrorState`] is what the supervisor keeps of that failure: the typed failure it was
//! recorded from, never the JSON the clients read. Both of its kinds are the same document on the
//! wire — `{"code","message"}` — and the view in `views` turns the state back into exactly those
//! bytes, which `tests/history_error.rs` pins.

use super::Supervisor;
use super::events::EventSubject;
use crate::electricity::CheckpointError;
use crate::model_history::HistoryError;
use crate::performance::PerformanceSnapshot;
use crate::protocol::history::HistoryErrorDto;
use crate::protocol::to_json;
use crate::telemetry::{EventKind, EventSeverity};
use serde::{Serialize, Serializer};

/// The history failure the supervisor remembers, as the typed failure it was recorded from. Two
/// sources report it: the model history itself, and the electricity checkpoint that saves into
/// it, which carries the history's own code and text. Both are one document on the wire,
/// `{"code","message"}`, the shape the status rows and the event log have always carried.
#[derive(Clone, Debug, Eq)]
pub(crate) enum HistoryErrorState {
    /// The history refused an operation of its own.
    History(HistoryError),
    /// The electricity checkpoint did not save; `code` and `message` are the history's.
    Checkpoint(CheckpointError),
}

impl HistoryErrorState {
    /// The stable wire word and the text of the failure, the two keys of the document. One helper
    /// for both questions asked of the state: what the rows show (`Serialize`, which is the
    /// inner failure's own document) and what counts as the same failure again (`PartialEq`).
    fn code_and_message(&self) -> (&str, String) {
        match self {
            Self::History(error) => (error.code(), error.to_string()),
            Self::Checkpoint(CheckpointError::NotSaved { code, message }) => {
                (code.as_str(), message.clone())
            }
        }
    }

    /// The document a model row shows as its history `error`.
    pub(crate) fn dto(&self) -> HistoryErrorDto {
        let (code, message) = self.code_and_message();
        HistoryErrorDto {
            code: Some(code.to_owned()),
            message,
        }
    }
}

/// Two recorded failures are the same failure when they show the same document, whatever kind
/// each was recorded from: the checkpoint reports the history's own code and text, so a failure
/// that reaches the clients through one source and then the other is one failure. The stop path
/// compares the old and the new error through this, and `ListingKey` keys the model list and the
/// statistics on it, so a derived equality of the two kinds would announce one failure twice and
/// rebuild both listings for nothing.
impl PartialEq for HistoryErrorState {
    fn eq(&self, other: &Self) -> bool {
        self.code_and_message() == other.code_and_message()
    }
}

impl From<HistoryError> for HistoryErrorState {
    fn from(error: HistoryError) -> Self {
        Self::History(error)
    }
}

impl From<CheckpointError> for HistoryErrorState {
    fn from(error: CheckpointError) -> Self {
        Self::Checkpoint(error)
    }
}

/// The document the rows and the event log show: the code, then the message. Each kind serializes
/// through its own failure, which is the one home of that document: the checkpoint's
/// `{"code","message"}` (`electricity.rs`) and the history's (`model_history::HistoryError`),
/// which is why a checkpoint of a history failure shows exactly the history's bytes.
impl Serialize for HistoryErrorState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::History(error) => error.serialize(serializer),
            Self::Checkpoint(error) => error.serialize(serializer),
        }
    }
}

impl Supervisor {
    pub(super) fn checkpoint_electricity_history(&mut self, snapshot: &PerformanceSnapshot) {
        if snapshot.lifecycle_generation.is_some()
            && let Some(checkpoint) = self.performance.electricity_checkpoint()
            && let Err(error) =
                (checkpoint.0)(self.primary.backend, self.primary.backend_port, snapshot)
        {
            self.record_history_error(error);
        }
    }

    pub(super) fn record_performance_history(&mut self, snapshot: &PerformanceSnapshot) {
        match self
            .performance
            .history()
            .observe(snapshot, crate::clock::unix_ms())
        {
            Err(error) => self.record_history_error(error),
            Ok(true) => self.performance.clear_history_error(),
            Ok(false) => {}
        }
    }

    /// Remember the failure, and announce the ones the clients have not seen yet. A save that
    /// succeeds clears it (`record_performance_history`), so a failure is one event per distinct
    /// failure, not one per retry.
    pub(super) fn record_history_error(&mut self, error: impl Into<HistoryErrorState>) {
        let error = error.into();
        if self.performance.set_history_error(error.clone()) {
            self.record_event(
                EventKind::ModelHistoryUnavailable,
                EventSeverity::Warn,
                to_json(&error),
                EventSubject::model(self.primary.model.clone()).with_pid(self.primary.pid()),
            );
        }
    }
}
