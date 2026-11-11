//! The estimate and the order a probe tries contexts in: the arithmetic of `estimate_context`,
//! the model-file path of `estimate_for_probe_model`, and the candidates of the two profiles.
use super::error::ProbeError;
use super::estimate::{
    ContextEstimateInput, EstimateConfidence, deep_next_context, deep_search_bounds,
    estimate_context, estimate_for_probe_model, quick_candidates,
};
use super::gguf_tests::synthetic_gguf;
use super::probe_target_model;
use super::runner::ProbeCaseResult;
use super::status::CaseStatus;
use super::tests::{fake_config, fake_config_with_context};
use crate::backend_kind::BackendKind;
use crate::protocol::requests::{ProbeProfile, ProbeRequest};
use crate::testkit::TempDir;
use std::fs;
use std::path::PathBuf;

#[test]
fn estimate_from_live_model_vram_uses_measured_confidence_and_caps_at_metadata() {
    let estimate = estimate_context(&ContextEstimateInput {
        configured_context: 200_000,
        metadata_context: Some(262_144),
        total_vram_mib: Some(32_607),
        used_vram_mib: Some(28_000),
        model_vram_mib: Some(26_000),
        approval_vram_mib: Some(1_000),
        model_file_mib: Some(21_000),
        running_context: Some(200_000),
        kv_mib_per_token: Some(0.02),
        safety_margin_mib: 2_048,
        step_tokens: 8_192,
    });

    assert_eq!(estimate.confidence, EstimateConfidence::Measured);
    assert_eq!(estimate.estimated_context, 262_144);
    assert_eq!(estimate.safety_margin_mib, 2_048);
}

#[test]
fn estimate_from_file_size_uses_metadata_confidence_and_rounds_down() {
    let estimate = estimate_context(&ContextEstimateInput {
        configured_context: 153_600,
        metadata_context: Some(262_144),
        total_vram_mib: Some(32_607),
        used_vram_mib: Some(2_000),
        model_vram_mib: None,
        approval_vram_mib: None,
        model_file_mib: Some(18_000),
        running_context: None,
        kv_mib_per_token: Some(0.03),
        safety_margin_mib: 2_048,
        step_tokens: 8_192,
    });

    assert_eq!(estimate.confidence, EstimateConfidence::Metadata);
    assert_eq!(estimate.estimated_context, 253_952);
}

#[test]
fn estimate_for_probe_model_uses_live_vram_and_slots_for_safe_upper_bound() {
    let temp = TempDir::new("context-probe");
    let fake_log = temp.join("fake.log");
    let config = fake_config_with_context(&temp, &fake_log, 200_000);
    fs::write(
        temp.join("models/test.gguf"),
        synthetic_gguf(&[("qwen35.context_length", 262_144)]),
    )
    .unwrap();
    let gpu_json = r#"{"available":true,"memory_total_mib":32607,"memory_used_mib":28000,"model_memory_mib":26000,"approval_memory_mib":1000}"#;
    let slots_json = r#"[{"n_ctx":200000}]"#;
    let request = ProbeRequest {
        model: "test-model".to_string(),
        preset: "balanced".to_string(),
        profile: Some(ProbeProfile::Deep),
    };

    let stored =
        estimate_for_probe_model(&config, Some("test-model"), gpu_json, slots_json, &request)
            .unwrap();

    assert_eq!(stored.estimate.confidence, EstimateConfidence::Measured);
    assert_eq!(stored.estimate.estimated_context, 262_144);
}

#[test]
fn a_downloaded_gguf_keeps_its_repository_reference_and_can_be_probed() {
    let temp = TempDir::new("context-probe-downloaded-gguf");
    let mut config = fake_config(&temp, &temp.join("fake.log"));
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "test-model")
        .unwrap();
    model.model_ref = Some("example-org/Model-GGUF".into());
    assert_eq!(
        probe_target_model(&config, "test-model").unwrap().file,
        "test.gguf"
    );
}

#[test]
fn estimate_for_probe_model_ignores_current_primary_vram_for_other_target() {
    let temp = TempDir::new("context-probe");
    let fake_log = temp.join("fake.log");
    let config = fake_config_with_context(&temp, &fake_log, 49_152);
    fs::write(
        temp.join("models/test.gguf"),
        synthetic_gguf(&[("qwen35.context_length", 262_144)]),
    )
    .unwrap();
    let gpu_json = r#"{"available":true,"memory_total_mib":32149,"memory_used_mib":29946,"model_memory_mib":27430,"approval_memory_mib":884}"#;
    let slots_json = r#"[{"n_ctx":200000}]"#;
    let request = ProbeRequest {
        model: "test-model".to_string(),
        preset: "balanced".to_string(),
        profile: Some(ProbeProfile::Quick),
    };

    let stored = estimate_for_probe_model(
        &config,
        Some("other-running-model"),
        gpu_json,
        slots_json,
        &request,
    )
    .unwrap();

    assert_ne!(stored.estimate.estimated_context, 0);
    assert!(stored.estimate.estimated_context >= 49_152);
}

#[test]
fn ninfer_context_probe_is_rejected_by_capability() {
    let temp = TempDir::new("context-probe");
    let fake_log = temp.join("fake.log");
    let mut config = fake_config(&temp, &fake_log);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "test-model")
        .unwrap();
    model.backend_kind = BackendKind::NInfer;
    model.backend = "NInfer".to_string();
    let request = ProbeRequest {
        model: "test-model".to_string(),
        preset: "balanced".to_string(),
        profile: Some(ProbeProfile::Quick),
    };

    let error = estimate_for_probe_model(&config, None, "{}", "[]", &request).unwrap_err();

    assert!(
        matches!(
            &error,
            ProbeError::BackendUnsupported {
                backend: "ninfer",
                ..
            }
        ),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("backend `ninfer` does not provide GGUF context probing"),
        "{error}"
    );
}

#[test]
fn quick_candidates_include_configured_estimate_safety_and_upper_without_duplicates() {
    assert_eq!(
        quick_candidates(200_000, 253_952, Some(262_144)),
        vec![200_000, 245_760, 253_952, 262_144]
    );
}

#[test]
fn quick_candidates_do_not_probe_below_configured_when_estimate_is_lower() {
    assert_eq!(quick_candidates(49_152, 0, Some(262_144)), vec![49_152]);
}

#[test]
fn deep_search_bounds_start_at_configured_and_cap_at_metadata() {
    assert_eq!(
        deep_search_bounds(153_600, 300_000, Some(262_144)),
        (153_600, 262_144)
    );
}

#[test]
fn deep_search_bounds_use_estimate_as_target_and_metadata_only_as_cap() {
    assert_eq!(
        deep_search_bounds(65_536, 49_152, Some(262_144)),
        (65_536, 65_536)
    );
}

#[test]
fn deep_search_bounds_use_stored_estimate_as_upper_bound_not_metadata_ceiling() {
    assert_eq!(
        deep_search_bounds(32_768, 49_152, Some(262_144)),
        (32_768, 49_152)
    );
}

#[test]
fn deep_next_context_probes_configured_then_safe_upper_bound() {
    let mut rows = Vec::new();
    assert_eq!(
        deep_next_context(&rows, 200_000, 253_952, 262_144, 8_192),
        Some(200_000)
    );

    rows.push(probe_case_for_test(200_000, CaseStatus::Ok));
    assert_eq!(
        deep_next_context(&rows, 200_000, 253_952, 262_144, 8_192),
        Some(253_952)
    );

    rows.push(probe_case_for_test(253_952, CaseStatus::Ok));
    assert_eq!(
        deep_next_context(&rows, 200_000, 253_952, 262_144, 8_192),
        None
    );
}

#[test]
fn deep_next_context_binary_searches_after_safe_upper_bound_fails() {
    let rows = vec![
        probe_case_for_test(200_000, CaseStatus::Ok),
        probe_case_for_test(253_952, CaseStatus::LoadFailed),
    ];

    assert_eq!(
        deep_next_context(&rows, 200_000, 253_952, 262_144, 8_192),
        Some(221_184)
    );
}

#[test]
fn deep_next_context_caps_safe_upper_bound_at_model_metadata_max() {
    let rows = vec![probe_case_for_test(200_000, CaseStatus::Ok)];

    assert_eq!(
        deep_next_context(&rows, 200_000, 300_000, 262_144, 8_192),
        Some(262_144)
    );
}

fn probe_case_for_test(context: u64, status: CaseStatus) -> ProbeCaseResult {
    ProbeCaseResult {
        requested_context: context,
        reported_context: Some(context),
        status,
        ready_model_mib: None,
        after_model_mib: None,
        decode_tps: None,
        draft_acceptance: None,
        log_path: PathBuf::from(format!("ctx-{context}.log")),
    }
}
