//! The model editor may restart only the launch whose settings it saved. Other clients
//! can switch models while the editor is open or while preflight reads the host.

use super::{Response, ok_reply, outcome};
use crate::control_error::ControlError;
use crate::launch::LaunchRequest;
use crate::protocol::requests::RestartIfCurrent;
use crate::protocol::status::ProcessState;
use crate::supervisor::{Supervisor, ask_for_switch};
use crate::sync::LockExt;
use crate::telemetry::EventKind;
use std::sync::Mutex;

#[derive(PartialEq, Eq)]
struct RunningLaunch {
    request: LaunchRequest,
    pid: u32,
    generation: Option<u64>,
}

impl RunningLaunch {
    fn matching(supervisor: &Supervisor, key: &str) -> Option<Self> {
        let status = supervisor.status_dto();
        if status.state != ProcessState::Running || status.model.as_deref() != Some(key) {
            return None;
        }
        let transition = supervisor.transition_handle();
        let transition = transition.lock_recover();
        if transition.phase.is_moving() && transition.requested_model.as_deref() != Some(key) {
            return None;
        }
        Some(Self {
            request: supervisor.restart_request()?,
            pid: status.pid?,
            generation: status.process_generation,
        })
    }
}

fn skipped() -> Response {
    ok_reply(&serde_json::json!({"restarted": false}))
}

pub(super) fn restart(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let edit = match RestartIfCurrent::parse(body) {
        Ok(edit) => edit,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let (launch, inputs) = {
        let guard = supervisor.lock_recover();
        let Some(launch) = RunningLaunch::matching(&guard, &edit.model) else {
            return skipped();
        };
        if let Err(error) = guard.ensure_primary_lifecycle_available() {
            return ControlError::from(error).reply();
        }
        (launch, guard.launch_inputs())
    };
    let credentials = inputs.credentials_for(&launch.request);
    let preflight = ask_for_switch(supervisor, &launch.request, edit.override_preflight);
    let mut guard = supervisor.lock_recover();
    if RunningLaunch::matching(&guard, &edit.model).as_ref() != Some(&launch) {
        return skipped();
    }
    if let Err(error) = guard.ensure_primary_lifecycle_available() {
        return ControlError::from(error).reply();
    }
    outcome(credentials.and_then(|secrets| {
        guard.switch_outcome_checked(launch.request, secrets, preflight, EventKind::Restarted)
    }))
}
