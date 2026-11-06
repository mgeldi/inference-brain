//! `ControlAction::SetTariff` and `ControlAction::ClearTariff`: the electricity price, written
//! through the daemon.
//!
//! The daemon owns the price timeline: `POST /energy/tariff` validates the price, writes
//! `tariff.json` atomically and prices every figure from the next read on. This sends the body a
//! [`TariffEdit`] stands for, after checking it with the daemon's own validators. A price touches
//! no model, so the request does not take the operations lock (a price must not wait for a model to
//! load, and the daemon serialises tariff writes itself). It does ask for the lifecycle permission,
//! as every write to the daemon does: a service attached read-only changes nothing, a price and the
//! removal of the whole price timeline included.

use super::ProductService;
use super::actions::ActionResult;
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::product::tariff_edit::{TariffEdit, clear_body};
use serde_json::Value;
use std::time::Duration;

/// How long the daemon has to write the price.
const TARIFF_TIMEOUT: Duration = Duration::from_secs(15);

impl ProductService {
    pub(super) fn set_tariff(&self, edit: &TariffEdit) -> ActionResult {
        let body = edit
            .body()
            .map_err(|error| ProductError::Tariff(Cause::new(error)))?;
        self.tariff_request(&body, "Electricity price saved")
    }

    pub(super) fn clear_tariff(&self) -> ActionResult {
        self.tariff_request(&clear_body(), "Electricity prices removed")
    }

    fn tariff_request(&self, body: &Value, message: &str) -> ActionResult {
        self.require_lifecycle_permission()?;
        let reply = self.control_request("POST", "/energy/tariff", body, TARIFF_TIMEOUT)?;
        Ok((reply, message.into()))
    }
}
