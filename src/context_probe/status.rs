//! The states of a context probe: where a running probe is, how one of its cases went, and how a
//! finished run ended.
//!
//! Their `Display` text is the `status` of the probe documents (`GET /context-probe`, the result
//! tables) and is unchanged: a case's word, a run's word with the reason after `failed: `, and
//! the `; restore failed: ..` that a lifecycle step adds when it could not put the primary back.

use serde::Serialize;
use std::fmt;

/// Where a running probe is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ActiveStatus {
    /// Accepted, not yet running.
    Queued,
    /// Re-estimating the context before the primary is stopped.
    Estimating,
    Running,
    /// A cancel was asked for and the worker has not stopped yet.
    Cancelling,
}

/// How one case (one backend run at one context) went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CaseStatus {
    /// The backend served and answered a completion at the context it was asked for.
    Ok,
    /// The case never got a backend that loaded (also the state a case starts in).
    LoadFailed,
    /// The backend process could not be started.
    SpawnFailed,
    /// The launch command could not be built.
    CommandFailed,
    /// The backend served but did not answer a completion.
    RequestFailed,
    /// It answered, but with another context than the one asked for.
    InvalidContext,
}

impl CaseStatus {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::LoadFailed => "load_failed",
            Self::SpawnFailed => "spawn_failed",
            Self::CommandFailed => "command_failed",
            Self::RequestFailed => "request_failed",
            Self::InvalidContext => "invalid_context",
        }
    }

    pub(super) const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }
}

impl fmt::Display for CaseStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunKind {
    Completed,
    Cancelled,
    Failed,
}

/// How a finished run ended: `completed`, `cancelled`, or `failed` with its reason, and, when the
/// lifecycle step after the run could not restore or release the primary, that failure too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RunStatus {
    kind: RunKind,
    reason: Option<String>,
    lifecycle_failure: Option<String>,
}

impl RunStatus {
    pub(super) fn completed() -> Self {
        Self::of(RunKind::Completed, None)
    }

    pub(super) fn cancelled() -> Self {
        Self::of(RunKind::Cancelled, None)
    }

    /// A run that failed with nothing more to say (no case came up).
    pub(super) fn failed() -> Self {
        Self::of(RunKind::Failed, None)
    }

    /// A run that failed for `reason`.
    pub(super) fn failed_because(reason: impl fmt::Display) -> Self {
        Self::of(RunKind::Failed, Some(reason.to_string()))
    }

    fn of(kind: RunKind, reason: Option<String>) -> Self {
        Self {
            kind,
            reason,
            lifecycle_failure: None,
        }
    }

    /// Whether the run completed and left nothing undone: only such a result can be applied.
    pub(super) fn is_completed(&self) -> bool {
        self.kind == RunKind::Completed && self.lifecycle_failure.is_none()
    }

    /// Records that `action` (restore or release) of the primary failed with `error`.
    pub(super) fn lifecycle_failed(&mut self, action: &str, error: impl fmt::Display) {
        self.lifecycle_failure = Some(format!("{action} failed: {error}"));
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.kind {
            RunKind::Completed => "completed",
            RunKind::Cancelled => "cancelled",
            RunKind::Failed => "failed",
        })?;
        if let Some(reason) = &self.reason {
            write!(f, ": {reason}")?;
        }
        if let Some(failure) = &self.lifecycle_failure {
            write!(f, "; {failure}")?;
        }
        Ok(())
    }
}

impl Serialize for RunStatus {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
