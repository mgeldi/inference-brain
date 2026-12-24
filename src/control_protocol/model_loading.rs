//! The explicit pause or unpause of model loading, with the unload the window and the tray ask for.

use crate::control_error::ControlError;
use crate::protocol::requests::ModelLoadingRequest;
use crate::supervisor::{Supervisor, SupervisorError};
use crate::sync::LockExt;
use std::sync::Mutex;

/// The code of a start the pause refused, the word the public port uses for it too.
pub(super) const PAUSED: &str = "model_loading_paused";

/// Whether `error` is a start the standing pause refused.
pub(super) fn is_paused(error: &ControlError) -> bool {
    std::iter::successors(error.inner(), |cause| std::error::Error::source(*cause)).any(|cause| {
        matches!(
            cause.downcast_ref::<SupervisorError>(),
            Some(SupervisorError::ModelLoadingPaused)
        )
    })
}

pub(super) fn set(supervisor: &Mutex<Supervisor>, body: &str) -> super::Response {
    let request = match serde_json::from_str::<ModelLoadingRequest>(body) {
        Ok(request) => request,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let mut supervisor = supervisor.lock_recover();
    if let Err(error) = supervisor.set_model_loading_paused(request.paused) {
        return ControlError::from(error).reply();
    }
    // The pause stands first, so nothing loads again behind the unload.
    if request.paused
        && request.unload
        && let Err(error) = supervisor.unload_for_pause()
    {
        return error.reply();
    }
    super::ok_true()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_during_the_pause_is_refused_with_its_code() {
        let refused = ControlError::from(SupervisorError::ModelLoadingPaused);
        let (status, body) = super::super::outcome(Err(refused));
        assert_eq!(status, 409);
        assert!(
            body.contains(r#""error_code":"model_loading_paused""#),
            "{body}"
        );
    }
}
