//! Credentials before the stop: what a worker route reads before it takes the Supervisor lock, and
//! how the locked switch uses it.
//!
//! A route that replaces the running model (`/switch`, `/mode`, `/restart`, `/fallback`) takes a
//! snapshot of the catalog under a short lock ([`Supervisor::launch_inputs`]), resolves the plan
//! of the launch from it and reads the credentials the plan names ([`LaunchInputs::credentials_for`])
//! with no lock held, so the keyring (up to 10 s at an unlock prompt) never blocks the Supervisor
//! while the old model serves. It then locks the Supervisor and hands the result in
//! ([`Credentials::Prepared`]). The locked section builds its own plan when the catalog changed
//! meanwhile or the request is not the one the route prepared, and it uses the secrets only when they
//! are those of exactly the credentials its command names; else it reads again, still before
//! anything stops. A credential that cannot be read refuses the switch with the old model serving.
//!
//! A start with nothing to stop reads under the lock, when it spawns; `/stop` does too, since it
//! stops on purpose ([`Credentials::AtSpawn`]).

use super::Supervisor;
use super::start::ReadAt;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::control_error::ControlError;
use crate::credentials::{Keyring, SecretEnv};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::launcher::build_command;
use crate::launcher::preflight::JudgedFiles;
use crate::supervisor::SupervisorError;
use std::sync::Arc;

/// What a switch knows about the credentials of the model it starts.
pub(crate) enum Credentials {
    /// Nothing was read: read them under the lock, before the old model stops.
    BeforeStop,
    /// The worker route read them before the lock.
    Prepared(Box<Prepared>),
    /// Read them when the replacement spawns, after the old model stopped.
    AtSpawn,
}

impl Credentials {
    /// When the switch that holds these reads the credentials it still has to read.
    pub(super) fn read_at(&self) -> ReadAt {
        match self {
            Self::AtSpawn => ReadAt::Spawn,
            Self::BeforeStop | Self::Prepared(_) => ReadAt::BeforeStop,
        }
    }
}

/// A launch resolved and its credentials read outside the Supervisor lock. The secrets are in a
/// `SecretEnv` and nowhere else; the plan keeps the markers.
pub(crate) struct Prepared {
    request: LaunchRequest,
    config_generation: u64,
    plan: LaunchPlan,
    secrets: SecretEnv,
}

impl Prepared {
    /// Whether this was prepared for `request` against the catalog the supervisor holds now.
    fn fits(&self, request: &LaunchRequest, config_generation: u64) -> bool {
        self.config_generation == config_generation && self.request == *request
    }
}

/// What a worker route needs to prepare a launch without the Supervisor lock: a snapshot of the
/// catalog, the engine builds and where credentials are read from.
pub(crate) struct LaunchInputs {
    config: Config,
    config_generation: u64,
    builds: Arc<EngineBuilds>,
    keyring: Keyring,
}

impl LaunchInputs {
    /// The credentials for the launch of `request`, read now: the plan is resolved and checked
    /// from the snapshot, and what it names is read from the keyring. A request that would not
    /// start is not an error here: the locked switch reports why, in its own order, so this is
    /// [`Credentials::BeforeStop`]. A credential that cannot be read is the error, which the
    /// route replies with as the launch would have failed, before anything stopped.
    pub(crate) fn credentials_for(
        &self,
        request: &LaunchRequest,
    ) -> Result<Credentials, ControlError> {
        let Ok(plan) = checked_plan(&self.config, &self.builds, request) else {
            return Ok(Credentials::BeforeStop);
        };
        let secrets = plan
            .materialize(&*self.keyring.start())
            .map_err(|error| ControlError::from(SupervisorError::from(error)))?;
        Ok(Credentials::Prepared(Box::new(Prepared {
            request: request.clone(),
            config_generation: self.config_generation,
            plan,
            secrets,
        })))
    }

    /// The files the memory preflight counts for the launch of `request`, when that launch would
    /// start and can be judged against the memory of the machine
    /// (`LaunchPlan::judgeable_artifacts`): the size of its weights on disk beside the projector
    /// its card holds and the dimensions of the model's cache. `None` for any other, which the
    /// preflight leaves alone and for which nothing is measured — and no projector is weighed and
    /// no file read for a launch that is not judged. Weighs and reads files, so it runs outside
    /// the lock.
    pub(crate) fn judgeable_artifacts(&self, request: &LaunchRequest) -> Option<JudgedFiles> {
        checked_plan(&self.config, &self.builds, request)
            .ok()?
            .judgeable_artifacts(&self.config)
    }
}

/// The plan of `request` for the primary, at `Built`, and the checks a launch passes before
/// anything is stopped: the model resolves, the program is an executable and the artifacts exist.
/// Pure but for the stats of the check.
pub(super) fn checked_plan(
    config: &Config,
    builds: &EngineBuilds,
    request: &LaunchRequest,
) -> Result<LaunchPlan, LaunchError> {
    let built = build_command(config, request)?;
    let plan = LaunchPlan::from_built(config, builds, built, LaunchRole::Primary);
    plan.check(config)?;
    Ok(plan)
}

impl Supervisor {
    /// What a worker route prepares a launch from. A short lock, no I/O.
    pub(crate) fn launch_inputs(&self) -> LaunchInputs {
        LaunchInputs {
            config: self.config_snapshot(),
            config_generation: self.config_generation,
            builds: self.engine_builds(),
            keyring: self.keyring.clone(),
        }
    }

    /// The checked plan of `request` and the secrets `credentials` read for it, when they were
    /// read for this request against this catalog. Everything that can be checked without touching
    /// the running backend: an invalid request must never select a fallback.
    pub(super) fn plan_for(
        &self,
        request: &LaunchRequest,
        credentials: Credentials,
    ) -> Result<(LaunchPlan, Option<SecretEnv>), LaunchError> {
        if let Credentials::Prepared(prepared) = credentials
            && prepared.fits(request, self.config_generation)
        {
            // The files may have gone since the worker looked.
            prepared.plan.check(&self.config)?;
            let Prepared { plan, secrets, .. } = *prepared;
            return Ok((plan, Some(secrets)));
        }
        checked_plan(&self.config, &self.builds, request).map(|plan| (plan, None))
    }
}
