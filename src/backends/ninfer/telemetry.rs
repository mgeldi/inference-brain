//! NInfer's telemetry hook (S3): the launch names a request log, the file NInfer appends its
//! per-request records to, and a stats interval, so the performance session has records to read
//! speed from. The log is prepared here, under the Supervisor lifecycle lock, because it is a
//! file the launch hands the server: created through its directory, pinned by identity, and
//! re-checked just before the spawn ([`TelemetryPrep::ready_for_spawn`], which asks the
//! [`SpawnGuard`] of the request log).
//!
//! Every outcome is a [`TelemetryPrep`], none stops the launch: a log that cannot be prepared
//! leaves the launch without it, with a session that is unavailable and says why. A launch that
//! sets its own stats interval keeps it; one that already names a request log has it replaced.

use super::request_log::{PreparedNinferRequestLog, RequestLogError, prepare_ninfer_request_log};
use crate::backends::adapter::{SpawnGuard, SpawnHost, TelemetryPrep};
use crate::launch::plan::LaunchPlan;
use crate::performance::{NINFER_REQUEST_LOG_SOURCE, PerformanceError, PreparedPerformanceSession};
use std::path::Path;

/// How often NInfer writes a throughput record to the request log. The cockpit's live speed
/// averages the last second of them.
const STATS_INTERVAL_MS: &str = "500";

/// Why the request log could not be named in the launch.
#[derive(Debug, thiserror::Error)]
enum TelemetryError {
    #[error("NInfer launch has no model artifact argument")]
    NoArtifact,
    #[error(transparent)]
    RequestLog(#[from] RequestLogError),
}

/// The hook of the NInfer adapter. Takes a request log the command already names out, then
/// names the one of this launch and the stats interval at the end of the arguments.
pub(crate) fn prepare_telemetry(plan: &mut LaunchPlan, host: &SpawnHost<'_>) -> TelemetryPrep {
    let Some(flags) = plan.spec().launch.request_log else {
        return TelemetryPrep::polled(plan.spec());
    };
    plan.remove_option(flags.path_flag);
    let Some(log_dir) = host.log_dir else {
        return unavailable(PerformanceError::LogDirUnavailable);
    };
    match prepare_log(plan, log_dir) {
        Ok(log) => {
            let path = log.path().to_path_buf();
            plan.append_option(flags.path_flag, &path.display().to_string());
            let mut added_options = vec![flags.path_flag];
            // A launch that sets its own interval keeps it.
            let (flag, interval) = if plan.has_option("--context-capacity") {
                ("--stats-interval", "500ms")
            } else {
                (flags.stats_interval_flag, STATS_INTERVAL_MS)
            };
            if !plan.has_option(flag) {
                plan.append_option(flag, interval);
                added_options.push(flag);
            }
            TelemetryPrep {
                session: PreparedPerformanceSession::ninfer_request_log(path),
                warning: None,
                guard: Some(Box::new(log)),
                added_options,
            }
        }
        Err(failure) => unavailable(PerformanceError::SetupFailed(failure.to_string())),
    }
}

/// The request log cannot be had: an unavailable session that says why.
fn unavailable(error: PerformanceError) -> TelemetryPrep {
    TelemetryPrep::unavailable(NINFER_REQUEST_LOG_SOURCE, error)
}

fn prepare_log(
    plan: &LaunchPlan,
    log_dir: &Path,
) -> Result<PreparedNinferRequestLog, TelemetryError> {
    let artifact = plan
        .facts()
        .model_artifact
        .as_deref()
        .ok_or(TelemetryError::NoArtifact)?;
    Ok(prepare_ninfer_request_log(log_dir, Path::new(artifact))?)
}

impl SpawnGuard for PreparedNinferRequestLog {
    fn source(&self) -> &'static str {
        NINFER_REQUEST_LOG_SOURCE
    }

    fn revalidate(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.revalidate_at_spawn()?)
    }
}

#[cfg(test)]
mod tests;
