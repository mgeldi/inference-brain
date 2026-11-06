//! The `request_telemetry=` line of `ib doctor` reads the declaration the status document and the
//! product snapshot read: for every backend kind, the words of the line are the `source` or the
//! `gap` (`code` and `reason`) of `RequestTelemetryDto` and of `RequestTelemetrySupport`.
use super::telemetry::fields;
use crate::backend_kind::BackendKind;
use crate::product::RequestTelemetrySupport;
use crate::protocol::request_telemetry::{GatewayRequestsDto, RequestTelemetryDto};

/// The value of `key=` in a line of space-separated `key=value` fields, a value in double quotes
/// read to its closing quote.
fn field(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("{key}="))? + key.len() + 1;
    let rest = &line[start..];
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().map(str::to_owned),
        None => rest.split(' ').next().map(str::to_owned),
    }
}

#[test]
fn the_doctor_line_says_what_the_status_document_and_the_snapshot_say() {
    for kind in BackendKind::ALL {
        let strategy = kind.capabilities().telemetry;
        let line = fields(strategy);
        let status =
            RequestTelemetryDto::of("model".to_owned(), strategy, GatewayRequestsDto::default());
        let declared = RequestTelemetrySupport::from(strategy);
        assert_eq!(status.source, declared.source, "{kind:?}");
        match status.gap {
            None => {
                assert_eq!(field(&line, "request_telemetry").as_deref(), Some("engine"));
                assert_eq!(
                    field(&line, "request_telemetry_source"),
                    status.source,
                    "{kind:?}: {line}"
                );
                assert_eq!(field(&line, "request_telemetry_reason"), None, "{line}");
            }
            Some(gap) => {
                assert_eq!(
                    field(&line, "request_telemetry").as_deref(),
                    Some("gateway_only")
                );
                assert_eq!(
                    field(&line, "request_telemetry_reason"),
                    Some(gap.code.clone()),
                    "{kind:?}: {line}"
                );
                assert_eq!(
                    field(&line, "request_telemetry_detail"),
                    Some(gap.reason.clone()),
                    "{kind:?}: {line}"
                );
                assert_eq!(
                    declared.gap.map(|stated| (stated.code, stated.reason)),
                    Some((gap.code, gap.reason)),
                    "{kind:?}"
                );
                assert_eq!(field(&line, "request_telemetry_source"), None, "{line}");
            }
        }
    }
}
