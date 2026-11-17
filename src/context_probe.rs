//! Context-size probes: an estimate from metadata and VRAM, and a measured search that stops the
//! primary model, runs the backend at growing contexts and restores the primary afterwards.
//!
//! This file keeps the manager, the state it guards and the lifecycle guard of a run. The rest is
//! one submodule per concern: `gguf` (the model's metadata), `estimate` (the context estimate and
//! the order of the search), `scrape` (what is read back from a llama.cpp backend), `runner` (the
//! worker and its cases), `wire` (the JSON views and the estimate reply), `child` (the case's
//! backend process) and `status`, `error` (the states and the errors).
//!
//! # Lock order
//!
//! `ContextProbeManager::state` first, then the Supervisor mutex. Starting a probe, finishing
//! one (restore versus release is decided and done under `state`), shutdown and applying a
//! recommendation all follow it, so a probe and a configuration edit win or lose as one step.
//! `hooks`, `worker` and the spawned-child record are leaves taken under `state` or alone, and
//! never held while another lock is taken. Every lock is taken with `*_recover()`.

use crate::backend_http::fetch_body_with;
use crate::backend_kind::BackendKind;
use crate::backend_kind::artifacts::ArtifactError;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ModelConfig};
use crate::gpu::GpuCollector;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::protocol::requests::{ProbeProfile, ProbeRequest};
use crate::supervisor::{ContextProbeLease, Supervisor};
use crate::sync::LockExt;
use crate::units::{Pid, Port};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

mod child;
mod error;
pub(crate) use error::ProbeError;
mod estimate;
use estimate::{ContextEstimate, estimate_for_probe_model};
mod gguf;
mod runner;
use runner::{ProbeCaseResult, ProbeJob, probe_limits, run_probe_job};
mod scrape;
mod status;
use status::{ActiveStatus, CaseStatus, RunStatus};
mod wire;
pub(crate) use wire::estimate_response;
use wire::{active_probe_value, stored_estimate_value};
// the daemon's sampler tests reach the slots snapshot through this path
#[cfg(all(test, unix))]
pub(crate) use wire::runtime_slots_snapshot;

#[derive(Clone, Debug, PartialEq)]
struct StoredEstimate {
    model: String,
    preset: String,
    configured_context: u64,
    metadata_context: Option<u64>,
    estimate: ContextEstimate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveProbe {
    id: u64,
    model: String,
    preset: String,
    profile: ProbeProfile,
    status: ActiveStatus,
    current_context: Option<u64>,
    completed_cases: u64,
    ok_cases: u64,
    failed_cases: u64,
    last_case_context: Option<u64>,
    last_reported_context: Option<u64>,
    last_case_status: Option<CaseStatus>,
    output_dir: Option<PathBuf>,
}

impl ActiveProbe {
    /// A probe that is accepted and not yet running.
    fn queued(job: &ProbeJob) -> Self {
        Self {
            id: job.id,
            model: job.model.clone(),
            preset: job.preset.clone(),
            profile: job.profile,
            status: ActiveStatus::Queued,
            current_context: None,
            completed_cases: 0,
            ok_cases: 0,
            failed_cases: 0,
            last_case_context: None,
            last_reported_context: None,
            last_case_status: None,
            output_dir: Some(job.output_dir.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ProbeRunSummary {
    id: u64,
    model: String,
    preset: String,
    profile: ProbeProfile,
    status: RunStatus,
    output_dir: PathBuf,
    recommended_context: Option<u64>,
    rows: Vec<ProbeCaseResult>,
}

#[derive(Clone, Debug, Default)]
struct ContextProbeState {
    next_id: u64,
    shutting_down: bool,
    active: Option<ActiveProbe>,
    cancel_requested: Option<Arc<AtomicBool>>,
    last_estimate: Option<StoredEstimate>,
    last_result: Option<ProbeRunSummary>,
}

struct ProbeStartContext {
    lease: ContextProbeLease,
    config: Config,
    /// The daemon's engine builds, so that the probe's plans read the features of the runtime the
    /// way a launch of the daemon does.
    builds: Arc<EngineBuilds>,
    current_model: Option<String>,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    current_port: Option<Port>,
    backend: Option<BackendKind>,
}

/// What a probe run reaches outside itself: the supervisor it borrows the GPU from, the GPU
/// collector, the manager's state and cancel flag, and the manager's timeouts and test hooks.
#[derive(Clone)]
struct ProbeEnv {
    supervisor: Arc<Mutex<Supervisor>>,
    gpu: Arc<GpuCollector>,
    state: Arc<Mutex<ContextProbeState>>,
    cancel_requested: Arc<AtomicBool>,
    ready_timeout: Duration,
    request_timeout: Duration,
    hooks: ProbeHooks,
}

impl ProbeEnv {
    fn cancelled(&self) -> bool {
        self.cancel_requested.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug, Default)]
struct ProbeHooks {
    #[cfg(all(test, unix))]
    panic_at: Option<ProbePanicPoint>,
    #[cfg(all(test, unix))]
    completion_pause: Option<ProbeCompletionPause>,
    #[cfg(all(test, unix))]
    spawned_child_pid: Option<Arc<Mutex<Option<Pid>>>>,
    #[cfg(all(test, unix))]
    apply_pause: Option<ProbeCompletionPause>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbePanicPoint {
    BeforePrimaryStop,
    AfterProbeChildSpawn,
}

#[cfg(all(test, unix))]
#[derive(Clone, Debug)]
struct ProbeCompletionPause {
    reached: Arc<std::sync::Barrier>,
    resume: Arc<std::sync::Barrier>,
}

impl ProbeHooks {
    fn panic_if(&self, point: ProbePanicPoint) {
        #[cfg(all(test, unix))]
        if self.panic_at == Some(point) {
            panic!("injected context probe worker panic at {point:?}");
        }
        #[cfg(not(all(test, unix)))]
        // best effort: nothing is discarded, only the test build reads the injection point
        let _ = point;
    }

    fn pause_before_lifecycle_action(&self) {
        #[cfg(all(test, unix))]
        if let Some(pause) = &self.completion_pause {
            pause.reached.wait();
            pause.resume.wait();
        }
    }

    fn record_spawned_child(&self, pid: Pid) {
        #[cfg(all(test, unix))]
        if let Some(spawned_child_pid) = &self.spawned_child_pid {
            *spawned_child_pid.lock_recover() = Some(pid);
        }
        #[cfg(not(all(test, unix)))]
        // best effort: nothing is discarded, only the test build records the pid
        let _ = pid;
    }

    fn pause_after_apply_validation(&self) {
        #[cfg(all(test, unix))]
        if let Some(pause) = &self.apply_pause {
            pause.reached.wait();
            pause.resume.wait();
        }
    }
}

struct ProbeLifecycleGuard {
    job: ProbeJob,
    lease: Option<ContextProbeLease>,
    primary_stopped: bool,
    env: ProbeEnv,
}

impl ProbeLifecycleGuard {
    fn new(job: ProbeJob, lease: ContextProbeLease, env: ProbeEnv) -> Self {
        Self {
            job,
            lease: Some(lease),
            primary_stopped: false,
            env,
        }
    }

    fn mark_primary_stopped(&mut self) {
        self.primary_stopped = true;
    }

    fn failure_summary(&self, status: RunStatus) -> ProbeRunSummary {
        self.job.ended(status)
    }

    fn finish(&mut self, mut summary: ProbeRunSummary) {
        let Some(lease) = self.lease.take() else {
            return;
        };
        // Completion and shutdown use ContextProbeState -> Supervisor as their
        // sole nested-lock order. Holding state across the decision and action
        // makes restore-versus-release one linearizable lifecycle transaction.
        self.env.hooks.pause_before_lifecycle_action();
        let mut state = self.env.state.lock_recover();
        let shutting_down = state.shutting_down;
        let restore = self.primary_stopped && !shutting_down;
        let lifecycle_result = {
            let mut supervisor = self.env.supervisor.lock_recover();
            if restore {
                supervisor.restore_primary_after_probe(&lease)
            } else {
                supervisor.lease.release_context_probe_lease(&lease)
            }
        };
        if let Err(error) = lifecycle_result {
            let action = if restore { "restore" } else { "release" };
            summary.status.lifecycle_failed(action, error);
        }
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.id == self.job.id)
        {
            state.active = None;
            state.cancel_requested = None;
        }
        state.last_result = Some(summary);
    }
}

impl Drop for ProbeLifecycleGuard {
    fn drop(&mut self) {
        if self.lease.is_some() {
            let summary = self.failure_summary(RunStatus::failed_because(
                "context probe worker exited without lifecycle completion",
            ));
            self.finish(summary);
        }
    }
}

#[derive(Debug)]
pub(crate) struct ContextProbeManager {
    output_root: PathBuf,
    ready_timeout: Duration,
    request_timeout: Duration,
    state: Arc<Mutex<ContextProbeState>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    hooks: Arc<Mutex<ProbeHooks>>,
}

impl ContextProbeManager {
    pub(crate) fn new(output_root: PathBuf) -> Self {
        Self {
            output_root,
            ready_timeout: Duration::from_secs(180),
            request_timeout: Duration::from_secs(120),
            state: Arc::new(Mutex::new(ContextProbeState {
                next_id: 1,
                shutting_down: false,
                active: None,
                cancel_requested: None,
                last_estimate: None,
                last_result: None,
            })),
            worker: Mutex::new(None),
            hooks: Arc::new(Mutex::new(ProbeHooks::default())),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn new_with_timeouts(
        output_root: PathBuf,
        ready_timeout: Duration,
        request_timeout: Duration,
    ) -> Self {
        Self {
            output_root,
            ready_timeout,
            request_timeout,
            state: Arc::new(Mutex::new(ContextProbeState {
                next_id: 1,
                shutting_down: false,
                active: None,
                cancel_requested: None,
                last_estimate: None,
                last_result: None,
            })),
            worker: Mutex::new(None),
            hooks: Arc::new(Mutex::new(ProbeHooks::default())),
        }
    }

    pub(crate) fn estimate_json(
        &self,
        runtime: &LiveRuntime<'_>,
        request: &ProbeRequest,
    ) -> Result<String, ProbeError> {
        let stored = estimate_for_probe_model(
            runtime.config,
            runtime.current_model,
            runtime.gpu_json,
            runtime.slots_json,
            request,
        )?;
        let body =
            serde_json::json!({"ok": true, "estimate": stored_estimate_value(&stored)}).to_string();
        self.state.lock_recover().last_estimate = Some(stored);
        Ok(body)
    }

    pub(crate) fn start_json(
        &self,
        request: &ProbeRequest,
        supervisor: &Arc<Mutex<Supervisor>>,
        gpu: Arc<GpuCollector>,
    ) -> Result<String, ProbeError> {
        ensure_probe_can_start(&self.state.lock_recover())?;
        self.join_worker()?;
        let profile = request.profile.unwrap_or(ProbeProfile::Quick);
        // When both locks are needed, ContextProbeState is always acquired
        // before Supervisor. Probe completion follows the same order.
        let mut state = self.state.lock_recover();
        ensure_probe_can_start(&state)?;
        let probe_start = reserve_probe_start(supervisor, request)?;
        let id = state.next_id;
        state.next_id += 1;
        let job = ProbeJob {
            id,
            model: request.model.clone(),
            preset: request.preset.clone(),
            profile,
            output_dir: self
                .output_root
                .join(format!("context-probe-{}", timestamp_id())),
        };
        let cancel_requested = Arc::new(AtomicBool::new(false));
        let active = ActiveProbe::queued(&job);
        // The worker updates `state.active` only after this call releases the lock, so the
        // reply describes the probe exactly as it was queued.
        let queued = active_probe_value(&active);
        state.active = Some(active);
        state.cancel_requested = Some(Arc::clone(&cancel_requested));
        let lease_on_spawn_failure = probe_start.lease.clone();
        let env = ProbeEnv {
            supervisor: Arc::clone(supervisor),
            gpu,
            state: Arc::clone(&self.state),
            cancel_requested,
            ready_timeout: self.ready_timeout,
            request_timeout: self.request_timeout,
            hooks: self.hooks.lock_recover().clone(),
        };
        let spawned = thread::Builder::new()
            .name(format!("context-probe-{id}"))
            .spawn(move || run_probe_job(&job, &probe_start, &env));
        match spawned {
            Ok(worker) => *self.worker.lock_recover() = Some(worker),
            Err(error) => {
                return Err(abandon_queued_probe(
                    &mut state,
                    supervisor,
                    &lease_on_spawn_failure,
                    error,
                ));
            }
        }
        Ok(serde_json::json!({
            "ok": true,
            "active": queued,
        })
        .to_string())
    }

    pub(crate) fn cancel_json(&self) -> String {
        let mut state = self.state.lock_recover();
        request_probe_cancellation(&mut state);
        "{\"ok\":true}".to_string()
    }

    pub(crate) fn shutdown(&self) -> Result<(), ProbeError> {
        {
            let mut state = self.state.lock_recover();
            state.shutting_down = true;
            request_probe_cancellation(&mut state);
        }
        self.join_worker()
    }

    fn join_worker(&self) -> Result<(), ProbeError> {
        let worker = self.worker.lock_recover().take();
        if let Some(worker) = worker {
            worker.join().map_err(|_| ProbeError::WorkerPanicked)?;
        }
        Ok(())
    }

    pub(crate) fn apply_last_recommendation_json(
        &self,
        config_path: &Path,
        supervisor: &Arc<Mutex<Supervisor>>,
    ) -> Result<String, ProbeError> {
        let hooks = self.hooks.lock_recover().clone();
        // Keep the probe state locked from validation through the configuration
        // replacement. start_json uses the same ContextProbeState -> Supervisor
        // order, so either the probe or this edit wins as one atomic operation.
        let state = self.state.lock_recover();
        if state.active.is_some() {
            return Err(ProbeError::ApplyWhileActive);
        }
        let summary = state
            .last_result
            .clone()
            .ok_or(ProbeError::NothingToApply)?;
        if !summary.status.is_completed() {
            return Err(ProbeError::LastNotCompleted {
                status: summary.status.to_string(),
            });
        }
        let context = summary
            .recommended_context
            .ok_or(ProbeError::NoRecommendation)?;
        let edit =
            crate::config_edit::PreparedConfigEdit::context(config_path, &summary.model, context)?;
        let updated_config = edit.validated_config()?;
        edit.check_takes_effect(&updated_config, &summary.model)?;
        // What the row now loads with: the recommendation, or a little less when it was divided
        // among slots and rounded down.
        let applied_context = updated_config
            .model(&summary.model)
            .map_or(context, |model| u64::from(model.context));
        hooks.pause_after_apply_validation();
        let mut supervisor = supervisor.lock_recover();
        let previous = supervisor.config_snapshot();
        // No observer can see this in-memory candidate until publication finishes:
        // the supervisor mutex remains held throughout commit and error recovery.
        supervisor.replace_config(updated_config)?;
        if let Err(error) = edit.commit() {
            if !error.published()
                && let Err(restore) = supervisor.replace_config(previous)
            {
                return Err(ProbeError::RestoreFailed {
                    error: Box::new(error),
                    restore: Box::new(restore),
                });
            }
            return Err(error.into());
        }
        Ok(serde_json::json!({
            "ok": true,
            "model": summary.model,
            "applied_context": applied_context,
            "config_path": config_path.display().to_string(),
            "restart_required": true,
        })
        .to_string())
    }

    #[cfg(all(test, unix))]
    pub(crate) fn record_last_result_for_test(
        &self,
        model: &str,
        recommended_context: Option<u64>,
    ) {
        self.state.lock_recover().last_result = Some(ProbeRunSummary {
            id: 99,
            model: model.to_string(),
            preset: "balanced".to_string(),
            profile: ProbeProfile::Quick,
            status: RunStatus::completed(),
            output_dir: PathBuf::from("benchmark-results/context-probe-test"),
            recommended_context,
            rows: Vec::new(),
        });
    }

    #[cfg(all(test, unix))]
    fn set_hooks_for_test(&self, hooks: ProbeHooks) {
        *self.hooks.lock_recover() = hooks;
    }

    #[cfg(all(test, unix))]
    fn shutting_down_for_test(&self) -> bool {
        self.state.lock_recover().shutting_down
    }
}

impl Drop for ContextProbeManager {
    fn drop(&mut self) {
        {
            let mut state = self.state.lock_recover();
            request_probe_cancellation(&mut state);
        }
        // best effort: Drop cannot report, and a panicking worker already printed its panic
        let _ = self.join_worker();
    }
}

/// What the estimate of a probe reads off the machine as it is now.
pub(crate) struct LiveRuntime<'a> {
    config: &'a Config,
    current_model: Option<&'a str>,
    gpu_json: &'a str,
    slots_json: &'a str,
}

fn ensure_probe_can_start(state: &ContextProbeState) -> Result<(), ProbeError> {
    if state.shutting_down {
        return Err(ProbeError::ShuttingDown);
    }
    if state.active.is_some() {
        return Err(ProbeError::AlreadyActive);
    }
    Ok(())
}

/// Checks that the probe can start and takes the context-probe lease from the supervisor, with
/// the picture of the supervisor the worker needs.
fn reserve_probe_start(
    supervisor: &Arc<Mutex<Supervisor>>,
    request: &ProbeRequest,
) -> Result<ProbeStartContext, ProbeError> {
    let mut supervisor = supervisor.lock_recover();
    let config = supervisor.config_snapshot();
    let builds = supervisor.engine_builds();
    preflight_probe_start(&config, request, supervisor.current_port(), &builds)?;
    let lease = supervisor.acquire_context_probe_lease()?;
    let (model_pid, approval_pid) = supervisor.current_pids();
    Ok(ProbeStartContext {
        lease,
        config,
        builds,
        current_model: supervisor.current_model_key(),
        model_pid,
        approval_pid,
        current_port: supervisor.current_port(),
        backend: supervisor.current_backend(),
    })
}

/// Undoes a queued probe whose worker thread could not be spawned: clears it from the state and
/// gives the lease back.
fn abandon_queued_probe(
    state: &mut ContextProbeState,
    supervisor: &Arc<Mutex<Supervisor>>,
    lease: &ContextProbeLease,
    error: std::io::Error,
) -> ProbeError {
    state.active = None;
    state.cancel_requested = None;
    let release_error = supervisor
        .lock_recover()
        .lease
        .release_context_probe_lease(lease)
        .err();
    match release_error {
        Some(release) => ProbeError::SpawnWorkerReleaseFailed {
            source: error,
            release: Box::new(release),
        },
        None => ProbeError::SpawnWorker(error),
    }
}

fn request_probe_cancellation(state: &mut ContextProbeState) {
    if let Some(cancel_requested) = &state.cancel_requested {
        cancel_requested.store(true, Ordering::SeqCst);
    }
    if let Some(active) = state.active.as_mut() {
        active.status = ActiveStatus::Cancelling;
    }
}

fn current_slots_json(
    port: Option<Port>,
    backend: Option<BackendKind>,
    timeout: Duration,
) -> String {
    // No backend is no model, and no engine stands in for it: nothing is asked.
    let Some(path) = crate::backends::current_slots_path(backend) else {
        return "[]".to_string();
    };
    let Some(port) = port else {
        return "[]".to_string();
    };
    fetch_body_with(port, path, &probe_limits(timeout, None)).unwrap_or_else(|_| "[]".to_string())
}

fn update_active_status(state: &Arc<Mutex<ContextProbeState>>, id: u64, status: ActiveStatus) {
    let mut state = state.lock_recover();
    if let Some(active) = state.active.as_mut()
        && active.id == id
    {
        active.status = status;
    }
}

fn update_active_case_started(state: &Arc<Mutex<ContextProbeState>>, id: u64, context: u64) {
    let mut state = state.lock_recover();
    if let Some(active) = state.active.as_mut()
        && active.id == id
    {
        active.status = ActiveStatus::Running;
        active.current_context = Some(context);
    }
}

fn update_active_case_completed(
    state: &Arc<Mutex<ContextProbeState>>,
    id: u64,
    result: &ProbeCaseResult,
) {
    let mut state = state.lock_recover();
    if let Some(active) = state.active.as_mut()
        && active.id == id
    {
        active.completed_cases += 1;
        if result.status.is_ok() {
            active.ok_cases += 1;
        } else {
            active.failed_cases += 1;
        }
        active.last_case_context = Some(result.requested_context);
        active.last_reported_context = result.reported_context;
        active.last_case_status = Some(result.status);
    }
}

fn timestamp_id() -> String {
    crate::clock::unix_ms().to_string()
}

fn probe_target_model<'a>(
    config: &'a Config,
    requested: &str,
) -> Result<&'a ModelConfig, ProbeError> {
    let model = config
        .model(requested)
        .ok_or_else(|| ProbeError::UnknownModel {
            model: requested.to_owned(),
        })?;
    if !model.backend_kind().capabilities().context_probe {
        return Err(ProbeError::BackendUnsupported {
            backend: model.backend_kind().as_str(),
            model: model.key.clone(),
        });
    }
    if model.model_ref.is_some() && model.file.is_empty() {
        return Err(ProbeError::ModelRef {
            model: model.key.clone(),
        });
    }
    Ok(model)
}

/// Checks, before the primary model is stopped, that the probe can start: the model can be
/// probed, and the plan of its launch passes the one check every launch passes (the program is an
/// executable file, the artifacts exist). The plan is a `Preview` one: this describes the launch
/// and starts nothing; the cases carry the `Probe` role (`probe_case_plan`). Both read the
/// daemon's `builds`.
fn preflight_probe_start(
    config: &Config,
    request: &ProbeRequest,
    current_port: Option<Port>,
    builds: &EngineBuilds,
) -> Result<(), ProbeError> {
    probe_target_model(config, &request.model)?;
    let plan = LaunchPlan::resolve(
        config,
        builds,
        &LaunchRequest {
            model: request.model.clone(),
            preset: request.preset.clone(),
            port: current_port.or(Some(config.settings.default_port)),
            extra_args: Vec::new(),
        },
        LaunchRole::Preview,
    )?;
    plan.check(config).map_err(probe_check_error)
}

/// A refusal of the plan's check as the probe reports it: the missing model file and the missing
/// program keep the wording the probe always had; any other refusal is the launch's own.
fn probe_check_error(error: LaunchError) -> ProbeError {
    match error {
        LaunchError::ExecutableMissing { program, .. } => {
            ProbeError::ExecutableMissing { path: program }
        }
        LaunchError::Artifact(ArtifactError::ModelMissing { path, .. }) => {
            ProbeError::ArtifactMissing {
                path: PathBuf::from(path),
            }
        }
        other => ProbeError::Launch(other),
    }
}

#[cfg(all(test, unix))]
mod apply_commit_tests;

#[cfg(all(test, unix))]
mod builds_tests;

#[cfg(all(test, unix))]
mod estimate_tests;

#[cfg(all(test, unix))]
mod gguf_tests;

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(test)]
mod row_ceiling_tests;
#[cfg(test)]
mod status_tests;

#[cfg(all(test, unix))]
mod plan_tests;

#[cfg(all(test, unix))]
mod runner_tests;

#[cfg(all(test, unix))]
mod scrape_tests;

#[cfg(all(test, unix))]
mod scope_tests;

#[cfg(all(test, unix))]
mod slots_snapshot_tests;

#[cfg(all(test, unix))]
mod spawn_tests;

#[cfg(all(test, unix))]
mod wire_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::gguf_tests::synthetic_gguf;
    use super::*;
    use crate::config::parse_config;
    use crate::gpu::GpuCollector;
    use crate::supervisor::{Supervisor, SupervisorError};
    use crate::telemetry::EventKind;
    use crate::testkit::backend::{cache_dir_settings, isolate_cache_dirs, write_fake_server};
    use crate::testkit::{
        PATIENCE, TempDir, wait_for_describing, wait_for_file_contains, wait_until,
    };
    use std::fs::{self, File};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[test]
    fn probe_start_preflight_rejects_unknown_preset_without_stopping_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let manager = test_probe_manager(&temp);

        assert_probe_start_rejected_without_primary_mutation(
            &manager,
            &supervisor,
            r#"{"model":"test-model","preset":"missing","profile":"quick"}"#,
            "unknown preset: missing",
        );
    }

    #[test]
    fn probe_start_preflight_rejects_missing_artifact_without_stopping_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let artifact = config.settings.model_dir.join("test.gguf");
        let supervisor = running_probe_supervisor(config, &fake_log);
        fs::remove_file(&artifact).unwrap();
        let manager = test_probe_manager(&temp);

        assert_probe_start_rejected_without_primary_mutation(
            &manager,
            &supervisor,
            r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#,
            &format!("model artifact is missing: {}", artifact.display()),
        );
    }

    #[test]
    fn probe_start_preflight_rejects_missing_executable_without_stopping_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let executable = config.backends["llama-cpp"].program.clone();
        let supervisor = running_probe_supervisor(config, &fake_log);
        fs::remove_file(&executable).unwrap();
        let manager = test_probe_manager(&temp);

        assert_probe_start_rejected_without_primary_mutation(
            &manager,
            &supervisor,
            r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#,
            &format!(
                "backend executable is missing or not executable: {}",
                executable.display()
            ),
        );
    }

    #[test]
    fn probe_start_preflight_preserves_build_command_mmproj_error_and_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let missing_mmproj = temp.join("models/missing-mmproj.gguf");
        let mut updated = supervisor.lock_recover().config_snapshot();
        updated.models[0].mmproj = Some("missing-mmproj.gguf".to_string());
        supervisor.lock_recover().replace_config(updated).unwrap();
        let manager = test_probe_manager(&temp);

        assert_probe_start_rejected_without_primary_mutation(
            &manager,
            &supervisor,
            r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#,
            &format!("missing mmproj: {}", missing_mmproj.display()),
        );
    }

    #[test]
    fn probe_start_preflight_builds_without_rebinding_the_current_port() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let occupied_port = listener.local_addr().unwrap().port();
        let request = ProbeRequest {
            model: "test-model".to_string(),
            preset: "balanced".to_string(),
            profile: Some(ProbeProfile::Quick),
        };

        preflight_probe_start(
            &config,
            &request,
            Some(Port::from(occupied_port)),
            &EngineBuilds::static_only(),
        )
        .unwrap();
    }

    #[test]
    fn concurrent_editor_change_is_preserved_and_apply_reports_conflict() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let original = fs::read_to_string(&config_path).unwrap();
        let edited = format!("{original}\n# external editor owns this change\n");
        let reached = Arc::new(std::sync::Barrier::new(2));
        let resume = Arc::new(std::sync::Barrier::new(2));
        manager.set_hooks_for_test(ProbeHooks {
            apply_pause: Some(ProbeCompletionPause {
                reached: Arc::clone(&reached),
                resume: Arc::clone(&resume),
            }),
            ..ProbeHooks::default()
        });
        let manager = Arc::new(manager);
        let apply_manager = Arc::clone(&manager);
        let apply_supervisor = Arc::clone(&supervisor);
        let apply_path = config_path.clone();
        let apply = thread::spawn(move || {
            apply_manager.apply_last_recommendation_json(&apply_path, &apply_supervisor)
        });
        reached.wait();
        fs::write(&config_path, &edited).unwrap();
        resume.wait();
        let error = apply
            .join()
            .unwrap()
            .expect_err("concurrent edit must cause a conflict");
        assert!(error.to_string().contains("changed"), "{error}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), edited);
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            2222
        );
    }

    #[test]
    fn invalid_candidate_never_changes_live_file_or_leaves_a_stage() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let invalid = fs::read_to_string(&config_path)
            .unwrap()
            .replace("default_model = \"first\"", "default_model = \"missing\"");
        fs::write(&config_path, &invalid).unwrap();
        let before = fs::read_dir(temp.path()).unwrap().count();
        let error = manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap_err();
        assert!(error.to_string().contains("missing"), "{error}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), invalid);
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), before);
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            2222
        );
    }

    #[test]
    fn context_apply_replaces_the_file_atomically_for_existing_readers() {
        use std::io::Read;
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let original = fs::read_to_string(&config_path).unwrap();
        let mut open_reader = File::open(&config_path).unwrap();
        manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap();
        let mut reader_contents = String::new();
        open_reader.read_to_string(&mut reader_contents).unwrap();
        assert_eq!(
            reader_contents, original,
            "existing readers saw an in-place rewrite"
        );
        assert!(
            fs::read_to_string(&config_path)
                .unwrap()
                .contains("context = 73728")
        );
    }

    #[test]
    fn apply_last_recommendation_updates_matching_toml_model_context() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);

        let json = manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap();

        assert!(json.contains(r#""ok":true"#));
        assert!(json.contains(r#""applied_context":73728"#));
        let updated = fs::read_to_string(&config_path).unwrap();
        assert!(updated.contains("key = \"first\"\nfile = \"first.gguf\""));
        assert!(updated.contains("context = 1111"));
        assert!(updated.contains("key = \"target\"\nfile = \"target.gguf\""));
        assert!(updated.contains("context = 73728"));
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            73_728
        );
    }

    /// A schema 2 row without a `context` key is applied through its profile, divided among its
    /// slots and rounded down; the response reports the context the row now loads with.
    #[test]
    fn apply_on_a_lifted_row_writes_the_per_slot_context_and_reports_what_it_loads_with() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let v1 = fs::read_to_string(&config_path).unwrap();
        let lifted = format!(
            "schema = 2\n{}\n[models.profile]\ncontext_per_slot = 1000\nslots = 5\n",
            v1.replace("context = 2222\n", "")
        );
        fs::write(&config_path, lifted).unwrap();

        let json = manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap();

        // 73728 over 5 slots is 14745 each, which loads as 73725.
        assert!(json.contains(r#""applied_context":73725"#), "{json}");
        let updated = fs::read_to_string(&config_path).unwrap();
        assert!(updated.contains("context_per_slot = 14745\n"), "{updated}");
        assert!(
            updated.contains("context = 1111"),
            "the other row is untouched"
        );
        assert!(
            !updated.contains("context = 73728"),
            "no total beside the profile"
        );
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            73_725
        );
    }

    /// A row the user catalog defines wins over the one in the file being edited, so the edit
    /// would change nothing the daemon uses: it is refused and nothing is written.
    #[test]
    fn apply_to_a_row_the_user_catalog_shadows_is_refused_and_changes_nothing() {
        let temp = TempDir::new("context-probe");
        let config_home = temp.join("config-home");
        temp.write(
            "config-home/inference-brain/catalog.toml",
            "[[models]]\nkey = \"target\"\nfile = \"target.gguf\"\nalias = \"target\"\npurpose = \"test\"\ncontext = 5000\nquant = \"fake\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nhint = \"user\"\nargs = []\n",
        );
        crate::host_config::with_user_config_home(&config_home, || {
            let (config_path, supervisor, manager) = apply_test_fixture(&temp);
            let original = fs::read_to_string(&config_path).unwrap();

            let error = manager
                .apply_last_recommendation_json(&config_path, &supervisor)
                .unwrap_err();

            assert!(
                matches!(
                    &error,
                    ProbeError::ConfigEdit(crate::config_edit::ConfigEditError::RowShadowed { model }) if model == "target"
                ),
                "{error:?}"
            );
            assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
            assert_eq!(
                supervisor
                    .lock_recover()
                    .config_snapshot()
                    .model("target")
                    .unwrap()
                    .context,
                5000,
                "the running config is the one it was"
            );
        });
    }

    #[test]
    fn apply_and_probe_start_are_serialized_after_apply_validation() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let original = fs::read_to_string(&config_path).unwrap();
        let reached = Arc::new(std::sync::Barrier::new(2));
        let resume = Arc::new(std::sync::Barrier::new(2));
        let manager = Arc::new(manager);
        manager.set_hooks_for_test(ProbeHooks {
            apply_pause: Some(ProbeCompletionPause {
                reached: Arc::clone(&reached),
                resume: Arc::clone(&resume),
            }),
            ..ProbeHooks::default()
        });

        let apply_manager = Arc::clone(&manager);
        let apply_supervisor = Arc::clone(&supervisor);
        let apply_path = config_path.clone();
        let apply = thread::spawn(move || {
            apply_manager.apply_last_recommendation_json(&apply_path, &apply_supervisor)
        });
        reached.wait();

        let start_manager = Arc::clone(&manager);
        let start_supervisor = Arc::clone(&supervisor);
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);
        let start = thread::spawn(move || {
            let result = start_manager.start_json(
                &probe_request(r#"{"model":"target","preset":"balanced","profile":"quick"}"#),
                &start_supervisor,
                Arc::new(GpuCollector::new()),
            );
            started_tx.send(result).unwrap();
        });

        assert!(
            manager.state.try_lock_recover().is_none(),
            "validated config edit must retain the probe-state lock"
        );
        assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
        resume.wait();
        assert!(apply.join().unwrap().is_ok());
        assert!(
            started_rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        start.join().unwrap();
        manager.cancel_json();
        wait_for_status(&manager, r#""active":null"#);
        assert!(
            fs::read_to_string(&config_path)
                .unwrap()
                .contains("context = 73728")
        );
    }

    #[test]
    fn active_probe_rejects_apply_without_modifying_config_file() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let original = fs::read_to_string(&config_path).unwrap();
        manager
            .start_json(
                &probe_request(r#"{"model":"target","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, r#""current_context":2222"#);

        let error = manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap_err();

        assert!(matches!(error, ProbeError::ApplyWhileActive), "{error:?}");
        assert_eq!(
            error.to_string(),
            "cannot apply while context probe is active"
        );
        assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            2222
        );
        manager.cancel_json();
        wait_for_status(&manager, r#""active":null"#);
    }

    #[test]
    fn rejected_config_replacement_leaves_the_shared_file_untouched() {
        let temp = TempDir::new("context-probe");
        let (config_path, supervisor, manager) = apply_test_fixture(&temp);
        let original = fs::read_to_string(&config_path).unwrap();
        let lease = supervisor
            .lock_recover()
            .acquire_context_probe_lease()
            .unwrap();

        let error = manager
            .apply_last_recommendation_json(&config_path, &supervisor)
            .unwrap_err();

        assert!(
            matches!(
                error,
                ProbeError::Supervisor(SupervisorError::PrimaryLifecycleReserved)
            ),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
        assert_eq!(
            supervisor
                .lock_recover()
                .config_snapshot()
                .model("target")
                .unwrap()
                .context,
            2222
        );
        supervisor
            .lock_recover()
            .lease
            .release_context_probe_lease(&lease)
            .unwrap();
    }

    #[test]
    fn deep_probe_tests_exact_configured_context_when_no_higher_estimate_exists() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config_with_context(&temp, &fake_log, 200_000);
        fs::write(
            temp.join("models/test.gguf"),
            synthetic_gguf(&[("qwen35.context_length", 262_144)]),
        )
        .unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        supervisor.lock_recover().start_fallback().unwrap();
        wait_for_file_contains(&fake_log, "--port 0");
        fs::write(&fake_log, "").unwrap();
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        );

        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"deep"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_file_contains(&fake_log, "fake");

        let command_log = fs::read_to_string(&fake_log).unwrap();
        assert!(command_log.contains("-c 200000"));
        assert!(!command_log.contains("-c 196608"));
    }

    #[test]
    fn probe_status_reports_current_candidate_progress() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        supervisor.lock_recover().start_fallback().unwrap();
        wait_for_file_contains(&fake_log, "--port 0");
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(500),
            Duration::from_millis(50),
        );

        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();

        wait_for_status(&manager, r#""current_context":32768"#);
        let status = manager.status_json();
        assert!(status.contains(r#""completed_cases":0"#));
    }

    #[test]
    fn active_probe_lease_rejects_switch_and_restores_captured_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let captured_model = supervisor.lock_recover().current_model_key().unwrap();
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(500),
            Duration::from_millis(20),
        );
        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, r#""current_context":32768"#);

        let switch_error = supervisor
            .lock_recover()
            .switch(
                LaunchRequest {
                    model: "test-model".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(18_499)),
                    extra_args: Vec::new(),
                },
                EventKind::Switched,
            )
            .unwrap_err();

        assert!(
            matches!(
                switch_error,
                crate::control_error::ControlError::LifecycleConflict(_)
            ),
            "{switch_error:?}"
        );
        assert!(
            switch_error
                .to_string()
                .contains("primary lifecycle is reserved by an active context probe"),
            "{switch_error}"
        );
        assert_eq!(
            supervisor.lock_recover().current_model_key().as_deref(),
            Some(captured_model.as_str())
        );
        manager.cancel_json();
        wait_for_status(&manager, "\"active\":null");
        let mut supervisor = supervisor.lock_recover();
        assert_eq!(
            supervisor.current_model_key().as_deref(),
            Some(captured_model.as_str())
        );
        assert!(supervisor.current_pids().0.is_some());
        let status = supervisor.status_json();
        assert!(status.contains("context_probe_restored"), "{status}");
    }

    #[test]
    fn shutdown_wins_while_probe_completion_is_paused_without_relaunch() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let launches_before = fake_launch_count(&fake_log);
        let reached = Arc::new(std::sync::Barrier::new(2));
        let resume = Arc::new(std::sync::Barrier::new(2));
        let manager = Arc::new(test_probe_manager(&temp));
        manager.set_hooks_for_test(ProbeHooks {
            completion_pause: Some(ProbeCompletionPause {
                reached: Arc::clone(&reached),
                resume: Arc::clone(&resume),
            }),
            ..ProbeHooks::default()
        });
        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        reached.wait();

        let manager_for_shutdown = Arc::clone(&manager);
        let shutdown = thread::spawn(move || manager_for_shutdown.shutdown());
        wait_until("manager shutdown flag", PATIENCE, || {
            manager.shutting_down_for_test()
        });
        resume.wait();
        shutdown.join().unwrap().unwrap();

        assert!(manager.status_json().contains(r#""active":null"#));
        assert_eq!(supervisor.lock_recover().current_pids().0, None);
        assert_eq!(fake_launch_count(&fake_log), launches_before + 1);
        supervisor.lock_recover().start_fallback().unwrap();
    }

    #[test]
    fn worker_panic_before_primary_stop_clears_active_and_releases_lease() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let original_pid = supervisor.lock_recover().current_pids().0;
        let manager = test_probe_manager(&temp);
        manager.set_hooks_for_test(ProbeHooks {
            panic_at: Some(ProbePanicPoint::BeforePrimaryStop),
            ..ProbeHooks::default()
        });

        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, r#""active":null"#);

        assert_eq!(supervisor.lock_recover().current_pids().0, original_pid);
        assert!(manager.status_json().contains("worker panicked"));
        supervisor.lock_recover().restart().unwrap();
    }

    #[test]
    fn worker_panic_after_probe_child_spawn_kills_child_and_restores_primary() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let spawned_child_pid = Arc::new(Mutex::new(None));
        let manager = test_probe_manager(&temp);
        manager.set_hooks_for_test(ProbeHooks {
            panic_at: Some(ProbePanicPoint::AfterProbeChildSpawn),
            spawned_child_pid: Some(Arc::clone(&spawned_child_pid)),
            ..ProbeHooks::default()
        });

        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, r#""active":null"#);

        let probe_pid = spawned_child_pid.lock_recover().expect("probe child pid");
        wait_until("probe child exit after worker panic", PATIENCE, || {
            !Path::new(&format!("/proc/{probe_pid}")).exists()
        });
        assert_eq!(
            supervisor.lock_recover().current_model_key().as_deref(),
            Some("test-model")
        );
        assert!(supervisor.lock_recover().current_pids().0.is_some());
        assert!(manager.status_json().contains("worker panicked"));
        supervisor.lock_recover().restart().unwrap();
    }

    #[test]
    fn dropping_active_probe_manager_joins_worker_and_releases_lease() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = running_probe_supervisor(config, &fake_log);
        let captured_model = supervisor.lock_recover().current_model_key().unwrap();
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, r#""current_context":32768"#);

        let started = Instant::now();
        drop(manager);

        assert!(started.elapsed() < Duration::from_secs(1));
        let mut supervisor = supervisor.lock_recover();
        assert_eq!(
            supervisor.current_model_key().as_deref(),
            Some(captured_model.as_str())
        );
        assert!(supervisor.current_pids().0.is_some());
        supervisor.restart().unwrap();
    }

    #[test]
    fn probe_job_writes_results_and_restores_previous_model() {
        let temp = TempDir::new("context-probe");
        let fake_log = temp.join("fake.log");
        let config = fake_config(&temp, &fake_log);
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        supervisor.lock_recover().start_fallback().unwrap();
        wait_for_file_contains(&fake_log, "--port 0");
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        );

        manager
            .start_json(
                &probe_request(r#"{"model":"test-model","preset":"balanced","profile":"quick"}"#),
                &supervisor,
                Arc::new(GpuCollector::new()),
            )
            .unwrap();
        wait_for_status(&manager, "\"active\":null");

        let result_dir = only_child_dir(&temp.join("benchmark-results"));
        assert!(result_dir.join("results.tsv").is_file());
        assert!(result_dir.join("results.md").is_file());
        assert!(
            fs::read_to_string(result_dir.join("results.tsv"))
                .unwrap()
                .contains("load_failed")
        );
        assert_eq!(
            supervisor.lock_recover().current_model_key().as_deref(),
            Some("test-model")
        );
        let status = manager.status_json();
        assert!(status.contains(r#""status":"failed""#));
        assert!(status.contains(r#""can_apply":false"#));
    }

    pub(super) fn fake_config(temp: &TempDir, fake_log: &Path) -> Config {
        fake_config_with_context(temp, fake_log, 32_768)
    }

    pub(super) fn apply_test_fixture(
        temp: &TempDir,
    ) -> (PathBuf, Arc<Mutex<Supervisor>>, ContextProbeManager) {
        let config_path = temp.join("models.toml");
        let llama_dir = temp.join("fake-llama");
        let model_dir = temp.join("models");
        fs::create_dir_all(&model_dir).unwrap();
        fs::write(model_dir.join("first.gguf"), b"fake").unwrap();
        fs::write(model_dir.join("target.gguf"), b"fake").unwrap();
        write_fake_server(
            &llama_dir.join("build/bin/llama-server"),
            "#!/usr/bin/env bash\nsleep 2\n",
        );
        fs::write(
            &config_path,
            format!(
                r#"[settings]
default_model = "first"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "{}"
model_dir = "{}"
{}
[presets.balanced]
args = []

[[models]]
key = "first"
file = "first.gguf"
alias = "first"
purpose = "test"
context = 1111
quant = "fake"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "first"
args = []

[[models]]
key = "target"
file = "target.gguf"
alias = "target"
purpose = "test"
context = 2222
quant = "fake"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "target"
args = []
"#,
                llama_dir.display(),
                model_dir.display(),
                cache_dir_settings(temp),
            ),
        )
        .unwrap();
        let config = Config::load(&config_path).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        let manager = ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(20),
            Duration::from_millis(20),
        );
        manager.record_last_result_for_test("target", Some(73_728));
        (config_path, supervisor, manager)
    }

    pub(super) fn fake_config_with_context(
        temp: &TempDir,
        fake_log: &Path,
        context: u64,
    ) -> Config {
        let llama_dir = temp.join("fake-llama");
        let model_dir = temp.join("models");
        fs::create_dir_all(&model_dir).unwrap();
        fs::write(model_dir.join("test.gguf"), b"not a real gguf").unwrap();
        let script = format!(
            "#!/usr/bin/env bash\necho fake \"$@\" >> {}\nsleep 2\n",
            fake_log.display()
        );
        write_fake_server(&llama_dir.join("build/bin/llama-server"), &script);
        let mut config = parse_config(&format!(
            r#"
[settings]
default_model = "test-model"
default_preset = "balanced"
default_port = 0
llama_cpp_dir = "{}"
model_dir = "{}"

[presets.balanced]
args = []

[[models]]
key = "test-model"
file = "test.gguf"
alias = "inference-brain,test-model"
purpose = "test"
context = {context}
quant = "fake"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = ["--host", "127.0.0.1"]
"#,
            llama_dir.display(),
            model_dir.display(),
        ))
        .unwrap();
        isolate_cache_dirs(&mut config, temp);
        config
    }

    fn running_probe_supervisor(config: Config, fake_log: &Path) -> Arc<Mutex<Supervisor>> {
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
            config, None, false,
        )));
        supervisor.lock_recover().start_fallback().unwrap();
        wait_for_file_contains(fake_log, "fake");
        supervisor
    }

    /// The request a route would have parsed from `body`.
    fn probe_request(body: &str) -> ProbeRequest {
        ProbeRequest::parse(body).unwrap()
    }

    fn test_probe_manager(temp: &TempDir) -> ContextProbeManager {
        ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(20),
            Duration::from_millis(20),
        )
    }

    fn assert_probe_start_rejected_without_primary_mutation(
        manager: &ContextProbeManager,
        supervisor: &Arc<Mutex<Supervisor>>,
        request: &str,
        expected_error: &str,
    ) {
        let before_pid = supervisor.lock_recover().current_pids().0;
        let result = manager.start_json(
            &probe_request(request),
            supervisor,
            Arc::new(GpuCollector::new()),
        );
        if result.is_ok() {
            manager.cancel_json();
            wait_for_status(manager, "\"active\":null");
        }

        let error = result.unwrap_err();
        assert!(error.to_string().contains(expected_error), "{error}");
        assert!(manager.status_json().contains(r#""active":null"#));
        assert_eq!(supervisor.lock_recover().current_pids().0, before_pid);
    }

    fn wait_for_status(manager: &ContextProbeManager, needle: &str) {
        wait_for_describing(&format!("status containing {needle}"), PATIENCE, || {
            let status = manager.status_json();
            if status.contains(needle) {
                Ok(())
            } else {
                Err(status)
            }
        });
    }

    fn fake_launch_count(path: &Path) -> usize {
        fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with("fake "))
            .count()
    }

    fn only_child_dir(path: &Path) -> PathBuf {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.is_dir())
            .unwrap()
    }
}
