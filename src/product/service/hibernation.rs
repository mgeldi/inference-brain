//! `ControlAction::SetHibernation`: the hibernation policy, written through the daemon.
//!
//! The daemon owns the policy file: `POST /hibernation` validates a whole policy, writes it
//! atomically and privately where `ib hibernation settings` writes it, and takes it up at once. The
//! edit names only the fields it changes, so this reads the policy the daemon runs under
//! (`GET /hibernation`), puts the edit in, validates the result as the daemon will, and sends it.
//! Nothing here touches a file.

use super::ProductService;
use super::actions::ActionResult;
use crate::control_error::Cause;
use crate::product::{HibernationEdit, ProductError};
use crate::protocol::hibernation::HibernationPolicyDto;
use crate::protocol::to_value;
use serde_json::{Value, json};
use std::time::Duration;

/// How long the daemon has to read or take up the policy.
const POLICY_TIMEOUT: Duration = Duration::from_secs(15);

impl ProductService {
    pub(super) fn set_hibernation(&self, edit: &HibernationEdit) -> ActionResult {
        if edit.is_empty() {
            return Err(ProductError::HibernationPolicy(Cause::message(
                "the edit names no field of the hibernation policy",
            )));
        }
        let _guard = self.lock_operations();
        self.require_lifecycle_permission()?;
        let current = self.hibernation_policy()?;
        let policy = edit
            .apply(&current)
            .map_err(|error| ProductError::HibernationPolicy(Cause::new(error)))?;
        self.control_request("POST", "/hibernation", &to_value(&policy), POLICY_TIMEOUT)?;
        Ok((
            json!({ "policy": policy }),
            "Hibernation policy saved".into(),
        ))
    }

    /// The policy the daemon runs under, as `GET /hibernation` reports it.
    fn hibernation_policy(
        &self,
    ) -> Result<crate::hibernation_policy::HibernationPolicy, ProductError> {
        let reply = self.control_request("GET", "/hibernation", &Value::Null, POLICY_TIMEOUT)?;
        reply
            .get("policy")
            .and_then(|policy| serde_json::from_value::<HibernationPolicyDto>(policy.clone()).ok())
            .and_then(|policy| policy.to_policy())
            .ok_or_else(|| {
                ProductError::HibernationPolicy(Cause::message(
                    "the daemon reports a hibernation policy this build cannot edit",
                ))
            })
    }
}
