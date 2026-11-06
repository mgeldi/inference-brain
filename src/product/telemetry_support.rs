//! What a backend kind declares about its request telemetry, stated for every kind in the product
//! snapshot (T-094, `BackendSupport::request_telemetry`).
//!
//! `GET /status` names the declaration of the model that runs (`request_telemetry.source` or
//! `.gap`), and `ib doctor` prints it per catalog row. Both read `backend_kind::telemetry`; this is
//! the same declaration, in the same shape, for the kinds that do not run, so a window can say of an
//! installed engine why it reports no speed without waiting for a model of it to load. A kind names
//! a source or a reason, never both and never neither: `From<TelemetryStrategy>` is the one
//! conversion, and `telemetry_support_tests` pins it to the status document and the doctor line.

use crate::backend_kind::telemetry::{TelemetryDeclaration, TelemetryStrategy};
use serde::{Deserialize, Serialize};

/// Why an engine's request figures are not read: the stable word and the sentence for a person
/// (`request_telemetry.gap` of `GET /status`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestTelemetryGap {
    /// A `snake_case` word (`not_read`); a word is added, never renamed.
    pub code: String,
    /// The reason as one sentence, in English.
    pub reason: String,
}

/// A backend kind's declaration: where its request figures come from, or why it gives none. Exactly
/// one of the two is set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestTelemetrySupport {
    /// The word of the source the engine's figures come from (`llama-cpp-metrics`, ...).
    pub source: Option<String>,
    /// Why the engine gives none; the public port's own request counts stand in.
    pub gap: Option<RequestTelemetryGap>,
}

impl From<TelemetryStrategy> for RequestTelemetrySupport {
    fn from(strategy: TelemetryStrategy) -> Self {
        match strategy.declaration() {
            TelemetryDeclaration::Source(source) => Self {
                source: Some(source.to_owned()),
                gap: None,
            },
            TelemetryDeclaration::Gap(gap) => Self {
                source: None,
                gap: Some(RequestTelemetryGap {
                    code: gap.code().to_owned(),
                    reason: gap.sentence().to_owned(),
                }),
            },
        }
    }
}
