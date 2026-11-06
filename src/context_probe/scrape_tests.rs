//! The readers of a llama.cpp backend's log: the context it reports, its decode speed, and the
//! status a case takes when the reported context differs from the requested one.
use super::scrape::{extract_decode_tps, extract_reported_context, status_after_reported_context};
use super::status::CaseStatus;
use crate::testkit::TempDir;
use std::fs;

#[test]
fn reported_context_prefers_runtime_slot_context_over_command_fallback() {
    let temp = TempDir::new("context-probe");
    let log = temp.join("probe.log");
    fs::write(
        &log,
        "cmd: llama-server -c 65536 --port 18080 -c 262144\n\
         slot   load_model: id  0 | task -1 | new slot, n_ctx = 262144\n",
    )
    .unwrap();

    assert_eq!(extract_reported_context(&log), Some(262_144));
}

#[test]
fn decode_tps_extracts_tokens_per_second_not_eval_millis() {
    let temp = TempDir::new("context-probe");
    let log = temp.join("probe.log");
    fs::write(
        &log,
        "eval time =     552.98 ms /     8 tokens (   69.12 ms per token,    14.47 tokens per second)\n",
    )
    .unwrap();

    assert_eq!(extract_decode_tps(&log), Some(14.47));
}

#[test]
fn ok_probe_with_mismatched_reported_context_is_invalid() {
    assert_eq!(
        status_after_reported_context(CaseStatus::Ok, 262_144, Some(65_536)),
        CaseStatus::InvalidContext
    );
    assert_eq!(
        status_after_reported_context(CaseStatus::Ok, 262_144, Some(262_144)),
        CaseStatus::Ok
    );
}
