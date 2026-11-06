//! The request-telemetry line of `ib doctor`'s inventory (T-094): per catalog row, whether the
//! model's request figures come from the engine (and from which source) or only from the
//! gateway's own counts (and why). Both answers are the backend kind's declaration
//! (`backend_kind::telemetry`), so the doctor, the published status and the TUI say the same.

use crate::backend_kind::telemetry::{TelemetryDeclaration, TelemetryStrategy};

/// The `key=value` fields of the line, after `  model <key> `:
/// `request_telemetry=engine request_telemetry_source=<source>`, or
/// `request_telemetry=gateway_only request_telemetry_reason=<code> request_telemetry_detail="<sentence>"`.
pub(super) fn fields(strategy: TelemetryStrategy) -> String {
    match strategy.declaration() {
        TelemetryDeclaration::Source(source) => {
            format!("request_telemetry=engine request_telemetry_source={source}")
        }
        TelemetryDeclaration::Gap(gap) => format!(
            "request_telemetry=gateway_only request_telemetry_reason={} request_telemetry_detail=\"{}\"",
            gap.code(),
            gap.sentence()
        ),
    }
}
