//! The backend a measured context probe starts for one case. It is started like the primary
//! model (`process_lifecycle`): in its own process group when the backend asks for one, killed
//! when the daemon dies, and torn down as a group when the case ends, so a worker the backend
//! forked does not outlive it and a crash of the daemon does not leave a server on the GPU. Like
//! the primary model's backend it is moved into a systemd scope of its own (`platform::scope`),
//! and for more reason: a probe pushes memory on purpose, so its backend is the one a userspace
//! out-of-memory killer is likeliest to pick, and in the daemon's cgroup that takes the daemon
//! and the gateway with it. The scope sets no `MemoryHigh`: a probe measures how far the machine
//! goes, and a level of the person's would measure the level.

use super::status::CaseStatus;
use crate::credentials::{CredentialError, SystemKeyring};
use crate::launch::plan::LaunchPlan;
use crate::platform::process::{Output, Scope, Teardown};
use crate::platform::scope::{ScopeRequest, ScopeRole, place_in_system_scope};
use crate::process_lifecycle::{
    backend_process, configure_process_group, spawn_backend_before, teardown_scope,
    terminate_child, try_reap_child,
};
use crate::units::Pid;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

/// How long the spawn queue and the fork may take, as for the primary model's start.
const SPAWN_DEADLINE: Duration = Duration::from_secs(30);

/// Why a case got no backend process. The case reports [`ProbeStartError::case_status`]. A
/// `Spawn` or `Credential` error is also written to the case log (`spawn_error=`); a `Log` error
/// cannot be, for there is no log.
#[derive(Debug, thiserror::Error)]
pub(super) enum ProbeStartError {
    #[error("create the case log {}: {source}", .path.display())]
    Log {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("start {}: {source}", .program.display())]
    Spawn {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
    /// A `@credential:` value of the backend's environment could not be read. The text names the
    /// credential, never its value.
    #[error(transparent)]
    Credential(#[from] CredentialError),
}

impl ProbeStartError {
    /// The status of the case's row in the results: `load_failed` when the log could not be
    /// made, `spawn_failed` when the backend could not be started (also for a credential it
    /// needs and could not get).
    pub(super) fn case_status(&self) -> CaseStatus {
        match self {
            Self::Log { .. } => CaseStatus::LoadFailed,
            Self::Spawn { .. } | Self::Credential(_) => CaseStatus::SpawnFailed,
        }
    }
}

/// The probe's backend process. It is torn down once, by [`ProbeChild::terminate`] or, if the
/// case ends any other way (a cancelled run, an early return, a caught worker panic), on drop.
pub(super) struct ProbeChild {
    /// `None` once the process was collected or torn down.
    child: Option<Child>,
    pid: Pid,
    scope: Scope,
}

impl ProbeChild {
    pub(super) fn id(&self) -> Pid {
        self.pid
    }

    /// Whether the backend has exited. An exit is collected here, after the rest of its group
    /// was killed, so a worker it left behind does not run on and the group id is not signalled
    /// once the leader is reaped.
    pub(super) fn has_exited(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return true;
        };
        match try_reap_child(child, self.scope) {
            Ok(Some(_)) => {
                self.child = None;
                true
            }
            Ok(None) | Err(_) => false,
        }
    }

    /// Stops the backend and its group and collects the exit; later calls and the drop do
    /// nothing more. It blocks for at most 62 s: the 2 s grace of SIGTERM and the 60 s the exit
    /// may take after SIGKILL (`process_lifecycle`); past that the background reaper owns the
    /// process. A backend that prints its timings when it is told to stop adds them to the case
    /// log, which is read afterwards.
    pub(super) fn terminate(&mut self) {
        if let Some(child) = self.child.take() {
            // The result says whether the exit was collected in time. If not, the background
            // reaper of `process_lifecycle` owns the process and keeps killing it.
            terminate_child(
                child,
                Teardown {
                    scope: self.scope,
                    output: Output::Silent,
                },
            );
        }
    }
}

/// Dropping stops the backend like [`ProbeChild::terminate`], and may block as long as it.
impl Drop for ProbeChild {
    fn drop(&mut self) {
        self.terminate();
    }
}

/// Starts the probe backend of `plan` with its output in the case log.
pub(super) fn start_probe_child(
    plan: &LaunchPlan,
    log_path: &Path,
) -> Result<ProbeChild, ProbeStartError> {
    let command = plan.command();
    let log_error = |source| ProbeStartError::Log {
        path: log_path.to_path_buf(),
        source,
    };
    let mut log = File::create(log_path).map_err(log_error)?;
    // best effort: the probe log is diagnostics; the case status carries the failure
    let _ = writeln!(log, "cmd: {command}");
    let stdout = log.try_clone().map_err(log_error)?;
    let stderr = log.try_clone().map_err(log_error)?;
    // Read after the `cmd:` line above: the log shows the marker, never the secret.
    let mut process = plan
        .materialize(&SystemKeyring::new())
        .and_then(|secrets| backend_process(command, &secrets))
        .map_err(|error| {
            // best effort: the probe log is diagnostics; the case status carries the failure
            let _ = writeln!(log, "spawn_error={error}");
            ProbeStartError::from(error)
        })?;
    process
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    configure_process_group(&mut process, command.backend);
    match spawn_backend_before(process, None, Instant::now() + SPAWN_DEADLINE) {
        Ok(child) => {
            let pid = Pid::from(child.id());
            note_scope(&mut log, &command.model_key, pid);
            Ok(ProbeChild {
                pid,
                child: Some(child),
                scope: teardown_scope(command.backend),
            })
        }
        Err(source) => {
            // best effort: the probe log is diagnostics; the case status carries the failure
            let _ = writeln!(log, "spawn_error={source}");
            Err(ProbeStartError::Spawn {
                program: command.program.clone(),
                source,
            })
        }
    }
}

/// Moves the probe's backend into a systemd scope of its own and writes how that went to the case
/// log (`scope=`). The case goes on whatever the answer: a host without a user manager keeps the
/// backend in the daemon's cgroup, as before.
fn note_scope(log: &mut File, model_key: &str, pid: Pid) {
    let request = ScopeRequest {
        role: ScopeRole::Backend,
        label: model_key,
        pid,
        memory_high: None,
    };
    let line = match place_in_system_scope(&request) {
        Ok(placement) => format!(
            "scope=runs in its own systemd scope {}{}",
            placement.unit,
            placement.dropped_note()
        ),
        Err(error) => format!("scope=stays in the daemon's control group: {error}"),
    };
    // best effort: the probe log is diagnostics; the case status carries the failure
    let _ = writeln!(log, "{line}");
}
