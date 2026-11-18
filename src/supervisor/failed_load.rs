//! A launch that ended before it became ready is a start that failed, not a model that died
//! while serving.
//!
//! The exit watchdog reaps both the same way — the event, the crash folder, the recovery policy —
//! but what the public port is left with differs. A model that served and died stays stopped under
//! the default `stay_stopped` policy until its owner starts it again. A launch that never came up
//! (a truncated weights file, an engine that refuses the model) leaves nothing the owner chose to
//! keep: the port parks the fallback model in its place, so the next request that names it, or
//! names no model, starts it the way a wake does, and a request naming the failed row is refused
//! by the gateway's switch backoff. A fallback that is the failed model itself is parked too: the
//! port sleeps on it, so a request naming another model switches as from any sleep and the next
//! request that names it, or none, tries it once more, instead of the whole port answering
//! `model_unavailable` until someone starts a model by hand (the variant seen on Windows).
//!
//! Start at [`FailedLoad::of`], read before the reap, and [`Supervisor::park_after_failed_load`],
//! called once the recovery policy has run. Covers every platform.

use super::Supervisor;
use crate::hibernation::{Phase, RememberedTarget};
use crate::launcher::fallback_request;
use crate::sync::LockExt;

/// The launch the gate was waiting for when its process exited: the gate still `Loading` or
/// `Waking` on it, so it never became ready.
pub(super) struct FailedLoad {
    target: RememberedTarget,
}

impl FailedLoad {
    /// The launch that is coming up on the gate, read before the reap: `None` without a gateway,
    /// and for a launch that became ready (or for no launch at all).
    pub(super) fn of(supervisor: &Supervisor) -> Option<Self> {
        if !supervisor.sleep.has_gateway() {
            return None;
        }
        let admission = supervisor.sleep.admission();
        if !matches!(admission.phase(), Phase::Loading | Phase::Waking) {
            return None;
        }
        admission.target().map(|target| Self { target })
    }

    fn model(&self) -> &str {
        &self.target.command.model_key
    }
}

impl Supervisor {
    /// After the recovery of a launch that never became ready: when nothing was started in its
    /// place (the `stay_stopped` policy, a fallback in its backoff, a fallback that failed), the
    /// endpoint parks the fallback model on the failed launch's port (also when the fallback is
    /// the model that failed), and the remembered model is
    /// forgotten so the next daemon start does not load the failed one again. Returns whether it
    /// parked.
    pub(super) fn park_after_failed_load(&self, failed: Option<FailedLoad>) -> bool {
        let Some(failed) = failed else {
            return false;
        };
        if self.primary.is_running() {
            return false;
        }
        let admission = self.sleep.admission();
        let still_waiting = matches!(admission.phase(), Phase::Loading | Phase::Waking)
            && admission
                .target()
                .is_some_and(|target| target.command.model_key == failed.model());
        if !still_waiting {
            return false;
        }
        self.forget_last_model_file();
        let mut request = fallback_request(&self.config);
        request.port = Some(failed.target.public_port);
        let parked = self
            .parked_target(&request)
            .is_some_and(|target| self.sleep.park_after_failed_load(target));
        if parked {
            // The park moved the epoch: the public port's view follows it, so the next request
            // routes on the parked model and not on the launch that failed.
            self.publish_routing_view();
        }
        parked
    }
}

impl Supervisor {
    /// The reason the engine of the primary launch gave for refusing its start, when it gave one
    /// (`readiness::StartupProgress::observe_refusal`): the text the events of an exit carry, so a
    /// model that stopped before it served says why.
    pub(super) fn start_refusal(&self) -> Option<String> {
        let startup = self.primary.startup.as_ref()?;
        startup.lock_recover().refusal().map(str::to_owned)
    }

    /// ` reason=<text>` for the message of an event about the primary's exit, or nothing when the
    /// engine stated none.
    pub(super) fn refusal_suffix(&self) -> String {
        self.start_refusal()
            .map_or_else(String::new, |reason| format!(" reason={reason}"))
    }
}
