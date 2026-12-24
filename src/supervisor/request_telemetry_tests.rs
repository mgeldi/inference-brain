//! The `request_telemetry` of the supervisor's status: the declaration of the backend
//! kind of the model that is loaded, and the idle document when none is.
use super::Supervisor;
use crate::backend_kind::BackendKind;
use crate::protocol::request_telemetry::RequestTelemetryDto;

fn supervisor() -> Supervisor {
    let config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    Supervisor::new(config, None)
}

#[test]
fn a_daemon_with_no_model_publishes_the_idle_document() {
    let supervisor = supervisor();
    assert_eq!(
        supervisor.request_telemetry_dto(),
        RequestTelemetryDto::default()
    );
    assert_eq!(
        supervisor.status_dto().request_telemetry,
        RequestTelemetryDto::default()
    );
}

/// Whatever kind runs, the status names the model and either a source or the reason there is
/// none: no kind publishes a model with neither, which is the silent gap this key closes.
#[test]
fn every_kind_that_runs_publishes_a_source_or_a_reason() {
    for kind in BackendKind::ALL {
        let mut supervisor = supervisor();
        supervisor.primary.model = Some("running-model".into());
        supervisor.primary.backend = Some(kind);

        let published = supervisor.status_dto().request_telemetry;

        assert_eq!(published.model.as_deref(), Some("running-model"));
        let name = kind.as_str();
        match kind.capabilities().telemetry.gap() {
            Some(gap) => {
                assert_eq!(published.source, None, "{name}");
                let published_gap = published.gap.unwrap_or_else(|| panic!("{name}: no gap"));
                assert_eq!(published_gap.code, gap.code(), "{name}");
                assert_eq!(published_gap.reason, gap.sentence(), "{name}");
            }
            None => {
                assert_eq!(published.gap, None, "{name}");
                assert_eq!(
                    published.source.as_deref(),
                    kind.capabilities().telemetry.source(),
                    "{name}"
                );
            }
        }
        assert_eq!(
            published.gateway,
            crate::protocol::request_telemetry::GatewayRequestsDto::default(),
            "{name}: a daemon without a gateway counts nothing"
        );
        assert!(!supervisor.has_open_request(), "{name}: and has none open");
    }
}
