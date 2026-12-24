//! The operator's pause on new model loads and the launch guard that enforces it.

use super::{Supervisor, SupervisorError};
use crate::control_error::ControlError;

impl Supervisor {
    pub(crate) fn model_loading_paused(&self) -> bool {
        self.sleep.admission().model_loading_paused()
    }

    pub(crate) fn set_model_loading_paused(&self, paused: bool) -> Result<(), SupervisorError> {
        self.ensure_daemon_active()?;
        if paused && self.lease.lifecycle_reserved() {
            return Err(SupervisorError::PrimaryLifecycleReserved);
        }
        self.sleep
            .admission()
            .set_model_loading_paused(paused, self.primary.pid());
        Ok(())
    }

    /// The unload of a pause that leaves nothing loaded: a model that runs or loads is parked as
    /// `POST /unload` parks it, and with none there is nothing to do.
    pub(crate) fn unload_for_pause(&mut self) -> Result<(), ControlError> {
        if self.primary.is_running() {
            self.unload_outcome()?;
        }
        Ok(())
    }

    pub(super) fn ensure_model_loading_allowed(&self) -> Result<(), SupervisorError> {
        if self.model_loading_paused() {
            return Err(SupervisorError::ModelLoadingPaused);
        }
        Ok(())
    }
}
