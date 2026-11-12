//! Why a context-size probe request, estimate or measured run failed.
//!
//! The `Display` text of every variant is the message the probe reported before these types
//! existed. It reaches the control API as the `error` of a `400` (the estimate) or a `409` (start
//! and apply), and the status of a failed run in the last-result document.

use crate::config_edit::ConfigEditError;
use crate::launch::LaunchError;
use crate::supervisor::SupervisorError;
use std::io;
use std::path::PathBuf;

/// Why GGUF metadata could not be read: the typed errors of the bounded reader in `model_file`,
/// named here because the probe's own error wraps them. Every variant's `Display` text is the
/// message the probe has always reported.
pub(crate) use crate::model_file::gguf::GgufError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ProbeError {
    // ---- the request (its body was read at the route, `protocol::requests::ProbeRequest`)
    #[error("unknown model: {model}")]
    UnknownModel { model: String },
    #[error("backend `{backend}` does not provide GGUF context probing; model is {model}")]
    BackendUnsupported {
        backend: &'static str,
        model: String,
    },
    #[error("context probing only supports local GGUF files; {model} uses model_ref")]
    ModelRef { model: String },
    #[error("model artifact is missing: {}", .path.display())]
    ArtifactMissing { path: PathBuf },
    #[error("backend executable is missing or not executable: {}", .path.display())]
    ExecutableMissing { path: PathBuf },
    #[error(transparent)]
    Launch(#[from] LaunchError),

    // ---- the manager
    #[error("context probe manager is shutting down")]
    ShuttingDown,
    #[error("context probe already active")]
    AlreadyActive,
    #[error("context probe worker thread panicked")]
    WorkerPanicked,
    #[error("spawn context probe worker: {0}")]
    SpawnWorker(#[source] io::Error),
    #[error("spawn context probe worker: {source}; lease release failed: {release}")]
    SpawnWorkerReleaseFailed {
        #[source]
        source: io::Error,
        release: Box<SupervisorError>,
    },
    /// The supervisor refused a lease, a stop, a restore or a configuration install.
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),

    // ---- applying a recommendation
    #[error("cannot apply while context probe is active")]
    ApplyWhileActive,
    #[error("no completed context probe result to apply")]
    NothingToApply,
    #[error("last context probe result is not completed: {status}")]
    LastNotCompleted { status: String },
    #[error("last context probe result has no recommended context")]
    NoRecommendation,
    #[error(transparent)]
    ConfigEdit(#[from] ConfigEditError),
    #[error("{error}; restore active configuration: {restore}")]
    RestoreFailed {
        error: Box<ConfigEditError>,
        restore: Box<SupervisorError>,
    },

    // ---- the model file and the output files
    #[error("read {}: {source}", .path.display())]
    ReadModel {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Gguf(#[from] GgufError),
    #[error("create {}: {source}", .path.display())]
    CreateOutputDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("write {}: {source}", .path.display())]
    WriteResults {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// The refusal of a row the probe cannot start by its file, beside the error it ends in.
#[cfg(test)]
mod model_ref_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let utf8 = String::from_utf8(vec![0xff]).unwrap_err();
        let utf8_text = utf8.to_string();
        let gguf = [
            (GgufError::NotGguf, "not a GGUF file".to_owned()),
            (
                GgufError::UnsupportedVersion(1),
                "unsupported GGUF version: 1".into(),
            ),
            (GgufError::OffsetOverflow, "GGUF offset overflow".into()),
            (
                GgufError::UnexpectedEof,
                "unexpected EOF while reading GGUF metadata".into(),
            ),
            (GgufError::StringTooLarge, "GGUF string too large".into()),
            (
                GgufError::NotUtf8(utf8),
                format!("GGUF string was not utf-8: {utf8_text}"),
            ),
            (
                GgufError::UnsupportedIntegerType(7),
                "metadata integer field has unsupported type 7".into(),
            ),
            (
                GgufError::UnsupportedMetadataType(13),
                "unsupported GGUF metadata type: 13".into(),
            ),
        ];
        for (error, text) in gguf {
            assert_eq!(error.to_string(), text);
        }
        let probe: [(ProbeError, String); 20] = [
            (
                ProbeError::UnknownModel {
                    model: "alpha".into(),
                },
                "unknown model: alpha".into(),
            ),
            (
                ProbeError::BackendUnsupported {
                    backend: "vllm",
                    model: "alpha".into(),
                },
                "backend `vllm` does not provide GGUF context probing; model is alpha".into(),
            ),
            (
                ProbeError::ModelRef {
                    model: "alpha".into(),
                },
                "context probing only supports local GGUF files; alpha uses model_ref".into(),
            ),
            (
                ProbeError::ArtifactMissing {
                    path: "/m/a.gguf".into(),
                },
                "model artifact is missing: /m/a.gguf".into(),
            ),
            (
                ProbeError::ExecutableMissing {
                    path: "/b/serve".into(),
                },
                "backend executable is missing or not executable: /b/serve".into(),
            ),
            (
                ProbeError::ShuttingDown,
                "context probe manager is shutting down".into(),
            ),
            (
                ProbeError::AlreadyActive,
                "context probe already active".into(),
            ),
            (
                ProbeError::WorkerPanicked,
                "context probe worker thread panicked".into(),
            ),
            (
                ProbeError::SpawnWorker(io()),
                "spawn context probe worker: denied".into(),
            ),
            (
                ProbeError::SpawnWorkerReleaseFailed {
                    source: io(),
                    release: Box::new(SupervisorError::StaleContextProbeLease),
                },
                "spawn context probe worker: denied; lease release failed: stale or inactive context probe lifecycle lease"
                    .into(),
            ),
            (
                ProbeError::Supervisor(SupervisorError::PrimaryLifecycleReserved),
                "primary lifecycle is reserved by an active context probe".into(),
            ),
            (
                ProbeError::RestoreFailed {
                    error: Box::new(ConfigEditError::Version(io())),
                    restore: Box::new(SupervisorError::ShuttingDown),
                },
                "denied; restore active configuration: daemon is shutting down".into(),
            ),
            (
                ProbeError::ApplyWhileActive,
                "cannot apply while context probe is active".into(),
            ),
            (
                ProbeError::NothingToApply,
                "no completed context probe result to apply".into(),
            ),
            (
                ProbeError::LastNotCompleted {
                    status: "failed: x".into(),
                },
                "last context probe result is not completed: failed: x".into(),
            ),
            (
                ProbeError::NoRecommendation,
                "last context probe result has no recommended context".into(),
            ),
            (
                ProbeError::ReadModel {
                    path: "/m/a.gguf".into(),
                    source: io(),
                },
                "read /m/a.gguf: denied".into(),
            ),
            (
                ProbeError::Gguf(GgufError::NotGguf),
                "not a GGUF file".into(),
            ),
            (
                ProbeError::CreateOutputDir {
                    path: "/o".into(),
                    source: io(),
                },
                "create /o: denied".into(),
            ),
            (
                ProbeError::WriteResults {
                    path: "/o/results.tsv".into(),
                    source: io(),
                },
                "write /o/results.tsv: denied".into(),
            ),
        ];
        for (error, text) in probe {
            assert_eq!(error.to_string(), text);
        }
    }
}
