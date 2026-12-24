//! The gateway's two reads of the published side: the `request_telemetry` key of
//! the status, and the `role_usage` document of `GET /gateway/usage`. Both are
//! the port's own counts, read from its leaf; neither is kept here.
//!
//! The original subject: what the running model's backend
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

    /// Whether the public port has a request open for the loaded model. The collector asks it to
    /// see the start of a request before the backend was asked again.
    pub(crate) fn has_open_request(&self) -> bool {
        let Some(model) = self.primary.model.as_deref() else {
            return false;
        };
        self.sleep
            .gateway()
            .is_some_and(|gateway| gateway.request_counts(model).in_flight > 0)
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
