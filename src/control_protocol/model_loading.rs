//! The tray's explicit pause or unpause of model loading.

use crate::control_error::ControlError;
use crate::protocol::requests::ModelLoadingRequest;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use std::sync::Mutex;

pub(super) fn set(supervisor: &Mutex<Supervisor>, body: &str) -> super::Response {
    let request = match serde_json::from_str::<ModelLoadingRequest>(body) {
        Ok(request) => request,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let result = supervisor
        .lock_recover()
        .set_model_loading_paused(request.paused);
    match result {
        Ok(()) => super::ok_true(),
        Err(error) => ControlError::from(error).reply(),
    }
}
