//! What a backend kind declares about its request telemetry: the source its figures come from, or,
//! when the engine gives none, the reason, as data.
//!
//! The declaration is a closed choice. A kind names one of the sources Inference Brain reads, or
//! [`TelemetryStrategy::Unavailable`] with a [`TelemetryGap`] that has a stable machine word and a
//! sentence for a person. There is no way to say nothing: the field is required in every
//! capability table, so a new kind that omits it does not compile, and `telemetry_tests` fails a
//! reason that has no word or no sentence. The consumers read the reason from here: `ib doctor`,
//! the published status (`request_telemetry`) and, through it, the TUI, which says why a busy
//! model shows no engine figures instead of "telemetry unavailable".
//!
//! The source words are the `source` of the telemetry document, unchanged. Whatever the engine
//! reports or not, the public inference port counts the requests it proxies (`inference_gateway`
//! `counters`), so a kind with a gap is never a kind with no figures at all.

/// Where llama.cpp's figures come from: its Prometheus-style `/metrics`.
pub(crate) const LLAMA_METRICS_SOURCE: &str = "llama-cpp-metrics";
/// Where NInfer's come from: the request log the process writes.
pub(crate) const NINFER_REQUEST_LOG_SOURCE: &str = "ninfer-request-log";
/// Where FreeToken's come from: its `/v1/stats` document.
pub(crate) const FREETOKEN_STATS_SOURCE: &str = "freetoken-stats";
/// Where Strata's and PolyStrata's come from: the server's `/metrics`.
pub(crate) const STRATA_METRICS_SOURCE: &str = "strata-metrics";
/// Where Basalt's come from: its server's `/metrics`, which is a document of its own field names
/// (`performance::basalt`), not Strata's.
pub(crate) const BASALT_METRICS_SOURCE: &str = "basalt-metrics";

/// Why an engine's request figures are not read. One variant per reason; a reason is added with
/// the kind that needs it, and a reason that no kind declares fails `telemetry_tests`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryGap {
    /// The engine serves figures of its own that Inference Brain has no reader for yet.
    NotRead,
}

impl TelemetryGap {
    /// Every reason, in the order the type lists them.
    pub const ALL: &'static [Self] = &[Self::NotRead];

    /// The stable machine word: `snake_case`, written to `request_telemetry.gap.code` of
    /// `GET /status` and to the `ib doctor` inventory. A word is added, never renamed.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotRead => "not_read",
        }
    }

    /// The reason as one sentence for a person, as the TUI and `ib doctor` print it.
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::NotRead => {
                "Inference Brain does not read this engine's request figures yet; only the \
                 public port's own request counts exist."
            }
        }
    }
}

/// How a backend kind's request telemetry is read, or why it is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryStrategy {
    LlamaCppMetrics,
    NinferRequestLog,
    FreeTokenStats,
    StrataMetrics,
    /// Basalt's `/metrics`: the same three blocks as Strata's (`live`, `totals`, `requests`), the
    /// engine's own field names, read by `performance::basalt`.
    BasaltMetrics,
    /// The engine's figures are not read; the gateway's counts stand in, and this says why.
    Unavailable(TelemetryGap),
}

impl TelemetryStrategy {
    pub fn times_requests(self) -> bool {
        matches!(
            self,
            Self::StrataMetrics
                | Self::BasaltMetrics
                | Self::NinferRequestLog
                | Self::LlamaCppMetrics
        )
    }

    /// Whether the reading is a file the process leaves behind, so that a last read after the
    /// process has exited still sees its final records. An endpoint dies with the process.
    pub fn readable_after_exit(self) -> bool {
        matches!(self, Self::NinferRequestLog)
    }

    /// What the kind declares, as one value: a source or a reason, never neither.
    pub(crate) const fn declaration(self) -> TelemetryDeclaration {
        match self {
            Self::LlamaCppMetrics => TelemetryDeclaration::Source(LLAMA_METRICS_SOURCE),
            Self::NinferRequestLog => TelemetryDeclaration::Source(NINFER_REQUEST_LOG_SOURCE),
            Self::FreeTokenStats => TelemetryDeclaration::Source(FREETOKEN_STATS_SOURCE),
            Self::StrataMetrics => TelemetryDeclaration::Source(STRATA_METRICS_SOURCE),
            Self::BasaltMetrics => TelemetryDeclaration::Source(BASALT_METRICS_SOURCE),
            Self::Unavailable(gap) => TelemetryDeclaration::Gap(gap),
        }
    }

    /// The word of the source the figures come from (the `source` of the telemetry document);
    /// `None` for a kind that declares a gap.
    pub const fn source(self) -> Option<&'static str> {
        match self.declaration() {
            TelemetryDeclaration::Source(source) => Some(source),
            TelemetryDeclaration::Gap(_) => None,
        }
    }

    /// Why the engine gives no figures; `None` for a kind that names a source.
    pub const fn gap(self) -> Option<TelemetryGap> {
        match self.declaration() {
            TelemetryDeclaration::Source(_) => None,
            TelemetryDeclaration::Gap(gap) => Some(gap),
        }
    }
}

/// A kind's declaration, matched exhaustively by whoever shows it: the engine's source, or why
/// there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TelemetryDeclaration {
    Source(&'static str),
    Gap(TelemetryGap),
}
