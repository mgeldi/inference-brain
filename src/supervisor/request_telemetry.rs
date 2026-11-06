//! The gateway's two reads of the published side (T-094, T-09L): the `request_telemetry` key of
//! the status (T-094), and the `role_usage` document of `GET /gateway/usage` (T-09L). Both are
//! the port's own counts, read from its leaf; neither is kept here.
//!
//! The original subject (T-094): what the running model's backend
//! kind declares about its request telemetry, beside what the public inference port counted of the
//! requests it proxied to that model. The kind's declaration is `backend_kind::telemetry`, the
//! counts are the gateway's (`inference_gateway::counters`); the wire type is
//! `protocol::request_telemetry`.
//!
//! The counts are read under the lifecycle lock, from the gateway's `counters` leaf, for one
//! statement (the order of `inference_gateway`'s header). The windows are read of the counters'
//! own monotonic clock, which they carry with them: the status's wall clock is no part of them.

use super::Supervisor;
use crate::protocol::request_telemetry::RequestTelemetryDto;
use crate::protocol::role_usage::RoleUsageDto;

impl Supervisor {
    /// The document for the model `status.model` names; the idle document while none is loaded.
    /// A daemon without a gateway has the declaration and zero counts.
    pub(super) fn request_telemetry_dto(&self) -> RequestTelemetryDto {
        let (Some(model), Some(kind)) = (self.primary.model.clone(), self.primary.backend) else {
            return RequestTelemetryDto::default();
        };
        let counts = self
            .sleep
            .gateway()
            .map(|gateway| gateway.request_counts(&model))
            .unwrap_or_default();
        RequestTelemetryDto::of(model, kind.capabilities().telemetry, counts)
    }

    /// What the public port counted of the current local day, per name it routed and of its
    /// routed switches: the body of `GET /gateway/usage`. Read from the gateway's own leaf, for
    /// one statement, under the lifecycle lock (the order `inference_gateway`'s header states).
    /// A daemon with no gateway — no public port at all — answers the empty document: no name
    /// counted, no switch landed, nothing refused.
    pub(crate) fn role_usage_dto(&self) -> RoleUsageDto {
        self.sleep
            .gateway()
            .map(crate::inference_gateway::GatewayPorts::role_usage)
            .unwrap_or_default()
    }
}
