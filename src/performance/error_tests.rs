//! Every message a backend's telemetry reports, with the code it reports it under, and the shape
//! the telemetry document gives it.
use super::error::PerformanceError;
use serde_json::json;
use std::path::Path;

#[test]
fn every_variant_keeps_its_code_and_its_text() {
    let cases: Vec<(PerformanceError, &str, &str)> = vec![
        (
            PerformanceError::SetupFailed("request log could not be prepared".into()),
            "telemetry_setup_failed",
            "request log could not be prepared",
        ),
        (
            PerformanceError::UnsupportedBackend { backend: "vllm" },
            "telemetry_unsupported_backend",
            "backend `vllm` has no qualified telemetry strategy",
        ),
        (
            PerformanceError::LogDirUnavailable,
            "telemetry_log_dir_unavailable",
            "NInfer telemetry requires a resolved Inference Brain log directory",
        ),
        (
            PerformanceError::NotObserved,
            "telemetry_not_observed",
            "model telemetry has not been observed yet",
        ),
        (
            PerformanceError::NotRunning,
            "model_not_running",
            "model is not running",
        ),
        (
            PerformanceError::FetchFailed {
                path: "/metrics".into(),
                error: "connection reset".into(),
            },
            "backend_telemetry_fetch_failed",
            "failed to fetch backend telemetry from /metrics: connection reset",
        ),
        (
            PerformanceError::FinalSampleFailed("connection refused".into()),
            "history_final_sample_failed",
            "connection refused",
        ),
        (
            PerformanceError::invalid_llama_metric("llamacpp:requests", "value is not numeric"),
            "invalid_llama_metric",
            "invalid llama.cpp metric llamacpp:requests: value is not numeric",
        ),
        (
            PerformanceError::missing_llama_metrics(),
            "missing_llama_metrics",
            "llama.cpp metrics response contains no supported samples",
        ),
        (
            PerformanceError::FreetokenUnparsable("expected value".into()),
            "freetoken_stats_unparsable",
            "/v1/stats did not return JSON: expected value",
        ),
        (
            PerformanceError::FreetokenUnrecognised,
            "freetoken_stats_unrecognised",
            "/v1/stats carried neither a throughput nor a requests object",
        ),
        (
            PerformanceError::StrataUnparsable("expected value".into()),
            "strata_metrics_unparsable",
            "/metrics did not return JSON: expected value",
        ),
        (
            PerformanceError::StrataUnrecognised,
            "strata_metrics_unrecognised",
            "/metrics carried neither a live nor a totals object",
        ),
        (
            PerformanceError::BasaltUnparsable("expected value".into()),
            "basalt_metrics_unparsable",
            "/metrics did not return JSON: expected value",
        ),
        (
            PerformanceError::BasaltUnrecognised,
            "basalt_metrics_unrecognised",
            "/metrics carried neither a live nor a totals object",
        ),
        (
            PerformanceError::invalid_ninfer_record("field is not numeric"),
            "invalid_ninfer_record",
            "invalid NInfer request-log record: field is not numeric",
        ),
        (
            PerformanceError::ninfer_log_io(
                Path::new("/l/request.jsonl"),
                &std::io::Error::other("denied"),
            ),
            "ninfer_log_io",
            "failed to read NInfer request log /l/request.jsonl: denied",
        ),
        (
            PerformanceError::waiting_for_ninfer_server_start(),
            "waiting_for_ninfer_server_start",
            "NInfer request log has no server_start record yet",
        ),
        (
            PerformanceError::ninfer_revision_exhausted(),
            "ninfer_collector_revision_exhausted",
            "NInfer request-log collector revision is exhausted",
        ),
    ];
    for (error, code, text) in cases {
        assert_eq!(error.code(), code, "{text}");
        assert_eq!(error.to_string(), text, "{code}");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"code": code, "message": text}),
            "the telemetry document is the code and the message and nothing else"
        );
        assert_eq!(error.clone(), error);
    }
}

#[test]
fn the_same_code_under_another_message_is_another_error() {
    let fetch = |error: &str| PerformanceError::FetchFailed {
        path: "/metrics".into(),
        error: error.into(),
    };

    assert_eq!(fetch("reset"), fetch("reset"));
    assert_ne!(fetch("reset"), fetch("refused"));
    assert_ne!(
        PerformanceError::StrataUnrecognised,
        PerformanceError::FreetokenUnrecognised
    );
}
