//! The typed view model: everything a cockpit view renders, built once per snapshot.
//!
//! Renderers never see JSON. `ViewModel::build` reads the parts of the snapshot an [`AppState`]
//! holds (the status and the model list as the protocol's types, the rest as the daemon's JSON
//! documents, all decoded when the snapshot arrived) and hands back plain typed fields. Every
//! field the newer daemons add is optional: an absent one is `None` (or an empty list),
//! never a made-up zero, so an old daemon's payload builds the same model with less in it.

use super::gauge::{Aim, GaugeKind};
use super::loans::{self, Loan};
use crate::electricity::ElectricityTotals;
use crate::launch::params::launch_params_json;
use crate::protocol::energy::{ElectricityRateDto, EnergyCostDto, EnergyDto};
use crate::protocol::models::RuntimeModeProfile;
use crate::protocol::request_telemetry::RequestTelemetryDto;
use crate::protocol::status::{
    HolderDto, LoadProgressDto, ProcessState, RecoveryAction, StartupState, StatusDto,
    TransitionDto, TransitionPhase,
};
use crate::protocol::warnings::{StatusWarning, status_warnings};
use crate::runtime_modes::{
    PRESET_MODE_LABELS, known_profile, preserve_thinking_from_args, profile_mode_launch,
};
use crate::telemetry::{EventKind, EventSeverity};
use crate::tui::data::{
    InferenceActivity, inference_activity, model_rows, model_runtime, model_status,
};
use crate::tui::probe::context_probe_can_apply_value;
use crate::tui::runtime_params::{runtime_param_value, runtime_slot_params, runtime_value_label};
use crate::tui::{
    AppState, EnergyAnswer, Fetch, InferencePhase, ModelRow, ModelRuntime, ModelStatus,
};
use serde_json::Value;
use std::cmp::Reverse;

/// The whole screen's data at one instant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewModel {
    /// The wall clock this model was built at (Unix ms), so every age column is relative to
    /// one instant.
    pub now_ms: u64,
    pub header: Header,
    pub phase: Phase,
    /// `None` when the GPU could not be observed.
    pub gpu: Option<GpuView>,
    /// `None` while the backend's lifetime telemetry is unavailable.
    pub session: Option<SessionView>,
    /// What the daemon reads off the machine outside the GPU; empty on a daemon that reads
    /// nothing.
    pub host: HostView,
    /// Finished requests, newest first.
    pub recent: Vec<RecentRow>,
    pub window_1h: Option<Window1h>,
    /// On-disk models plus the loaded one: running first, then the most recently used.
    pub models: Vec<PickerRow>,
    /// Every model in the catalog, in the same order; `a` in the picker shows these.
    pub all_models: Vec<PickerRow>,
    /// What idle offers to load again: the on-disk model used most recently, or the first
    /// one when none has any history (the daemon publishes no last-model field).
    pub last_model: Option<PickerRow>,
    /// Newest first.
    pub events: Vec<EventRow>,
    pub last_event: Option<EventRow>,
    pub probe: ProbeView,
    /// The revision of the model list this payload carried, when the daemon says.
    pub models_revision: Option<u64>,
    /// MiB held by processes other than the model, a borrower's loan included: the card has that
    /// much less room either way. `0` when the GPU is unobserved: check `gpu` before judging
    /// whether a model fits.
    pub other_holders_mib: u64,
    /// What the tune pop-up shows: the loaded model's runtime parameters.
    pub tuning: Tuning,
    /// The daemon's fallback model, the target of the fallback confirm.
    pub fallback_model: Option<String>,
    /// The control calls the daemon has seen, newest first. Empty until the calls tab is
    /// opened and the requests are fetched.
    pub calls: Vec<CallRow>,
    /// The daemon's raw logs; not fetched until the logs tab is opened.
    pub logs: Logs,
    /// What the daemon's status says is wrong without the state word showing it; empty while
    /// nothing is.
    pub warnings: Vec<Warning>,
    /// Where the loaded model's request figures come from, why the engine gives none when it
    /// does not, and what the public port counted of its requests (T-094). The idle document
    /// from a daemon that says nothing.
    pub request_telemetry: RequestTelemetryDto,
    /// The daemon's energy component: the tariff in force, the sources it reads, and whether
    /// its ledger can keep them; `None` from a daemon that has no ledger.
    pub energy: Option<EnergyDto>,
    /// The energy history the refresh worker fetched while the ENERGY overlay is open, with
    /// the query it was asked for; `NotFetched` until it is, and the last answer is kept while
    /// the query is unchanged.
    pub energy_history: Fetch<EnergyAnswer>,
}

/// A warning the status document carries: a readiness deadline that passed while the model
/// keeps loading, or a lifecycle worker that has panicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Warning {
    /// The word on the header's badge.
    pub badge: &'static str,
    /// The sentence the NOW section says.
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Header {
    pub model: Option<String>,
    /// The model's display name, or its key when the catalog has none.
    pub display: Option<String>,
    pub backend: Option<String>,
    /// The configured context length in tokens.
    pub context: Option<u64>,
    /// The runtime mode label (`deep`, `coding`, ...).
    pub mode: Option<String>,
    /// Whether the model was launched with reasoning on; `None` when it has no such switch.
    pub think: Option<bool>,
    pub uptime_ms: Option<u64>,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Phase {
    /// Nothing has been fetched yet: the first snapshot is still on its way.
    Connecting,
    /// A request is in flight.
    Running(NowLive),
    /// A model is up and serving, and nothing is in flight.
    Ready,
    /// A model is starting, or a switch is under way (saving the cache, stopping, ...).
    Loading(Loading),
    /// The GPU is not inference': a client holds the lease, or the lease has ended and the
    /// model waits for the card to settle before it reloads.
    Lent(Lent),
    Crashed(Crash),
    /// No model, no lease, no crash.
    Idle,
    /// The daemon cannot be reached; carries what the client saw, which may be empty.
    Disconnected(String),
    /// The daemon answered, but its status could not be read: it is there and the cockpit
    /// cannot tell what it is doing. Carries why. The model list and the actions stay on; the
    /// daemon says what it will do with them.
    Unreadable(String),
}

impl Phase {
    /// Whether a request is being read or generated right now, which is when the numbers on
    /// screen move and the cockpit asks the daemon for them faster. A queued request is
    /// waiting, not moving.
    pub(crate) fn is_generating(&self) -> bool {
        matches!(self, Phase::Running(now) if now.phase != LivePhase::Queued)
    }

    /// The big number of the NOW section, while a request is in flight.
    pub(crate) fn big_number(&self) -> Option<Aim> {
        match self {
            Phase::Running(now) => now.big_number(),
            _ => None,
        }
    }
}

/// What is happening now. The token counts and the context come from the backend's slots,
/// so a backend without slots leaves them `None`; the rates are the backend's live ones.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NowLive {
    pub phase: LivePhase,
    pub slot: Option<u64>,
    pub task: Option<u64>,
    /// Requests being worked on and waiting, as the backend counts them.
    pub processing: Option<u64>,
    pub queued: Option<u64>,
    /// Live decode speed; `None` until one has been measured.
    pub decode_tps: Option<f64>,
    /// Live prompt speed; only known while the prompt is being read.
    pub prompt_tps: Option<f64>,
    /// Session averages, for when there is no live rate yet.
    pub avg_decode_tps: Option<f64>,
    pub avg_prompt_tps: Option<f64>,
    /// The request's whole prompt, and how much of it is behind us (cached plus evaluated).
    pub prompt_total: Option<u64>,
    pub prompt_done: Option<u64>,
    pub prompt_cached: Option<u64>,
    pub prompt_evaluated: Option<u64>,
    /// Share of the prompt served from the cache.
    pub cache_pct: Option<f64>,
    pub output_generated: Option<u64>,
    pub output_remaining: Option<u64>,
    /// The slot's tokens in the context: the prompt plus what is generated so far.
    pub context_used: Option<u64>,
    pub context_max: Option<u64>,
    /// Session-wide share of drafted tokens the model accepted.
    pub draft_accept_pct: Option<f64>,
}

impl NowLive {
    /// The number the screen draws big, and what it is: the prompt speed while the prompt is
    /// read, the decode speed while tokens are generated, the session average while no live
    /// rate is known yet, and nothing for a queued request or an unknown rate.
    pub(crate) fn big_number(&self) -> Option<Aim> {
        match self.phase {
            LivePhase::Prefill => self.prompt_tps.map(|tps| (GaugeKind::Prompt, tps)),
            LivePhase::Queued => None,
            LivePhase::Decode | LivePhase::Processing => self
                .decode_tps
                .map(|tps| (GaugeKind::Decode, tps))
                .or_else(|| self.avg_decode_tps.map(|tps| (GaugeKind::Average, tps))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LivePhase {
    Queued,
    Prefill,
    Decode,
    /// In flight, but the backend does not say which part.
    Processing,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Loading {
    /// The model being started; `status.model` is empty while a switch is under way.
    pub target: Option<String>,
    /// The daemon's transition phase (`Unknown` for a phase this build has no word for).
    pub transition_phase: Option<TransitionPhase>,
    /// The startup state as the daemon publishes it (`Unknown` for a state this build has no
    /// word for). Absent until a process has been launched.
    pub state: Option<StartupState>,
    pub elapsed_ms: Option<u64>,
    /// The startup's own error, when it has one.
    pub error: Option<String>,
    /// Absent when the daemon cannot say how far the weights are.
    pub progress: Option<LoadProgress>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LoadProgress {
    pub vram_mib: Option<u64>,
    /// The model's recorded peak; absent when it has never been measured.
    pub expected_mib: Option<u64>,
    pub read_bytes: Option<u64>,
    pub read_bytes_per_s: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lent {
    /// The first (oldest) lease; `more_holders` counts the others. `None` when no client
    /// holds the GPU: the lease has ended and `reload` says what the model waits for.
    pub holder: Option<String>,
    pub pid: Option<u32>,
    pub reason: Option<String>,
    pub since_ms: Option<u64>,
    pub more_holders: usize,
    /// Every client that holds a lease, oldest first, by name (`a client` when it gave none).
    /// Empty while only the reload is pending: nobody holds the GPU then.
    pub holders: Vec<String>,
    /// VRAM free right now.
    pub free_mib: Option<u64>,
    /// The reload waiting for the card to settle. Present only after the last lease has
    /// ended (`status.lease.resume`), never while a client still holds the GPU.
    pub reload: Option<Reload>,
    /// What the clients that hold a lease hold of the card together: the processes the daemon
    /// attributes to them (`lease_holder`). `None` when the card is not observed or none is
    /// attributed.
    pub held_mib: Option<u64>,
    /// The key of the model the daemon was last asked for, while a client holds the GPU and none
    /// of the daemon's own models is loaded: a record, shown apart as "not loaded", never the
    /// identity of what is on the card. `None` when the daemon's model is loaded, nobody holds the
    /// GPU, or it was asked for none.
    pub last_requested: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reload {
    pub model: Option<String>,
    /// How much VRAM must be free before the model starts.
    pub need_mib: Option<u64>,
    /// VRAM free at the daemon's last look.
    pub free_mib: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Crash {
    pub model: Option<String>,
    /// The daemon's recovery cause (`unexpected_exit`; `unknown` for a cause this build has no
    /// word for); absent when the status holds no recovery.
    pub reason: Option<String>,
    /// How the process ended, as its exit event reports it (`signal: 9 (SIGKILL)`).
    pub exit: Option<String>,
    pub at_ms: Option<u64>,
    /// The HTTP wrapper survives and can reload its engine on the next request.
    pub reload_on_request: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GpuView {
    pub name: Option<String>,
    pub used_mib: Option<u64>,
    pub total_mib: Option<u64>,
    pub free_mib: Option<u64>,
    /// VRAM the model process group holds.
    pub model_mib: Option<u64>,
    /// The largest three processes that are neither the model nor a loan, biggest first.
    pub others: Vec<Holder>,
    /// What the rest of the non-model processes hold together.
    pub others_rest_mib: u64,
    /// What each lease holder holds: the sum of the processes marked as its own. They are not
    /// among `others`.
    pub loans: Vec<Loan>,
    pub power_w: Option<f64>,
    pub power_limit_w: Option<f64>,
    pub temp_c: Option<f64>,
    /// `None` on a daemon that does not sample clocks.
    pub clocks: Option<Clocks>,
    /// Why the card is not at full speed (`power_cap`, `thermal`, `idle`, ...).
    pub throttle: Vec<String>,
    pub util_pct: Option<f64>,
    /// The board's cumulative energy counter, for energy per token.
    pub energy_mj: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Holder {
    pub name: Option<String>,
    pub mib: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Clocks {
    pub graphics_mhz: Option<u64>,
    pub memory_mhz: Option<u64>,
}

/// Counters since the model was loaded.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SessionView {
    pub generated: Option<u64>,
    /// Prompt tokens the backend evaluated, and the ones it took from its cache.
    pub evaluated: Option<u64>,
    pub cached: Option<u64>,
    pub cached_pct: Option<f64>,
    pub avg_decode_tps: Option<f64>,
    /// Only when the backend reports a request counter.
    pub requests: Option<u64>,
    /// Board energy since the model loaded.
    pub energy_j: Option<f64>,
    /// The CPU package's energy since the model loaded: the whole package, every process.
    /// Absent when the daemon has no CPU source.
    pub cpu_energy_j: Option<f64>,
    /// The part of the board's energy that went through it while a request was in flight. Absent
    /// until a request has finished, and for a backend that does not time its requests.
    pub active_energy_j: Option<f64>,
    /// The package's over the same windows; absent where the board's is, and where the package
    /// had no reading for one of them.
    pub cpu_active_energy_j: Option<f64>,
    /// Matched request energy and output across this model/runtime profile's history. Older
    /// daemons may supply only the current launch's matched totals. Legacy energy/token
    /// counters cannot establish matching coverage and never fill this field.
    pub electricity: Option<ElectricityTotals>,
    /// What the launch has used since the load, at the daemon's tariff: the run's cost the
    /// SESSION line shows instead of pricing joules itself. Absent without a tariff.
    pub cost_since_load: Option<EnergyCostDto>,
    /// The token-weighted rate the daemon computed from the matched evidence, with its
    /// qualifiers; absent without evidence.
    pub rate: Option<ElectricityRateDto>,
}

/// The daemon's host readings.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HostView {
    /// The CPU package's power draw right now.
    pub cpu_power_w: Option<f64>,
    /// Where the CPU readings come from (`rapl`, `hwmon`); absent without a source.
    pub cpu_source: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecentRow {
    pub ended_ms: u64,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub ttft_ms: Option<u64>,
    pub decode_tps: Option<f64>,
    pub duration_ms: u64,
    /// Inferred from sampled state instead of the backend's own account of the request.
    pub approximate: bool,
}

/// How the last hour divided between prefill, decode and idle.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window1h {
    pub seconds: f64,
    pub prefill_pct: Option<f64>,
    pub decode_pct: Option<f64>,
    pub idle_pct: Option<f64>,
    pub energy_j: Option<f64>,
    pub generated: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PickerRow {
    pub key: String,
    pub name: String,
    pub status: ModelStatus,
    /// The loaded model, whether or not it fell back to it.
    pub running: bool,
    pub available: bool,
    pub decode_tps: Option<f64>,
    pub prompt_tps: Option<f64>,
    /// Raw historical request electricity for this row's active or configured runtime profile.
    pub electricity: Option<ElectricityTotals>,
    /// The energy of a million of the row's answer tokens, priced by the daemon at its tariff
    /// when it has one: the cost column of the comparison. Absent without evidence.
    pub rate: Option<ElectricityRateDto>,
    pub context: Option<u64>,
    /// The model's recorded VRAM peak; absent when it has never been measured.
    pub peak_vram_mib: Option<u64>,
    /// What a model that has never run is expected to need: the daemon's estimate from its
    /// weights on disk (`launch::estimate`); only set while there is no peak.
    pub estimate_mib: Option<u64>,
    /// The weights on disk, in MiB, when the daemon says.
    pub weights_mib: Option<u64>,
    pub vision: bool,
    pub think: bool,
    pub last_used_ms: Option<u64>,
}

impl PickerRow {
    /// The VRAM the model needs: its recorded peak, else the estimate from its weights. The
    /// flag says it is the estimate.
    pub(crate) fn need_mib(&self) -> Option<(u64, bool)> {
        self.peak_vram_mib
            .map(|mib| (mib, false))
            .or_else(|| self.estimate_mib.map(|mib| (mib, true)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EventRow {
    pub id: Option<u64>,
    pub timestamp_ms: Option<u64>,
    pub severity: EventSeverity,
    /// The word the daemon wrote, shown as it came.
    pub kind: String,
    /// `kind`, when this build knows the word.
    pub known_kind: Option<EventKind>,
    pub message: String,
    pub model: Option<String>,
    pub pid: Option<u32>,
    pub duration_ms: Option<u64>,
}

/// The loaded model's runtime parameters, for the tune pop-up.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tuning {
    /// The table of runtime modes the daemon publishes for the loaded model; `None` for a model
    /// that names none, or while nothing is loaded.
    pub mode_profile: Option<RuntimeModeProfile>,
    /// Sampling and launch parameters the runtime reports, in display order; one it does
    /// not report is left out.
    pub params: Vec<RuntimeParam>,
    /// What each runtime mode would set, from the table of the loaded model's profile (the
    /// preset table for a model that has none). Empty for a profile this build has no table for,
    /// such as one the catalog declared as data: the cockpit shows no values it does not know.
    pub modes: Vec<ModePreview>,
    /// Whether the model was launched keeping its thinking in the history; `None` when its
    /// arguments say nothing.
    pub preserve_thinking: Option<bool>,
}

/// One runtime mode's sampling parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModePreview {
    pub mode: &'static str,
    /// In [`RUNTIME_PARAMS`] order; a parameter the mode does not set is left out.
    pub params: Vec<(&'static str, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RuntimeParam {
    pub name: &'static str,
    pub value: String,
    /// The live slot's value, not the launch default.
    pub live: bool,
}

/// One control call the daemon has served.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CallRow {
    pub id: Option<u64>,
    pub timestamp_ms: Option<u64>,
    pub method: Option<String>,
    pub path: Option<String>,
    pub status: Option<u64>,
    pub duration_ms: Option<u64>,
}

/// The daemon's raw logs, as far as they have been fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Logs {
    /// Not fetched: the logs tab has not been open, or its first answer is on the way.
    #[default]
    NotLoaded,
    /// The fetch failed; carries the client's words.
    Failed(String),
    Loaded(LogsView),
}

/// The four log streams, in the order of [`LOG_STREAMS`], oldest line first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LogsView {
    pub streams: [Vec<LogLine>; 4],
    /// Older lines the daemon left out to stay under its response limit.
    pub dropped_lines: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogLine {
    pub timestamp_ms: Option<u64>,
    pub text: String,
}

/// The streams the daemon keeps: which process wrote them, and to what.
pub(crate) const LOG_STREAMS: [(&str, &str); 4] = [
    ("model", "stderr"),
    ("model", "stdout"),
    ("approval", "stderr"),
    ("approval", "stdout"),
];

/// How many of a stream's newest lines the model keeps.
const LOG_LINE_LIMIT: usize = 400;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ProbeView {
    pub estimate: Option<ProbeEstimate>,
    pub active: Option<ProbeActive>,
    pub last: Option<ProbeResult>,
    pub output_root: Option<String>,
    /// The last result may be applied: no probe is running and it recommends a context.
    pub can_apply: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProbeEstimate {
    pub model: Option<String>,
    pub confidence: Option<String>,
    pub estimated_context: Option<u64>,
    pub configured_context: Option<u64>,
    pub metadata_context: Option<u64>,
    pub safety_margin_mib: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProbeActive {
    pub id: Option<u64>,
    pub model: Option<String>,
    pub profile: Option<String>,
    pub status: Option<String>,
    pub current_context: Option<u64>,
    pub completed_cases: Option<u64>,
    pub ok_cases: Option<u64>,
    pub failed_cases: Option<u64>,
    pub last_case_context: Option<u64>,
    pub last_reported_context: Option<u64>,
    pub last_case_status: Option<String>,
    pub output_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProbeResult {
    pub id: Option<u64>,
    pub model: Option<String>,
    pub status: Option<String>,
    pub recommended_context: Option<u64>,
    pub output_dir: Option<String>,
    pub rows: Vec<ProbeRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProbeRow {
    pub requested_context: Option<u64>,
    pub reported_context: Option<u64>,
    pub status: Option<String>,
    pub ready_model_mib: Option<u64>,
    pub after_model_mib: Option<u64>,
    pub decode_tps: Option<f64>,
    pub draft_acceptance: Option<String>,
}

/// How many events the model keeps.
const EVENT_LIMIT: usize = 40;

pub(super) fn get_u64(value: &Value, key: &str) -> Option<u64> {
    value.get(key)?.as_u64()
}

fn get_f64(value: &Value, key: &str) -> Option<f64> {
    value.get(key)?.as_f64().filter(|number| number.is_finite())
}

pub(super) fn get_str(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

fn get_pid(value: &Value, key: &str) -> Option<u32> {
    u32::try_from(get_u64(value, key)?).ok()
}

/// A JSON object, or `None` for null, absent and anything else.
fn object(value: &Value) -> Option<&Value> {
    value.is_object().then_some(value)
}

impl ViewModel {
    /// Builds the model from the parts of the snapshot `state` holds. They were decoded when
    /// the snapshot arrived; the slot overview and the identity-guarded performance overview
    /// `ingest` already computed are reused, so telemetry that belongs to another model
    /// lifecycle shows nothing here either.
    pub(in crate::tui) fn build(state: &AppState, now_ms: u64) -> ViewModel {
        let data = &state.data;
        let runtime = data.runtime.loaded();
        let telemetry = data.telemetry.loaded();

        let rows = model_rows(&data.models);
        let (all_models, models_on_disk) = picker_rows(&rows, &model_runtime(&data.status));
        let last_model = last_model(&models_on_disk);

        let holders = data
            .status
            .loaded()
            .map_or(&[][..], |status| status.lease.holders.as_slice());
        let (gpu_view, other_holders_mib) = data
            .gpu
            .loaded()
            .and_then(|gpu| gpu_view(gpu, holders))
            .map_or((None, 0), |(view, others)| (Some(view), others));
        let events = events_view(data.events.loaded());
        // The lifetime telemetry is trusted only when the identity guard accepted it.
        let trusted_telemetry = telemetry.filter(|_| state.performance.available);

        let phase = phase(&Snapshot {
            state,
            status: &data.status,
            transition: data.transition.loaded(),
            events: &events,
            gpu: gpu_view.as_ref(),
        });
        let loading = matches!(phase, Phase::Loading(_));
        let status = data.status.loaded();
        ViewModel {
            now_ms,
            header: header(state, status, runtime, &rows),
            phase,
            gpu: gpu_view,
            session: session_view(state, trusted_telemetry),
            host: host_view(data.host.as_ref()),
            recent: recent_rows(trusted_telemetry),
            window_1h: trusted_telemetry.and_then(window_1h),
            models: models_on_disk,
            all_models,
            last_model,
            last_event: events.first().cloned(),
            events,
            probe: probe_view(data.context_probe.loaded()),
            models_revision: data.models_revision,
            other_holders_mib,
            tuning: tuning(runtime, &rows),
            fallback_model: status.and_then(|status| text(&status.fallback_model)),
            calls: call_rows(data.requests.loaded()),
            logs: logs_view(&state.raw_logs),
            warnings: warnings(status, loading),
            request_telemetry: status
                .map(|status| status.request_telemetry.clone())
                .unwrap_or_default(),
            energy: energy_view(data.energy.as_ref()),
            energy_history: state.energy_history.clone(),
        }
    }
}

/// The dashboard's `energy` component, decoded once: the tariff in force, the sources and the
/// ledger's persistence. `None` when the daemon sends no component, or one that is not the
/// document it should be.
fn energy_view(energy: Option<&Value>) -> Option<EnergyDto> {
    let energy = energy.filter(|part| part.is_object())?;
    serde_json::from_value(energy.clone()).ok()
}

/// The status document's warnings (see [`status_warnings`]). A deadline that has passed only
/// counts while a model is loading: once it is ready, or stopped, crashed or lent, the
/// daemon's startup document may still carry it, but nothing is late any more.
fn warnings(status: Option<&StatusDto>, loading: bool) -> Vec<Warning> {
    let Some(status) = status else {
        return Vec::new();
    };
    status_warnings(status)
        .into_iter()
        .filter(|warning| loading || *warning != StatusWarning::DeadlineExceeded)
        .map(|warning| Warning {
            badge: warning.badge(),
            text: warning.to_string(),
        })
        .collect()
}

/// What `phase` decides from.
struct Snapshot<'a> {
    state: &'a AppState,
    status: &'a Fetch<StatusDto>,
    transition: Option<&'a TransitionDto>,
    events: &'a [EventRow],
    gpu: Option<&'a GpuView>,
}

/// The decision order: connecting, disconnected or unreadable, lent, crashed, loading, then
/// running or ready, else idle. A lease outranks a crash because taking one leaves `recovery` set.
fn phase(snapshot: &Snapshot) -> Phase {
    let Snapshot {
        state,
        status,
        transition,
        events,
        gpu,
    } = *snapshot;
    let status = match status {
        Fetch::Loaded(status) => status,
        Fetch::NotFetched => return Phase::Connecting,
        Fetch::Failed(message) => return Phase::Disconnected(message.trim().to_string()),
        Fetch::Unreadable(message) => return Phase::Unreadable(message.trim().to_string()),
    };
    if let Some(lent) = lent(status, transition, gpu) {
        return Phase::Lent(lent);
    }
    if status
        .recovery
        .as_ref()
        .is_some_and(|recovery| recovery.action == RecoveryAction::StayedStopped)
        || status.state == ProcessState::Crashed
    {
        return Phase::Crashed(crash(status, events));
    }
    if status.is_loading_in(transition) {
        return Phase::Loading(loading(status, transition));
    }
    if status.state != ProcessState::Running {
        return Phase::Idle;
    }
    let activity = inference_activity(&state.slot_overview, &state.performance);
    match activity.phase {
        InferencePhase::Queued
        | InferencePhase::PrefillWarmup
        | InferencePhase::Processing
        | InferencePhase::Decode => Phase::Running(now_live(state, &activity)),
        InferencePhase::Idle | InferencePhase::Starting | InferencePhase::Unavailable => {
            Phase::Ready
        }
    }
}

/// The text, unless it is empty: the daemon writes `""` for a name it does not have.
fn text(word: &str) -> Option<String> {
    (!word.is_empty()).then(|| word.to_owned())
}

/// [`text`] of a name that may be `null`.
fn optional_text(word: Option<&String>) -> Option<String> {
    word.and_then(|word| text(word))
}

fn loading(status: &StatusDto, transition: Option<&TransitionDto>) -> Loading {
    let startup = status.startup.as_ref();
    Loading {
        target: transition
            .and_then(|transition| optional_text(transition.requested_model.as_ref())),
        transition_phase: transition.map(|transition| transition.phase),
        state: startup.map(|startup| startup.state),
        elapsed_ms: startup.map(|startup| startup.elapsed_ms),
        error: startup.and_then(|startup| optional_text(startup.last_error.as_ref())),
        progress: startup
            .and_then(|startup| startup.progress.as_ref())
            .and_then(load_progress),
    }
}

fn load_progress(progress: &LoadProgressDto) -> Option<LoadProgress> {
    let parsed = LoadProgress {
        vram_mib: progress.vram_mib,
        expected_mib: progress.expected_mib,
        read_bytes: progress.read_bytes,
        read_bytes_per_s: progress.read_bytes_per_s,
    };
    (parsed.vram_mib.is_some() || parsed.read_bytes.is_some()).then_some(parsed)
}

/// The GPU is not inference': a client holds a lease, or every lease has ended and the model
/// waits for the card to settle (`lease.resume`). The daemon never reports both at once.
fn lent(
    status: &StatusDto,
    transition: Option<&TransitionDto>,
    gpu: Option<&GpuView>,
) -> Option<Lent> {
    let holders = status.lease.holders.as_slice();
    let reload = status.lease.resume.as_ref().map(|resume| Reload {
        model: text(&resume.model),
        // A model needs some VRAM: the `0` a missing figure reads as says nothing.
        need_mib: Some(resume.need_mib).filter(|mib| *mib > 0),
        free_mib: resume.free_mib,
    });
    if holders.is_empty() && reload.is_none() {
        return None;
    }
    let first = holders.first();
    // The first lease stops the daemon's own model and names the one its end brings back
    // (`lease.restores`). With no model loaded and none to restore, the card is the borrower's and
    // what the daemon was last asked for is only a record.
    let borrower_holds = !holders.is_empty()
        && optional_text(status.model.as_ref()).is_none()
        && optional_text(status.lease.restores.as_ref()).is_none();
    Some(Lent {
        holder: first.and_then(|first| text(&first.holder)),
        pid: first.map(|first| first.pid).filter(|pid| *pid != 0),
        reason: first.and_then(|first| optional_text(first.reason.as_ref())),
        since_ms: first.map(|first| first.since_ms),
        more_holders: holders.len().saturating_sub(1),
        holders: holders
            .iter()
            .map(|holder| text(&holder.holder).unwrap_or_else(|| "a client".to_string()))
            .collect(),
        free_mib: gpu.and_then(|gpu| gpu.free_mib),
        reload: reload.filter(|_| holders.is_empty()),
        held_mib: gpu
            .map(|gpu| gpu.loans.iter().map(|loan| loan.mib).sum::<u64>())
            .filter(|mib| *mib > 0),
        last_requested: borrower_holds
            .then(|| loans::last_requested(status, transition))
            .flatten(),
    })
}

/// The newest exit event names how the process ended: its message ends in `status=...`.
fn crash(status: &StatusDto, events: &[EventRow]) -> Crash {
    let model = optional_text(status.model.as_ref());
    if status.startup_state() == Some(StartupState::Unavailable) {
        let event = events.iter().find(|event| {
            event.known_kind == Some(EventKind::BackendUnavailable)
                && (model.is_none() || event.model == model)
        });
        return Crash {
            model,
            reason: Some("native engine unavailable".to_string()),
            exit: status
                .startup
                .as_ref()
                .and_then(|startup| optional_text(startup.last_error.as_ref())),
            at_ms: event.and_then(|event| event.timestamp_ms),
            reload_on_request: true,
        };
    }
    let recovery = status.recovery.as_ref();
    // The daemon writes `unknown` when it could not tell which model died: that is no name.
    let failed = recovery
        .and_then(|recovery| text(&recovery.failed_model))
        .filter(|model| model != "unknown");
    let exit_event = events.iter().find(|event| {
        event.known_kind == Some(EventKind::ModelExitedUnexpected)
            && (failed.is_none() || event.model == failed)
    });
    Crash {
        model: failed.or_else(|| exit_event.and_then(|event| event.model.clone())),
        reason: recovery.map(|recovery| recovery.cause.to_string()),
        exit: exit_event
            .and_then(|event| event.message.rsplit_once("status="))
            .map(|(_, exit)| exit.trim().to_string())
            .filter(|exit| !exit.is_empty()),
        at_ms: exit_event.and_then(|event| event.timestamp_ms),
        reload_on_request: false,
    }
}

fn now_live(state: &AppState, activity: &InferenceActivity) -> NowLive {
    let slots = &state.slot_overview;
    let performance = &state.performance;
    // Token counts and the context exist only where the backend has slots.
    let in_slot = slots.slot_count > 0 && slots.active_slots > 0;
    let slot = |value: Option<u64>| value.filter(|_| in_slot);
    let counted = performance.available && !performance.stale;
    let prompt_total = slot(slots.context_used.or(slots.input_tokens));
    let prompt_done =
        slot(slots.input_tokens).map(|done| prompt_total.map_or(done, |total| done.min(total)));
    let prompt_cached = slot(slots.input_cached_tokens);
    let output_generated = slot(slots.generated_tokens);
    let cache_pct = prompt_cached
        .zip(prompt_total)
        .filter(|(_, total)| *total > 0)
        .map(|(cached, total)| cached as f64 * 100.0 / total as f64);
    NowLive {
        phase: match activity.phase {
            InferencePhase::Queued => LivePhase::Queued,
            InferencePhase::PrefillWarmup => LivePhase::Prefill,
            InferencePhase::Decode => LivePhase::Decode,
            _ => LivePhase::Processing,
        },
        slot: slot(slots.slot_id),
        task: slot(slots.task),
        processing: performance.current.processing_requests.filter(|_| counted),
        queued: performance.current.queued_requests.filter(|_| counted),
        decode_tps: activity.decode_tps,
        prompt_tps: activity.prompt_tps,
        avg_decode_tps: performance.averages.decode_tps.filter(|_| counted),
        avg_prompt_tps: performance.averages.prompt_tps.filter(|_| counted),
        prompt_total,
        prompt_done,
        prompt_cached,
        prompt_evaluated: slot(slots.input_evaluated_tokens),
        cache_pct,
        output_generated,
        output_remaining: slot(slots.remaining_tokens),
        // The prompt and what has been generated on top of it both sit in the KV cache.
        context_used: prompt_total
            .map(|prompt| prompt.saturating_add(output_generated.unwrap_or(0))),
        context_max: slot(slots.context_max),
        draft_accept_pct: performance
            .averages
            .mtp_acceptance_ratio
            .filter(|_| counted)
            .map(|ratio| ratio * 100.0),
    }
}

fn header(
    state: &AppState,
    status: Option<&StatusDto>,
    runtime: Option<&Value>,
    rows: &[ModelRow],
) -> Header {
    let model = status.and_then(|status| optional_text(status.model.as_ref()));
    let row = model
        .as_deref()
        .and_then(|key| rows.iter().find(|row| row.key == key));
    let launch = runtime.map(|runtime| &runtime["primary"]);
    let performance = &state.performance;
    Header {
        display: model
            .as_ref()
            .map(|key| row.map_or_else(|| key.clone(), |row| row.display_name().to_string())),
        model,
        backend: status.and_then(|status| optional_text(status.backend.as_ref())),
        context: row
            .map(|row| row.context)
            .filter(|context| *context > 0)
            .or(state.slot_overview.context_max),
        mode: launch.and_then(|primary| get_str(primary, "mode")),
        think: launch.and_then(
            |primary| match primary["launch_params"]["reasoning"].as_str() {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            },
        ),
        uptime_ms: performance.uptime_ms.filter(|_| performance.available),
        port: status.and_then(|status| status.port),
    }
}

/// The reasons the card is throttled, as the daemon words them.
fn throttle_reasons(gpu: &Value) -> Vec<String> {
    gpu["throttle"]
        .as_array()
        .map(|reasons| {
            reasons
                .iter()
                .filter_map(|reason| reason.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The GPU view and the MiB non-model processes hold (a lease holder's loan included), or `None`
/// when the card is not observed. Without a process list (an old daemon, or `nvidia-smi` only) the
/// others are what the used memory has beyond the model's. `holders` are the clients that hold a
/// lease: the processes the daemon marks as theirs are their loans (see [`loans`]).
fn gpu_view(gpu: &Value, holders: &[HolderDto]) -> Option<(GpuView, u64)> {
    if gpu["available"].as_bool() != Some(true) {
        return None;
    }
    let used_mib = get_u64(gpu, "memory_used_mib");
    let model_mib = get_u64(gpu, "model_memory_mib");
    let split = loans::split(gpu, holders, used_mib, model_mib);
    let held_mib = split.held_mib();
    let graphics_mhz = get_u64(gpu, "graphics_clock_mhz");
    let memory_mhz = get_u64(gpu, "memory_clock_mhz");
    let view = GpuView {
        name: get_str(gpu, "name"),
        used_mib,
        total_mib: get_u64(gpu, "memory_total_mib"),
        free_mib: get_u64(gpu, "memory_free_mib"),
        model_mib,
        others: split.others,
        others_rest_mib: split.others_rest_mib,
        loans: split.loans,
        power_w: get_f64(gpu, "power_draw_w"),
        power_limit_w: get_f64(gpu, "power_limit_w"),
        temp_c: get_f64(gpu, "temperature_c"),
        clocks: (graphics_mhz.is_some() || memory_mhz.is_some()).then_some(Clocks {
            graphics_mhz,
            memory_mhz,
        }),
        throttle: throttle_reasons(gpu),
        util_pct: get_f64(gpu, "gpu_utilization_pct"),
        energy_mj: get_u64(gpu, "energy_mj"),
    };
    Some((view, held_mib))
}

/// `telemetry` is the lifetime telemetry once the identity guard has accepted it.
fn session_view(state: &AppState, telemetry: Option<&Value>) -> Option<SessionView> {
    let telemetry = telemetry?;
    let performance = &state.performance;
    let totals = &performance.totals;
    let cached_pct = match (totals.cached_prompt_tokens, totals.evaluated_prompt_tokens) {
        (Some(cached), Some(evaluated)) if cached.saturating_add(evaluated) > 0 => {
            Some(cached as f64 * 100.0 / cached.saturating_add(evaluated) as f64)
        }
        _ => performance
            .averages
            .cache_reuse_ratio
            .map(|ratio| ratio * 100.0),
    };
    Some(SessionView {
        generated: totals.generated_tokens,
        evaluated: totals.evaluated_prompt_tokens,
        cached: totals.cached_prompt_tokens,
        cached_pct,
        avg_decode_tps: performance.averages.decode_tps,
        requests: get_u64(telemetry, "finished_requests")
            .or_else(|| get_u64(&telemetry["totals"], "requests")),
        energy_j: get_f64(telemetry, "energy_since_load_j"),
        cpu_energy_j: get_f64(telemetry, "cpu_energy_since_load_j"),
        active_energy_j: get_f64(telemetry, "active_energy_since_load_j"),
        cpu_active_energy_j: get_f64(telemetry, "cpu_active_energy_since_load_j"),
        electricity: request_electricity(telemetry),
        cost_since_load: priced(telemetry.get("energy_cost_since_load")),
        rate: priced(telemetry.get("electricity_rate")),
    })
}

/// One of the daemon's priced figures: a present object that decodes as `T`, else nothing.
fn priced<T: serde::de::DeserializeOwned>(part: Option<&Value>) -> Option<T> {
    let part = part.filter(|part| part.is_object())?;
    serde_json::from_value(part.clone()).ok()
}

fn request_electricity(telemetry: &Value) -> Option<ElectricityTotals> {
    // A present but invalid history must not be replaced with a session average: it would
    // hide missing or corrupt historical evidence behind a reassuring current-launch rate.
    let raw = telemetry
        .get("electricity_history")
        .or_else(|| telemetry.get("electricity_session"))?;
    let totals: ElectricityTotals = serde_json::from_value(raw.clone()).ok()?;
    totals.is_valid().then_some(totals)
}

fn host_view(host: Option<&Value>) -> HostView {
    host.map_or_else(HostView::default, |host| HostView {
        cpu_power_w: get_f64(host, "cpu_power_w"),
        cpu_source: get_str(host, "cpu_source"),
    })
}

fn recent_rows(telemetry: Option<&Value>) -> Vec<RecentRow> {
    let mut rows: Vec<RecentRow> = telemetry
        .and_then(|telemetry| telemetry["recent_requests"].as_array())
        .map(|records| {
            records
                .iter()
                .filter_map(|record| {
                    Some(RecentRow {
                        ended_ms: get_u64(record, "ended_ms")?,
                        prompt_tokens: get_u64(record, "prompt_tokens")?,
                        cached_tokens: get_u64(record, "cached_tokens")?,
                        output_tokens: get_u64(record, "output_tokens")?,
                        ttft_ms: get_u64(record, "ttft_ms"),
                        decode_tps: get_f64(record, "decode_tps"),
                        duration_ms: get_u64(record, "duration_ms")?,
                        approximate: record["approximate"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // The daemon serves them newest first already; a stable sort keeps that for equal times.
    rows.sort_by_key(|row| Reverse(row.ended_ms));
    rows
}

fn window_1h(telemetry: &Value) -> Option<Window1h> {
    let window = object(&telemetry["window_1h"])?;
    Some(Window1h {
        seconds: get_f64(window, "seconds")?,
        prefill_pct: get_f64(window, "prefill_pct"),
        decode_pct: get_f64(window, "decode_pct"),
        idle_pct: get_f64(window, "idle_pct"),
        energy_j: get_f64(window, "energy_j"),
        generated: get_u64(window, "generated"),
    })
}

/// Every row, and the on-disk ones plus the loaded model; both running first, then by how
/// recently they were used, and in the catalog's order among equals.
fn picker_rows(rows: &[ModelRow], runtime: &ModelRuntime) -> (Vec<PickerRow>, Vec<PickerRow>) {
    let mut all: Vec<PickerRow> = rows
        .iter()
        .map(|row| {
            let status = model_status(row, runtime);
            let history = row.performance_history.history.as_ref();
            PickerRow {
                key: row.key.clone(),
                name: row.display_name().to_string(),
                status,
                running: matches!(status, ModelStatus::Live | ModelStatus::Fallback),
                available: row.available,
                decode_tps: history.and_then(|history| history.decode_tps),
                prompt_tps: history.and_then(|history| history.prompt_tps),
                electricity: row.performance_history.electricity.clone(),
                rate: row.performance_history.electricity_rate.clone(),
                context: Some(row.context).filter(|context| *context > 0),
                peak_vram_mib: row.performance_history.peak_vram_mib,
                estimate_mib: row
                    .performance_history
                    .peak_vram_mib
                    .is_none()
                    .then_some(row.vram_estimate_mib)
                    .flatten(),
                weights_mib: row.artifact_bytes.map(|bytes| bytes / 1_048_576),
                vision: row.supports_capability("vision"),
                think: row.supports_capability("reasoning"),
                last_used_ms: history.and_then(|history| history.last_used_ms),
            }
        })
        .collect();
    all.sort_by_key(|row| (Reverse(row.running), Reverse(row.last_used_ms)));
    let on_disk = all
        .iter()
        .filter(|row| row.available || row.running)
        .cloned()
        .collect();
    (all, on_disk)
}

/// The on-disk model used most recently, or the first when none has any history.
fn last_model(on_disk: &[PickerRow]) -> Option<PickerRow> {
    on_disk
        .iter()
        .filter(|row| row.last_used_ms.is_some())
        .min_by_key(|row| Reverse(row.last_used_ms))
        .or_else(|| on_disk.first())
        .cloned()
}

fn events_view(events: Option<&Value>) -> Vec<EventRow> {
    events
        .and_then(|events| events["events"].as_array())
        .map(|list| {
            list.iter()
                .rev()
                .filter_map(event_row)
                .take(EVENT_LIMIT)
                .collect()
        })
        .unwrap_or_default()
}

fn event_row(event: &Value) -> Option<EventRow> {
    let event = object(event)?;
    let kind = get_str(event, "kind");
    Some(EventRow {
        id: get_u64(event, "id"),
        timestamp_ms: get_u64(event, "timestamp_ms"),
        severity: event["severity"]
            .as_str()
            .and_then(|word| word.parse().ok())
            .unwrap_or(EventSeverity::Info),
        kind: kind.clone().unwrap_or_default(),
        known_kind: kind.and_then(|word| word.parse().ok()),
        message: get_str(event, "message").unwrap_or_default(),
        model: get_str(event, "model"),
        pid: get_pid(event, "pid"),
        duration_ms: get_u64(event, "duration_ms"),
    })
}

fn probe_view(probe: Option<&Value>) -> ProbeView {
    let Some(probe) = probe else {
        return ProbeView::default();
    };
    let active = object(&probe["active"]).map(|active| ProbeActive {
        id: get_u64(active, "id"),
        model: get_str(active, "model"),
        profile: get_str(active, "profile"),
        status: get_str(active, "status"),
        current_context: get_u64(active, "current_context"),
        completed_cases: get_u64(active, "completed_cases"),
        ok_cases: get_u64(active, "ok_cases"),
        failed_cases: get_u64(active, "failed_cases"),
        last_case_context: get_u64(active, "last_case_context"),
        last_reported_context: get_u64(active, "last_reported_context"),
        last_case_status: get_str(active, "last_case_status"),
        output_dir: get_str(active, "output_dir"),
    });
    let last_result = object(&probe["last_result"]);
    ProbeView {
        estimate: object(&probe["last_estimate"]).map(|estimate| ProbeEstimate {
            model: get_str(estimate, "model"),
            confidence: get_str(estimate, "confidence"),
            estimated_context: get_u64(estimate, "estimated_context"),
            configured_context: get_u64(estimate, "configured_context"),
            metadata_context: get_u64(estimate, "metadata_context"),
            safety_margin_mib: get_u64(estimate, "safety_margin_mib"),
        }),
        can_apply: context_probe_can_apply_value(probe),
        active,
        last: last_result.map(|last| ProbeResult {
            id: get_u64(last, "id"),
            model: get_str(last, "model"),
            status: get_str(last, "status"),
            recommended_context: get_u64(last, "recommended_context"),
            output_dir: get_str(last, "output_dir"),
            rows: last["rows"]
                .as_array()
                .map(|rows| rows.iter().map(probe_row).collect())
                .unwrap_or_default(),
        }),
        output_root: get_str(probe, "output_root"),
    }
}

fn probe_row(row: &Value) -> ProbeRow {
    ProbeRow {
        requested_context: get_u64(row, "requested_context"),
        reported_context: get_u64(row, "reported_context"),
        status: get_str(row, "status"),
        ready_model_mib: get_u64(row, "ready_model_mib"),
        after_model_mib: get_u64(row, "after_model_mib"),
        decode_tps: get_f64(row, "decode_tps"),
        draft_acceptance: get_str(row, "draft_acceptance"),
    }
}

/// The sampling and launch parameters shown, in this order.
pub(crate) const RUNTIME_PARAMS: [&str; 11] = [
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "repeat_penalty",
    "presence_penalty",
    "frequency_penalty",
    "dry_multiplier",
    "mirostat",
    "reasoning",
    "reasoning_budget",
];

/// How many control calls the model keeps.
const CALL_LIMIT: usize = 40;

fn tuning(runtime: Option<&Value>, rows: &[ModelRow]) -> Tuning {
    let Some(runtime) = runtime else {
        return Tuning::default();
    };
    let launch = runtime["primary"].get("launch_params");
    let slot = runtime_slot_params(runtime);
    // The daemon publishes the profile with the model list; the runtime names the model by key.
    let mode_profile = runtime["primary"]["model"].as_str().and_then(|key| {
        rows.iter()
            .find(|row| row.key == key)
            .and_then(|row| row.runtime_mode_profile)
    });
    let args: Vec<String> = runtime["primary"]["args"]
        .as_array()
        .map(|args| {
            args.iter()
                .filter_map(|arg| arg.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Tuning {
        mode_profile,
        params: RUNTIME_PARAMS
            .iter()
            .filter_map(|&name| {
                let value = runtime_param_value(slot, launch, name)?;
                is_scalar(value).then(|| RuntimeParam {
                    name,
                    value: runtime_value_label(value),
                    live: slot.is_some_and(|params| params.get(name).is_some()),
                })
            })
            .collect(),
        // What the modes would set is for a model that is loaded.
        modes: if runtime["primary"]["model"].is_string() {
            PRESET_MODE_LABELS
                .iter()
                .filter_map(|&mode| mode_preview(mode, mode_profile))
                .collect()
        } else {
            Vec::new()
        },
        preserve_thinking: preserve_thinking_from_args(&args),
    }
}

fn is_scalar(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Bool(_) | Value::Number(_))
}

/// What `mode` would set, from the launch table of the model's profile. A model without a profile
/// is shown the preset table. A profile this build has no table for — a profile the catalog
/// declared as data, or a built-in of a newer daemon — has no preview: its values are the
/// daemon's, and the values of another table would be shown as if they were the model's (T-096).
fn mode_preview(mode: &'static str, profile: Option<RuntimeModeProfile>) -> Option<ModePreview> {
    let built_in = match profile {
        None => crate::config::BuiltInProfile::Qwen,
        Some(published) => known_profile(published)?,
    };
    let launch = profile_mode_launch(
        &crate::config::RuntimeModeProfile::BuiltIn(built_in),
        mode,
        true,
    )
    .ok()?;
    let values = launch_params_json(&launch.args);
    Some(ModePreview {
        mode,
        params: RUNTIME_PARAMS
            .iter()
            .filter_map(|&name| {
                let value = values.get(name).filter(|value| is_scalar(value))?;
                Some((name, runtime_value_label(value)))
            })
            .collect(),
    })
}

fn call_rows(requests: Option<&Value>) -> Vec<CallRow> {
    requests
        .and_then(|requests| requests["requests"].as_array())
        .map(|calls| {
            calls
                .iter()
                .rev()
                .filter_map(object)
                .take(CALL_LIMIT)
                .map(|call| CallRow {
                    id: get_u64(call, "id"),
                    timestamp_ms: get_u64(call, "timestamp_ms"),
                    method: get_str(call, "method"),
                    path: get_str(call, "path"),
                    status: get_u64(call, "status"),
                    duration_ms: get_u64(call, "duration_ms"),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The four streams from the `/logs` answer, or why there are none.
fn logs_view(logs: &Fetch<Value>) -> Logs {
    let logs = match logs {
        Fetch::Loaded(logs) => logs,
        Fetch::NotFetched => return Logs::NotLoaded,
        Fetch::Failed(error) | Fetch::Unreadable(error) => {
            return Logs::Failed(error.trim().to_string());
        }
    };
    let mut view = LogsView {
        dropped_lines: if logs["truncated"].as_bool() == Some(true) {
            get_u64(logs, "dropped_lines").unwrap_or(0)
        } else {
            0
        },
        ..LogsView::default()
    };
    for (slot, (role, stream)) in view.streams.iter_mut().zip(LOG_STREAMS) {
        let lines = logs["streams"].as_array().and_then(|streams| {
            streams
                .iter()
                .find(|entry| entry["role"] == role && entry["stream"] == stream)
        });
        let lines = lines.and_then(|entry| entry["lines"].as_array());
        let lines = lines.map_or(&[][..], Vec::as_slice);
        *slot = lines[lines.len().saturating_sub(LOG_LINE_LIMIT)..]
            .iter()
            .filter_map(|line| {
                Some(LogLine {
                    timestamp_ms: get_u64(line, "timestamp_ms"),
                    text: line["text"].as_str()?.to_owned(),
                })
            })
            .collect();
    }
    Logs::Loaded(view)
}
