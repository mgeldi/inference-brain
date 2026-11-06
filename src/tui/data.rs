//! Readings of the daemon's documents for the terminal UI: functions from what the daemon served to
//! the typed values the cockpit shows.
//!
//! Slots: `slot_samples` reads llama.cpp's `/slots` array and `slot_overview_at` turns it into the
//! working slot's task, tokens, context use and rates. A rate is the growth of a counter between
//! two samples (`rate`), `None` when they cannot be compared; the prompt rate is measured from the
//! first sample of each task (`prompt_rate_anchors`), because llama.cpp advances its prompt counter
//! a batch at a time.
//!
//! Telemetry: `reconcile_performance_overview` refuses telemetry that belongs to another primary or
//! whose lifecycle generation moved backwards, and reports `telemetry_resync` instead. Models:
//! `model_rows` and `model_status` read the model list and the state of a row.
//!
//! A reading never invents a value: a field that is missing, negative or not a number is `None`, or
//! leaves the record it belongs to untrusted.

use super::{
    Availability, Deserialize, Fetch, InferencePhase, ModelPerformanceError,
    ModelPerformanceHistory, ModelPerformanceProfile, ModelRecovery, ModelRow, ModelRuntime,
    ModelSpeedHistory, ModelStatus, ModelsDto, PerformanceAveragesOverview,
    PerformanceCurrentOverview, PerformanceErrorCode, PerformanceErrorOverview,
    PerformanceOverview, PerformanceTotalsOverview, PrimaryIdentity, RecoveryCause, SlotOverview,
    SlotSample, StatusDto, TelemetryLifecycleIdentity,
};
use crate::performance::reading_number;
use crate::protocol::models::{ModelRowDto, RuntimeModeProfile};
use crate::protocol::status::ProcessState;
use crate::protocol::to_value;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use serde_json::Value;
use std::time::Instant;

/// Whether the slot is working on a task.
fn is_processing(slot: &Value) -> bool {
    slot.get("is_processing")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A counter of the slot's first `next_token` entry (`n_decoded`, `n_remain`).
fn next_token_counter(slot: &Value, counter: &str) -> Option<u64> {
    slot.get("next_token")
        .and_then(Value::as_array)
        .and_then(|tokens| tokens.first())
        .and_then(|token| token.get(counter))
        .and_then(Value::as_u64)
}

pub(super) fn slot_samples(slots: &str, sampled_at: Instant) -> Vec<SlotSample> {
    let Ok(value) = serde_json::from_str::<Value>(slots) else {
        return Vec::new();
    };
    let Some(slots) = value.as_array() else {
        return Vec::new();
    };
    slots
        .iter()
        .filter_map(|slot| {
            Some(SlotSample {
                id: slot.get("id").and_then(Value::as_u64)?,
                task: slot.get("id_task").and_then(Value::as_u64),
                is_processing: is_processing(slot),
                n_prompt_tokens_processed: slot
                    .get("n_prompt_tokens_processed")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                n_decoded: next_token_counter(slot, "n_decoded").unwrap_or(0),
                sampled_at,
            })
        })
        .collect()
}

#[cfg(test)]
pub(super) fn slot_overview(
    slots: &str,
    previous: Option<&[SlotSample]>,
    anchors: Option<&[SlotSample]>,
    model_ready: bool,
) -> SlotOverview {
    slot_overview_at(slots, Instant::now(), previous, anchors, model_ready)
}

/// The slots as of `sampled_at`, the moment the snapshot was taken (the daemon's clock when it
/// gives one, else the moment it arrived), so a rate is measured over the time the daemon
/// really spent between two looks.
pub(super) fn slot_overview_at(
    slots: &str,
    sampled_at: Instant,
    previous: Option<&[SlotSample]>,
    anchors: Option<&[SlotSample]>,
    model_ready: bool,
) -> SlotOverview {
    let Ok(value) = serde_json::from_str::<Value>(slots) else {
        return unavailable_slot_overview();
    };
    let Some(slots_array) = value.as_array() else {
        return unavailable_slot_overview();
    };
    let active_slots = slots_array
        .iter()
        .filter(|slot| is_processing(slot))
        .count();
    let Some(slot) = slots_array.iter().find(|slot| is_processing(slot)) else {
        return idle_slot_overview(slots_array, active_slots, model_ready);
    };
    let id = slot.get("id").and_then(Value::as_u64);
    let task = slot.get("id_task").and_then(Value::as_u64);
    let n_decoded = next_token_counter(slot, "n_decoded");
    let input_cached_tokens = slot.get("n_prompt_tokens_cache").and_then(Value::as_u64);
    let input_evaluated_tokens = slot
        .get("n_prompt_tokens_processed")
        .and_then(Value::as_u64);
    let input_tokens = input_cached_tokens
        .zip(input_evaluated_tokens)
        .map(|(cached, evaluated)| cached.saturating_add(evaluated));
    let current_sample = slot_samples(slots, sampled_at)
        .into_iter()
        .find(|sample| Some(sample.id) == id);
    let (tps, input_tps) = slot_rates(current_sample.as_ref(), previous, anchors, task);
    SlotOverview {
        phase: if n_decoded.unwrap_or(0) > 0 || tps > 0.0 {
            InferencePhase::Decode
        } else {
            InferencePhase::PrefillWarmup
        },
        slot_count: slots_array.len(),
        active_slots,
        slot_id: id,
        task,
        input_tokens,
        input_cached_tokens,
        input_evaluated_tokens,
        input_tps,
        context_used: slot.get("n_prompt_tokens").and_then(Value::as_u64),
        context_max: slot.get("n_ctx").and_then(Value::as_u64),
        generated_tokens: n_decoded,
        remaining_tokens: next_token_counter(slot, "n_remain"),
        tps,
    }
}

/// The overview while no slot works: idle once the model serves, else still starting; the
/// context size is the first slot's.
fn idle_slot_overview(slots: &[Value], active_slots: usize, model_ready: bool) -> SlotOverview {
    SlotOverview {
        phase: if model_ready {
            InferencePhase::Idle
        } else {
            InferencePhase::Starting
        },
        slot_count: slots.len(),
        active_slots,
        context_max: slots
            .first()
            .and_then(|slot| slot.get("n_ctx"))
            .and_then(Value::as_u64),
        ..unavailable_slot_overview()
    }
}

/// How fast the working slot decodes (`previous`, the last look) and reads its prompt
/// (`anchors`, the start of the task), in tokens per second; 0 where it cannot be compared.
fn slot_rates(
    current: Option<&SlotSample>,
    previous: Option<&[SlotSample]>,
    anchors: Option<&[SlotSample]>,
    task: Option<u64>,
) -> (f64, f64) {
    let over = |earlier: Option<&[SlotSample]>, counter: fn(&SlotSample) -> u64| {
        let (Some(current), Some(earlier), Some(task)) = (current, earlier, task) else {
            return 0.0;
        };
        earlier
            .iter()
            .find(|sample| sample.id == current.id && sample.task == Some(task))
            .and_then(|sample| rate(current, sample, counter))
            .unwrap_or(0.0)
    };
    (
        over(previous, |sample| sample.n_decoded),
        over(anchors, |sample| sample.n_prompt_tokens_processed),
    )
}

pub(super) fn unavailable_slot_overview() -> SlotOverview {
    SlotOverview {
        phase: InferencePhase::Unavailable,
        slot_count: 0,
        active_slots: 0,
        slot_id: None,
        task: None,
        input_tokens: None,
        input_cached_tokens: None,
        input_evaluated_tokens: None,
        input_tps: 0.0,
        context_used: None,
        context_max: None,
        generated_tokens: None,
        remaining_tokens: None,
        tps: 0.0,
    }
}

/// How fast a slot's `counter` grew between two samples, per second. `None` when the samples
/// cannot be compared: `previous` is not older, or the counter fell (a new task took the slot).
pub(super) fn rate(
    current: &SlotSample,
    previous: &SlotSample,
    counter: impl Fn(&SlotSample) -> u64,
) -> Option<f64> {
    let elapsed = current
        .sampled_at
        .checked_duration_since(previous.sampled_at)?
        .as_secs_f64();
    let (now, before) = (counter(current), counter(previous));
    if elapsed <= 0.0 || now < before {
        return None;
    }
    Some((now - before) as f64 / elapsed)
}

/// Anchor samples used to measure prompt speed over a whole task.
///
/// llama.cpp advances `n_prompt_tokens_processed` one full batch at a time, so
/// differencing consecutive polls credits a whole batch to a single poll
/// interval and reports roughly `batch_size / poll_period` regardless of the
/// model's real speed. Holding the first sample of each task makes the rate an
/// average over the task, which is what the server itself reports.
pub(super) fn prompt_rate_anchors(
    previous: &[SlotSample],
    current: &[SlotSample],
) -> Vec<SlotSample> {
    current
        .iter()
        .map(|sample| {
            previous
                .iter()
                .find(|anchor| {
                    anchor.id == sample.id
                        && anchor.task == sample.task
                        && anchor.n_prompt_tokens_processed <= sample.n_prompt_tokens_processed
                })
                .cloned()
                .unwrap_or_else(|| sample.clone())
        })
        .collect()
}

/// Whether the status says the model serves: see [`StatusDto::is_ready`].
pub(super) fn status_model_ready(status: &Fetch<StatusDto>) -> bool {
    status.loaded().is_some_and(StatusDto::is_ready)
}

/// The model process the status describes, while it runs.
pub(super) fn status_primary_identity(status: &Fetch<StatusDto>) -> Option<PrimaryIdentity> {
    let status = status.loaded()?;
    if status.state != ProcessState::Running {
        return None;
    }
    Some(PrimaryIdentity {
        model: status.model.clone()?,
        pid: status.pid?,
    })
}

/// The model process the `/runtime` document describes (`primary`), while it runs.
pub(super) fn runtime_primary_identity(runtime: &Fetch<Value>) -> Option<PrimaryIdentity> {
    let primary = runtime.loaded()?.get("primary")?;
    if primary.get("state").and_then(Value::as_str) != Some("running") {
        return None;
    }
    Some(PrimaryIdentity {
        model: primary.get("model")?.as_str()?.to_string(),
        pid: primary
            .get("pid")?
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())?,
    })
}

/// Empties the slots a `/runtime` document lists, and says why, when they are those of another
/// model process than the one the status describes.
pub(super) fn clear_runtime_slots(runtime: &mut Fetch<Value>) {
    let Fetch::Loaded(Value::Object(object)) = runtime else {
        return;
    };
    object.insert("slots".to_string(), Value::Array(Vec::new()));
    object.insert(
        "slots_error".to_string(),
        Value::String(
            "runtime/status primary mismatch; waiting for a coherent refresh".to_string(),
        ),
    );
}

pub(super) fn parse_performance_overview(telemetry: &Fetch<Value>) -> PerformanceOverview {
    let value = match telemetry {
        Fetch::NotFetched => {
            return unavailable_performance(
                PerformanceErrorCode::Loading,
                "lifetime telemetry is loading",
            );
        }
        Fetch::Failed(message) | Fetch::Unreadable(message) => {
            return unavailable_performance(PerformanceErrorCode::Transport, message.trim());
        }
        Fetch::Loaded(value) => value,
    };
    let Some(object) = value.as_object() else {
        return unavailable_performance(
            PerformanceErrorCode::InvalidResponse,
            "lifetime telemetry response is not an object",
        );
    };
    PerformanceOverview {
        available: object
            .get("available")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        stale: object
            .get("stale")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        source: object
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
        model: object
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        pid: object
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok()),
        lifecycle_generation: object.get("lifecycle_generation").and_then(Value::as_u64),
        uptime_ms: object.get("uptime_ms").and_then(Value::as_u64),
        current: performance_current(object.get("current").unwrap_or(&Value::Null)),
        totals: performance_totals(object.get("totals").unwrap_or(&Value::Null)),
        averages: performance_averages(object.get("averages").unwrap_or(&Value::Null)),
        error: object.get("error").and_then(|error| {
            let code = error.get("code")?.as_str()?;
            let message = error.get("message")?.as_str()?;
            Some(PerformanceErrorOverview {
                code: PerformanceErrorCode::Reported(code.to_string()),
                message: message.to_string(),
            })
        }),
    }
}

fn performance_current(current: &Value) -> PerformanceCurrentOverview {
    PerformanceCurrentOverview {
        phase: current
            .get("phase")
            .and_then(Value::as_str)
            .map(str::to_string),
        processing_requests: current.get("processing_requests").and_then(Value::as_u64),
        queued_requests: current.get("queued_requests").and_then(Value::as_u64),
        prompt_tps: reading_number(Some(current), "prompt_tps"),
        decode_tps: reading_number(Some(current), "decode_tps"),
    }
}

fn performance_totals(totals: &Value) -> PerformanceTotalsOverview {
    PerformanceTotalsOverview {
        evaluated_prompt_tokens: totals
            .get("evaluated_prompt_tokens")
            .and_then(Value::as_u64),
        cached_prompt_tokens: totals.get("cached_prompt_tokens").and_then(Value::as_u64),
        generated_tokens: totals.get("generated_tokens").and_then(Value::as_u64),
        prompt_seconds: reading_number(Some(totals), "prompt_seconds"),
        decode_seconds: reading_number(Some(totals), "decode_seconds"),
        context_peak_tokens: totals.get("context_peak_tokens").and_then(Value::as_u64),
        drafted_tokens: totals.get("drafted_tokens").and_then(Value::as_u64),
        accepted_draft_tokens: totals.get("accepted_draft_tokens").and_then(Value::as_u64),
        draft_backend: totals
            .get("draft_backend")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|backend| !backend.is_empty())
            .map(str::to_owned),
    }
}

fn performance_averages(averages: &Value) -> PerformanceAveragesOverview {
    PerformanceAveragesOverview {
        prompt_tps: reading_number(Some(averages), "prompt_tps"),
        decode_tps: reading_number(Some(averages), "decode_tps"),
        cache_reuse_ratio: reading_number(Some(averages), "cache_reuse_ratio"),
        mtp_acceptance_ratio: reading_number(Some(averages), "mtp_acceptance_ratio"),
    }
}

pub(super) fn reconcile_performance_overview(
    performance: PerformanceOverview,
    trusted_identity: Option<&PrimaryIdentity>,
    previous_lifecycle: Option<&TelemetryLifecycleIdentity>,
) -> PerformanceOverview {
    if !performance.available {
        return performance;
    }
    let telemetry_identity = performance
        .model
        .as_ref()
        .zip(performance.pid)
        .map(|(model, pid)| PrimaryIdentity {
            model: model.clone(),
            pid,
        });
    let identity_matches = trusted_identity
        .zip(telemetry_identity.as_ref())
        .is_some_and(|(trusted, telemetry)| trusted == telemetry);
    if !identity_matches {
        return telemetry_resync_performance(
            trusted_identity,
            "lifetime telemetry belongs to a different primary snapshot",
        );
    }
    if let (Some(previous), Some(generation), Some(trusted)) = (
        previous_lifecycle,
        performance.lifecycle_generation,
        trusted_identity,
    ) && previous.primary == *trusted
        && generation < previous.generation
    {
        return telemetry_resync_performance(
            trusted_identity,
            "lifetime telemetry generation moved backwards during refresh",
        );
    }
    performance
}

fn telemetry_resync_performance(
    trusted_identity: Option<&PrimaryIdentity>,
    message: &str,
) -> PerformanceOverview {
    let mut performance = unavailable_performance(PerformanceErrorCode::Resync, message);
    if let Some(identity) = trusted_identity {
        performance.model = Some(identity.model.clone());
        performance.pid = Some(identity.pid);
    }
    performance
}

pub(super) fn telemetry_lifecycle_identity(
    performance: &PerformanceOverview,
) -> Option<TelemetryLifecycleIdentity> {
    performance.available.then_some(())?;
    Some(TelemetryLifecycleIdentity {
        primary: PrimaryIdentity {
            model: performance.model.clone()?,
            pid: performance.pid?,
        },
        generation: performance.lifecycle_generation?,
    })
}

pub(super) struct InferenceActivity {
    pub phase: InferencePhase,
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
}

/// Resolve activity once so the status panel and speed history agree. A real
/// slot sample is authoritative even when idle; an empty /slots response from
/// a backend without slots must instead use fresh normalized telemetry.
pub(super) fn inference_activity(
    slots: &SlotOverview,
    performance: &PerformanceOverview,
) -> InferenceActivity {
    let positive = |rate: f64| (rate.is_finite() && rate > 0.0).then_some(rate);
    let without_rates = |phase| InferenceActivity {
        phase,
        prompt_tps: None,
        decode_tps: None,
    };
    if slots.slot_count > 0 {
        return InferenceActivity {
            phase: slots.phase,
            prompt_tps: (slots.phase == InferencePhase::PrefillWarmup)
                .then(|| positive(slots.input_tps))
                .flatten(),
            decode_tps: (slots.phase == InferencePhase::Decode)
                .then(|| positive(slots.tps))
                .flatten(),
        };
    }
    if slots.phase == InferencePhase::Starting {
        return without_rates(InferencePhase::Starting);
    }
    if !performance.available || performance.stale {
        return without_rates(InferencePhase::Unavailable);
    }
    let current = &performance.current;
    let waiting = current.queued_requests.is_some_and(|count| count > 0);
    if current.processing_requests == Some(0) {
        return without_rates(if waiting {
            InferencePhase::Queued
        } else {
            InferencePhase::Idle
        });
    }
    // Also protect clients connected to older daemons that interpreted retained
    // llama.cpp averages as current phase and speed.
    if performance.source == "llama-cpp-metrics" {
        return without_rates(
            if current.processing_requests.is_some_and(|count| count > 0) {
                InferencePhase::Processing
            } else if waiting {
                InferencePhase::Queued
            } else {
                InferencePhase::Unavailable
            },
        );
    }
    let phase = telemetry_phase(current.phase.as_deref());
    InferenceActivity {
        phase,
        prompt_tps: (phase == InferencePhase::PrefillWarmup)
            .then(|| current.prompt_tps.and_then(positive))
            .flatten(),
        decode_tps: (phase == InferencePhase::Decode)
            .then(|| current.decode_tps.and_then(positive))
            .flatten(),
    }
}

/// The phase a telemetry word names; a word this build does not know is unavailable.
fn telemetry_phase(word: Option<&str>) -> InferencePhase {
    match word {
        Some("idle" | "ready") => InferencePhase::Idle,
        Some("starting" | "loading") => InferencePhase::Starting,
        Some("prefill" | "prompt" | "reading") => InferencePhase::PrefillWarmup,
        Some("processing") => InferencePhase::Processing,
        Some("decode" | "generation" | "generating") => InferencePhase::Decode,
        Some("queued") => InferencePhase::Queued,
        _ => InferencePhase::Unavailable,
    }
}

pub(super) fn unavailable_performance(
    code: PerformanceErrorCode,
    message: impl Into<String>,
) -> PerformanceOverview {
    PerformanceOverview {
        source: "unavailable".to_string(),
        error: Some(PerformanceErrorOverview {
            code,
            message: message.into(),
        }),
        ..PerformanceOverview::default()
    }
}

pub(super) fn configured_model_context(
    status: &Fetch<StatusDto>,
    models: &Fetch<ModelsDto>,
) -> Option<u64> {
    let model = status.loaded()?.model.as_deref()?;
    models
        .loaded()?
        .models
        .iter()
        .find(|row| row.key == model || row.alias == model)
        .map(|row| u64::from(row.context))
        .filter(|context| *context > 0)
}

/// The rows of the model list, in the daemon's order; none while there is no list.
pub(super) fn model_rows(models: &Fetch<ModelsDto>) -> Vec<ModelRow> {
    let Some(models) = models.loaded() else {
        return Vec::new();
    };
    models
        .models
        .iter()
        .map(|row| model_row(row, &models.default_model))
        .collect()
}

#[cfg(test)]
pub(super) fn parse_models(models: &str) -> Vec<ModelRow> {
    model_rows(&Fetch::from_body(models))
}

fn model_row(row: &ModelRowDto, default_model: &str) -> ModelRow {
    ModelRow {
        is_default: row.key == default_model,
        key: row.key.clone(),
        display_name: row.display_name.clone(),
        alias: row.alias.clone(),
        file: row.file.clone(),
        capabilities: row.capabilities.clone(),
        availability: row.availability,
        available: row.available,
        local_path: row.local_path.clone().unwrap_or_default(),
        purpose: row.purpose.clone(),
        context: u64::from(row.context),
        kv: row.kv.clone(),
        hint: row.hint.clone(),
        artifact_bytes: row.artifact_bytes,
        vram_estimate_mib: row.vram_estimate_mib,
        runtime_mode_profile: row
            .runtime_mode_profile
            .as_deref()
            .map(RuntimeModeProfile::from_word),
        // The row's view is a typed document (`protocol::history`); the dashboard reads the
        // words of a document it did not write, so it goes back to one.
        performance_history: model_performance_history(&to_value(&row.performance_history)),
    }
}

/// `null` (nothing recorded) reads as unmeasured, like a document that is not an object.
fn model_performance_history(value: &Value) -> ModelPerformanceHistory {
    let Some(value) = value.as_object() else {
        return ModelPerformanceHistory {
            status: "unmeasured".to_string(),
            ..ModelPerformanceHistory::default()
        };
    };
    let profile = value
        .get("profile")
        .and_then(parse_model_performance_profile);
    let history = value
        .get("history")
        .and_then(|history| ModelSpeedHistory::deserialize(history).ok());
    let electricity = profile.as_ref().and_then(|_| {
        let raw = value.get("electricity").or_else(|| {
            value
                .get("history")
                .and_then(|history| history.get("electricity"))
        })?;
        let totals: crate::electricity::ElectricityTotals =
            serde_json::from_value(raw.clone()).ok()?;
        totals.is_valid().then_some(totals)
    });
    // Served next to the evidence, whatever the speed history's status is: the rate is the
    // control plane's, priced at the daemon's tariff.
    let electricity_rate = value
        .get("electricity_rate")
        .filter(|rate| rate.is_object())
        .and_then(|rate| serde_json::from_value(rate.clone()).ok());
    // Served whatever the speed history's status is.
    let peak_vram_mib = value.get("peak_vram_mib").and_then(Value::as_u64);
    // The status word decides which of profile and history are kept.
    let (status, profile, history) = match value.get("status").and_then(Value::as_str) {
        Some("measured") if profile.is_some() && history.is_some() => {
            ("measured", profile, history)
        }
        Some("profile-changed") if profile.is_some() && history.is_none() => {
            ("profile-changed", profile, None)
        }
        Some("unavailable") => ("unavailable", profile, None),
        Some("unmeasured") => ("unmeasured", profile, None),
        _ => {
            return ModelPerformanceHistory {
                status: "unmeasured".to_string(),
                electricity,
                electricity_rate,
                peak_vram_mib,
                ..ModelPerformanceHistory::default()
            };
        }
    };
    ModelPerformanceHistory {
        status: status.to_string(),
        profile,
        history,
        electricity,
        electricity_rate,
        peak_vram_mib,
        other_profiles: value
            .get("other_profiles")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        error: value.get("error").and_then(parse_model_performance_error),
    }
}

fn parse_model_performance_profile(value: &Value) -> Option<ModelPerformanceProfile> {
    let value = value.as_object()?;
    let id = value.get("id")?.as_str()?.trim();
    let label = value.get("label")?.as_str()?.trim();
    let source = value.get("source")?.as_str()?;
    if id.is_empty() || label.is_empty() || !matches!(source, "active" | "configured-default") {
        return None;
    }
    Some(ModelPerformanceProfile {
        id: id.to_string(),
        label: label.to_string(),
        source: source.to_string(),
    })
}

fn parse_model_performance_error(value: &Value) -> Option<ModelPerformanceError> {
    let value = value.as_object()?;
    Some(ModelPerformanceError {
        code: value.get("code")?.as_str()?.to_string(),
        message: value.get("message")?.as_str()?.to_string(),
    })
}

impl ModelRow {
    pub(super) fn supports_capability(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|item| item == capability)
    }

    pub(super) fn display_name(&self) -> &str {
        if self.display_name.is_empty() {
            &self.key
        } else {
            &self.display_name
        }
    }

    pub(super) fn availability_label(&self) -> &'static str {
        match self.availability {
            Availability::Missing => "missing",
            Availability::BackendMissing => "backend-missing",
            Availability::Remote => "remote",
            Availability::Available => "ok",
            // The card is kept and its data was deleted on purpose. A dashboard that has no
            // archive view of its own says the fact it can say: the data is not there.
            Availability::Archived => "missing",
            Availability::Unknown if !self.available => "missing",
            Availability::Unknown => "ok",
        }
    }
}

#[cfg(test)]
pub(super) fn parse_model_runtime(status: &str) -> ModelRuntime {
    model_runtime(&Fetch::from_body(status))
}

/// Which model runs and what the last failure was, from the status.
pub(super) fn model_runtime(status: &Fetch<StatusDto>) -> ModelRuntime {
    let Some(status) = status.loaded() else {
        return ModelRuntime::default();
    };
    let live_model = (status.state == ProcessState::Running)
        .then(|| status.model.clone())
        .flatten();
    let recovery = status.recovery.as_ref().and_then(|recovery| {
        Some(ModelRecovery {
            failed_model: recovery.failed_model.clone(),
            cause: recovery.cause,
            fallback_model: recovery.fallback_model.clone()?,
        })
    });
    ModelRuntime {
        live_model,
        recovery,
    }
}

pub(super) fn model_status(model: &ModelRow, runtime: &ModelRuntime) -> ModelStatus {
    let active_recovery = runtime
        .recovery
        .as_ref()
        .filter(|recovery| runtime.live_model.as_deref() == Some(recovery.fallback_model.as_str()));
    if runtime.live_model.as_deref() == Some(model.key.as_str()) {
        return if active_recovery.is_some() {
            ModelStatus::Fallback
        } else {
            ModelStatus::Live
        };
    }
    if let Some(recovery) = active_recovery.filter(|recovery| recovery.failed_model == model.key) {
        return if recovery.cause == RecoveryCause::UnexpectedExit {
            ModelStatus::Crashed
        } else {
            ModelStatus::Failed
        };
    }
    match model.availability_label() {
        "remote" => ModelStatus::Remote,
        "backend-missing" => ModelStatus::BackendMissing,
        "missing" => ModelStatus::Missing,
        _ => ModelStatus::Ready,
    }
}

pub(super) fn terminal_width(value: &str) -> usize {
    // Ratatui's Buffer adds one terminal cell for each halfwidth katakana
    // (han)dakuten even though unicode-width treats those grapheme extenders
    // as zero-width. Mirror that CellWidth compatibility rule so measurement
    // and the Buffer-based grapheme truncation cannot disagree.
    Line::from(value).width().saturating_add(
        value
            .chars()
            .filter(|character| matches!(*character, '\u{ff9e}' | '\u{ff9f}'))
            .count(),
    )
}

pub(super) fn truncate(value: &str, max_width: usize) -> String {
    if terminal_width(value) <= max_width {
        return value.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    let prefix_width = max_width.saturating_sub(terminal_width("…"));
    if prefix_width == 0 {
        return "…".to_string();
    }
    let buffer_width = saturating_u16_from_usize(prefix_width);
    let mut buffer = Buffer::empty(Rect::new(0, 0, buffer_width, 1));
    let (rendered_end, _) =
        buffer.set_stringn(0, 0, value, usize::from(buffer_width), Style::default());
    let mut prefix = String::new();
    let mut x = 0;
    while x < rendered_end {
        let symbol = buffer[(x, 0)].symbol();
        prefix.push_str(symbol);
        x = x.saturating_add(saturating_u16_from_usize(terminal_width(symbol).max(1)));
    }
    prefix.push('…');
    prefix
}
