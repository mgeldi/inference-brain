//! Why the model speed history could not be loaded, validated or saved.
//!
//! One variant per message the history has always reported. A variant's `Display` text is the
//! `message` of the status document and `code()` its `code`; the error serializes as exactly
//! `{"code","message"}`. The operating-system error behind an I/O or parse failure stays
//! reachable through `source()` and is not part of that shape. `error_tests` pins every pair.

use super::{MAX_DOCUMENT_BYTES, MAX_PROFILES};
use crate::electricity::CheckpointError;
use serde::{Serialize, Serializer};
use std::fmt::{self, Display, Formatter};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The counter of a history record that ran out of range. `Display` is the text of the error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Counter {
    PromptTokens,
    DecodeTokens,
    Sessions,
    Electricity,
    Seconds,
    RequestEnergy,
    Revision,
}

impl Display for Counter {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::PromptTokens => "prompt token history overflow",
            Self::DecodeTokens => "decode token history overflow",
            Self::Sessions => "history session count overflow",
            Self::Electricity => "history electricity counter overflow",
            Self::Seconds => "history seconds overflow",
            Self::RequestEnergy => "history request energy overflow",
            Self::Revision => "history revision overflow",
        })
    }
}

#[derive(Clone, Debug, thiserror::Error)]
pub(crate) enum HistoryError {
    // ---- code `history_io`
    #[error("failed to {action} {}: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: Arc<io::Error>,
    },
    // ---- code `profile_identity_conflict`
    #[error("profile {profile} changed label")]
    ProfileLabelChanged { profile: String },
    #[error(
        "model {model} profile {profile} has conflicting labels {existing:?} and {requested:?}"
    )]
    ProfileLabelConflict {
        model: String,
        profile: String,
        existing: String,
        requested: String,
    },
    // ---- code `history_counter_overflow`
    #[error("{0}")]
    CounterOverflow(Counter),
    // ---- code `history_writer_locked`
    #[error("model speed history is read-only because another daemon owns the writer lock")]
    ReadOnly,
    #[error("another daemon owns the model speed history writer lock")]
    WriterLocked,
    // ---- code `history_unavailable`
    #[error("model speed history is unavailable")]
    Unavailable,
    // ---- code `invalid_history_value`
    #[error("history seconds must be finite and non-negative")]
    InvalidSeconds,
    #[error(
        "history electricity must have finite non-negative joules and consistent request/token counters"
    )]
    InvalidElectricity,
    // ---- code `history_profile_limit`
    #[error("model speed history profile limit reached")]
    ProfileLimit,
    #[error("history contains more than {MAX_PROFILES} profiles")]
    StoredProfileLimit,
    // ---- code `invalid_history_profile`
    #[error("{field} must be non-empty, bounded UTF-8 without control characters")]
    InvalidText { field: &'static str },
    #[error("profile id must be exactly 32 lowercase hexadecimal characters")]
    InvalidProfileId,
    // ---- code `history_path_invalid`
    #[error("history path has no parent")]
    PathHasNoParent,
    // ---- code `history_file_unsafe`
    #[error("history path {} is not a regular file", path.display())]
    NotRegularFile { path: PathBuf },
    // ---- code `history_too_large`
    #[error("history file exceeds {MAX_DOCUMENT_BYTES} bytes")]
    FileTooLarge,
    #[error("serialized history exceeds {MAX_DOCUMENT_BYTES} bytes")]
    SerializedTooLarge,
    // ---- code `history_corrupt`
    #[error("failed to parse {}: {source}", path.display())]
    Unparseable {
        path: PathBuf,
        #[source]
        source: Arc<serde_json::Error>,
    },
    #[error("history contains invalid non-finite or negative seconds")]
    StoredSeconds,
    #[error(
        "history electricity must have finite non-negative joules and consistent request/token counters"
    )]
    StoredElectricity,
    #[error("history contains counters without paired work evidence")]
    UnpairedCounters,
    #[error("history contains a duplicate model/profile record")]
    DuplicateRecord,
    // ---- code `history_version_unsupported`
    #[error("unsupported model speed history version {version}")]
    UnsupportedVersion { version: u32 },
    // ---- code `history_serialize`
    #[error("failed to serialize history: {source}")]
    Serialize {
        #[source]
        source: Arc<serde_json::Error>,
    },
}

impl HistoryError {
    /// An I/O failure while doing `action` to `path`.
    pub(super) fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_path_buf(),
            source: Arc::new(source),
        }
    }

    /// The stable word of the status document's `error.code`.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "history_io",
            Self::ProfileLabelChanged { .. } | Self::ProfileLabelConflict { .. } => {
                "profile_identity_conflict"
            }
            Self::CounterOverflow(_) => "history_counter_overflow",
            Self::ReadOnly | Self::WriterLocked => "history_writer_locked",
            Self::Unavailable => "history_unavailable",
            Self::InvalidSeconds | Self::InvalidElectricity => "invalid_history_value",
            Self::ProfileLimit | Self::StoredProfileLimit => "history_profile_limit",
            Self::InvalidText { .. } | Self::InvalidProfileId => "invalid_history_profile",
            Self::PathHasNoParent => "history_path_invalid",
            Self::NotRegularFile { .. } => "history_file_unsafe",
            Self::FileTooLarge | Self::SerializedTooLarge => "history_too_large",
            Self::Unparseable { .. }
            | Self::StoredSeconds
            | Self::StoredElectricity
            | Self::UnpairedCounters
            | Self::DuplicateRecord => "history_corrupt",
            Self::UnsupportedVersion { .. } => "history_version_unsupported",
            Self::Serialize { .. } => "history_serialize",
        }
    }

    /// Another daemon owns the writer lock: the history is read-only here, not broken.
    pub(crate) const fn is_writer_locked(&self) -> bool {
        matches!(self, Self::ReadOnly | Self::WriterLocked)
    }
}

/// Two errors are the same when they say the same: the cause is already in the message.
impl PartialEq for HistoryError {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code() && self.to_string() == other.to_string()
    }
}

impl Eq for HistoryError {}

/// The electricity checkpoint keeps what the history reported: its code and its message.
impl From<HistoryError> for CheckpointError {
    fn from(error: HistoryError) -> Self {
        Self::NotSaved {
            code: error.code().to_owned(),
            message: error.to_string(),
        }
    }
}

impl Serialize for HistoryError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Document<'a> {
            code: &'a str,
            message: &'a str,
        }
        Document {
            code: self.code(),
            message: &self.to_string(),
        }
        .serialize(serializer)
    }
}
