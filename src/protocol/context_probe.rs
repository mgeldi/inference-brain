//! The body of `GET /context-probe`: the context-size probe that is running, the estimate it
//! last made, and how its last run went, with the directory it writes under.
//!
//! The same views are the replies of the other probe routes: the queued probe that
//! `POST /context-probe` answers with, and the estimate of `POST /context-probe/estimate`.
use super::requests::ProbeProfile;
use serde::Serialize;

/// The `context_probe` component of the published snapshot. A daemon that has run no probe has
/// the empty form of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct ContextProbeStatusDto {
    /// The probe that is queued or running; `null` when none is.
    pub active: Option<ActiveProbeDto>,
    pub last_estimate: Option<ProbeEstimateDto>,
    pub last_result: Option<ProbeRunDto>,
    pub output_root: String,
}

/// A probe that is queued or running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ActiveProbeDto {
    pub id: u64,
    pub model: String,
    pub preset: String,
    pub profile: ProbeProfile,
    pub status: ActiveProbeState,
    pub current_context: Option<u64>,
    pub completed_cases: u64,
    pub ok_cases: u64,
    pub failed_cases: u64,
    pub last_case_context: Option<u64>,
    pub last_reported_context: Option<u64>,
    pub last_case_status: Option<ProbeCaseState>,
    pub output_dir: Option<String>,
}

/// Where a running probe is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ActiveProbeState {
    /// Accepted, not yet running.
    Queued,
    /// Re-estimating the context before the primary is stopped.
    Estimating,
    Running,
    /// A cancel was asked for and the worker has not stopped yet.
    Cancelling,
}

/// How one case (one backend run at one context) went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProbeCaseState {
    Ok,
    LoadFailed,
    SpawnFailed,
    CommandFailed,
    RequestFailed,
    /// It answered, but with another context than the one asked for.
    InvalidContext,
}

/// The context the probe expects to fit, from the free memory and the model's metadata.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ProbeEstimateDto {
    pub model: String,
    pub preset: String,
    pub configured_context: u64,
    pub metadata_context: Option<u64>,
    pub estimated_context: u64,
    pub confidence: ProbeConfidence,
    pub kv_mib_per_token: f64,
    pub safety_margin_mib: u64,
}

/// What an estimate rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProbeConfidence {
    /// Worked out from what the running model holds.
    Measured,
    /// Worked out from the size of the weights file.
    Metadata,
    /// The configured context, as nothing was known to work from.
    Low,
}

/// A finished run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ProbeRunDto {
    pub id: u64,
    pub model: String,
    pub preset: String,
    pub profile: ProbeProfile,
    /// `completed`, `cancelled` or `failed` with its reason, and the failure of the step after
    /// the run when the primary could not be put back.
    pub status: String,
    pub output_dir: String,
    pub recommended_context: Option<u64>,
    /// Whether the recommendation can be written to the catalog: the run completed, left
    /// nothing undone and found one.
    pub can_apply: bool,
    pub rows: Vec<ProbeCaseDto>,
}

/// One case of a run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ProbeCaseDto {
    pub requested_context: u64,
    pub reported_context: Option<u64>,
    pub status: ProbeCaseState,
    pub ready_model_mib: Option<u64>,
    pub after_model_mib: Option<u64>,
    /// To hundredths of a token per second.
    pub decode_tps: Option<f64>,
    pub draft_acceptance: Option<String>,
    pub log: String,
}
