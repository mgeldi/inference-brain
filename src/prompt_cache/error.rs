//! Why a prompt-cache or conversation-archive operation failed.
//!
//! [`CacheError`] covers the one-parent save and restore, the staged writeback, the named
//! capture and restore of a conversation and the conversation archive. It holds the failures
//! every area shares (the backend, the filesystem, a failed cleanup) and wraps one enum per area
//! ([`DirectoryError`], [`SaveError`], [`StagingError`], [`WritebackError`], [`CaptureError`],
//! [`RequestError`], [`ConversationArchiveError`], [`LegacyError`], [`TransactionError`])
//! transparently: a wrapped error reads and chains as the area's own. The `Display` text of
//! every variant is the message that operation reported before the type existed; it reaches the
//! event log, the status document's `prompt_cache.detail` and the control API unchanged.
//! [`SlotCacheError`] is the backend's side of it: a `save` or `restore` request to a slot.

use crate::cache_writeback::CopyError;
use crate::http_lite::HttpError;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

/// A slot request to the backend that did not complete.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SlotCacheError {
    /// The backend answered with a status other than `200`, so the operation ran natively and
    /// failed there: whatever it was asked to write may exist. `status` is the status line;
    /// `cannot_snapshot` says the answer means the engine cannot snapshot at all
    /// ([`cannot_snapshot`]), read once here from the status code and the body.
    #[error("{status}")]
    Http {
        status: String,
        cannot_snapshot: bool,
    },
    /// The request failed before an answer: connect, deadline, framing, an unreadable body.
    #[error(transparent)]
    Request(HttpError),
    #[error("slot {action} returned unreadable JSON: {source}")]
    UnreadableJson {
        action: String,
        #[source]
        source: serde_json::Error,
    },
}

impl From<HttpError> for SlotCacheError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Status(reply) => Self::Http {
                cannot_snapshot: cannot_snapshot(reply.code, &reply.body),
                status: reply.status_line,
            },
            other => Self::Request(other),
        }
    }
}

impl SlotCacheError {
    /// Whether the backend answered, which is when a native `save` has finished running. Any
    /// other failure leaves the operation's outcome unknown.
    pub(crate) fn answered(&self) -> bool {
        matches!(self, Self::Http { .. })
    }

    /// Whether the backend's answer means this engine cannot snapshot at all, so asking again is
    /// pointless: not the answer of one save that failed.
    pub(crate) fn cannot_snapshot(&self) -> bool {
        matches!(
            self,
            Self::Http {
                cannot_snapshot: true,
                ..
            }
        )
    }
}

/// The text the snapshot builder of an engine puts in the error of a save it cannot build (a
/// Strata build: `conversation snapshot: invalid K/V extent`, WIN-261).
const SNAPSHOT_BUILDER_ERROR: &str = "conversation snapshot";

/// Whether an answer to a slot action says the engine cannot snapshot: `501` (llama-server
/// without a slot directory: not supported), `404` (no such action), or a `500` whose body is
/// the snapshot builder's error. A `503` (the slot is busy), a `400` and any other `500` (a full
/// disk, a write that failed) are one save that failed, asked again at the next sleep.
fn cannot_snapshot(code: u16, body: &str) -> bool {
    match code {
        404 | 501 => true,
        500 => body.contains(SNAPSHOT_BUILDER_ERROR),
        _ => false,
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CacheError {
    // ---- the backend, the filesystem and the formats they carry, and the save that failed twice
    #[error(transparent)]
    Slot(#[from] SlotCacheError),

    #[error(transparent)]
    Io(#[from] io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    /// The launch was prepared without a usable cache directory; this is why.
    #[error(transparent)]
    Preparation(Arc<CacheError>),

    /// A save failed, and so did removing what it left behind.
    #[error("{error}; {cleanup}")]
    CleanupFailed {
        error: Box<CacheError>,
        cleanup: Box<CacheError>,
    },

    // ---- the operations, by area
    /// The cache directory: where it is, whether it may be used, what keeps it tidy.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// The one-parent save and restore of the prompt cache.
    #[error(transparent)]
    Save(#[from] SaveError),
    /// The staged writeback, before it commits: what it needs, the checkpoint it replaces and
    /// the capture it takes.
    #[error(transparent)]
    Staging(#[from] StagingError),
    /// The staged writeback committing its durable copy.
    #[error(transparent)]
    Writeback(#[from] WritebackError),
    /// The named capture and restore of a conversation.
    #[error(transparent)]
    Capture(#[from] CaptureError),
    /// The conversation archive: the requests and launches it accepts.
    #[error(transparent)]
    Request(#[from] RequestError),
    /// The conversation archive: its sizes and budget, its files and who owns them.
    #[error(transparent)]
    Archive(#[from] ConversationArchiveError),
    /// The conversation archive: a legacy entry becoming a conversation.
    #[error(transparent)]
    Legacy(#[from] LegacyError),
    /// The conversation archive: completing a capture transaction and retiring what it replaced.
    #[error(transparent)]
    Transaction(#[from] TransactionError),
}

/// The cache directory: where it is, whether it may be used, what keeps it tidy.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DirectoryError {
    /// A per-user default directory is another user's, a link or open to others. The text names
    /// the way out, because a directory in a shared place cannot always be removed.
    #[cfg(unix)]
    #[error(
        "{0}; remove or fix it as its owner (or root), or set prompt_cache_dir / prompt_cache_stage_dir (or INFERENCE_BRAIN_PROMPT_CACHE_DIR / INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR) to a directory of your own"
    )]
    UserDirectory(#[from] crate::platform::fs::UserDirError),
    #[cfg(unix)]
    #[error("conversation archive requires a private directory (0700)")]
    ArchiveDirectoryNotPrivate,
    #[cfg(target_os = "linux")]
    #[error("inspect archive filesystem: {0}")]
    InspectArchiveFilesystem(#[source] io::Error),
    #[cfg(target_os = "linux")]
    #[error("conversation archive requires persistent disk storage, not tmpfs/RAM")]
    ArchiveOnRam,
    #[error("--slot-save-path requires a directory")]
    SlotSavePathNeedsDirectory,
    #[error("resolve cache directory: {0}")]
    ResolveDirectory(#[source] io::Error),
    #[cfg(unix)]
    #[error("create {}: {source}", .path.display())]
    CreateDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(windows)]
    #[error("create private cache directory: {0}")]
    CreatePrivateDirectory(#[source] io::Error),
    #[error("cache path must be a directory, not a symlink")]
    NotADirectory,
    #[error("{} is not writable: {source}", .path.display())]
    NotWritable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("maintain cache {}: {source}", .path.display())]
    Maintain {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("remove cache entry: {0}")]
    RemoveEntry(#[source] io::Error),
}

/// The one-parent save and restore of the prompt cache.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SaveError {
    #[error("remove previous cache entry: {0}")]
    RemovePreviousEntry(#[source] io::Error),
    #[error("claim cache entry: {0}")]
    ClaimEntry(#[source] io::Error),
    #[error("write metadata: {0}")]
    WriteMetadata(#[source] io::Error),
    #[error("cache writeback worker panicked")]
    WritebackWorkerPanicked,
    #[error("cache writeback worker already collected")]
    WritebackWorkerCollected,
    #[error(
        "insufficient physical/cgroup RAM headroom for durable writeback; previous parent retained"
    )]
    WritebackNeedsMemory,
}

/// The staged writeback, before it commits: what it needs, the checkpoint it replaces and the
/// capture it takes.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StagingError {
    #[cfg(unix)]
    #[error("staging requires qualified INT8 KV and MTP4; keeping synchronous SAVE")]
    NeedsInt8Mtp4,
    #[cfg(unix)]
    #[error("unqualified context geometry; keeping synchronous SAVE")]
    Geometry,
    #[cfg(unix)]
    #[error("staging requires exactly one parent entry")]
    NeedsOneParent,
    #[cfg(unix)]
    #[error("missing native runtime directory")]
    NoRuntimeDirectory,
    #[cfg(unix)]
    #[error("unqualified Strata serializer revision; keeping synchronous SAVE")]
    SerializerRevision,
    #[cfg(unix)]
    #[error("unreadable Strata engine/BUILD.json; keeping synchronous SAVE")]
    EngineBuild,
    #[cfg(unix)]
    #[error("cache staging root must be absolute")]
    RootNotAbsolute,
    #[cfg(unix)]
    #[error("cache staging root must be owned and private (0700), never a symlink")]
    RootNotPrivate,
    #[cfg(unix)]
    #[error("cache staging requires tmpfs")]
    RootNotTmpfs,
    #[cfg(unix)]
    #[error("background durable writeback requires a disk cache directory")]
    NeedsDiskCache,
    #[cfg(windows)]
    #[error("RAM staging is Linux-only; keeping synchronous durable SAVE on Windows")]
    LinuxOnly,
    #[error("unsupported native session header or model geometry")]
    UnsupportedNativeHeader,
    #[error("no qualified prior checkpoint")]
    NoPriorCheckpoint,
    #[error("prior checkpoint belongs to another launch")]
    PriorCheckpointForeign,
    #[error("prior checkpoint length differs")]
    PriorCheckpointLength,
    #[error("prior session tokens outside launch geometry")]
    PriorTokensOutsideGeometry,
    #[error("unqualified running engine version or concurrency")]
    EngineUnqualified,
    #[error("staged target already exists")]
    TargetExists,
    #[error("insufficient RAM/tmpfs/disk headroom for strict capture bound")]
    Headroom,
    #[error("staged SAVE omitted byte count")]
    NoByteCount,
    #[error("staged SAVE omitted token count")]
    NoTokenCount,
    #[error("staged SAVE response outside qualified bounds")]
    ResponseBounds,
    #[error("staged SAVE length mismatch")]
    LengthMismatch,
    #[error("staged SAVE native identity/token mismatch")]
    IdentityMismatch,
    #[error(transparent)]
    Status(HttpError),
}

/// The staged writeback committing its durable copy.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WritebackError {
    #[error("cache destination is not owned by inference")]
    DestinationNotOwned,
    #[error("durable cache writeback: {0}")]
    Writeback(#[source] CopyError),
    #[error("publish cache metadata: {0}")]
    PublishCacheMetadata(#[source] io::Error),
    #[error("remove obsolete sidecar: {0}")]
    RemoveObsoleteSidecar(#[source] io::Error),
    #[error("invalidate cache identity: {0}")]
    InvalidateIdentity(#[source] io::Error),
    #[error("flush invalidated cache identity: {0}")]
    FlushInvalidatedIdentity(#[source] io::Error),
}

/// The named capture and restore of a conversation.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptureError {
    #[error("unreadable pending capture ownership")]
    PendingOwnershipUnreadable,
    #[error("owned native capture temporary is not a regular file")]
    CaptureTemporaryNotRegular,
    #[error("capture ownership changed before publication")]
    CaptureOwnershipChanged,
    #[error("capture retirement transaction metadata exceeds its safe bound")]
    RetirementMetadataTooLarge,
    #[error("publish conversation metadata: {0}")]
    PublishConversationMetadata(#[source] io::Error),
    #[error("backend/profile does not export the single conversation slot")]
    ConversationSlotUnsupported,
    /// The engine refused a snapshot of this launch before: it is not asked again (WIN-261).
    #[error("the engine refused to save this launch's conversation before; it is not asked again")]
    SnapshotRefused,
    #[error("reserve capture: {0}")]
    ReserveCapture(#[source] io::Error),
    #[error("reserve native export: {0}")]
    ReserveNativeExport(#[source] io::Error),
    #[error("native export: {0}")]
    NativeExport(#[source] io::Error),
    #[error("native export did not write a state")]
    NativeExportEmpty,
    #[error("invalid conversation filename")]
    InvalidConversationFilename,
    #[error("conversation metadata missing")]
    ConversationMetadataMissing,
    #[error("conversation launch/ownership identity changed")]
    ConversationIdentityChanged,
}

/// The conversation archive: the requests and launches it accepts.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RequestError {
    #[error("conversation request JSON: {0}")]
    Json(#[source] serde_json::Error),
    #[error("conversation request must be a JSON object")]
    NotObject,
    #[error("conversation snapshots require native slot 0")]
    SlotNotZero,
    #[error("invalid X-Inference-Brain-Conversation-ID")]
    InvalidConversationId,
    #[error(
        "request has no validated conversation prefix; supply X-Inference-Brain-Conversation-ID"
    )]
    NoConversationPrefix,
    #[error("native conversation snapshots unavailable for this backend or parallel profile")]
    ConversationsUnsupported,
    #[error("conversation archive must use the native export directory")]
    ArchiveDirectoryMismatch,
    #[error("capture requires the active context's original launch")]
    CaptureWrongLaunch,
    #[error("captured wake context is no longer in the archive")]
    WakeContextMissing,
}

/// The conversation archive: its sizes and budget, its files and who owns them.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConversationArchiveError {
    #[error("cache size overflow")]
    SizeOverflow,
    #[error("conversation size overflow")]
    ConversationSizeOverflow,
    #[error("live conversation exceeds snapshot count/byte budget; keeping it loaded")]
    ConversationOverBudget,
    #[error("cache budget cannot evict an active snapshot")]
    BudgetBlockedByActive,
    #[error("{} has no file name", .path.display())]
    NoFileName { path: PathBuf },
    #[error("{} is not a regular cache file", .path.display())]
    NotRegularCacheFile { path: PathBuf },
    #[error("owned conversation metadata is invalid")]
    InvalidOwnedMetadata,
    #[error("unfinished native capture has a live or unknown owner/writer; keeping context loaded")]
    PendingCaptureLive,
    #[error("cache ownership changed during eviction")]
    EvictionOwnershipChanged,
    #[error("evict owned snapshot: {0}")]
    EvictSnapshot(#[source] io::Error),
}

/// The conversation archive: a legacy entry becoming a conversation.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LegacyError {
    #[error("legacy metadata is not a regular file")]
    MetadataNotRegular,
    #[error("completed legacy metadata is missing")]
    MetadataMissing,
    #[error("legacy transaction did not publish new metadata; refusing stale context label")]
    NotRepublished,
    #[error("legacy metadata is unreadable")]
    MetadataUnreadable,
    #[error("completed legacy ownership/launch identity changed")]
    IdentityChanged,
    #[error("completed legacy state is empty")]
    StateEmpty,
    #[error("legacy metadata changed during import")]
    ChangedDuringImport,
}

/// The conversation archive: completing a capture transaction and retiring what it replaced.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TransactionError {
    #[error("capture commit metadata is missing")]
    CommitMetadataMissing,
    #[error("capture commit ownership changed")]
    CommitOwnershipChanged,
    #[error("capture commit metadata is not an object")]
    CommitMetadataNotObject,
    #[error("capture replacement filename changed")]
    ReplacementFilenameChanged,
    #[error("durable capture replacement missing: {0}")]
    ReplacementMissing(#[source] io::Error),
    #[error("durable capture replacement is empty")]
    ReplacementEmpty,
    #[error("capture retirement plan: {0}")]
    RetirementPlan(#[source] serde_json::Error),
    #[error("invalid capture retirement metadata path")]
    RetirementMetadataPath,
    #[error("retirement metadata is not a regular owned file")]
    RetirementMetadataNotRegular,
    #[error("retirement ownership changed; snapshot retained")]
    RetirementOwnershipChanged,
    #[error("invalid capture retirement file")]
    RetirementFileInvalid,
    #[error("capture retirement file is outside its owned snapshot")]
    RetirementFileOutside,
    #[error("retirement file is not a regular owned file")]
    RetirementFileNotRegular,
    #[error("retire captured snapshot: {0}")]
    RetireSnapshot(#[source] io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_lite::StatusReply;

    fn io() -> io::Error {
        io::Error::other("denied")
    }

    fn json() -> serde_json::Error {
        serde_json::from_str::<serde_json::Value>("{").unwrap_err()
    }

    #[test]
    fn slot_error_text_is_unchanged() {
        let json = json();
        let json_text = json.to_string();
        let cases = [
            (
                SlotCacheError::Http {
                    cannot_snapshot: false,
                    status: "HTTP/1.1 500 Internal Server Error".into(),
                },
                "HTTP/1.1 500 Internal Server Error".to_owned(),
            ),
            (
                SlotCacheError::Request(HttpError::Timeout),
                "request deadline exceeded".to_owned(),
            ),
            (
                SlotCacheError::UnreadableJson {
                    action: "save".into(),
                    source: json,
                },
                format!("slot save returned unreadable JSON: {json_text}"),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn a_status_line_becomes_http_and_every_other_failure_a_request_error() {
        let answered = SlotCacheError::from(HttpError::Status(StatusReply {
            code: 409,
            status_line: "HTTP/1.1 409 Conflict".into(),
            body: String::new(),
        }));
        assert!(
            matches!(&answered, SlotCacheError::Http { status, .. } if status == "HTTP/1.1 409 Conflict")
        );
        assert!(answered.answered());

        for failure in [
            HttpError::Timeout,
            HttpError::Connect("connect 127.0.0.1:1: refused".into()),
            HttpError::ClosedBeforeBody,
        ] {
            let error = SlotCacheError::from(failure);
            assert!(matches!(error, SlotCacheError::Request(_)), "{error:?}");
            assert!(!error.answered());
        }
    }

    /// The decision that a native save ran (and so left a claim to record) used to be
    /// `error.starts_with("HTTP/")`. It is the variant now: text that merely looks like a
    /// status line is not an answer.
    #[test]
    fn native_save_completion_no_longer_depends_on_error_text() {
        let lookalike =
            SlotCacheError::Request(HttpError::Connect("HTTP/1.1 500 pretend answer".into()));

        assert!(lookalike.to_string().starts_with("HTTP/"));
        assert!(!lookalike.answered());
    }

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/c/cache");
        let json_error = json();
        let json_text = json_error.to_string();
        let preparation = Arc::new(CacheError::Directory(
            DirectoryError::SlotSavePathNeedsDirectory,
        ));
        let mut cases: Vec<(CacheError, String)> = vec![
            (CacheError::Io(io()), "denied".into()),
            (CacheError::Json(json_error), json_text.clone()),
            (
                CacheError::Slot(SlotCacheError::Http {
                    cannot_snapshot: false,
                    status: "HTTP/1.1 500 Internal Server Error".into(),
                }),
                "HTTP/1.1 500 Internal Server Error".into(),
            ),
            (
                CacheError::Preparation(preparation),
                "--slot-save-path requires a directory".into(),
            ),
            (
                CacheError::Directory(DirectoryError::SlotSavePathNeedsDirectory),
                "--slot-save-path requires a directory".into(),
            ),
            (
                CacheError::Directory(DirectoryError::ResolveDirectory(io())),
                "resolve cache directory: denied".into(),
            ),
            (
                CacheError::Directory(DirectoryError::NotADirectory),
                "cache path must be a directory, not a symlink".into(),
            ),
            (
                CacheError::Directory(DirectoryError::NotWritable {
                    path: path(),
                    source: io(),
                }),
                "/c/cache is not writable: denied".into(),
            ),
            (
                CacheError::Directory(DirectoryError::Maintain {
                    path: path(),
                    source: io(),
                }),
                "maintain cache /c/cache: denied".into(),
            ),
            (
                CacheError::Directory(DirectoryError::RemoveEntry(io())),
                "remove cache entry: denied".into(),
            ),
            (
                CacheError::Save(SaveError::RemovePreviousEntry(io())),
                "remove previous cache entry: denied".into(),
            ),
            (
                CacheError::Save(SaveError::ClaimEntry(io())),
                "claim cache entry: denied".into(),
            ),
            (CacheError::Save(SaveError::WriteMetadata(io())), "write metadata: denied".into()),
            (
                CacheError::CleanupFailed {
                    error: Box::new(CacheError::Save(SaveError::WriteMetadata(io()))),
                    cleanup: Box::new(CacheError::Directory(DirectoryError::RemoveEntry(io()))),
                },
                "write metadata: denied; remove cache entry: denied".into(),
            ),
            (
                CacheError::Save(SaveError::WritebackWorkerPanicked),
                "cache writeback worker panicked".into(),
            ),
            (
                CacheError::Save(SaveError::WritebackWorkerCollected),
                "cache writeback worker already collected".into(),
            ),
            (
                CacheError::Save(SaveError::WritebackNeedsMemory),
                "insufficient physical/cgroup RAM headroom for durable writeback; previous parent retained"
                    .into(),
            ),
            (
                CacheError::Staging(StagingError::UnsupportedNativeHeader),
                "unsupported native session header or model geometry".into(),
            ),
            (
                CacheError::Staging(StagingError::NoPriorCheckpoint),
                "no qualified prior checkpoint".into(),
            ),
            (
                CacheError::Staging(StagingError::PriorCheckpointForeign),
                "prior checkpoint belongs to another launch".into(),
            ),
            (
                CacheError::Staging(StagingError::PriorCheckpointLength),
                "prior checkpoint length differs".into(),
            ),
            (
                CacheError::Staging(StagingError::PriorTokensOutsideGeometry),
                "prior session tokens outside launch geometry".into(),
            ),
            (
                CacheError::Staging(StagingError::EngineUnqualified),
                "unqualified running engine version or concurrency".into(),
            ),
            (
                CacheError::Staging(StagingError::TargetExists),
                "staged target already exists".into(),
            ),
            (
                CacheError::Staging(StagingError::Headroom),
                "insufficient RAM/tmpfs/disk headroom for strict capture bound".into(),
            ),
            (
                CacheError::Staging(StagingError::NoByteCount),
                "staged SAVE omitted byte count".into(),
            ),
            (
                CacheError::Staging(StagingError::NoTokenCount),
                "staged SAVE omitted token count".into(),
            ),
            (
                CacheError::Staging(StagingError::ResponseBounds),
                "staged SAVE response outside qualified bounds".into(),
            ),
            (
                CacheError::Staging(StagingError::LengthMismatch),
                "staged SAVE length mismatch".into(),
            ),
            (
                CacheError::Staging(StagingError::IdentityMismatch),
                "staged SAVE native identity/token mismatch".into(),
            ),
            (
                CacheError::Staging(StagingError::Status(HttpError::Timeout)),
                "request deadline exceeded".into(),
            ),
            (
                CacheError::Writeback(WritebackError::DestinationNotOwned),
                "cache destination is not owned by inference".into(),
            ),
            (
                CacheError::Writeback(WritebackError::Writeback(CopyError::from(io()))),
                "durable cache writeback: denied".into(),
            ),
            (
                CacheError::Writeback(WritebackError::PublishCacheMetadata(io())),
                "publish cache metadata: denied".into(),
            ),
            (
                CacheError::Writeback(WritebackError::RemoveObsoleteSidecar(io())),
                "remove obsolete sidecar: denied".into(),
            ),
            (
                CacheError::Writeback(WritebackError::InvalidateIdentity(io())),
                "invalidate cache identity: denied".into(),
            ),
            (
                CacheError::Writeback(WritebackError::FlushInvalidatedIdentity(io())),
                "flush invalidated cache identity: denied".into(),
            ),
            (
                CacheError::Capture(CaptureError::PendingOwnershipUnreadable),
                "unreadable pending capture ownership".into(),
            ),
            (
                CacheError::Capture(CaptureError::CaptureTemporaryNotRegular),
                "owned native capture temporary is not a regular file".into(),
            ),
            (
                CacheError::Capture(CaptureError::CaptureOwnershipChanged),
                "capture ownership changed before publication".into(),
            ),
            (
                CacheError::Capture(CaptureError::RetirementMetadataTooLarge),
                "capture retirement transaction metadata exceeds its safe bound".into(),
            ),
            (
                CacheError::Capture(CaptureError::PublishConversationMetadata(io())),
                "publish conversation metadata: denied".into(),
            ),
            (
                CacheError::Capture(CaptureError::ConversationSlotUnsupported),
                "backend/profile does not export the single conversation slot".into(),
            ),
            (
                CacheError::Capture(CaptureError::ReserveCapture(io())),
                "reserve capture: denied".into(),
            ),
            (
                CacheError::Capture(CaptureError::ReserveNativeExport(io())),
                "reserve native export: denied".into(),
            ),
            (
                CacheError::Capture(CaptureError::NativeExport(io())),
                "native export: denied".into(),
            ),
            (
                CacheError::Capture(CaptureError::NativeExportEmpty),
                "native export did not write a state".into(),
            ),
            (
                CacheError::Capture(CaptureError::InvalidConversationFilename),
                "invalid conversation filename".into(),
            ),
            (
                CacheError::Capture(CaptureError::ConversationMetadataMissing),
                "conversation metadata missing".into(),
            ),
            (
                CacheError::Capture(CaptureError::ConversationIdentityChanged),
                "conversation launch/ownership identity changed".into(),
            ),
            (
                CacheError::Request(RequestError::Json(json())),
                format!("conversation request JSON: {json_text}"),
            ),
            (
                CacheError::Request(RequestError::NotObject),
                "conversation request must be a JSON object".into(),
            ),
            (
                CacheError::Request(RequestError::SlotNotZero),
                "conversation snapshots require native slot 0".into(),
            ),
            (
                CacheError::Request(RequestError::InvalidConversationId),
                "invalid X-Inference-Brain-Conversation-ID".into(),
            ),
            (
                CacheError::Request(RequestError::NoConversationPrefix),
                "request has no validated conversation prefix; supply X-Inference-Brain-Conversation-ID"
                    .into(),
            ),
            (
                CacheError::Request(RequestError::ConversationsUnsupported),
                "native conversation snapshots unavailable for this backend or parallel profile"
                    .into(),
            ),
            (
                CacheError::Request(RequestError::ArchiveDirectoryMismatch),
                "conversation archive must use the native export directory".into(),
            ),
            (
                CacheError::Request(RequestError::CaptureWrongLaunch),
                "capture requires the active context's original launch".into(),
            ),
            (
                CacheError::Request(RequestError::WakeContextMissing),
                "captured wake context is no longer in the archive".into(),
            ),
            (CacheError::Archive(ConversationArchiveError::SizeOverflow), "cache size overflow".into()),
            (
                CacheError::Archive(ConversationArchiveError::ConversationSizeOverflow),
                "conversation size overflow".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::ConversationOverBudget),
                "live conversation exceeds snapshot count/byte budget; keeping it loaded".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::BudgetBlockedByActive),
                "cache budget cannot evict an active snapshot".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::NoFileName { path: "..".into() }),
                ".. has no file name".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::NotRegularCacheFile { path: path() }),
                "/c/cache is not a regular cache file".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::InvalidOwnedMetadata),
                "owned conversation metadata is invalid".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::PendingCaptureLive),
                "unfinished native capture has a live or unknown owner/writer; keeping context loaded"
                    .into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::EvictionOwnershipChanged),
                "cache ownership changed during eviction".into(),
            ),
            (
                CacheError::Archive(ConversationArchiveError::EvictSnapshot(io())),
                "evict owned snapshot: denied".into(),
            ),
            (
                CacheError::Legacy(LegacyError::MetadataNotRegular),
                "legacy metadata is not a regular file".into(),
            ),
            (
                CacheError::Legacy(LegacyError::MetadataMissing),
                "completed legacy metadata is missing".into(),
            ),
            (
                CacheError::Legacy(LegacyError::NotRepublished),
                "legacy transaction did not publish new metadata; refusing stale context label"
                    .into(),
            ),
            (
                CacheError::Legacy(LegacyError::MetadataUnreadable),
                "legacy metadata is unreadable".into(),
            ),
            (
                CacheError::Legacy(LegacyError::IdentityChanged),
                "completed legacy ownership/launch identity changed".into(),
            ),
            (
                CacheError::Legacy(LegacyError::StateEmpty),
                "completed legacy state is empty".into(),
            ),
            (
                CacheError::Legacy(LegacyError::ChangedDuringImport),
                "legacy metadata changed during import".into(),
            ),
            (
                CacheError::Transaction(TransactionError::CommitMetadataMissing),
                "capture commit metadata is missing".into(),
            ),
            (
                CacheError::Transaction(TransactionError::CommitOwnershipChanged),
                "capture commit ownership changed".into(),
            ),
            (
                CacheError::Transaction(TransactionError::CommitMetadataNotObject),
                "capture commit metadata is not an object".into(),
            ),
            (
                CacheError::Transaction(TransactionError::ReplacementFilenameChanged),
                "capture replacement filename changed".into(),
            ),
            (
                CacheError::Transaction(TransactionError::ReplacementMissing(io())),
                "durable capture replacement missing: denied".into(),
            ),
            (
                CacheError::Transaction(TransactionError::ReplacementEmpty),
                "durable capture replacement is empty".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementPlan(json())),
                format!("capture retirement plan: {json_text}"),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementMetadataPath),
                "invalid capture retirement metadata path".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementMetadataNotRegular),
                "retirement metadata is not a regular owned file".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementOwnershipChanged),
                "retirement ownership changed; snapshot retained".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementFileInvalid),
                "invalid capture retirement file".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementFileOutside),
                "capture retirement file is outside its owned snapshot".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetirementFileNotRegular),
                "retirement file is not a regular owned file".into(),
            ),
            (
                CacheError::Transaction(TransactionError::RetireSnapshot(io())),
                "retire captured snapshot: denied".into(),
            ),
        ];
        #[cfg(unix)]
        cases.extend([
            (
                CacheError::Directory(DirectoryError::ArchiveDirectoryNotPrivate),
                "conversation archive requires a private directory (0700)".into(),
            ),
            (
                CacheError::Directory(DirectoryError::CreateDirectory {
                    path: path(),
                    source: io(),
                }),
                "create /c/cache: denied".into(),
            ),
            (
                CacheError::Staging(StagingError::NeedsInt8Mtp4),
                "staging requires qualified INT8 KV and MTP4; keeping synchronous SAVE".into(),
            ),
            (
                CacheError::Staging(StagingError::Geometry),
                "unqualified context geometry; keeping synchronous SAVE".into(),
            ),
            (
                CacheError::Staging(StagingError::NeedsOneParent),
                "staging requires exactly one parent entry".into(),
            ),
            (
                CacheError::Staging(StagingError::NoRuntimeDirectory),
                "missing native runtime directory".into(),
            ),
            (
                CacheError::Staging(StagingError::SerializerRevision),
                "unqualified Strata serializer revision; keeping synchronous SAVE".into(),
            ),
            (
                CacheError::Staging(StagingError::EngineBuild),
                "unreadable Strata engine/BUILD.json; keeping synchronous SAVE".into(),
            ),
            (
                CacheError::Staging(StagingError::RootNotAbsolute),
                "cache staging root must be absolute".into(),
            ),
            (
                CacheError::Staging(StagingError::RootNotPrivate),
                "cache staging root must be owned and private (0700), never a symlink".into(),
            ),
            (
                CacheError::Staging(StagingError::RootNotTmpfs),
                "cache staging requires tmpfs".into(),
            ),
            (
                CacheError::Staging(StagingError::NeedsDiskCache),
                "background durable writeback requires a disk cache directory".into(),
            ),
        ]);
        #[cfg(windows)]
        cases.extend([
            (
                CacheError::Directory(DirectoryError::CreatePrivateDirectory(io())),
                "create private cache directory: denied".into(),
            ),
            (
                CacheError::Staging(StagingError::LinuxOnly),
                "RAM staging is Linux-only; keeping synchronous durable SAVE on Windows".into(),
            ),
        ]);
        #[cfg(target_os = "linux")]
        cases.extend([
            (
                CacheError::Directory(DirectoryError::InspectArchiveFilesystem(io())),
                "inspect archive filesystem: denied".into(),
            ),
            (
                CacheError::Directory(DirectoryError::ArchiveOnRam),
                "conversation archive requires persistent disk storage, not tmpfs/RAM".into(),
            ),
        ]);
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
