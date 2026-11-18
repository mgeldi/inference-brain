//! Why a backend's telemetry could not be read or set up.
//!
//! One variant per message a reading has reported. A variant's `Display` text is the `message` of
//! the telemetry document and `code()` its `error.code`; the error serializes as exactly
//! `{"code","message"}`. A cause that is not `Clone` (a parse failure, an I/O error) is kept as the
//! text the message shows. `error_tests` pins every code and text.

use serde::{Serialize, Serializer};
use std::fmt::Display;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PerformanceError {
    // ---- the session could not be set up
    #[error("{0}")]
    SetupFailed(String),
    #[error("backend `{backend}` has no qualified telemetry strategy")]
    UnsupportedBackend { backend: &'static str },
    #[error("NInfer telemetry requires a resolved Inference Brain log directory")]
    LogDirUnavailable,
    // ---- nothing to read yet, or no one to read it from
    #[error("model telemetry has not been observed yet")]
    NotObserved,
    #[error("model is not running")]
    NotRunning,
    // ---- a backend endpoint
    #[error("failed to fetch backend telemetry from {path}: {error}")]
    FetchFailed { path: String, error: String },
    #[error("{0}")]
    FinalSampleFailed(String),
    #[error("invalid llama.cpp metric {metric}: {reason}")]
    InvalidLlamaMetric { metric: String, reason: String },
    #[error("llama.cpp metrics response contains no supported samples")]
    MissingLlamaMetrics,
    #[error("/v1/stats did not return JSON: {0}")]
    FreetokenUnparsable(String),
    #[error("/v1/stats carried neither a throughput nor a requests object")]
    FreetokenUnrecognised,
    #[error("/metrics did not return JSON: {0}")]
    StrataUnparsable(String),
    #[error("/metrics carried neither a live nor a totals object")]
    StrataUnrecognised,
    #[error("/metrics did not return JSON: {0}")]
    BasaltUnparsable(String),
    #[error("/metrics carried neither a live nor a totals object")]
    BasaltUnrecognised,
    // ---- NInfer's request log
    #[error("invalid NInfer request-log record: {0}")]
    InvalidNinferRecord(String),
    #[error("failed to read NInfer request log {}: {error}", path.display())]
    NinferLogIo { path: PathBuf, error: String },
    #[error("NInfer request log has no server_start record yet")]
    WaitingForNinferServerStart,
    #[error("NInfer request-log collector revision is exhausted")]
    NinferRevisionExhausted,
}

impl PerformanceError {
    pub(super) fn invalid_llama_metric(metric: &str, reason: &str) -> Self {
        Self::InvalidLlamaMetric {
            metric: metric.to_owned(),
            reason: reason.to_owned(),
        }
    }

    pub(super) fn missing_llama_metrics() -> Self {
        Self::MissingLlamaMetrics
    }

    pub(super) fn invalid_ninfer_record(reason: impl Display) -> Self {
        Self::InvalidNinferRecord(reason.to_string())
    }

    pub(super) fn ninfer_log_io(path: &Path, error: &std::io::Error) -> Self {
        Self::NinferLogIo {
            path: path.to_path_buf(),
            error: error.to_string(),
        }
    }

    pub(super) fn waiting_for_ninfer_server_start() -> Self {
        Self::WaitingForNinferServerStart
    }

    pub(super) fn ninfer_revision_exhausted() -> Self {
        Self::NinferRevisionExhausted
    }

    /// The stable word of the telemetry document's `error.code`.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::SetupFailed(_) => "telemetry_setup_failed",
            Self::UnsupportedBackend { .. } => "telemetry_unsupported_backend",
            Self::LogDirUnavailable => "telemetry_log_dir_unavailable",
            Self::NotObserved => "telemetry_not_observed",
            Self::NotRunning => "model_not_running",
            Self::FetchFailed { .. } => "backend_telemetry_fetch_failed",
            Self::FinalSampleFailed(_) => "history_final_sample_failed",
            Self::InvalidLlamaMetric { .. } => "invalid_llama_metric",
            Self::MissingLlamaMetrics => "missing_llama_metrics",
            Self::FreetokenUnparsable(_) => "freetoken_stats_unparsable",
            Self::FreetokenUnrecognised => "freetoken_stats_unrecognised",
            Self::StrataUnparsable(_) => "strata_metrics_unparsable",
            Self::StrataUnrecognised => "strata_metrics_unrecognised",
            Self::BasaltUnparsable(_) => "basalt_metrics_unparsable",
            Self::BasaltUnrecognised => "basalt_metrics_unrecognised",
            Self::InvalidNinferRecord(_) => "invalid_ninfer_record",
            Self::NinferLogIo { .. } => "ninfer_log_io",
            Self::WaitingForNinferServerStart => "waiting_for_ninfer_server_start",
            Self::NinferRevisionExhausted => "ninfer_collector_revision_exhausted",
        }
    }
}

impl Serialize for PerformanceError {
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
