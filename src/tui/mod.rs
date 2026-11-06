//! The terminal dashboard: the data it shows and the entry point (`run`, which starts the cockpit
//! in `cockpit::app`). Everything the cockpit shows is read from the daemon here, over the control
//! socket, and the TUI changes nothing except through `PendingAction`s.
//!
//! A refresh worker (`dashboard`) polls the daemon's `/dashboard` document on a thread of its own,
//! or the separate routes of an older daemon that lacks it, and hands the newest `DashboardData`
//! over through a one-slot mailbox. Each part is a `Fetch`: loaded, failed (nothing came back, or
//! it was not a JSON object) or unreadable (the daemon answered, this client cannot read that
//! part). `AppState::ingest` turns a snapshot into what the views read: the performance overview,
//! the slot readings and rates (`data`), the model rows and the launch parameters of the loaded
//! model. A figure that is negative or not a number makes its record untrusted, not partly shown.
//!
//! A mutation (switch, mode, context probe, fallback, stop, restart, taking the GPU back) is a
//! `PendingAction` that an `ActionWorker` (`actions`) sends on a thread, one at a time, so neither
//! input handling nor rendering waits on the daemon.

use crate::protocol::de::{nonnegative_f64, nullable_nonnegative_f64};
use crate::protocol::models::{Availability, ModelsDto, RuntimeModeProfile};
use crate::protocol::requests::ProbeProfile;
use crate::protocol::status::{RecoveryCause, StatusDto, TransitionDto};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod actions;
mod client;
#[cfg(all(test, unix))]
mod client_wire_tests;
pub(crate) mod cockpit;
mod dashboard;
mod data;
pub(crate) mod error;
#[cfg(test)]
mod fixtures_tests;
mod preflight;
mod probe;
#[cfg(test)]
mod rate_tests;
mod runtime_params;
#[cfg(test)]
mod typed_tests;

use actions::{ActionOutcome, ActionWorker, REASON_CHARS, first_line, summarize};
use client::{
    fetch_component, fetch_json, poll_client, tui_context_probe_estimate_request,
    tui_context_probe_start_request, tui_mode_request, tui_switch_request,
};
use dashboard::{EnergyAnswer, Fetch, RefreshInterest, SnapshotReceiver, spawn_refresh_worker};
use data::{
    clear_runtime_slots, configured_model_context, parse_performance_overview, prompt_rate_anchors,
    reconcile_performance_overview, runtime_primary_identity, slot_overview_at, slot_samples,
    status_model_ready, status_primary_identity, telemetry_lifecycle_identity,
    unavailable_performance, unavailable_slot_overview,
};
use error::TuiError;
use runtime_params::runtime_slots_json;

/// Why the dashboard check refused a body.
#[cfg(test)]
#[derive(Debug, thiserror::Error)]
pub(crate) enum DashboardRejection {
    #[error(transparent)]
    NotJson(serde_json::Error),
    #[error("missing dashboard {field}")]
    MissingPart { field: &'static str },
    /// The ingestion of the dashboard found its telemetry out of step; this is what it said.
    #[error("{message}")]
    Resync { message: String },
    #[error("dashboard generation differs from telemetry lifecycle generation")]
    GenerationDiffers,
    /// `detail` is the debug form of the error the ingestion recorded.
    #[error("available dashboard telemetry rejected: {detail}")]
    TelemetryRejected { detail: String },
}

/// Integration-test seam through the real dashboard decoder and state ingestion.
#[cfg(test)]
pub(crate) fn validate_dashboard_telemetry(body: &str) -> Result<(), DashboardRejection> {
    let json: serde_json::Value =
        serde_json::from_str(body).map_err(DashboardRejection::NotJson)?;
    for field in [
        "status",
        "models",
        "events",
        "runtime",
        "telemetry",
        "gpu",
        "context_probe",
        "transition",
    ] {
        if !json[field].is_object() {
            return Err(DashboardRejection::MissingPart { field });
        }
    }
    let data = DashboardData::from_dashboard(body);
    let before = parse_performance_overview(&data.telemetry);
    let generation = data.generation;
    let mut state = AppState::loading();
    state.ingest(data);
    if let Some(error) = &state.performance.error
        && error.code == PerformanceErrorCode::Resync
    {
        return Err(DashboardRejection::Resync {
            message: error.message.clone(),
        });
    }
    if before.lifecycle_generation.is_some() && before.lifecycle_generation != generation {
        return Err(DashboardRejection::GenerationDiffers);
    }
    if before.available && !state.performance.available {
        return Err(DashboardRejection::TelemetryRejected {
            detail: format!("{:?}", state.performance.error),
        });
    }
    Ok(())
}

const TUI_MODEL_PRESET: &str = "balanced";
const TUI_POLL_CLIENT: &str = crate::protocol::TUI_POLL_TAG;
/// A speed is measured over at least this long between two looks at the slots.
const MIN_RATE_INTERVAL: Duration = Duration::from_millis(800);
/// A daemon clock that jumps further than this between two snapshots is not trusted.
const MAX_CLOCK_STEP_MS: u64 = 3_600_000;

/// One poll of the daemon: each part as the poll left it. Only the status, the model list and
/// the transition have a type of their own (`protocol`); the other parts are the daemon's
/// documents as JSON.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DashboardData {
    status: Fetch<StatusDto>,
    models: Fetch<ModelsDto>,
    events: Fetch<Value>,
    requests: Fetch<Value>,
    runtime: Fetch<Value>,
    telemetry: Fetch<Value>,
    gpu: Fetch<Value>,
    context_probe: Fetch<Value>,
    raw_logs: Fetch<Value>,
    /// The energy history the refresh worker fetched while the ENERGY overlay is open, with
    /// the query it was asked for; `NotFetched` the rest of the time, and then the last
    /// answer is kept.
    energy_history: Fetch<EnergyAnswer>,
    last_refresh: String,
    generation: Option<u64>,
    models_revision: Option<u64>,
    /// The daemon left the model list out because the poll named the revision the UI holds;
    /// `models` is then not fetched and `AppState::ingest` keeps the list it has.
    models_unchanged: bool,
    transition: Fetch<TransitionDto>,
    /// The daemon's host readings (`host` in `/dashboard`): none from a daemon that has none.
    host: Option<Value>,
    /// The daemon's energy component (`energy` in `/dashboard`): the tariff in force, the
    /// sources and the ledger's persistence; none from a daemon that has no ledger.
    energy: Option<Value>,
    /// The daemon's clock when it built the payload (`sampled_at_ms`), when it says.
    sampled_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PerformanceOverview {
    available: bool,
    stale: bool,
    source: String,
    model: Option<String>,
    pid: Option<u32>,
    lifecycle_generation: Option<u64>,
    uptime_ms: Option<u64>,
    current: PerformanceCurrentOverview,
    totals: PerformanceTotalsOverview,
    averages: PerformanceAveragesOverview,
    error: Option<PerformanceErrorOverview>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PerformanceCurrentOverview {
    phase: Option<String>,
    processing_requests: Option<u64>,
    queued_requests: Option<u64>,
    prompt_tps: Option<f64>,
    decode_tps: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PerformanceTotalsOverview {
    evaluated_prompt_tokens: Option<u64>,
    cached_prompt_tokens: Option<u64>,
    generated_tokens: Option<u64>,
    prompt_seconds: Option<f64>,
    decode_seconds: Option<f64>,
    context_peak_tokens: Option<u64>,
    drafted_tokens: Option<u64>,
    accepted_draft_tokens: Option<u64>,
    draft_backend: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PerformanceAveragesOverview {
    prompt_tps: Option<f64>,
    decode_tps: Option<f64>,
    cache_reuse_ratio: Option<f64>,
    mtp_acceptance_ratio: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PerformanceErrorOverview {
    code: PerformanceErrorCode,
    message: String,
}

/// The `code` of a telemetry error: a case the dashboard names itself when it has no reading it
/// can trust, or a code the daemon reported.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PerformanceErrorCode {
    /// The first lifetime reading has not arrived.
    Loading,
    /// The poll failed or its answer could not be read.
    Transport,
    /// The answer is not a telemetry document.
    InvalidResponse,
    /// The reading belongs to another process or dashboard generation, so it is not shown.
    Resync,
    /// A code the daemon reported.
    Reported(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PrimaryIdentity {
    model: String,
    pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TelemetryLifecycleIdentity {
    primary: PrimaryIdentity,
    generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct ModelRow {
    key: String,
    display_name: String,
    alias: String,
    file: String,
    capabilities: Vec<String>,
    availability: Availability,
    available: bool,
    local_path: String,
    purpose: String,
    context: u64,
    kv: String,
    hint: String,
    is_default: bool,
    /// What the weights take on disk, when the daemon says (a model that is on disk).
    artifact_bytes: Option<u64>,
    /// What a model that has never run is expected to need, in MiB, as the daemon computes it
    /// from the weights on disk and the default-preset launch; `None` when it has no estimate
    /// (the weights are not known, sit outside VRAM or are partly offloaded) and from an old
    /// daemon.
    vram_estimate_mib: Option<u64>,
    /// The table of runtime modes the model's launch is rebuilt from; `None` for a model that has
    /// no runtime modes and from an old daemon.
    runtime_mode_profile: Option<RuntimeModeProfile>,
    performance_history: ModelPerformanceHistory,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ModelPerformanceHistory {
    status: String,
    profile: Option<ModelPerformanceProfile>,
    history: Option<ModelSpeedHistory>,
    /// Raw matched request electricity for this profile, independently of speed coverage.
    electricity: Option<crate::electricity::ElectricityTotals>,
    /// The energy of a million of the profile's answer tokens, priced by the daemon at its
    /// tariff when it has one; absent without evidence and from an older daemon.
    electricity_rate: Option<crate::protocol::energy::ElectricityRateDto>,
    /// The model's recorded VRAM peak (MiB), when the daemon has measured one.
    peak_vram_mib: Option<u64>,
    other_profiles: u64,
    error: Option<ModelPerformanceError>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelPerformanceProfile {
    id: String,
    label: String,
    source: String,
}

/// `performance_history.history`: what was measured for a profile. One figure that is negative
/// or not a number, or one that is missing, leaves the whole record untrusted.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct ModelSpeedHistory {
    #[serde(deserialize_with = "nullable_nonnegative_f64")]
    prompt_tps: Option<f64>,
    #[serde(deserialize_with = "nullable_nonnegative_f64")]
    decode_tps: Option<f64>,
    prompt_tokens: u64,
    decode_tokens: u64,
    #[serde(deserialize_with = "nonnegative_f64")]
    prompt_seconds: f64,
    #[serde(deserialize_with = "nonnegative_f64")]
    decode_seconds: f64,
    sessions: u64,
    #[serde(default)]
    last_used_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelPerformanceError {
    code: String,
    message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ModelRuntime {
    live_model: Option<String>,
    recovery: Option<ModelRecovery>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelRecovery {
    failed_model: String,
    cause: RecoveryCause,
    fallback_model: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModelStatus {
    Live,
    Fallback,
    Crashed,
    Failed,
    Ready,
    Remote,
    BackendMissing,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotSample {
    id: u64,
    task: Option<u64>,
    is_processing: bool,
    n_prompt_tokens_processed: u64,
    n_decoded: u64,
    sampled_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InferencePhase {
    Idle,
    Queued,
    Starting,
    PrefillWarmup,
    Processing,
    Decode,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
struct SlotOverview {
    phase: InferencePhase,
    slot_count: usize,
    active_slots: usize,
    slot_id: Option<u64>,
    task: Option<u64>,
    input_tokens: Option<u64>,
    input_cached_tokens: Option<u64>,
    input_evaluated_tokens: Option<u64>,
    input_tps: f64,
    context_used: Option<u64>,
    context_max: Option<u64>,
    generated_tokens: Option<u64>,
    remaining_tokens: Option<u64>,
    tps: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppState {
    data: DashboardData,
    performance: PerformanceOverview,
    slot_samples: Vec<SlotSample>,
    slot_anchors: Vec<SlotSample>,
    /// The daemon's clock and the instant of the snapshot `slot_samples` came from, to place
    /// the next snapshot on the daemon's timeline.
    slot_clock: Option<(u64, Instant)>,
    slot_overview: SlotOverview,
    raw_logs: Fetch<Value>,
    /// The latest energy history answer, with the query it was asked for, kept while the
    /// ENERGY overlay is open; `NotFetched` until the first poll that fetches it.
    energy_history: Fetch<EnergyAnswer>,
    slot_primary_identity: Option<PrimaryIdentity>,
    telemetry_lifecycle_identity: Option<TelemetryLifecycleIdentity>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PendingAction {
    Switch {
        model: String,
    },
    /// A switch with `"override": true`, which only a `y` to "Start anyway?" makes (`preflight`).
    SwitchAnyway {
        model: String,
    },
    Mode {
        mode: String,
        preserve_thinking: bool,
    },
    ContextProbeStart {
        model: String,
        profile: ProbeProfile,
    },
    ContextProbeCancel,
    ContextProbeEstimate {
        model: String,
    },
    ContextProbeApply,
    Fallback,
    Stop,
    Restart,
    /// Take the GPU back from whoever it is lent to.
    LeaseRevoke,
    /// Set the daemon's electricity tariff to this price, from the TUI's field: `currency` is
    /// the tariff's, when the daemon already holds one, else the euro; `applies` is from now.
    SetTariff {
        per_kwh: f64,
        currency: String,
    },
    /// Clear the daemon's electricity tariff.
    ClearTariff,
    /// The one-time move of the `tui.toml` price to the daemon: posted for the whole history,
    /// only when the daemon holds none yet; the key is deleted when the post succeeds.
    MigrateTariff {
        per_kwh: f64,
    },
}

impl AppState {
    fn loading() -> Self {
        Self {
            data: DashboardData::loading(),
            performance: parse_performance_overview(&Fetch::NotFetched),
            slot_samples: Vec::new(),
            slot_anchors: Vec::new(),
            slot_clock: None,
            slot_overview: unavailable_slot_overview(),
            raw_logs: Fetch::NotFetched,
            energy_history: Fetch::NotFetched,
            slot_primary_identity: None,
            telemetry_lifecycle_identity: None,
        }
    }

    /// When the snapshot was taken: on the daemon's timeline, placed by its clock relative to
    /// the snapshot the slot samples came from, when both say; else when it arrived.
    fn snapshot_instant(&self, daemon_ms: Option<u64>) -> Instant {
        match (self.slot_clock, daemon_ms) {
            (Some((then_ms, then_at)), Some(ms))
                if ms >= then_ms && ms - then_ms <= MAX_CLOCK_STEP_MS =>
            {
                then_at + Duration::from_millis(ms - then_ms)
            }
            _ => Instant::now(),
        }
    }

    fn ingest(&mut self, mut data: DashboardData) {
        if data.models_unchanged {
            // The daemon left the list out because we hold its revision.
            data.models = self.data.models.clone();
            data.models_unchanged = false;
        }
        let trusted_identity = status_primary_identity(&data.status);
        let slots = self.read_slots(&mut data, trusted_identity.as_ref());
        let too_soon = self.update_slot_overview(&data, &slots);
        self.update_performance(&data, trusted_identity.as_ref());
        if !too_soon {
            self.slot_samples = slots.samples;
            self.slot_clock = data.sampled_at_ms.map(|ms| (ms, slots.sampled_at));
        }
        self.slot_anchors = slots.anchors;
        self.slot_primary_identity = trusted_identity;
        self.raw_logs = std::mem::take(&mut data.raw_logs);
        // The history the worker fetched while the overlay is open; `NotFetched` polls (the
        // thirty-second gate) keep the last answer on screen.
        if !matches!(data.energy_history, Fetch::NotFetched) {
            self.energy_history = std::mem::take(&mut data.energy_history);
        }
        self.data = data;
    }

    /// The slots of `data`, which count only while the runtime document and the status name the
    /// same running primary; any other slots are cleared out of `data`.
    fn read_slots(
        &self,
        data: &mut DashboardData,
        trusted_identity: Option<&PrimaryIdentity>,
    ) -> SlotReading {
        let runtime_identity = runtime_primary_identity(&data.runtime);
        let slots_are_current =
            trusted_identity.is_some() && trusted_identity == runtime_identity.as_ref();
        let lifecycle_continues = slots_are_current
            && self.slot_primary_identity.as_ref() == trusted_identity
            && self.data.generation == data.generation;
        let json = if slots_are_current {
            runtime_slots_json(&data.runtime)
        } else {
            clear_runtime_slots(&mut data.runtime);
            "[]".to_string()
        };
        let sampled_at = self.snapshot_instant(data.sampled_at_ms);
        let samples = slot_samples(&json, sampled_at);
        let anchors = if lifecycle_continues {
            prompt_rate_anchors(&self.slot_anchors, &samples)
        } else {
            samples.clone()
        };
        SlotReading {
            json,
            sampled_at,
            samples,
            anchors,
            lifecycle_continues,
        }
    }

    /// Sets the slot overview from `slots`; returns whether the baseline is too young to
    /// measure a rate from, in which case the samples are not replaced.
    fn update_slot_overview(&mut self, data: &DashboardData, slots: &SlotReading) -> bool {
        let baseline = slots
            .lifecycle_continues
            .then_some(self.slot_samples.as_slice());
        // A rate is measured from the baseline snapshot, and only over at least this long: two
        // snapshots a moment apart (a refresh after an action, a slow frame) carry a second's
        // worth of tokens across a fraction of a second, which is not a speed. Until the
        // baseline is old enough the rate stays what it was.
        let too_soon = baseline
            .and_then(<[SlotSample]>::first)
            .is_some_and(|first| {
                slots.sampled_at.saturating_duration_since(first.sampled_at) < MIN_RATE_INTERVAL
            });
        let previous_rate = (self.slot_overview.task, self.slot_overview.tps);
        self.slot_overview = slot_overview_at(
            &slots.json,
            slots.sampled_at,
            baseline,
            Some(slots.anchors.as_slice()),
            status_model_ready(&data.status),
        );
        if too_soon
            && self.slot_overview.task.is_some()
            && self.slot_overview.task == previous_rate.0
        {
            self.slot_overview.tps = previous_rate.1;
        }
        if self.slot_overview.context_max.is_none() {
            self.slot_overview.context_max = configured_model_context(&data.status, &data.models);
        }
        too_soon
    }

    /// Sets the lifetime telemetry from `data`, held to the primary that is running and to the
    /// dashboard generation it came with.
    fn update_performance(
        &mut self,
        data: &DashboardData,
        trusted_identity: Option<&PrimaryIdentity>,
    ) {
        if self
            .telemetry_lifecycle_identity
            .as_ref()
            .is_some_and(|identity| Some(&identity.primary) != trusted_identity)
        {
            self.telemetry_lifecycle_identity = None;
        }
        self.performance = reconcile_performance_overview(
            parse_performance_overview(&data.telemetry),
            trusted_identity,
            self.telemetry_lifecycle_identity.as_ref(),
        );
        if self.performance.available
            && data.generation.is_some()
            && self.performance.lifecycle_generation != data.generation
        {
            self.performance = unavailable_performance(
                PerformanceErrorCode::Resync,
                "telemetry belongs to another dashboard generation",
            );
        }
        if let Some(identity) = telemetry_lifecycle_identity(&self.performance) {
            self.telemetry_lifecycle_identity = Some(identity);
        }
    }
}

/// The slots of one dashboard snapshot, and whether they continue the previous snapshot's.
struct SlotReading {
    /// The slots as the JSON text `slot_overview_at` reads.
    json: String,
    sampled_at: Instant,
    samples: Vec<SlotSample>,
    anchors: Vec<SlotSample>,
    /// The same primary, in the same dashboard generation, as the snapshot before.
    lifecycle_continues: bool,
}

impl PendingAction {
    fn label(&self) -> String {
        match self {
            PendingAction::Switch { model } => format!("switch to {model}"),
            PendingAction::SwitchAnyway { model } => format!("switch anyway to {model}"),
            PendingAction::Mode {
                mode,
                preserve_thinking,
            } => format!(
                "apply runtime mode {mode} (preserve thinking {})",
                if *preserve_thinking { "on" } else { "off" }
            ),
            PendingAction::ContextProbeStart { model, profile } => {
                format!("{profile} context probe for {model}; temporarily stops current primary")
            }
            PendingAction::ContextProbeCancel => "cancel context probe".to_string(),
            PendingAction::ContextProbeEstimate { model } => {
                format!("estimate context for {model}")
            }
            PendingAction::ContextProbeApply => "apply context recommendation".into(),
            PendingAction::Fallback => "fallback".to_string(),
            PendingAction::Stop => "stop to fallback".to_string(),
            PendingAction::Restart => "restart".to_string(),
            PendingAction::LeaseRevoke => "take the GPU back".to_string(),
            PendingAction::SetTariff { per_kwh, currency } => {
                let price = crate::tui::cockpit::config::format_price(*per_kwh);
                if currency == "EUR" {
                    format!("electricity price {price} €/kWh")
                } else {
                    format!("electricity price {price} {currency}/kWh")
                }
            }
            PendingAction::ClearTariff => "clear the electricity price".to_string(),
            PendingAction::MigrateTariff { .. } => {
                "move the electricity price to the background service".to_string()
            }
        }
    }
}

pub(crate) fn run(socket: &Path) -> Result<(), TuiError> {
    cockpit::app::run(socket)
}

#[cfg(test)]
mod tests {
    use super::data::{
        InferenceActivity, inference_activity, model_status, parse_model_runtime, parse_models,
        rate, slot_overview, terminal_width, truncate,
    };
    use super::*;
    use crate::protocol::requests::SwitchRequest;
    use crate::protocol::to_json;
    #[cfg(unix)]
    use crate::sync::LockExt;
    use serde_json::Value;
    #[cfg(unix)]
    use std::io::{Read, Write};
    #[cfg(unix)]
    use std::thread;

    /// A part of the dashboard as the daemon would serve it.
    #[allow(clippy::needless_pass_by_value)] // why: every caller passes a `json!` literal
    fn fetched<T: serde::de::DeserializeOwned>(document: Value) -> Fetch<T> {
        Fetch::from_body(&document.to_string())
    }

    fn telemetry_of(body: impl AsRef<str>) -> Fetch<Value> {
        Fetch::from_body(body.as_ref())
    }

    fn performance_fixture() -> &'static str {
        r#"{"available":true,"stale":false,"source":"llama-cpp-metrics","model":"qwen3.8","pid":8022,"lifecycle_generation":7,"uptime_ms":8040000,"current":{"phase":"idle","processing_requests":0,"queued_requests":2,"prompt_tps":null,"decode_tps":null},"totals":{"evaluated_prompt_tokens":2310000,"cached_prompt_tokens":15410000,"generated_tokens":84200,"prompt_seconds":1560.8,"decode_seconds":1021.4,"context_peak_tokens":136500,"drafted_tokens":126000,"accepted_draft_tokens":92000},"averages":{"prompt_tps":1479.9,"decode_tps":82.4,"cache_reuse_ratio":0.8696,"mtp_acceptance_ratio":0.7302},"error":null}"#
    }

    #[test]
    fn ninfer_telemetry_reports_its_own_speculative_backend_label() {
        let telemetry = r#"{"available":true,"stale":false,"source":"ninfer-request-log","model":"ninfer-test-nvfp4-v2-dflash2-160k","pid":1,"lifecycle_generation":1,"uptime_ms":1000,"current":{"phase":"idle","processing_requests":0,"queued_requests":null,"prompt_tps":null,"decode_tps":null},"totals":{"evaluated_prompt_tokens":68,"cached_prompt_tokens":0,"generated_tokens":400,"decode_work_tokens":399,"prompt_seconds":0.08,"decode_seconds":2.05,"context_peak_tokens":468,"drafted_tokens":687,"accepted_draft_tokens":300,"draft_backend":"dflash2"},"averages":{"prompt_tps":818.2,"decode_tps":194.5,"cache_reuse_ratio":0.0,"mtp_acceptance_ratio":0.4366},"error":null}"#;
        let overview = parse_performance_overview(&telemetry_of(telemetry));
        assert_eq!(overview.totals.draft_backend.as_deref(), Some("dflash2"));
    }

    #[test]
    fn llama_telemetry_without_a_reported_backend_keeps_no_draft_backend() {
        let overview = parse_performance_overview(&telemetry_of(performance_fixture()));
        assert_eq!(overview.totals.draft_backend, None);
    }

    fn lifetime_telemetry_state() -> AppState {
        let mut state = AppState::loading();
        state.data.telemetry = telemetry_of(performance_fixture());
        state.performance = parse_performance_overview(&state.data.telemetry);
        state.slot_overview = slot_overview(
            r#"[{"id":0,"n_ctx":262144,"is_processing":false}]"#,
            None,
            None,
            true,
        );
        state
    }

    fn performance_for_primary(
        model: &str,
        pid: u32,
        generation: u64,
        phase: &str,
        decode_tps: Option<f64>,
    ) -> String {
        let mut value = serde_json::from_str::<Value>(performance_fixture()).unwrap();
        value["source"] = Value::String("ninfer-request-log".to_string());
        value["model"] = Value::String(model.to_string());
        value["pid"] = Value::from(pid);
        value["lifecycle_generation"] = Value::from(generation);
        value["stale"] = Value::from(false);
        value["current"]["phase"] = Value::String(phase.to_string());
        value["current"]["processing_requests"] = Value::from(u64::from(matches!(
            phase,
            "prefill" | "decode" | "processing"
        )));
        value["current"]["decode_tps"] = decode_tps.map(Value::from).unwrap_or(Value::Null);
        value.to_string()
    }

    /// `telemetry` as the daemon serves it when its source has stopped answering.
    fn marked_stale(telemetry: &str) -> String {
        let mut value = serde_json::from_str::<Value>(telemetry).unwrap();
        value["stale"] = Value::from(true);
        value.to_string()
    }

    fn dashboard_for_primary(
        model: &str,
        pid: u32,
        slots: &str,
        telemetry: String,
    ) -> DashboardData {
        let mut data = DashboardData::loading();
        let slots_value = serde_json::from_str::<Value>(slots).unwrap();
        data.status = fetched(serde_json::json!({
            "state": "running",
            "model": model,
            "pid": pid,
            "startup": {"state": "ready"},
        }));
        data.runtime = fetched(serde_json::json!({
            "primary": {"state": "running", "model": model, "pid": pid},
            "slots": slots_value,
            "slots_error": null,
        }));
        data.models = fetched(serde_json::json!({
            "models": [{"key": model, "alias": model, "context": 262_144}],
        }));
        data.telemetry = telemetry_of(telemetry);
        data
    }

    #[test]
    fn dashboard_generation_rejects_telemetry_from_another_launch() {
        let mut state = AppState::loading();
        let mut data =
            dashboard_for_primary("qwen3.8", 8022, "[]", performance_fixture().to_string());
        data.generation = Some(8);
        state.ingest(data);
        assert!(
            !state.performance.available,
            "generation 7 telemetry accepted in generation 8 dashboard"
        );
        assert_eq!(
            state.performance.error.as_ref().unwrap().code,
            PerformanceErrorCode::Resync
        );
    }

    #[cfg(unix)]
    #[test]
    fn dashboard_loading_and_refresh_include_normalized_telemetry() {
        assert_eq!(DashboardData::loading().telemetry, Fetch::NotFetched);

        let (_temp, socket) = temp_socket("telemetry");
        let listener = crate::platform::ipc::UnixListener::bind(&socket).unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let server_requests = std::sync::Arc::clone(&requests);
        let telemetry = performance_fixture().to_string();
        let expected_telemetry = telemetry.clone();
        let handle = std::thread::spawn(move || {
            for _ in 0..1 {
                let (mut stream, _) = listener.accept().unwrap();
                let request = read_test_http_request(&mut stream);
                let body = serde_json::json!({
                    "generation": 7, "status": {}, "models": {}, "runtime": {"slots": []},
                    "telemetry": serde_json::from_str::<Value>(&telemetry).unwrap(),
                    "events": {}, "gpu": {}, "context_probe": {}, "configuration": {},
                    "transition": {"state": "idle", "phase": "ready"},
                })
                .to_string();
                server_requests.lock_recover().push(request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        });

        let data = DashboardData::refresh(&socket);

        handle.join().unwrap();
        assert_eq!(data.telemetry, telemetry_of(&expected_telemetry));
        let requests = requests.lock_recover();
        let telemetry_request = requests
            .iter()
            .find(|request| request.starts_with("GET /dashboard "))
            .expect("telemetry request");
        assert!(telemetry_request.contains("\r\nX-Inference-Brain-Client: tui-poll\r\n"));
    }

    #[test]
    fn ingest_updates_data_and_raw_logs() {
        let mut state = AppState::loading();
        let mut data = DashboardData::loading();
        data.gpu = Fetch::from_body(
            r#"{"available":true,"gpu_utilization_pct":55,"memory_used_mib":4096}"#,
        );
        data.raw_logs = Fetch::from_body(r#"{"streams":[]}"#);

        state.ingest(data);

        assert_eq!(
            state.data.gpu,
            Fetch::from_body(
                r#"{"available":true,"gpu_utilization_pct":55,"memory_used_mib":4096}"#
            )
        );
        assert_eq!(state.raw_logs, Fetch::from_body(r#"{"streams":[]}"#));
    }

    #[test]
    fn ingest_parses_lifetime_telemetry_and_restores_registry_context_capacity() {
        let mut state = AppState::loading();
        let data = dashboard_for_primary("qwen3.8", 8022, "[]", performance_fixture().to_string());

        state.ingest(data);

        assert_eq!(state.performance.model.as_deref(), Some("qwen3.8"));
        assert_eq!(state.performance.averages.decode_tps, Some(82.4));
        assert_eq!(state.slot_overview.context_max, Some(262_144));
    }

    #[test]
    fn ingest_discards_runtime_slots_from_the_previous_primary() {
        let mut state = AppState::loading();
        let old_slots = r#"[{"id":0,"id_task":9,"is_processing":true,"n_prompt_tokens":100,"next_token":[{"n_decoded":12}]}]"#;
        let mut data = dashboard_for_primary(
            "model-a",
            101,
            old_slots,
            performance_for_primary("model-a", 202, 8, "decode", Some(80.0)),
        );
        data.status = Fetch::from_body(
            r#"{"state":"running","model":"model-a","pid":202,"startup":{"state":"ready"}}"#,
        );

        state.ingest(data);

        assert_eq!(state.slot_overview.active_slots, 0);
        assert!(state.slot_samples.is_empty());
        assert_eq!(
            runtime_params::runtime_slots_json(&state.data.runtime),
            "[]"
        );
        assert!(state.performance.available);
        assert_eq!(state.performance.model.as_deref(), Some("model-a"));
        assert_eq!(state.performance.pid, Some(202));
    }

    #[test]
    fn ingest_rejects_telemetry_from_a_different_primary() {
        let mut state = AppState::loading();
        let data = dashboard_for_primary(
            "model-a",
            101,
            "[]",
            performance_for_primary("model-b", 101, 8, "decode", Some(80.0)),
        );

        state.ingest(data);

        assert!(!state.performance.available);
        assert_eq!(
            state.performance.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::Resync)
        );
        assert_eq!(activity(&state).phase, InferencePhase::Unavailable);
    }

    #[test]
    fn ingest_rejects_an_older_generation_for_the_same_primary() {
        let mut state = AppState::loading();
        state.ingest(dashboard_for_primary(
            "model-a",
            101,
            "[]",
            performance_for_primary("model-a", 101, 9, "idle", None),
        ));
        assert_eq!(state.performance.lifecycle_generation, Some(9));

        state.ingest(dashboard_for_primary(
            "model-a",
            101,
            "[]",
            performance_for_primary("model-a", 101, 8, "decode", Some(80.0)),
        ));

        assert!(!state.performance.available);
        assert_eq!(
            state.performance.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::Resync)
        );
    }

    /// A llama.cpp slot decoding task `task`, `n_decoded` tokens in.
    fn decoding_slots(task: u64, n_decoded: u64) -> String {
        format!(
            r#"[{{"id":0,"id_task":{task},"is_processing":true,"n_prompt_tokens_processed":100,"next_token":[{{"n_decoded":{n_decoded}}}]}}]"#
        )
    }

    fn snapshot_at(daemon_ms: Option<u64>, slots: &str) -> DashboardData {
        let mut data = dashboard_for_primary(
            "model-a",
            101,
            slots,
            performance_for_primary("model-a", 101, 7, "decode", None),
        );
        data.generation = Some(7);
        data.sampled_at_ms = daemon_ms;
        data
    }

    #[test]
    fn the_slot_rate_is_measured_over_a_second_of_the_daemons_clock_and_kept_between() {
        let mut state = AppState::loading();
        let base = 1_790_000_000_000;
        // The first look has nothing to measure against.
        state.ingest(snapshot_at(Some(base), &decoding_slots(9, 1_000)));
        assert_eq!(state.slot_overview.tps, 0.0);
        // A second later on the daemon's clock, 290 tokens on: 290 tok/s.
        state.ingest(snapshot_at(Some(base + 1_000), &decoding_slots(9, 1_290)));
        assert!(
            (state.slot_overview.tps - 290.0).abs() < 1.0,
            "{}",
            state.slot_overview.tps
        );
        // A snapshot 100 ms after that carries 300 more tokens: not 3,000 tok/s, the rate stays.
        state.ingest(snapshot_at(Some(base + 1_100), &decoding_slots(9, 1_590)));
        assert!(
            (state.slot_overview.tps - 290.0).abs() < 1.0,
            "{}",
            state.slot_overview.tps
        );
        assert_eq!(
            state.slot_overview.generated_tokens,
            Some(1_590),
            "the counts are current"
        );
        // The next full second is measured from the last baseline, not from the short look:
        // 290 tokens over the second since the 1,290.
        state.ingest(snapshot_at(Some(base + 2_000), &decoding_slots(9, 1_580)));
        assert!(
            (state.slot_overview.tps - 290.0).abs() < 1.0,
            "{}",
            state.slot_overview.tps
        );
        // A short look at a new task has no rate to keep.
        state.ingest(snapshot_at(Some(base + 2_100), &decoding_slots(10, 40)));
        assert_eq!(state.slot_overview.tps, 0.0);
    }

    #[test]
    fn short_looks_are_judged_by_the_daemons_clock_not_by_when_they_arrived() {
        let mut state = AppState::loading();
        let base = 1_790_000_000_000;
        state.ingest(snapshot_at(Some(base), &decoding_slots(9, 1_000)));
        // Arriving one after the other, but a second apart on the daemon's clock: measured.
        state.ingest(snapshot_at(Some(base + 1_000), &decoding_slots(9, 1_300)));
        assert!(
            (state.slot_overview.tps - 300.0).abs() < 1.0,
            "{}",
            state.slot_overview.tps
        );
        // A daemon clock that stepped back is not trusted: the arrival time decides, and it
        // was a moment ago.
        state.ingest(snapshot_at(Some(base), &decoding_slots(9, 5_000)));
        assert!(
            (state.slot_overview.tps - 300.0).abs() < 1.0,
            "{}",
            state.slot_overview.tps
        );
    }

    #[test]
    fn without_a_daemon_clock_the_arrival_time_decides_and_short_looks_keep_the_rate() {
        let mut state = AppState::loading();
        state.slot_primary_identity = Some(PrimaryIdentity {
            model: "model-a".to_string(),
            pid: 101,
        });
        state.slot_samples = vec![SlotSample {
            id: 0,
            task: Some(9),
            is_processing: true,
            n_prompt_tokens_processed: 100,
            n_decoded: 10,
            sampled_at: crate::clock::instant_ago(Duration::from_secs(1)),
        }];
        state.data.generation = Some(7);
        state.ingest(snapshot_at(None, &decoding_slots(9, 40)));
        let first = state.slot_overview.tps;
        assert!((25.0..=35.0).contains(&first), "{first}");
        // Straight away again, with 1,000 more tokens: kept, not a spike.
        state.ingest(snapshot_at(None, &decoding_slots(9, 1_040)));
        assert_eq!(state.slot_overview.tps, first);
    }

    #[test]
    fn prompt_rate_anchor_holds_the_first_sample_while_one_task_keeps_running() {
        let started = crate::clock::instant_ago(Duration::from_secs(18));
        let first = SlotSample {
            id: 0,
            task: Some(7),
            is_processing: true,
            n_prompt_tokens_processed: 0,
            n_decoded: 0,
            sampled_at: started,
        };
        let later = SlotSample {
            n_prompt_tokens_processed: 6144,
            sampled_at: Instant::now(),
            ..first
        };

        let anchors =
            prompt_rate_anchors(std::slice::from_ref(&first), std::slice::from_ref(&later));

        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].n_prompt_tokens_processed, 0);
        assert_eq!(anchors[0].sampled_at, started);
    }

    #[test]
    fn prompt_rate_anchor_restarts_when_the_slot_moves_to_a_new_task() {
        let old = SlotSample {
            id: 0,
            task: Some(7),
            is_processing: true,
            n_prompt_tokens_processed: 6144,
            n_decoded: 0,
            sampled_at: crate::clock::instant_ago(Duration::from_secs(18)),
        };
        let fresh = SlotSample {
            task: Some(8),
            n_prompt_tokens_processed: 0,
            sampled_at: Instant::now(),
            ..old
        };

        let anchors = prompt_rate_anchors(std::slice::from_ref(&old), std::slice::from_ref(&fresh));

        assert_eq!(anchors[0].task, Some(8));
        assert_eq!(anchors[0].n_prompt_tokens_processed, 0);
    }

    #[test]
    fn prompt_rate_is_averaged_over_the_task_not_over_one_poll_burst() {
        // llama.cpp commits prompt tokens one 2048 batch at a time. Three batches
        // over 18 s is 341 tok/s; differencing consecutive polls would instead
        // credit the last 2048 to a single 1.5 s poll and report about 1365.
        let anchor = SlotSample {
            id: 0,
            task: Some(7),
            is_processing: true,
            n_prompt_tokens_processed: 0,
            n_decoded: 0,
            sampled_at: crate::clock::instant_ago(Duration::from_secs(18)),
        };
        let previous_poll = SlotSample {
            n_prompt_tokens_processed: 4096,
            sampled_at: crate::clock::instant_ago(Duration::from_millis(1500)),
            ..anchor
        };
        let slots = r#"[{"id":0,"n_ctx":131072,"is_processing":true,"id_task":7,"n_prompt_tokens":8192,"n_prompt_tokens_processed":6144,"n_prompt_tokens_cache":0,"next_token":[{"n_decoded":0}]}]"#;

        let overview = slot_overview(
            slots,
            Some(std::slice::from_ref(&previous_poll)),
            Some(std::slice::from_ref(&anchor)),
            true,
        );

        assert!(
            (300.0..380.0).contains(&overview.input_tps),
            "expected the task average near 341 tok/s, got {}",
            overview.input_tps
        );
    }

    #[test]
    fn slot_overview_reports_worker_counts_without_exposing_slot_ids() {
        let slots = r#"[{"id":0,"n_ctx":149504,"is_processing":false},{"id":1,"n_ctx":149504,"is_processing":true,"id_task":7,"n_prompt_tokens":101,"n_prompt_tokens_processed":100,"n_prompt_tokens_cache":0,"next_token":[{"n_decoded":1}]}]"#;

        let overview = slot_overview(slots, None, None, true);

        assert_eq!(overview.slot_count, 2);
        assert_eq!(overview.active_slots, 1);
        assert_eq!(overview.slot_id, Some(1));
    }

    #[test]
    fn slot_overview_extracts_context_and_generation_budget() {
        let slots = r#"[{"id":0,"n_ctx":150016,"speculative":false,"is_processing":true,"id_task":16414,"n_prompt_tokens":136466,"n_prompt_tokens_processed":36,"n_prompt_tokens_cache":135370,"params":{"max_tokens":32768},"next_token":[{"n_remain":31707,"n_decoded":1061}]}]"#;

        let overview = slot_overview(slots, None, None, false);

        assert_eq!(overview.phase, InferencePhase::Decode);
        assert_eq!(overview.slot_count, 1);
        assert_eq!(overview.active_slots, 1);
        assert_eq!(overview.context_used, Some(136466));
        assert_eq!(overview.context_max, Some(150016));
        assert_eq!(overview.input_cached_tokens, Some(135370));
        assert_eq!(overview.input_evaluated_tokens, Some(36));
        assert_eq!(overview.input_tokens, Some(135406));
        assert_eq!(overview.generated_tokens, Some(1061));
        assert_eq!(overview.remaining_tokens, Some(31707));
        assert_eq!(overview.input_tps, 0.0);
    }

    #[test]
    fn slot_input_tps_calculates_prompt_processing_delta() {
        let started = Instant::now();
        let previous = slot_samples(
            r#"[{"id":0,"is_processing":true,"id_task":7,"n_prompt_tokens_processed":10,"next_token":[{"n_decoded":0}]}]"#,
            started,
        );
        let current = slot_samples(
            r#"[{"id":0,"is_processing":true,"id_task":7,"n_prompt_tokens_processed":50,"next_token":[{"n_decoded":0}]}]"#,
            started + Duration::from_secs(2),
        );

        let processed = |slot: &SlotSample| slot.n_prompt_tokens_processed;
        assert_eq!(rate(&current[0], &previous[0], processed), Some(20.0));
        assert_eq!(
            rate(&current[0], &previous[0], |slot| slot.n_decoded),
            Some(0.0)
        );
    }

    #[test]
    fn slot_overview_treats_first_generated_token_as_output_activity() {
        let slots = r#"[{"id":0,"n_ctx":150016,"is_processing":true,"id_task":9,"n_prompt_tokens":8193,"n_prompt_tokens_processed":8192,"n_prompt_tokens_cache":0,"next_token":[{"n_remain":1023,"n_decoded":1}]}]"#;

        let overview = slot_overview(slots, None, None, true);

        assert_eq!(overview.phase, InferencePhase::Decode);
        assert_eq!(overview.generated_tokens, Some(1));
        assert_eq!(overview.tps, 0.0);
    }

    #[test]
    fn performance_overview_parses_normalized_lifecycle_contract() {
        let overview = parse_performance_overview(&telemetry_of(performance_fixture()));

        assert!(overview.available);
        assert!(!overview.stale);
        assert_eq!(overview.source, "llama-cpp-metrics");
        assert_eq!(overview.model.as_deref(), Some("qwen3.8"));
        assert_eq!(overview.pid, Some(8022));
        assert_eq!(overview.lifecycle_generation, Some(7));
        assert_eq!(overview.uptime_ms, Some(8_040_000));
        assert_eq!(overview.current.phase.as_deref(), Some("idle"));
        assert_eq!(overview.current.queued_requests, Some(2));
        assert_eq!(overview.totals.evaluated_prompt_tokens, Some(2_310_000));
        assert_eq!(overview.totals.generated_tokens, Some(84_200));
        assert_eq!(overview.averages.prompt_tps, Some(1479.9));
        assert_eq!(overview.averages.decode_tps, Some(82.4));
        assert_eq!(overview.averages.cache_reuse_ratio, Some(0.8696));
        assert_eq!(overview.averages.mtp_acceptance_ratio, Some(0.7302));
        assert_eq!(overview.error, None);
    }

    #[test]
    fn performance_overview_normalizes_loading_transport_and_payload_errors() {
        let loading = parse_performance_overview(&Fetch::NotFetched);
        assert!(!loading.available);
        assert_eq!(
            loading.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::Loading)
        );

        let transport = parse_performance_overview(&Fetch::Failed("disconnected".to_string()));
        assert!(!transport.available);
        assert_eq!(
            transport.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::Transport)
        );
        assert_eq!(
            transport.error.as_ref().map(|error| error.message.as_str()),
            Some("disconnected")
        );

        // A body that is not JSON is what the client could read of the daemon's words.
        let invalid = parse_performance_overview(&telemetry_of("not-json"));
        assert!(!invalid.available);
        assert_eq!(
            invalid.error.as_ref().map(|error| error.message.as_str()),
            Some("not-json")
        );

        let not_an_object = parse_performance_overview(&Fetch::Loaded(Value::from(3)));
        assert!(!not_an_object.available);
        assert_eq!(
            not_an_object.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::InvalidResponse)
        );
    }

    fn activity(state: &AppState) -> InferenceActivity {
        inference_activity(&state.slot_overview, &state.performance)
    }

    #[test]
    fn ninfer_current_phase_is_used_when_no_active_llama_slot_exists() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = slot_overview("[]", None, None, true);
        state.data.telemetry = telemetry_of(
            performance_fixture()
                .replace(
                    "\"source\":\"llama-cpp-metrics\"",
                    "\"source\":\"ninfer-request-log\"",
                )
                .replace("\"phase\":\"idle\"", "\"phase\":\"prefill\"")
                .replace("\"processing_requests\":0", "\"processing_requests\":1")
                .replace("\"prompt_tps\":null", "\"prompt_tps\":2048.0"),
        );
        state.performance = parse_performance_overview(&state.data.telemetry);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::PrefillWarmup);
        assert_eq!(activity.prompt_tps, Some(2048.0));
        assert_eq!(activity.decode_tps, None);
    }

    #[test]
    fn ninfer_processing_and_queued_phases_are_resolved_without_a_slot() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = slot_overview("[]", None, None, true);
        state.data.telemetry = telemetry_of(
            performance_fixture()
                .replace("\"phase\":\"idle\"", "\"phase\":\"processing\"")
                .replace("\"processing_requests\":0", "\"processing_requests\":1"),
        );
        state.performance = parse_performance_overview(&state.data.telemetry);
        assert_eq!(activity(&state).phase, InferencePhase::Processing);

        state.data.telemetry = telemetry_of(
            performance_fixture()
                .replace(
                    "\"source\":\"llama-cpp-metrics\"",
                    "\"source\":\"ninfer-request-log\"",
                )
                .replace("\"phase\":\"idle\"", "\"phase\":\"queued\""),
        );
        state.performance = parse_performance_overview(&state.data.telemetry);
        assert_eq!(activity(&state).phase, InferencePhase::Queued);
    }

    #[test]
    fn idle_llama_slots_override_retained_generation_in_old_daemon_telemetry() {
        let mut state = lifetime_telemetry_state();
        state.performance.current.phase = Some("decode".to_string());
        state.performance.current.processing_requests = Some(1);
        state.performance.current.queued_requests = Some(0);
        state.performance.current.decode_tps = Some(98.8);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Idle);
        assert_eq!(activity.decode_tps, None);
        assert_eq!(
            state.performance.averages.decode_tps,
            Some(82.4),
            "the lifetime average remains"
        );
    }

    #[test]
    fn llama_metrics_without_slots_never_present_averages_as_live_generation() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = unavailable_slot_overview();
        state.performance.current.phase = Some("decode".to_string());
        state.performance.current.processing_requests = Some(1);
        state.performance.current.decode_tps = Some(98.8);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Processing);
        assert_eq!(activity.decode_tps, None);
    }

    #[test]
    fn ninfer_idle_counts_override_retained_generation_in_old_daemon_telemetry() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = slot_overview("[]", None, None, true);
        state.performance.source = "ninfer-request-log".to_string();
        state.performance.current.phase = Some("decode".to_string());
        state.performance.current.processing_requests = Some(0);
        state.performance.current.queued_requests = Some(0);
        state.performance.current.decode_tps = Some(98.8);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Idle);
        assert_eq!(activity.decode_tps, None);
    }

    #[test]
    fn active_llama_slots_keep_phase_and_instantaneous_rate_precedence() {
        let mut state = lifetime_telemetry_state();
        state.data.telemetry = telemetry_of(
            performance_fixture()
                .replace(
                    "\"source\":\"llama-cpp-metrics\"",
                    "\"source\":\"ninfer-request-log\"",
                )
                .replace(
                    "\"available\":true,\"stale\":false",
                    "\"available\":true,\"stale\":true",
                )
                .replace("\"phase\":\"idle\"", "\"phase\":\"prefill\"")
                .replace("\"prompt_tps\":null", "\"prompt_tps\":2048.0"),
        );
        state.performance = parse_performance_overview(&state.data.telemetry);
        state.slot_overview = SlotOverview {
            phase: InferencePhase::Decode,
            slot_count: 1,
            active_slots: 1,
            slot_id: Some(0),
            task: Some(9),
            input_tokens: Some(12_288),
            input_cached_tokens: Some(4096),
            input_evaluated_tokens: Some(8192),
            input_tps: 1500.0,
            context_used: Some(12_300),
            context_max: Some(262_144),
            generated_tokens: Some(100),
            remaining_tokens: Some(1000),
            tps: 27.7,
        };

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Decode);
        assert_eq!(activity.decode_tps, Some(27.7));
        assert_eq!(activity.prompt_tps, None);
    }

    #[test]
    fn stale_ninfer_current_is_hidden_while_lifetime_averages_remain() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = slot_overview("[]", None, None, true);
        state.data.telemetry = telemetry_of(marked_stale(&performance_for_primary(
            "qwen3.8",
            8022,
            7,
            "decode",
            Some(80.0),
        )));
        state.performance = parse_performance_overview(&state.data.telemetry);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Unavailable);
        assert_eq!(activity.decode_tps, None);
        assert!(state.performance.stale);
        assert_eq!(state.performance.averages.decode_tps, Some(82.4));
        assert_eq!(
            state.performance.totals.evaluated_prompt_tokens,
            Some(2_310_000)
        );
        assert_eq!(state.performance.totals.generated_tokens, Some(84_200));
    }

    #[test]
    fn stale_loading_and_unavailable_telemetry_resolve_to_one_unavailable_phase() {
        let mut stale = lifetime_telemetry_state();
        stale.slot_overview = slot_overview("[]", None, None, true);
        stale.data.telemetry = telemetry_of(performance_fixture().replace(
            "\"available\":true,\"stale\":false",
            "\"available\":true,\"stale\":true",
        ));
        stale.performance = parse_performance_overview(&stale.data.telemetry);
        assert_eq!(activity(&stale).phase, InferencePhase::Unavailable);

        assert_eq!(
            activity(&AppState::loading()).phase,
            InferencePhase::Unavailable
        );

        let mut unavailable = lifetime_telemetry_state();
        unavailable.slot_overview = slot_overview("[]", None, None, true);
        unavailable.data.telemetry = telemetry_of(performance_fixture().replace(
            "\"available\":true,\"stale\":false",
            "\"available\":false,\"stale\":false",
        ));
        unavailable.performance = parse_performance_overview(&unavailable.data.telemetry);
        assert_eq!(activity(&unavailable).phase, InferencePhase::Unavailable);
    }

    #[test]
    fn concurrent_ninfer_rates_resolve_to_the_phase_and_only_its_own_rate() {
        let mut state = lifetime_telemetry_state();
        state.slot_overview = slot_overview("[]", None, None, true);
        state.performance.source = "ninfer-request-log".to_string();
        state.performance.current.processing_requests = Some(2);
        state.performance.current.phase = Some("decode".to_string());
        state.performance.current.prompt_tps = Some(321.5);
        state.performance.current.decode_tps = Some(64.25);

        let activity = activity(&state);

        assert_eq!(activity.phase, InferencePhase::Decode);
        assert_eq!(activity.decode_tps, Some(64.25));
        assert_eq!(
            activity.prompt_tps, None,
            "the other phase's rate is not shown"
        );
    }

    #[test]
    fn truncate_uses_terminal_cells_and_preserves_unicode_graphemes() {
        let cjk = truncate("AB模型", 5);
        let emoji = truncate("AB🚀CD", 5);
        let family = truncate("A👨‍👩‍👧‍👦BC", 4);
        let halfwidth_katakana = truncate("ｶﾞXYZ", 4);

        assert_eq!(cjk, "AB模…");
        assert_eq!(emoji, "AB🚀…");
        assert_eq!(family, "A👨‍👩‍👧‍👦…");
        assert_eq!(halfwidth_katakana, "ｶﾞX…");
        for (value, width) in [(cjk, 5), (emoji, 5), (family, 4), (halfwidth_katakana, 4)] {
            assert!(
                terminal_width(&value) <= width,
                "rendered text exceeded {width} terminal cells"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_worker_posts_a_mode_without_blocking_and_refuses_a_second_action() {
        let (_temp, socket) = temp_socket("mode");
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let listener = crate::platform::ipc::UnixListener::bind(&socket).unwrap();
        let server_requests = std::sync::Arc::clone(&requests);
        // The worker only posts /mode: the wake-triggered refresh happens in the background
        // worker, so the server expects a single request.
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_test_http_request(&mut stream);
            server_requests.lock_recover().push(request);
            thread::sleep(Duration::from_millis(200));
            let body = r#"{"ok":true}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let started = Instant::now();
        let mut worker = ActionWorker::new(socket);
        assert!(worker.start(PendingAction::Mode {
            mode: "fast".to_string(),
            preserve_thinking: true,
        }));
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "mode action blocked UI input"
        );
        assert!(!worker.is_idle());
        assert!(
            !worker.start(PendingAction::Stop),
            "conflicting action accepted"
        );

        handle.join().unwrap();
        let requests = requests.lock_recover();
        assert!(requests[0].starts_with("POST /mode "));
        assert!(requests[0].contains(r#"{"mode":"fast","preserve_thinking":true}"#));
        for _ in 0..100 {
            if worker.poll() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(worker.is_idle());
        let outcome = worker.take_outcome().expect("an outcome");
        assert_eq!(
            outcome.label(),
            "apply runtime mode fast (preserve thinking on)"
        );
        assert_eq!(outcome.result.unwrap(), r#"{"ok":true}"#);
    }

    #[test]
    fn slot_overview_reports_decode_when_counter_increases() {
        let previous = slot_samples(
            r#"[{"id":0,"is_processing":true,"id_task":7,"next_token":[{"n_decoded":40}]}]"#,
            crate::clock::instant_ago(Duration::from_secs(1)),
        );
        let current = r#"[{"id":0,"n_ctx":200192,"is_processing":true,"id_task":7,"next_token":[{"n_remain":20,"n_decoded":100}]}]"#;

        let overview = slot_overview(current, Some(&previous), None, true);

        assert_eq!(overview.phase, InferencePhase::Decode);
        assert!(overview.tps > 0.0);
    }

    #[test]
    fn slot_overview_does_not_calculate_speed_when_task_is_missing() {
        let previous = slot_samples(
            r#"[{"id":0,"is_processing":true,"next_token":[{"n_decoded":40}]}]"#,
            crate::clock::instant_ago(Duration::from_secs(1)),
        );
        let current = r#"[{"id":0,"n_ctx":200192,"is_processing":true,"next_token":[{"n_remain":20,"n_decoded":100}]}]"#;

        let overview = slot_overview(current, Some(&previous), None, true);

        assert_eq!(overview.phase, InferencePhase::Decode);
        assert_eq!(overview.tps, 0.0);
    }

    #[test]
    fn slot_overview_distinguishes_idle_starting_and_unavailable() {
        assert_eq!(
            slot_overview("[]", None, None, true).phase,
            InferencePhase::Idle
        );
        assert_eq!(
            slot_overview("[]", None, None, false).phase,
            InferencePhase::Starting
        );
        assert_eq!(
            slot_overview("error: connect failed", None, None, true).phase,
            InferencePhase::Unavailable
        );
    }

    #[test]
    fn parses_model_rows_and_marks_default() {
        let json = r#"{"default_model":"safe","models":[{"key":"safe","file":"safe.gguf","purpose":"fallback","context":153600,"kv":"K=q8_0,V=turbo4","hint":"safe brain","availability":"available","available":true,"local_path":"/models/safe.gguf"},{"key":"big","file":"big.gguf","purpose":"long","context":262144,"kv":"K=q8_0,V=turbo3","hint":"big brain","availability":"missing","available":false,"local_path":"/models/big.gguf"}]}"#;

        let models = parse_models(json);

        assert_eq!(models.len(), 2);
        assert_eq!(models[0].key, "safe");
        assert!(models[0].is_default);
        assert!(!models[1].is_default);
        assert_eq!(
            model_status(&models[0], &ModelRuntime::default()),
            ModelStatus::Ready
        );
        assert_eq!(
            model_status(&models[1], &ModelRuntime::default()),
            ModelStatus::Missing
        );
    }

    #[test]
    fn model_rows_parse_exact_capabilities_and_default_missing_arrays_to_empty() {
        let rows = parse_models(
            r#"{"models":[
                {"key":"vision","capabilities":["coding","reasoning","vision"]},
                {"key":"legacy"}
            ]}"#,
        );

        assert!(rows[0].supports_capability("vision"));
        assert!(rows[0].supports_capability("reasoning"));
        assert!(!rows[0].supports_capability("think"));
        assert!(rows[1].capabilities.is_empty());
    }

    #[test]
    fn model_rows_parse_profile_scoped_performance_history_and_keep_legacy_rows_unmeasured() {
        let rows = parse_models(
            r#"{"models":[
                {"key":"measured","performance_history":{"model":"measured","status":"measured","profile":{"id":"nvfp4-mtp","label":"NVFP4 + MTP","source":"active"},"history":{"prompt_tps":1234.5,"decode_tps":87.6,"prompt_tokens":12000,"decode_tokens":800,"prompt_seconds":9.72,"decode_seconds":9.13,"sessions":4,"last_used_ms":1750000000000},"other_profiles":2,"error":null}},
                {"key":"changed","performance_history":{"model":"changed","status":"profile-changed","profile":{"id":"new-profile","label":"New","source":"configured-default"},"history":null,"other_profiles":1,"error":null}},
                {"key":"legacy"},
                {"key":"malformed","performance_history":{"status":"measured","profile":"wrong","history":{"prompt_tps":"fast","sessions":-1}}}
            ]}"#,
        );

        assert_eq!(rows[0].performance_history.status, "measured");
        assert_eq!(
            rows[0].performance_history.profile.as_ref().unwrap().id,
            "nvfp4-mtp"
        );
        assert_eq!(
            rows[0]
                .performance_history
                .history
                .as_ref()
                .unwrap()
                .decode_tps,
            Some(87.6)
        );
        assert_eq!(rows[0].performance_history.other_profiles, 2);
        assert_eq!(rows[1].performance_history.status, "profile-changed");
        assert!(rows[1].performance_history.history.is_none());
        assert_eq!(rows[2].performance_history.status, "unmeasured");
        assert_eq!(rows[3].performance_history.status, "unmeasured");
    }

    #[test]
    fn model_runtime_states_distinguish_live_fallback_and_crash() {
        let models = parse_models(
            r#"{"default_model":"safe","models":[
                {"key":"safe","display_name":"Safe","alias":"safe","availability":"available","available":true},
                {"key":"big","display_name":"Big","alias":"big","availability":"available","available":true},
                {"key":"idle","display_name":"Idle","alias":"idle","availability":"available","available":true}
            ]}"#,
        );
        let runtime = parse_model_runtime(
            r#"{"state":"running","model":"safe","recovery":{"failed_model":"big","cause":"unexpected_exit","fallback_model":"safe"}}"#,
        );

        assert_eq!(model_status(&models[0], &runtime), ModelStatus::Fallback);
        assert_eq!(model_status(&models[1], &runtime), ModelStatus::Crashed);
        assert_eq!(model_status(&models[2], &runtime), ModelStatus::Ready);
    }

    #[test]
    fn model_runtime_states_cover_start_failure_live_remote_and_missing() {
        let models = parse_models(
            r#"{"models":[
                {"key":"live","availability":"available","available":true},
                {"key":"failed","availability":"available","available":true},
                {"key":"remote","availability":"remote","available":true},
                {"key":"missing","availability":"missing","available":false}
            ]}"#,
        );
        let recovery = parse_model_runtime(
            r#"{"state":"running","model":"live","recovery":{"failed_model":"failed","cause":"start_failure","fallback_model":"live"}}"#,
        );

        assert_eq!(model_status(&models[0], &recovery), ModelStatus::Fallback);
        assert_eq!(model_status(&models[1], &recovery), ModelStatus::Failed);
        assert_eq!(model_status(&models[2], &recovery), ModelStatus::Remote);
        assert_eq!(model_status(&models[3], &recovery), ModelStatus::Missing);

        let normal = parse_model_runtime(r#"{"state":"running","model":"live"}"#);
        assert_eq!(model_status(&models[0], &normal), ModelStatus::Live);
    }

    #[test]
    fn backend_missing_has_a_distinct_unavailable_status() {
        let models = parse_models(
            r#"{"models":[{"key":"backend","availability":"backend-missing","available":false,"artifact_available":true,"backend_executable":false}]}"#,
        );

        assert_eq!(
            model_status(&models[0], &ModelRuntime::default()),
            ModelStatus::BackendMissing
        );
    }

    #[test]
    fn malformed_or_inactive_recovery_does_not_create_false_runtime_states() {
        let models = parse_models(
            r#"{"models":[
                {"key":"safe","availability":"available","available":true},
                {"key":"big","availability":"available","available":true}
            ]}"#,
        );

        let malformed = parse_model_runtime("not json");
        assert_eq!(model_status(&models[0], &malformed), ModelStatus::Ready);

        let stopped = parse_model_runtime(
            r#"{"state":"stopped","model":"safe","recovery":{"failed_model":"big","cause":"unexpected_exit","fallback_model":"safe"}}"#,
        );
        assert_eq!(model_status(&models[0], &stopped), ModelStatus::Ready);
        assert_eq!(model_status(&models[1], &stopped), ModelStatus::Ready);
    }

    #[test]
    fn display_name_replaces_alias_list() {
        let models = parse_models(
            r#"{"models":[{"key":"flash","display_name":"Example Dense 3.8 · IQ4_XS · 262K","alias":"example-3.8-262k,example38-262k"}]}"#,
        );

        assert_eq!(
            models[0].display_name(),
            "Example Dense 3.8 · IQ4_XS · 262K"
        );
        assert!(!models[0].display_name().contains(','));
    }

    #[test]
    fn context_probe_start_label_warns_about_temporary_model_replacement() {
        let action = PendingAction::ContextProbeStart {
            model: "qwen".to_string(),
            profile: ProbeProfile::Quick,
        };

        assert_eq!(
            action.label(),
            "quick context probe for qwen; temporarily stops current primary"
        );
    }

    #[test]
    fn context_probe_bodies_use_tuned_model_profile() {
        assert_eq!(
            to_json(&tui_context_probe_estimate_request("qwen")),
            r#"{"model":"qwen","preset":"balanced"}"#
        );
        assert_eq!(
            to_json(&tui_context_probe_start_request("qwen", ProbeProfile::Deep)),
            r#"{"model":"qwen","preset":"balanced","profile":"deep"}"#
        );
    }

    /// A socket path inside a fresh directory; keep the `TempDir` while the socket is in use. Keep
    /// `label` short: a Unix socket address holds about 100 bytes.
    #[cfg(unix)]
    fn temp_socket(label: &str) -> (crate::testkit::TempDir, std::path::PathBuf) {
        let dir = crate::testkit::TempDir::new(label);
        let socket = dir.join("s");
        (dir, socket)
    }

    #[cfg(unix)]
    fn read_test_http_request(stream: &mut crate::platform::ipc::UnixStream) -> String {
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            let read = stream.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
            if request_body_complete(&request) {
                break;
            }
        }
        String::from_utf8(request).unwrap()
    }

    #[cfg(unix)]
    fn request_body_complete(request: &[u8]) -> bool {
        let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            return false;
        };
        let headers = String::from_utf8_lossy(&request[..header_end]);
        let content_length = headers
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        request.len() >= header_end + 4 + content_length
    }

    #[test]
    fn switch_body_escapes_model_key() {
        assert_eq!(
            SwitchRequest {
                model: "weird\"model".to_string(),
                preset: "balanced".to_string(),
                port: None,
                override_preflight: false,
            }
            .to_body(),
            "{\"model\":\"weird\\\"model\",\"preset\":\"balanced\"}"
        );
    }

    #[test]
    fn tui_uses_balanced_as_fixed_internal_model_profile() {
        assert_eq!(TUI_MODEL_PRESET, "balanced");
    }

    #[test]
    fn tui_switch_body_uses_tuned_model_profile() {
        assert_eq!(
            tui_switch_request("qwen").to_body(),
            "{\"model\":\"qwen\",\"preset\":\"balanced\"}"
        );
    }

    #[test]
    fn mode_body_includes_selected_runtime_mode() {
        assert_eq!(
            to_json(&tui_mode_request("deep", true)),
            "{\"mode\":\"deep\",\"preserve_thinking\":true}"
        );
    }

    #[test]
    fn switch_confirmation_only_mentions_model() {
        let action = PendingAction::Switch {
            model: "qwen".to_string(),
        };

        assert_eq!(action.label(), "switch to qwen");
    }

    #[test]
    fn refresh_worker_delivers_snapshots_and_honors_wake() {
        // Nonexistent socket: every endpoint returns an error string, but the
        // worker still produces complete snapshots.
        let socket = PathBuf::from("/tmp/inference-brain-test-no-such-socket.sock");
        let (wake_tx, data_rx) = spawn_refresh_worker(
            socket,
            Duration::from_secs(30),
            Duration::from_millis(40),
            Duration::from_secs(30),
        );

        let first = data_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial snapshot");
        assert!(matches!(first.status, Fetch::Failed(_)));
        assert!(matches!(first.telemetry, Fetch::Failed(_)));

        // Interval is 30s, so a second snapshot arriving quickly proves the
        // wake channel triggers an immediate poll.
        wake_tx.try_send(RefreshInterest::default()).unwrap();
        let second = data_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("wake-triggered snapshot");
        assert!(matches!(second.status, Fetch::Failed(_)));
        assert!(matches!(second.telemetry, Fetch::Failed(_)));

        // Dropping the receiver terminates the worker (send fails). No
        // assertion possible beyond not hanging: drop and let the test end.
        drop(data_rx);
    }
}
