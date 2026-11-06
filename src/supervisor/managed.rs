//! The process the supervisor owns for one model and everything it keeps about it. The supervisor
//! holds two of them, the primary and the approval sidecar, so the two cannot drift apart field by
//! field. What a stop or an exit clears is deliberately not the same for every field (the model
//! identity and the cancelled startup outlive the process, so the status can still say what died),
//! so the clearing stays with the code that stops or reaps; this module owns the shape and the
//! one atomic way in.
//!
//! One field is at the centre of the secret rule: the secrets of the launch, kept with the model
//! they were read for, so that a restart of the model that is, or was just, running needs no
//! keyring read. They are only ever moved in and out (there is no `Clone` of a secret) and their
//! `Debug` prints the variable names. The default is to forget them: the stop of a model moves
//! them out of this slot and drops them, and a start of that model reads the store again. Only a
//! stop whose caller names the restart that follows (`supervisor/stop.rs`) moves them into its
//! result instead, and that value is what the restart passes into the next launch; a caller that
//! does not restart lets it go. A catalog reload clears what is kept, because the catalog the
//! secrets were read for is gone.

use crate::backend_kind::BackendKind;
use crate::credentials::SecretEnv;
use crate::launch::LaunchCommand;
use crate::launch::plan::LaunchPlan;
use crate::platform::process::Scope;
use crate::process_lifecycle::teardown_scope;
use crate::readiness::{ReadinessWatcher, StartupProgress};
use crate::units::{Pid, Port};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// One model process and its bookkeeping. Every field is `None` while nothing was started.
#[derive(Debug, Default)]
pub(super) struct ManagedModel {
    /// The owned process; `None` once it was stopped or reaped.
    pub(super) child: Option<Child>,
    /// The catalog key of the model.
    pub(super) model: Option<String>,
    /// The port the backend process listens on. A launch behind the inference gateway is
    /// published on another port: that is `launch.port`, not this one.
    pub(super) backend_port: Option<Port>,
    pub(super) backend: Option<BackendKind>,
    /// The backend's display name, as the status reports it.
    pub(super) label: Option<String>,
    /// The command that was launched, decorations included; gone with the process.
    pub(super) launch: Option<LaunchCommand>,
    /// The plan `launch` is the command of: its built command is what a restart starts from.
    /// Set only by [`Self::install_launched`] (the sidecar has none) and cleared with `launch` by
    /// [`Self::forget_launch`], so the two are both there or both gone.
    pub(super) plan: Option<LaunchPlan>,
    /// The secrets the launch put into the process, with the model they were read for. Moved in by
    /// [`Self::install`] and moved out by [`Self::take_kept`]; never cloned. A stop of this model
    /// empties this slot by default, and only a stop called with a restart of this model hands the
    /// value to its caller (`supervisor/stop.rs`), so a start of the model finds something kept
    /// only when a stop said a restart of it follows.
    pub(super) secrets: Option<KeptSecrets>,
    /// What a stop handed over for the next start of the model that runs in this side's slot: the
    /// approval sidecar, whose restart is not the launch its stop is part of (the watchdog starts
    /// it, a `/stop` restarts it later). `Supervisor::stop_approval_child_for_restart` parks the
    /// value here and the sidecar's start takes it out; the sidecar's next install drops what is
    /// left. A plain stop parks nothing, so the sidecar's next start reads the keyring.
    pub(super) parked: Option<KeptSecrets>,
    /// How far the launch got, shared with the log and readiness watchers. It outlives the
    /// process (cancelled) so the status keeps the last state.
    pub(super) startup: Option<Arc<Mutex<StartupProgress>>>,
    pub(super) readiness: Option<ReadinessWatcher>,
    pub(super) started_at: Option<Instant>,
}

/// The secrets of one launch, with the model they were read for. The name is what lets a restart
/// of that model reuse them after a stop that forgot the model's identity (a lease that unloads
/// the primary, a wake), and what keeps them from ever starting a different model. A stop moves
/// one of these out of [`ManagedModel`]; the value is a secret in transit: the caller that
/// restarts the model it names passes it on, every other caller drops it.
#[derive(Debug)]
pub(super) struct KeptSecrets {
    model: String,
    secrets: SecretEnv,
}

impl KeptSecrets {
    /// The secrets, for a launch of `model` whose command names exactly the credentials they
    /// resolved (`SecretEnv::covers`): the restart of the model they were read for. Anything else
    /// is dropped here, so what one model read starts no other model.
    pub(super) fn into_secrets_for(
        self,
        model: &str,
        env: &[(String, String)],
    ) -> Option<SecretEnv> {
        (self.model == model)
            .then_some(self.secrets)
            .filter(|secrets| secrets.covers(env))
    }
}

/// A model that was just spawned: everything `ManagedModel::install` records about it.
#[derive(Debug)]
pub(super) struct StartedModel {
    pub(super) child: Child,
    pub(super) model: String,
    /// The port the backend listens on (see `ManagedModel::backend_port`).
    pub(super) backend_port: Port,
    pub(super) backend: BackendKind,
    pub(super) label: String,
    pub(super) launch: LaunchCommand,
    /// The secrets of this launch, moved out of the spawn: what a restart of the model reuses
    /// (see `ManagedModel::secrets`).
    pub(super) secrets: SecretEnv,
    pub(super) startup: Arc<Mutex<StartupProgress>>,
    pub(super) readiness: Option<ReadinessWatcher>,
    pub(super) started_at: Instant,
}

impl ManagedModel {
    pub(super) fn is_running(&self) -> bool {
        self.child.is_some()
    }

    /// The id of the owned process, `None` once it was stopped or reaped.
    pub(super) fn pid(&self) -> Option<Pid> {
        self.child.as_ref().map(|child| Pid::from(child.id()))
    }

    /// How far a signal to this model's process reaches: a backend that runs in a process group
    /// of its own is signalled as a group, so its workers go with it.
    pub(super) fn scope(&self) -> Scope {
        self.backend.map_or(Scope::Process, teardown_scope)
    }

    /// Takes a freshly spawned model over, replacing every field: nothing of the model that was
    /// here before survives. The secrets of the launch are kept with the name of the model they
    /// were read for.
    pub(super) fn install(&mut self, started: StartedModel) {
        let model = started.model.clone();
        *self = Self {
            child: Some(started.child),
            model: Some(started.model),
            backend_port: Some(started.backend_port),
            backend: Some(started.backend),
            label: Some(started.label),
            launch: Some(started.launch),
            plan: None,
            secrets: Some(KeptSecrets {
                model,
                secrets: started.secrets,
            }),
            parked: None,
            startup: Some(started.startup),
            readiness: started.readiness,
            started_at: Some(started.started_at),
        };
    }

    /// [`Self::install`], and remembers the plan whose command the launch is.
    pub(super) fn install_launched(&mut self, started: StartedModel, plan: LaunchPlan) {
        self.install(started);
        self.plan = Some(plan);
    }

    /// The plan of the running model. `None` when nothing runs, and for a model that was not
    /// installed with one.
    pub(super) fn launched(&self) -> Option<&LaunchPlan> {
        self.plan.as_ref()
    }

    /// Moves out the kept secrets, whatever launch they were read for. This is what a stop of this
    /// model does first: the slot keeps nothing once its launch is gone. A caller that restarts
    /// this model passes the value on ([`KeptSecrets::into_secrets_for`]); every other caller lets
    /// it go, which is the default.
    pub(super) fn take_kept(&mut self) -> Option<KeptSecrets> {
        self.secrets.take()
    }

    /// Moves out the kept secrets, of the launch that was here and of the stop that parked them,
    /// and drops them: no start of this model can be the restart they were read for any more, so
    /// the next one reads the keyring again. A stop does not need this; it empties the slot itself.
    /// It is for a point that ends a launch without stopping it, as the catalog reload does.
    pub(super) fn forget_kept_secrets(&mut self) {
        self.secrets = None;
        self.parked = None;
    }

    /// Park what a stop of this sidecar handed over for the sidecar's next start.
    pub(super) fn park_kept(&mut self, kept: KeptSecrets) {
        self.parked = Some(kept);
    }

    /// The parked secrets, moving into the start that restarts this sidecar's model.
    pub(super) fn take_parked(&mut self) -> Option<KeptSecrets> {
        self.parked.take()
    }

    /// Forgets the launch of a model whose process is gone: its command and the plan it is the
    /// command of. The identity stays, so the status can still say what died. The kept secrets are
    /// no part of this: the stop that forgets the launch empties the slot itself and decides what
    /// happens to them — [`Self::take_kept`] for a stop whose caller names the restart that
    /// follows, [`Self::forget_kept_secrets`] where no restart follows, as every reap does.
    pub(super) fn forget_launch(&mut self) {
        self.launch = None;
        self.plan = None;
    }

    /// The command the running model was started from, before its decorations.
    pub(super) fn built(&self) -> Option<&LaunchCommand> {
        self.launched().map(LaunchPlan::built)
    }

    /// Forgets everything, the identity and the startup state too, and hands the process back
    /// to whoever must still stop it. No production path forgets that much: a stop keeps the
    /// identity for the status, so only the tests take this way out.
    #[cfg(all(test, unix))]
    pub(super) fn clear(&mut self) -> Option<Child> {
        let child = self.child.take();
        *self = Self::default();
        child
    }
}
