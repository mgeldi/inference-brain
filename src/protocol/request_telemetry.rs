//! The `request_telemetry` key of `GET /status`: where the loaded model's request figures come
//! from, why the engine gives none when it does not, and what the public inference port counted
//! of the requests it proxied to that model either way (T-094).
//!
//! The daemon builds a [`RequestTelemetryDto`] from the backend kind's declaration
//! (`backend_kind::telemetry`) and the gateway's counters (`inference_gateway::counters`); the
//! TUI and the later GUI read the same type. A model that is not loaded has the idle document:
//! `model`, `source` and `gap` are `null`, and the counts are zeros. Every key is additive and a
//! reader treats a missing one as its default, so an older daemon's status builds the same type.
use super::de::null_default;
use crate::backend_kind::telemetry::{TelemetryDeclaration, TelemetryGap, TelemetryStrategy};
use serde::{Deserialize, Serialize};

/// Why the engine's request figures are not read: the stable word and the sentence for a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TelemetryGapDto {
    /// A `snake_case` word (`not_read`); a word is added, never renamed.
    pub code: String,
    /// The reason as one sentence.
    pub reason: String,
}

/// What the public inference port counted of the requests it proxied to one model, since the
/// daemon started. `started` counts the requests the gate **admitted** for the model — a request
/// the port refused before admitting it is not counted, and one it refused after admission is
/// `failed` — and each admitted request ends in exactly one of `finished` (the backend's answer
/// reached its end, whatever its status: a backend 4xx is a finished answer) and `failed` (it
/// never did, or the status was 500 or above); `in_flight` is the difference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GatewayRequestsDto {
    pub started: u64,
    pub finished: u64,
    pub failed: u64,
    pub in_flight: u64,
    /// How many finished answers carried an OpenAI `usage` object the gateway could read.
    pub usage_answers: u64,
    /// The sum of `usage.prompt_tokens` of those answers.
    pub prompt_tokens: u64,
    /// The sum of `usage.completion_tokens` of those answers.
    pub completion_tokens: u64,
    /// Requests started in the last minute, ten minutes and hour (the windows of the TUI's
    /// SPEED chart). The gateway keeps a bucket per minute — the current one and the 60 before
    /// it — on a monotonic clock of its own, so these counts never cap and a step of the system
    /// clock moves none of them. A window of N minutes is the current minute and the N whole
    /// minutes before it: it never misses a start younger than N minutes and reaches back N to
    /// N+1 minutes (`inference_gateway::counters`).
    pub started_1m: u64,
    pub started_10m: u64,
    pub started_1h: u64,
}

impl From<TelemetryGap> for TelemetryGapDto {
    fn from(gap: TelemetryGap) -> Self {
        Self {
            code: gap.code().to_owned(),
            reason: gap.sentence().to_owned(),
        }
    }
}

impl GatewayRequestsDto {
    /// Whether the port has anything to report for the model: a request started in the last hour,
    /// or one still in flight. The TUI never says "no requests" while this holds.
    pub(crate) fn is_active(&self) -> bool {
        self.in_flight > 0 || self.started_1h > 0
    }
}

/// The `request_telemetry` document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RequestTelemetryDto {
    /// The catalog key the figures are about; `null` while no model is loaded.
    pub model: Option<String>,
    /// The word of the source the engine's figures come from (`llama-cpp-metrics`, ...); `null`
    /// when the engine gives none (then `gap` says why) or no model is loaded.
    pub source: Option<String>,
    /// Why the engine gives no figures; `null` when `source` names one or no model is loaded.
    pub gap: Option<TelemetryGapDto>,
    /// The public port's own counts: all the figures there are for an engine with a `gap`.
    #[serde(deserialize_with = "null_default")]
    pub gateway: GatewayRequestsDto,
}

impl RequestTelemetryDto {
    /// The document of the loaded model `model`, whose backend kind declares `strategy`, beside
    /// the counts the port made of its requests.
    pub(crate) fn of(
        model: String,
        strategy: TelemetryStrategy,
        gateway: GatewayRequestsDto,
    ) -> Self {
        let (source, gap) = match strategy.declaration() {
            TelemetryDeclaration::Source(source) => (Some(source.to_owned()), None),
            TelemetryDeclaration::Gap(gap) => (None, Some(TelemetryGapDto::from(gap))),
        };
        Self {
            model: Some(model),
            source,
            gap,
            gateway,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_idle_document_has_every_key_and_zero_counts() {
        let doc = crate::protocol::to_value(&RequestTelemetryDto::default());
        assert_eq!(
            doc,
            json!({
                "model": null,
                "source": null,
                "gap": null,
                "gateway": {
                    "started": 0, "finished": 0, "failed": 0, "in_flight": 0,
                    "usage_answers": 0, "prompt_tokens": 0, "completion_tokens": 0,
                    "started_1m": 0, "started_10m": 0, "started_1h": 0
                }
            })
        );
    }

    #[test]
    fn a_kind_with_a_source_names_it_and_a_kind_with_a_gap_names_the_reason() {
        let counts = GatewayRequestsDto {
            started: 2,
            ..GatewayRequestsDto::default()
        };
        let engine =
            RequestTelemetryDto::of("m".into(), TelemetryStrategy::LlamaCppMetrics, counts);
        assert_eq!(engine.source.as_deref(), Some("llama-cpp-metrics"));
        assert_eq!(engine.gap, None);
        assert_eq!(engine.gateway.started, 2);

        let blind = RequestTelemetryDto::of(
            "m".into(),
            TelemetryStrategy::Unavailable(TelemetryGap::NotRead),
            counts,
        );
        assert_eq!(blind.source, None);
        let gap = blind.gap.expect("a declared reason");
        assert_eq!(gap.code, "not_read");
        assert_eq!(gap.reason, TelemetryGap::NotRead.sentence());
    }

    #[test]
    fn an_older_status_without_the_key_reads_as_the_idle_document() {
        let read: RequestTelemetryDto = serde_json::from_value(json!({})).unwrap();
        assert_eq!(read, RequestTelemetryDto::default());
        let read: RequestTelemetryDto =
            serde_json::from_value(json!({"model": "m", "gateway": null})).unwrap();
        assert_eq!(read.model.as_deref(), Some("m"));
        assert_eq!(read.gateway, GatewayRequestsDto::default());
    }

    #[test]
    fn a_port_with_a_start_in_the_hour_or_a_request_in_flight_is_active() {
        assert!(!GatewayRequestsDto::default().is_active());
        let started = GatewayRequestsDto {
            started_1h: 1,
            ..GatewayRequestsDto::default()
        };
        let running = GatewayRequestsDto {
            in_flight: 1,
            ..GatewayRequestsDto::default()
        };
        assert!(started.is_active() && running.is_active());
    }
}
