//! The operator's pause on new model loads and the launch guard that enforces it.

use super::{Supervisor, SupervisorError};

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

    pub(super) fn ensure_model_loading_allowed(&self) -> Result<(), SupervisorError> {
        if self.model_loading_paused() {
            return Err(SupervisorError::ModelLoadingPaused);
        }
        Ok(())
    }
}
