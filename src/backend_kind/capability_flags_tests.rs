//! The capability flags that replaced `if backend == BackendKind::..` at the call sites: which
//! backends read their telemetry after exit, keep their weights in VRAM and take `-ngl`.
use super::BackendKind;
use super::capabilities::{TelemetryGap, TelemetryStrategy};

fn kinds_with(flag: impl Fn(BackendKind) -> bool) -> Vec<&'static str> {
    BackendKind::ALL
        .into_iter()
        .filter(|kind| flag(*kind))
        .map(BackendKind::as_str)
        .collect()
}

#[test]
fn only_a_request_log_is_still_there_after_the_process_exits() {
    assert!(TelemetryStrategy::NinferRequestLog.readable_after_exit());
    for strategy in [
        TelemetryStrategy::LlamaCppMetrics,
        TelemetryStrategy::FreeTokenStats,
        TelemetryStrategy::StrataMetrics,
        TelemetryStrategy::BasaltMetrics,
        TelemetryStrategy::Unavailable(TelemetryGap::NotRead),
    ] {
        assert!(!strategy.readable_after_exit(), "{strategy:?}");
    }
    assert_eq!(
        kinds_with(|kind| kind.capabilities().telemetry.readable_after_exit()),
        ["ninfer"]
    );
}

#[test]
fn the_weights_file_estimates_vram_only_where_the_weights_sit_in_vram() {
    assert_eq!(
        kinds_with(|kind| kind.capabilities().weights_in_vram),
        ["llama-cpp", "ninfer"]
    );
}

#[test]
fn only_llama_cpp_offloads_layers_it_cannot_fit() {
    assert_eq!(
        kinds_with(|kind| kind.capabilities().gpu_layer_offload),
        ["llama-cpp"]
    );
}
