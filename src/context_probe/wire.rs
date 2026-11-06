//! The JSON the probe publishes: the views of an active probe, a stored estimate and a finished
//! run for `GET /context-probe` (the types of `protocol::context_probe`), and the replies of the
//! estimate route.
//!
//! The views are plain data in, DTOs (or `Value`s of them) out, with no lock and no I/O. `estimate_response` and
//! `runtime_slots_snapshot` take the Supervisor lock only to copy what they need and release it
//! before the GPU snapshot and the slots request, so they never wait on a backend under it.

use super::estimate::EstimateConfidence;
use super::runner::ProbeCaseResult;
use super::status::{ActiveStatus, CaseStatus};
use super::{ActiveProbe, ContextProbeManager, LiveRuntime, ProbeRunSummary, StoredEstimate};
use crate::backend_http::fetch_body;
use crate::backends::current_slots_path;
use crate::control_error::ControlError;
use crate::gpu::GpuCollector;
use crate::protocol::context_probe::{
    ActiveProbeDto, ActiveProbeState, ContextProbeStatusDto, ProbeCaseDto, ProbeCaseState,
    ProbeConfidence, ProbeEstimateDto, ProbeRunDto,
};
use crate::protocol::requests::ProbeRequest;
use crate::protocol::to_value;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use serde_json::Value;
use std::sync::{Arc, Mutex};

impl From<ActiveStatus> for ActiveProbeState {
    fn from(status: ActiveStatus) -> Self {
        match status {
            ActiveStatus::Queued => Self::Queued,
            ActiveStatus::Estimating => Self::Estimating,
            ActiveStatus::Running => Self::Running,
            ActiveStatus::Cancelling => Self::Cancelling,
        }
    }
}

impl From<CaseStatus> for ProbeCaseState {
    fn from(status: CaseStatus) -> Self {
        match status {
            CaseStatus::Ok => Self::Ok,
            CaseStatus::LoadFailed => Self::LoadFailed,
            CaseStatus::SpawnFailed => Self::SpawnFailed,
            CaseStatus::CommandFailed => Self::CommandFailed,
            CaseStatus::RequestFailed => Self::RequestFailed,
            CaseStatus::InvalidContext => Self::InvalidContext,
        }
    }
}

impl From<&EstimateConfidence> for ProbeConfidence {
    fn from(confidence: &EstimateConfidence) -> Self {
        match confidence {
            EstimateConfidence::Measured => Self::Measured,
            EstimateConfidence::Metadata => Self::Metadata,
            EstimateConfidence::Low => Self::Low,
        }
    }
}

fn active_probe_dto(active: &ActiveProbe) -> ActiveProbeDto {
    ActiveProbeDto {
        id: active.id,
        model: active.model.clone(),
        preset: active.preset.clone(),
        profile: active.profile,
        status: active.status.into(),
        current_context: active.current_context,
        completed_cases: active.completed_cases,
        ok_cases: active.ok_cases,
        failed_cases: active.failed_cases,
        last_case_context: active.last_case_context,
        last_reported_context: active.last_reported_context,
        last_case_status: active.last_case_status.map(Into::into),
        output_dir: active
            .output_dir
            .as_ref()
            .map(|path| path.display().to_string()),
    }
}

fn stored_estimate_dto(stored: &StoredEstimate) -> ProbeEstimateDto {
    ProbeEstimateDto {
        model: stored.model.clone(),
        preset: stored.preset.clone(),
        configured_context: stored.configured_context,
        metadata_context: stored.metadata_context,
        estimated_context: stored.estimate.estimated_context,
        confidence: (&stored.estimate.confidence).into(),
        kv_mib_per_token: stored.estimate.kv_mib_per_token,
        safety_margin_mib: stored.estimate.safety_margin_mib,
    }
}

fn probe_run_dto(summary: &ProbeRunSummary) -> ProbeRunDto {
    ProbeRunDto {
        id: summary.id,
        model: summary.model.clone(),
        preset: summary.preset.clone(),
        profile: summary.profile,
        status: summary.status.to_string(),
        output_dir: summary.output_dir.display().to_string(),
        recommended_context: summary.recommended_context,
        can_apply: summary.status.is_completed() && summary.recommended_context.is_some(),
        rows: summary.rows.iter().map(probe_case_dto).collect(),
    }
}

fn probe_case_dto(row: &ProbeCaseResult) -> ProbeCaseDto {
    ProbeCaseDto {
        requested_context: row.requested_context,
        reported_context: row.reported_context,
        status: row.status.into(),
        ready_model_mib: row.ready_model_mib,
        after_model_mib: row.after_model_mib,
        decode_tps: row.decode_tps.map(|value| (value * 100.0).round() / 100.0),
        draft_acceptance: row.draft_acceptance.clone(),
        log: row.log_path.display().to_string(),
    }
}

pub(super) fn active_probe_value(active: &ActiveProbe) -> Value {
    to_value(&active_probe_dto(active))
}

pub(super) fn stored_estimate_value(stored: &StoredEstimate) -> Value {
    to_value(&stored_estimate_dto(stored))
}

#[cfg(all(test, unix))]
pub(super) fn probe_run_summary_value(summary: &ProbeRunSummary) -> Value {
    to_value(&probe_run_dto(summary))
}

impl ContextProbeManager {
    /// `GET /context-probe`: the probe that runs, the last estimate and the last result.
    pub(crate) fn status_dto(&self) -> ContextProbeStatusDto {
        let state = self.state.lock_recover();
        ContextProbeStatusDto {
            active: state.active.as_ref().map(active_probe_dto),
            last_estimate: state.last_estimate.as_ref().map(stored_estimate_dto),
            last_result: state.last_result.as_ref().map(probe_run_dto),
            output_root: self.output_root.display().to_string(),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn status_json(&self) -> String {
        crate::protocol::to_json(&self.status_dto())
    }
}

/// The `POST /context-probe/estimate` reply for the model that is loaded now.
pub(crate) fn estimate_response(
    supervisor: &Arc<Mutex<Supervisor>>,
    gpu: &Arc<GpuCollector>,
    context_probe: &Arc<ContextProbeManager>,
    request: &ProbeRequest,
) -> (u16, String) {
    let (config, current_model, model_pid, approval_pid) = {
        let supervisor = supervisor.lock_recover();
        let (model_pid, approval_pid) = supervisor.current_pids();
        (
            supervisor.config_snapshot(),
            supervisor.current_model_key(),
            model_pid,
            approval_pid,
        )
    };
    // No model-file scope here: the estimate reads the board's device memory alone.
    let gpu_json = gpu.snapshot_json(model_pid, approval_pid, None);
    let (slots, _) = runtime_slots_snapshot(supervisor);
    let runtime = LiveRuntime {
        config: &config,
        current_model: current_model.as_deref(),
        gpu_json: &gpu_json,
        slots_json: &slots,
    };
    match context_probe.estimate_json(&runtime, request) {
        Ok(json) => (200, json),
        Err(error) => ControlError::request_validation(error).reply(),
    }
}

pub(crate) fn runtime_slots_snapshot(
    supervisor: &Arc<Mutex<Supervisor>>,
) -> (String, Option<String>) {
    let (port, backend) = {
        let supervisor = supervisor.lock_recover();
        (supervisor.current_port(), supervisor.current_backend())
    };
    let Some(path) = current_slots_path(backend) else {
        // A backend without a slots endpoint has no slots; no backend at all is no model.
        return ("[]".to_string(), backend.is_none().then(not_running));
    };
    let Some(port) = port else {
        return ("[]".to_string(), Some(not_running()));
    };
    match fetch_body(port, path) {
        Ok(body) => (body, None),
        Err(error) => ("[]".to_string(), Some(format!("slots proxy: {error}"))),
    }
}

fn not_running() -> String {
    "model is not running".to_string()
}
