//! The gate stands on the model that runs: no policy change and no request replaces it (WIN-259).
//!
//! On the tester's machine, switching "Sleep when idle" on stopped the ready model and started
//! another one, with no request routed to it: the gate remembered a model a refused routed switch
//! had asked for minutes before and said it was asleep (`state: waking`, `remembered_model` of the
//! refused probe) while the ready model served, and the next request "woke" the remembered one over
//! it. Two places let the gate's word part from the process:
//!
//! * a start announces the model it is about to launch to the gate (`loading`) before it stops the
//!   one that serves; a stop that then fails left the gate on the model that never started while
//!   the old one went on serving;
//! * a wake trusted the gate alone: it stopped whatever ran and started the remembered target.
//!
//! [`Supervisor::adopt_running_launch`] puts the gate back on the launch that runs and is ready;
//! the policy route calls it after it took the policy up, a refused start after its stop failed,
//! and a wake asked for while a ready model runs answers with it and stops nothing. Start there.

use super::Supervisor;

impl Supervisor {
    /// When a model runs and is ready, the gate stands on its launch: a stale sleeping, waking or
    /// loading word is replaced by that launch, loaded. Answers whether a ready model runs.
    pub(super) fn adopt_running_launch(&self) -> bool {
        if !self.primary.is_running() || !self.startup_is_ready() {
            return false;
        }
        // A launch whose first readiness the archive has not settled keeps its barrier: only the
        // maintenance tick that checked its restore calls it ready.
        if self.sleep.phase() != crate::hibernation::Phase::Sleeping && !self.sleep.wake_settled() {
            return false;
        }
        let (Some(built), Some(preset)) =
            (self.primary.built().cloned(), self.current_preset.clone())
        else {
            return false;
        };
        self.remember_hibernation_launch(&built, &preset, self.current_mode.clone());
        if let Some(target) = self.sleep.target() {
            // A fence, a lease or a stop keeps its own word: `adopt_running` leaves those states.
            self.sleep.admission().adopt_running(target);
        }
        true
    }
}
