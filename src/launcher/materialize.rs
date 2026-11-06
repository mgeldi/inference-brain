//! Reading the credentials of a launch plan. The plan and its command keep the `@credential:`
//! markers; `materialize` is the stage that reads the keyring, and the only place a resolved
//! secret comes into being (`SecretEnv`, which `process_lifecycle::backend_process` then puts into
//! the backend's environment).

use crate::credentials::{CredentialError, CredentialSource, SecretEnv};
use crate::launch::plan::LaunchPlan;

impl LaunchPlan {
    /// The secrets the plan's current command names, read from `source`. A plan that names no
    /// credential reads nothing, so a launch without credentials never touches the store.
    ///
    /// Slow work: the system store is bounded at 10 s for all the credentials of a start. A caller
    /// that can read before it takes the Supervisor lock does (the worker routes that stop a
    /// running model); the others read under it, right before the spawn.
    pub(crate) fn materialize(
        &self,
        source: &dyn CredentialSource,
    ) -> Result<SecretEnv, CredentialError> {
        if self.facts().credentials.is_empty() {
            return Ok(SecretEnv::default());
        }
        SecretEnv::resolve(&self.command().env, source)
    }
}
