//! The two identities of a launch plan: the speed-history profile and the prompt-cache identity.
//!
//! The profile is the id and label under which the model history files a launch's measurements.
//! It is hashed from the command as the adapter rendered it (`built`), not from the command at
//! the plan's current stage, so what the later stages add (telemetry flags, the conversation slot
//! path, a staging transport) never reaches the id, and a restart that decorates again lands on
//! the same profile. The hash itself is `model_profile::from_launch`, whose normaliser tables
//! stay where they are; the profile therefore keeps the values the identity goldens pin.
//!
//! The cache identity is the opposite choice: it is hashed from the plan's current command, so it
//! is the decorated plan's. The conversation slot path (S1) is part of what a saved state fits,
//! while the metrics flag (S2) and the staging transport are not, and the digest's own
//! normalisation (`identity::fingerprint`) leaves those out. The request log of NInfer (S3) comes
//! after the cache is prepared and is ignored too.
//!
//! Unlike the stages that only transform a plan, both stat the weights, the projector and the
//! runtime program (their size and mtime are part of the id), as `from_launch` does.

use crate::config::Config;
use crate::identity::{digest, fingerprint};
use crate::launch::plan::LaunchPlan;
use crate::model_profile::{
    ProfileDescriptor, file_identity, from_launch, launch_weight_identities,
};
use std::path::Path;

impl LaunchPlan {
    /// The model-history profile of this launch for the weights at `artifact` and the vision
    /// projector at `projector`, if the model has one.
    pub(crate) fn profile_identity(
        &self,
        artifact: &Path,
        projector: Option<&Path>,
    ) -> ProfileDescriptor {
        from_launch(self.built(), artifact, projector)
    }

    /// The profile the daemon files the history of this launch's model under: the weights and
    /// the vision projector the catalog names for the model (their size and mtime are hashed),
    /// not the ones the launch command states. `None` for a model the catalog does not have.
    /// The daemon (`Supervisor::profile_for_plan`) and `ib import-history` both ask this.
    pub(crate) fn history_profile(&self, config: &Config) -> Option<ProfileDescriptor> {
        let model = config.model(&self.built().model_key)?;
        let model_dir = &config.settings.model_dir;
        Some(self.profile_identity(
            &model_dir.join(&model.file),
            model.mmproj_path(model_dir).as_deref(),
        ))
    }

    /// The digest of everything that decides whether a saved prompt-cache state fits this launch:
    /// the backend, the runtime (a bare program name is looked up on `PATH`, as the spawn does),
    /// the weights, the launch arguments that matter and the environment. Taken from the plan's
    /// current command, so it is meant for the decorated plan.
    pub(crate) fn cache_identity(&self) -> String {
        let command = self.command();
        let artifacts = launch_weight_identities(command.backend, &command.args);
        let runtime = if command.program.components().count() == 1 {
            crate::platform::exec::find_executable_on_path(
                command.program.as_os_str(),
                std::env::var_os("PATH").as_deref(),
            )
            .unwrap_or_else(|| command.program.clone())
        } else {
            command.program.clone()
        };
        let identity = serde_json::json!({
            "version": 2,
            "architecture": std::env::consts::ARCH,
            "backend": command.backend.as_str(),
            "runtime": file_identity(&runtime),
            "artifacts": artifacts,
            "args": fingerprint(&command.args),
            "environment": command.env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
        });
        digest(&[identity.to_string()])
    }
}

/// A plan and the catalog it was resolved from: what an identity needs to name the files the
/// daemon would hash.
pub(crate) type PlanIn<'a> = (&'a Config, &'a LaunchPlan);

/// The two identities of a launch before and after an edit, as the plans compute them (Q9): the
/// ids `ib profile set` shows next to the arguments, so that nobody has to guess whether an edit
/// starts a new speed history or leaves the saved prompt cache unusable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdentityDiff {
    /// The speed-history profile id, before and after.
    pub(crate) profile: (String, String),
    /// The prompt-cache identity, before and after.
    pub(crate) cache: (String, String),
}

/// The identities of `before` and of `after`, which are the plans of the same model resolved
/// from the row as it is and as the edit would leave it, each with the catalog it came from. The
/// profile id is the one the daemon files the history under ([`LaunchPlan::history_profile`]):
/// the weights and the projector the catalog names, whether or not the launch carries them.
/// `None` when a plan's model is not in its catalog, which no plan resolved from that catalog is.
pub(crate) fn identity_diff(before: PlanIn<'_>, after: PlanIn<'_>) -> Option<IdentityDiff> {
    let profile =
        |(config, plan): PlanIn<'_>| plan.history_profile(config).map(|profile| profile.id);
    Some(IdentityDiff {
        profile: (profile(before)?, profile(after)?),
        cache: (before.1.cache_identity(), after.1.cache_identity()),
    })
}
