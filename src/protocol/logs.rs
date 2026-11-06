//! The body of `GET /logs`, and the line of a log file persisted to disk: what the daemon kept of
//! the model's and the approval sidecar's output, within a byte budget.
//!
//! The document lists four streams in a fixed order, the lines of each oldest first, and says
//! whether lines were left out (`truncated`, `dropped_lines`) and whether the copy on disk is
//! healthy (`persistence`). The types borrow the text of the lines, which can weigh megabytes.
use crate::units::Pid;
use serde::Serialize;

/// The `/logs` document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct LogsDto<'a> {
    pub streams: Vec<LogStreamDto<'a>>,
    pub persistence: LogPersistenceDto<'a>,
    /// Whether the byte budget left lines out.
    pub truncated: bool,
    /// How many lines the budget left out, the oldest first.
    pub dropped_lines: usize,
}

/// One stream of one child: the word of its role (`model`, `approval`) and of its stream
/// (`stdout`, `stderr`), and its lines, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct LogStreamDto<'a> {
    pub role: &'static str,
    pub stream: &'static str,
    pub lines: Vec<LogLineDto<'a>>,
}

/// One captured line, in the document and, one per row, in the file persisted for its stream.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct LogLineDto<'a> {
    pub timestamp_ms: u64,
    pub role: &'static str,
    pub stream: &'static str,
    pub model: &'a str,
    pub pid: Option<Pid>,
    pub text: &'a str,
}

/// The health of the copy on disk.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct LogPersistenceDto<'a> {
    pub status: LogPersistenceState,
    pub error: Option<&'a str>,
    pub failed_writes: u64,
}

/// Whether lines are also written to disk, and whether that works.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LogPersistenceState {
    /// No log directory is configured.
    Disabled,
    Ok,
    /// A write failed since the last good one; `error` says why.
    Error,
}
