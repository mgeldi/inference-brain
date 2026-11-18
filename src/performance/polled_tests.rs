//! Which strategies have an endpoint to poll, and what a session does with one that has none.
use super::*;
use crate::backend_kind::capabilities::TelemetryGap;

fn identity() -> PerformanceSessionIdentity {
    PerformanceSessionIdentity {
        model: "model".into(),
        pid: Pid::from(42),
        port: Port::from(8081),
        lifecycle_generation: Generation::from(1),
        started_at: Instant::now(),
    }
}

#[test]
fn only_a_strategy_with_an_endpoint_makes_a_polled_session() {
    for strategy in [
        TelemetryStrategy::LlamaCppMetrics,
        TelemetryStrategy::FreeTokenStats,
        TelemetryStrategy::StrataMetrics,
        TelemetryStrategy::BasaltMetrics,
    ] {
        let session = PreparedPerformanceSession::polled(strategy)
            .unwrap_or_else(|| panic!("{strategy:?} has an endpoint"))
            .bind(identity());
        assert_eq!(session.source(), source_name(strategy));
    }
    for strategy in [
        TelemetryStrategy::NinferRequestLog,
        TelemetryStrategy::Unavailable(TelemetryGap::NotRead),
    ] {
        assert!(
            PreparedPerformanceSession::polled(strategy).is_none(),
            "{strategy:?}"
        );
    }
}

#[test]
fn a_source_that_holds_a_strategy_without_an_endpoint_is_refused_not_read_as_llama_cpp() {
    for strategy in [
        TelemetryStrategy::NinferRequestLog,
        TelemetryStrategy::Unavailable(TelemetryGap::NotRead),
    ] {
        let request = PerformanceObservationRequest {
            identity: identity(),
            ticket: 1,
            source: PerformanceSessionSource::Polled(strategy),
        };
        let observation = request.observe(|_, _| panic!("no endpoint is asked for"));

        let error = observation.result.unwrap_err();
        assert_eq!(
            error.code(),
            "telemetry_unsupported_backend",
            "{strategy:?}"
        );
    }
}

#[test]
fn a_number_is_read_the_same_from_an_endpoint_and_from_a_log_record() {
    let record = serde_json::json!({"seconds": 1.5, "negative": -1.0, "text": "2"});
    let object = record.as_object().unwrap();

    assert_eq!(reading_number(Some(&record), "seconds"), Some(1.5));
    assert_eq!(nonnegative_number(object, "seconds"), Some(1.5));
    for key in ["negative", "text", "missing"] {
        assert_eq!(reading_number(Some(&record), key), None, "{key}");
        assert_eq!(nonnegative_number(object, key), None, "{key}");
    }
    assert_eq!(reading_number(None, "seconds"), None);
}
