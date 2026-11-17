//! The worker of a context probe: one job from its estimate to its results, and each case it runs.
//!
//! `run_probe_job` is the entry point; `ContextProbeManager::start_json` runs it on the worker
//! thread it spawns. It re-estimates, stops the primary, runs one backend per candidate context
//! (`run_quick_probe_cases` or `run_deep_probe_cases`, each case through `run_probe_case` on its
//! own port), writes `results.tsv` and `results.md` and returns the summary. The manager's
//! lifecycle guard restores or releases the primary afterwards, also when this code panics.
//! The Supervisor lock and `ContextProbeState` are each taken for one call and never together;
//! neither is held while the worker waits for a backend of the probe.

use super::child::{ProbeChild, start_probe_child};
use super::error::ProbeError;
use super::estimate::{deep_next_context, estimate_for_probe_model, quick_candidates};
use super::gguf::read_gguf_metadata;
use super::scrape::{
    extract_decode_tps, extract_draft_acceptance, extract_reported_context, gpu_model_mib,
    status_after_reported_context,
};
use super::status::{ActiveStatus, CaseStatus, RunStatus};
use super::{
    ProbeEnv, ProbeLifecycleGuard, ProbePanicPoint, ProbeRunSummary, ProbeStartContext,
    current_slots_json, update_active_case_completed, update_active_case_started,
    update_active_status,
};
use crate::backend_http::{BACKEND_HTTP_MAX_RESPONSE_BYTES, fetch_body_with, post_json};
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::http_lite::{HttpError, Limits};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::protocol::requests::{ProbeProfile, ProbeRequest};
use crate::sync::LockExt;
use crate::units::{Pid, Port, saturating_u16_from_usize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// What one probe run is about: its id, the model and preset it probes, how deep, and where its
/// results go.
#[derive(Clone, Debug)]
pub(super) struct ProbeJob {
    pub(super) id: u64,
    pub(super) model: String,
    pub(super) preset: String,
    pub(super) profile: ProbeProfile,
    pub(super) output_dir: PathBuf,
}

impl ProbeJob {
    /// The summary of a run that ended with `status` before any case result existed.
    pub(super) fn ended(&self, status: RunStatus) -> ProbeRunSummary {
        self.summary(status, None, Vec::new())
    }

    pub(super) fn summary(
        &self,
        status: RunStatus,
        recommended_context: Option<u64>,
        rows: Vec<ProbeCaseResult>,
    ) -> ProbeRunSummary {
        ProbeRunSummary {
            id: self.id,
            model: self.model.clone(),
            preset: self.preset.clone(),
            profile: self.profile,
            status,
            output_dir: self.output_dir.clone(),
            recommended_context,
            rows,
        }
    }
}

/// A probe run in progress: the job, the configuration it probes with and its surroundings.
struct ProbeRun<'a> {
    job: &'a ProbeJob,
    config: &'a Config,
    /// The daemon's engine builds, which every case's plan reads.
    builds: &'a EngineBuilds,
    env: &'a ProbeEnv,
}

/// The context sizes a run searches between.
#[derive(Clone, Copy, Debug)]
struct ContextBounds {
    configured: u64,
    estimated: u64,
    metadata: u64,
}

pub(super) fn run_probe_job(job: &ProbeJob, start: &ProbeStartContext, env: &ProbeEnv) {
    let mut lifecycle = ProbeLifecycleGuard::new(job.clone(), start.lease.clone(), env.clone());
    let execution = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute_probe_job(job, start, env, &mut lifecycle)
    }));
    let summary = match execution {
        Ok(summary) => summary,
        Err(payload) => lifecycle.failure_summary(RunStatus::failed_because(format!(
            "context probe worker panicked: {}",
            panic_payload_message(payload.as_ref())
        ))),
    };
    lifecycle.finish(summary);
}

/// The probe from its estimate to its results: re-estimates the context, stops the primary and
/// runs the cases. Whatever ends the run early is the summary it returns.
fn execute_probe_job(
    job: &ProbeJob,
    start: &ProbeStartContext,
    env: &ProbeEnv,
    lifecycle: &mut ProbeLifecycleGuard,
) -> ProbeRunSummary {
    update_active_status(&env.state, job.id, ActiveStatus::Estimating);
    let estimated_context = match estimate_before_run(job, start, env) {
        Ok(estimated) => estimated,
        Err(error) => return job.ended(RunStatus::failed_because(error)),
    };
    if env.cancelled() {
        return job.ended(RunStatus::cancelled());
    }

    env.hooks.panic_if(ProbePanicPoint::BeforePrimaryStop);
    update_active_status(&env.state, job.id, ActiveStatus::Running);
    let stopped = env
        .supervisor
        .lock_recover()
        .stop_primary_for_probe(&start.lease);
    if let Err(error) = stopped {
        return job.ended(RunStatus::failed_because(error));
    }
    lifecycle.mark_primary_stopped();
    let run = ProbeRun {
        job,
        config: &start.config,
        builds: &start.builds,
        env,
    };
    run_probe_job_inner(&run, estimated_context)
        .unwrap_or_else(|error| job.ended(RunStatus::failed_because(error)))
}

/// Estimates the context the probe starts from, with the machine as it is now, and keeps the
/// estimate as the manager's last one.
fn estimate_before_run(
    job: &ProbeJob,
    start: &ProbeStartContext,
    env: &ProbeEnv,
) -> Result<u64, ProbeError> {
    // No model-file scope: the estimate reads the device memory, and the two mapping
    // keys of the board stand `null` for a probe's own child.
    let gpu_json = env
        .gpu
        .snapshot_json(start.model_pid, start.approval_pid, None);
    let slots_json = current_slots_json(
        start.current_port,
        start.backend,
        Duration::from_millis(750),
    );
    let request = ProbeRequest {
        model: job.model.clone(),
        preset: job.preset.clone(),
        profile: Some(job.profile),
    };
    let fresh_estimate = estimate_for_probe_model(
        &start.config,
        start.current_model.as_deref(),
        &gpu_json,
        &slots_json,
        &request,
    )?;
    env.state.lock_recover().last_estimate = Some(fresh_estimate.clone());
    Ok(fresh_estimate.estimate.estimated_context)
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.as_str()
    } else {
        "unknown panic payload"
    }
}

fn run_probe_job_inner(
    run: &ProbeRun<'_>,
    estimated_context: u64,
) -> Result<ProbeRunSummary, ProbeError> {
    let ProbeRun {
        job, config, env, ..
    } = run;
    fs::create_dir_all(&job.output_dir).map_err(|source| ProbeError::CreateOutputDir {
        path: job.output_dir.clone(),
        source,
    })?;
    let model = config
        .model(&job.model)
        .ok_or_else(|| ProbeError::UnknownModel {
            model: job.model.clone(),
        })?;
    let model_path = config.settings.model_dir.join(&model.file);
    // best effort: a model without readable metadata is probed without the estimate
    let metadata = read_gguf_metadata(&model_path).ok();
    let bounds = ContextBounds {
        configured: model.context as u64,
        estimated: estimated_context,
        metadata: metadata
            .as_ref()
            .and_then(|metadata| metadata.row_ceiling(model))
            .unwrap_or(model.context as u64),
    };
    let rows = if job.profile == ProbeProfile::Deep {
        run_deep_probe_cases(run, bounds)
    } else {
        run_quick_probe_cases(run, bounds)
    };
    write_probe_results(job, &rows)?;
    let recommended_context = rows
        .iter()
        .filter(|row| row.status.is_ok())
        .map(|row| row.requested_context)
        .max();
    let status = probe_run_status(env.cancelled(), &rows);
    Ok(job.summary(status, recommended_context, rows))
}

/// One case per quick candidate, each on its own port, until the run is cancelled.
fn run_quick_probe_cases(run: &ProbeRun<'_>, bounds: ContextBounds) -> Vec<ProbeCaseResult> {
    let mut rows = Vec::new();
    let candidates = quick_candidates(bounds.configured, bounds.estimated, Some(bounds.metadata));
    for (index, context) in candidates.into_iter().enumerate() {
        if run.env.cancelled() {
            break;
        }
        update_active_case_started(&run.env.state, run.job.id, context);
        let port = Port::from(18_080_u16.saturating_add(saturating_u16_from_usize(index)));
        let result = run_probe_case(run, context, port);
        update_active_case_completed(&run.env.state, run.job.id, &result);
        rows.push(result);
    }
    rows
}

pub(super) fn probe_run_status(cancelled: bool, rows: &[ProbeCaseResult]) -> RunStatus {
    if cancelled {
        return RunStatus::cancelled();
    }
    if rows.iter().any(|row| row.status.is_ok()) {
        RunStatus::completed()
    } else {
        RunStatus::failed()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProbeCaseResult {
    pub(super) requested_context: u64,
    pub(super) reported_context: Option<u64>,
    pub(super) status: CaseStatus,
    pub(super) ready_model_mib: Option<u64>,
    pub(super) after_model_mib: Option<u64>,
    pub(super) decode_tps: Option<f64>,
    pub(super) draft_acceptance: Option<String>,
    pub(super) log_path: PathBuf,
}

impl ProbeCaseResult {
    /// A case that has not got further than being asked for.
    fn load_failed(requested_context: u64, log_path: PathBuf) -> Self {
        Self {
            requested_context,
            reported_context: None,
            status: CaseStatus::LoadFailed,
            ready_model_mib: None,
            after_model_mib: None,
            decode_tps: None,
            draft_acceptance: None,
            log_path,
        }
    }

    /// The cells of the results tables: requested and reported context, status, the two memory
    /// readings, decode speed, draft acceptance and the log path; an unknown value is empty.
    pub(super) fn cells(&self) -> [String; 8] {
        fn number<T: ToString>(value: Option<T>) -> String {
            value.map(|value| value.to_string()).unwrap_or_default()
        }
        [
            self.requested_context.to_string(),
            number(self.reported_context),
            self.status.to_string(),
            number(self.ready_model_mib),
            number(self.after_model_mib),
            self.decode_tps
                .map(|value| format!("{value:.2}"))
                .unwrap_or_default(),
            self.draft_acceptance.clone().unwrap_or_default(),
            self.log_path.display().to_string(),
        ]
    }
}

/// Cases at the contexts `deep_next_context` picks, each on its own port, until it has nothing
/// left to try or the run is cancelled.
fn run_deep_probe_cases(run: &ProbeRun<'_>, bounds: ContextBounds) -> Vec<ProbeCaseResult> {
    let step = 8_192;
    let mut rows = Vec::new();
    let mut port_offset = 0u16;
    while !run.env.cancelled() {
        let Some(context) = deep_next_context(
            &rows,
            bounds.configured,
            bounds.estimated,
            bounds.metadata,
            step,
        ) else {
            break;
        };
        update_active_case_started(&run.env.state, run.job.id, context);
        let result = run_probe_case(run, context, Port::from(18_080 + port_offset));
        port_offset = port_offset.saturating_add(1);
        update_active_case_completed(&run.env.state, run.job.id, &result);
        rows.push(result);
    }
    rows
}

/// The plan of one probe case: the row's own launch with `context` as a request argument, on
/// `port`. The context is a total, as the row's `-c` is; the row's `--parallel` is left as it is.
pub(super) fn probe_case_plan(
    config: &Config,
    builds: &EngineBuilds,
    job: &ProbeJob,
    context: u64,
    port: Port,
) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        builds,
        &LaunchRequest {
            model: job.model.clone(),
            preset: job.preset.clone(),
            port: Some(port),
            extra_args: vec!["-c".to_string(), context.to_string()],
        },
        LaunchRole::Probe { context },
    )
}

/// Runs the backend at `context` on `port` and measures it. A case that cannot start, load or
/// answer is a row with the status that says why, never an error.
fn run_probe_case(run: &ProbeRun<'_>, context: u64, port: Port) -> ProbeCaseResult {
    let ProbeRun {
        job,
        config,
        builds,
        env,
    } = run;
    let safe_model = job
        .model
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    let log_path = job
        .output_dir
        .join(format!("{safe_model}__ctx_{context}.log"));
    let mut result = ProbeCaseResult::load_failed(context, log_path.clone());
    let plan = match probe_case_plan(config, builds, job, context, port) {
        Ok(plan) => plan,
        Err(error) => {
            // best effort: the probe log is diagnostics; the case status carries the failure
            let _ = fs::write(&log_path, format!("command_error={error}\n"));
            result.status = CaseStatus::CommandFailed;
            return result;
        }
    };
    // A std::process::Child keeps running when merely dropped. Keep it behind
    // an RAII guard so cancellation, early returns, and caught worker panics
    // all terminate and reap the probe backend before primary restoration.
    let mut child = match start_probe_child(&plan, &log_path) {
        Ok(child) => child,
        Err(error) => {
            result.status = error.case_status();
            return result;
        }
    };
    let child_pid = child.id();
    env.hooks.record_spawned_child(child_pid);
    env.hooks.panic_if(ProbePanicPoint::AfterProbeChildSpawn);
    if wait_for_probe_ready(port, env.ready_timeout, &mut child, &env.cancel_requested) {
        measure_served_case(env, port, child_pid, &mut result);
    }
    child.terminate();
    result.reported_context = extract_reported_context(&log_path);
    result.status = status_after_reported_context(
        result.status,
        result.requested_context,
        result.reported_context,
    );
    result.decode_tps = extract_decode_tps(&log_path);
    result.draft_acceptance = extract_draft_acceptance(&log_path);
    result
}

/// A probe backend that serves: how much memory it holds, whether it answers a completion, and
/// how much it holds afterwards.
fn measure_served_case(env: &ProbeEnv, port: Port, child_pid: Pid, result: &mut ProbeCaseResult) {
    let (_, approval_pid) = env.supervisor.lock_recover().current_pids();
    // No scope for the model's files: the probe's child has no row of the published list.
    let ready_gpu = env.gpu.snapshot_json(Some(child_pid), approval_pid, None);
    result.ready_model_mib = gpu_model_mib(&ready_gpu);
    if post_probe_completion(port, env.request_timeout, &env.cancel_requested).is_ok() {
        result.status = CaseStatus::Ok;
    } else {
        result.status = CaseStatus::RequestFailed;
    }
    let after_gpu = env.gpu.snapshot_json(Some(child_pid), approval_pid, None);
    result.after_model_mib = gpu_model_mib(&after_gpu);
}

fn wait_for_probe_ready(
    port: Port,
    timeout: Duration,
    child: &mut ProbeChild,
    cancel_requested: &Arc<AtomicBool>,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if cancel_requested.load(Ordering::SeqCst) {
            return false;
        }
        if child.has_exited() {
            return false;
        }
        let limits = probe_limits(Duration::from_millis(500), Some(cancel_requested));
        if fetch_body_with(port, "/v1/models", &limits).is_ok()
            && !cancel_requested.load(Ordering::SeqCst)
        {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The chat completion every probed backend is asked for once it serves.
pub(super) const PROBE_COMPLETION_PAYLOAD: &str = r#"{"model":"inference-brain","messages":[{"role":"user","content":"Say ok."}],"max_tokens":8,"temperature":0.2,"stream":false}"#;

pub(super) fn post_probe_completion(
    port: Port,
    timeout: Duration,
    cancel_requested: &Arc<AtomicBool>,
) -> Result<(), HttpError> {
    let limits = probe_limits(timeout, Some(cancel_requested));
    post_json(
        port,
        "/v1/chat/completions",
        PROBE_COMPLETION_PAYLOAD.as_bytes(),
        &limits,
    )?;
    // A probe cancelled while the answer arrived does not count that answer.
    if cancel_requested.load(Ordering::SeqCst) {
        return Err(HttpError::Cancelled);
    }
    Ok(())
}

/// What one probe call may take: `timeout`, the usual cap on a backend's answer, and, for a
/// call a cancelled probe must not wait out, the probe's cancel flag.
pub(super) fn probe_limits(
    timeout: Duration,
    cancel_requested: Option<&Arc<AtomicBool>>,
) -> Limits {
    Limits {
        cancel: cancel_requested.map(Arc::clone),
        ..Limits::new(timeout, BACKEND_HTTP_MAX_RESPONSE_BYTES)
    }
}

/// Writes the results of a run next to its logs, as a tab-separated table and a Markdown one.
pub(super) fn write_probe_results(
    job: &ProbeJob,
    rows: &[ProbeCaseResult],
) -> Result<(), ProbeError> {
    let ProbeJob {
        model,
        preset,
        profile,
        output_dir,
        ..
    } = job;
    let mut tsv = String::from(
        "model\tpreset\tprofile\trequested_context\treported_context\tstatus\tready_model_mib\tafter_model_mib\tdecode_tps\tdraft_acceptance\tlog\n",
    );
    for row in rows {
        tsv.push_str(&format!(
            "{model}\t{preset}\t{profile}\t{}\n",
            row.cells().join("\t")
        ));
    }
    write_result_file(&output_dir.join("results.tsv"), tsv)?;

    let mut md = format!(
        "# Context Probe\n\n- Model: `{model}`\n- Preset: `{preset}`\n- Profile: `{profile}`\n\n| Requested ctx | Reported ctx | Status | Ready model MiB | After model MiB | Decode tok/s | Draft acceptance | Log |\n|---:|---:|---|---:|---:|---:|---:|---|\n"
    );
    for row in rows {
        let [
            requested,
            reported,
            status,
            ready,
            after,
            decode,
            draft,
            log,
        ] = row.cells();
        md.push_str(&format!(
            "| {requested} | {reported} | {status} | {ready} | {after} | {decode} | {draft} | `{log}` |\n"
        ));
    }
    write_result_file(&output_dir.join("results.md"), md)
}

fn write_result_file(path: &Path, contents: String) -> Result<(), ProbeError> {
    fs::write(path, contents).map_err(|source| ProbeError::WriteResults {
        path: path.to_path_buf(),
        source,
    })
}
