//! The context a model can be probed at: an estimate from the model file, the KV cache and the GPU
//! memory as it is now, and the order in which a probe tries contexts.
//!
//! `estimate_for_probe_model` is the entry point; it reads the model's GGUF metadata and builds a
//! `ContextEstimateInput` for `estimate_context`, which is pure arithmetic. `quick_candidates`
//! and `deep_next_context` pick the contexts of the two probe profiles from the estimate and the
//! cases already run. Nothing here starts a process or takes a lock.

use super::error::ProbeError;
use super::gguf::{kv_mib_per_token_from_metadata, read_gguf_metadata};
use super::runner::ProbeCaseResult;
use super::scrape::slot_context;
use super::{StoredEstimate, probe_target_model};
use crate::config::Config;
use crate::protocol::requests::ProbeRequest;
use crate::units::f64_to_u64_saturating;
use serde_json::Value;
use std::fs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EstimateConfidence {
    Measured,
    Metadata,
    Low,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ContextEstimateInput {
    pub configured_context: u64,
    pub metadata_context: Option<u64>,
    pub total_vram_mib: Option<u64>,
    pub used_vram_mib: Option<u64>,
    pub model_vram_mib: Option<u64>,
    pub approval_vram_mib: Option<u64>,
    pub model_file_mib: Option<u64>,
    pub running_context: Option<u64>,
    pub kv_mib_per_token: Option<f64>,
    pub safety_margin_mib: u64,
    pub step_tokens: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ContextEstimate {
    pub estimated_context: u64,
    pub confidence: EstimateConfidence,
    pub kv_mib_per_token: f64,
    pub safety_margin_mib: u64,
}

pub(super) fn estimate_context(input: &ContextEstimateInput) -> ContextEstimate {
    let kv_mib_per_token = input.kv_mib_per_token.unwrap_or(0.025).max(0.001);
    let step = input.step_tokens.max(1);
    let cap = input.metadata_context.unwrap_or(u64::MAX);
    let Some(total) = input.total_vram_mib else {
        return ContextEstimate {
            estimated_context: round_down(input.configured_context.min(cap), step),
            confidence: EstimateConfidence::Low,
            kv_mib_per_token,
            safety_margin_mib: input.safety_margin_mib,
        };
    };
    let used = input.used_vram_mib.unwrap_or(0);
    let approval = input.approval_vram_mib.unwrap_or(0);

    let (raw_context, confidence) = if let (Some(model_vram), Some(running_context)) =
        (input.model_vram_mib, input.running_context)
    {
        let running_kv_mib =
            f64_to_u64_saturating((running_context as f64 * kv_mib_per_token).round());
        let base_model_mib = model_vram.saturating_sub(running_kv_mib);
        let non_model_used = used.saturating_sub(model_vram).saturating_sub(approval);
        let context_budget_mib = total
            .saturating_sub(non_model_used)
            .saturating_sub(approval)
            .saturating_sub(input.safety_margin_mib)
            .saturating_sub(base_model_mib);
        (
            f64_to_u64_saturating((context_budget_mib as f64 / kv_mib_per_token).floor()),
            EstimateConfidence::Measured,
        )
    } else if let Some(model_file_mib) = input.model_file_mib {
        let base_model_mib =
            f64_to_u64_saturating(((model_file_mib as f64) * 1.10).round()) + 1_024;
        let context_budget_mib = total
            .saturating_sub(used)
            .saturating_sub(input.safety_margin_mib)
            .saturating_sub(base_model_mib);
        (
            f64_to_u64_saturating((context_budget_mib as f64 / kv_mib_per_token).floor()),
            EstimateConfidence::Metadata,
        )
    } else {
        (input.configured_context, EstimateConfidence::Low)
    };

    let estimated_context = round_down(raw_context.min(cap), step);
    ContextEstimate {
        estimated_context,
        confidence,
        kv_mib_per_token,
        safety_margin_mib: input.safety_margin_mib,
    }
}

pub(super) fn quick_candidates(
    configured: u64,
    estimated: u64,
    metadata_max: Option<u64>,
) -> Vec<u64> {
    let cap = metadata_max.unwrap_or(u64::MAX);
    let configured = configured.min(cap).max(1);
    if estimated < configured {
        return vec![configured];
    }
    let estimated = estimated.max(configured).min(cap);
    let mut candidates = vec![configured];
    let lower = estimated.saturating_sub(8_192).max(configured).min(cap);
    candidates.push(lower);
    candidates.push(estimated);
    if estimated < cap {
        candidates.push((estimated + 8_192).min(cap));
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates
}

#[cfg(all(test, unix))]
pub(super) fn deep_search_bounds(
    configured: u64,
    estimated: u64,
    metadata_max: Option<u64>,
) -> (u64, u64) {
    let high = metadata_max
        .unwrap_or(estimated.max(configured))
        .min(estimated.max(configured));
    (configured.min(high), high)
}

pub(super) fn deep_next_context(
    rows: &[ProbeCaseResult],
    configured_context: u64,
    estimated_context: u64,
    max_context: u64,
    step_tokens: u64,
) -> Option<u64> {
    let step = step_tokens.max(1);
    let max_context = max_context.max(1);
    let configured_probe = configured_context.min(max_context).max(1);
    let safe_upper = estimated_context
        .max(configured_probe)
        .min(max_context)
        .max(configured_probe);
    if rows.is_empty() {
        return Some(configured_probe);
    }

    let already_tested = |context| rows.iter().any(|row| row.requested_context == context);
    let highest_ok = rows
        .iter()
        .filter(|row| row.status.is_ok())
        .map(|row| row.requested_context)
        .max();
    if let Some(low) = highest_ok {
        let failed_high = rows
            .iter()
            .filter(|row| !row.status.is_ok() && row.requested_context > low)
            .map(|row| row.requested_context)
            .min();
        let high = match failed_high {
            Some(high) => high,
            None if low < safe_upper && !already_tested(safe_upper) => return Some(safe_upper),
            None => return None,
        };
        return midpoint_context(low, high, step, &already_tested);
    }

    let high = rows
        .iter()
        .filter(|row| !row.status.is_ok())
        .map(|row| row.requested_context)
        .min()
        .unwrap_or(configured_probe);
    midpoint_context(0, high, step, &already_tested)
}

fn midpoint_context(
    low: u64,
    high: u64,
    step: u64,
    already_tested: &impl Fn(u64) -> bool,
) -> Option<u64> {
    if high.saturating_sub(low) <= step {
        return None;
    }
    let midpoint = low + (high - low) / 2;
    let context = round_down(midpoint, step)
        .max(low.saturating_add(1))
        .min(high.saturating_sub(1));
    (!already_tested(context)).then_some(context)
}

fn round_down(value: u64, step: u64) -> u64 {
    if step <= 1 {
        return value;
    }
    (value / step) * step
}

pub(super) fn estimate_for_probe_model(
    config: &Config,
    current_model: Option<&str>,
    gpu_json: &str,
    slots_json: &str,
    request: &ProbeRequest,
) -> Result<StoredEstimate, ProbeError> {
    let model = probe_target_model(config, &request.model)?;
    let model_path = config.settings.model_dir.join(&model.file);
    // best effort: a model without readable metadata is probed without the estimate
    let metadata = read_gguf_metadata(&model_path).ok();
    let metadata_context = metadata
        .as_ref()
        .and_then(|metadata| metadata.row_ceiling(model))
        .or(Some(model.context as u64));
    let kv_mib_per_token = metadata
        .as_ref()
        .and_then(|metadata| kv_mib_per_token_from_metadata(metadata, &model.kv))
        .unwrap_or(0.025);
    let model_file_mib = fs::metadata(&model_path)
        .ok()
        .map(|metadata| metadata.len().div_ceil(1_048_576));
    let selected_is_running = current_model == Some(model.key.as_str());
    let running_context = selected_is_running
        .then(|| slot_context(slots_json))
        .flatten();
    let gpu = GpuSnapshot::from_json(gpu_json);
    let used_vram_mib = if selected_is_running {
        gpu.used_mib
    } else {
        Some(
            gpu.used_mib
                .unwrap_or(0)
                .saturating_sub(gpu.model_mib.unwrap_or(0)),
        )
    };
    let estimate = estimate_context(&ContextEstimateInput {
        configured_context: model.context as u64,
        metadata_context,
        total_vram_mib: gpu.total_mib,
        used_vram_mib,
        model_vram_mib: selected_is_running.then_some(gpu.model_mib).flatten(),
        approval_vram_mib: gpu.approval_mib,
        model_file_mib,
        running_context,
        kv_mib_per_token: Some(kv_mib_per_token),
        safety_margin_mib: 2_048,
        step_tokens: 8_192,
    });
    Ok(StoredEstimate {
        model: model.key.clone(),
        preset: request.preset.clone(),
        configured_context: model.context as u64,
        metadata_context,
        estimate,
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
struct GpuSnapshot {
    total_mib: Option<u64>,
    used_mib: Option<u64>,
    model_mib: Option<u64>,
    approval_mib: Option<u64>,
}

impl GpuSnapshot {
    fn from_json(json: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(json) else {
            return Self::default();
        };
        if !value
            .get("available")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Self::default();
        }
        Self {
            total_mib: value.get("memory_total_mib").and_then(Value::as_u64),
            used_mib: value.get("memory_used_mib").and_then(Value::as_u64),
            model_mib: value.get("model_memory_mib").and_then(Value::as_u64),
            approval_mib: value.get("approval_memory_mib").and_then(Value::as_u64),
        }
    }
}
