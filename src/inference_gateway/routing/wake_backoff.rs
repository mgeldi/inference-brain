//! A wake of a model whose launch never became ready.
//!
//! A start that fails parks the port on the fallback, also when the fallback is the model that
//! failed (`supervisor::failed_load`): the port sleeps on it, and a request that names no model,
//! or names it, wakes it as from any sleep. That request takes its turn with no routed switch, so
//! the switch's own landing check (`switch_landing`) never saw the wake: the request heard 503
//! `stale_authority` when the launch ended, nothing armed the target's backoff window, and the next
//! request woke the broken engine again — one launch per request.
//!
//! [`WakeWatch`] stands beside the wait for a turn:
//!
//! * **before a wake is claimed** ([`WakeWatch::before_wait`]), a sleeping target inside its backoff
//!   window is refused with the routed switch's 503 `switch_backoff` and the seconds left, so a
//!   wake does not start the engine the window holds back;
//! * **after the wait**, a request that waited on a wake (its own or another's) whose launch ended
//!   with nothing coming up in its place ([`WakeWatch::after`]) hears the switch's words — 503
//!   `model_unavailable`, "this port could not start MODEL" — and the target's window is armed,
//!   the one window a routed switch to it arms (`switching::arm_window`).
//!
//! A wake that lands, a wait a routed switch moved past, a lease, a stop or a shutdown that took
//! the port during the wake (`Hibernation::launch_failed` says no failed start), and every other
//! error keep their own answer and arm nothing. Each read of the gate is one leaf lock for one statement; nothing is held across an
//! `.await`.

use super::super::ConnectionContext;
use super::super::error::GatewayError;
use super::super::switching::{self, Backoffs};
use crate::hibernation::{AdmissionError, Hibernation, Phase, RememberedTarget, RequestPermit};
use crate::protocol::routing::SwitchTarget;
use std::time::Duration;

/// The leaves a watch reads and writes: the gate, the backoff windows and their length.
struct Leaves<'a> {
    admission: &'a Hibernation,
    backoffs: &'a Backoffs,
    length: Duration,
}

/// The wake one request waits on, beside its wait for a turn.
pub(in crate::inference_gateway) struct WakeWatch<'a> {
    leaves: Option<Leaves<'a>>,
    waited: Option<SwitchTarget>,
}

impl<'a> WakeWatch<'a> {
    /// The watch of a request on `context`'s port.
    pub(in crate::inference_gateway) fn of(context: &'a ConnectionContext) -> Self {
        Self {
            leaves: Some(Leaves {
                admission: &context.admission,
                backoffs: &context.switch_backoffs,
                length: context.limits.switch_backoff,
            }),
            waited: None,
        }
    }

    /// A watch that refuses nothing and answers nothing: a wait whose caller judges no wake.
    #[cfg(all(test, unix))]
    pub(in crate::inference_gateway) fn none() -> Self {
        Self {
            leaves: None,
            waited: None,
        }
    }

    /// [`Self::before_wake`] for a request the gate still waits with. When the launch it waited on
    /// failed, the port already sleeps on the fallback: that model is not the one that failed, so the
    /// request neither names it nor arms its window.
    pub(in crate::inference_gateway) fn before_wait(
        &mut self,
        permit: &RequestPermit,
    ) -> Result<(), GatewayError> {
        if permit.is_current() {
            self.before_wake()
        } else {
            Ok(())
        }
    }

    /// Before the wait claims a wake: the target the gate sleeps on, or is waking, is the one this
    /// request waits on; a sleeping one inside its backoff window is refused.
    fn before_wake(&mut self) -> Result<(), GatewayError> {
        let Some(leaves) = &self.leaves else {
            return Ok(());
        };
        let phase = leaves.admission.phase();
        if !matches!(phase, Phase::Sleeping | Phase::Waking) {
            return Ok(());
        }
        let Some(remembered) = leaves.admission.target() else {
            return Ok(());
        };
        let target = target_of(&remembered);
        if phase == Phase::Sleeping
            && let Some((secs, _)) = switching::window_left(leaves.backoffs, leaves.length, &target)
        {
            return Err(GatewayError::SwitchBackoff {
                model: target.model_key,
                secs,
            });
        }
        self.waited = Some(target);
        Ok(())
    }

    /// The answer of a wait that ended in `error`: a wait on a wake whose launch failed (parked after
    /// the failed load, or unavailable) is that wake failing, with the target's window armed.
    pub(in crate::inference_gateway) fn after(&self, error: GatewayError) -> GatewayError {
        let (Some(leaves), Some(target)) = (&self.leaves, &self.waited) else {
            return error;
        };
        let moved = matches!(
            error,
            GatewayError::Admission(
                AdmissionError::AuthorityChangedWhileWaiting | AdmissionError::CancelledByAuthority
            )
        );
        if !(moved && leaves.admission.launch_failed()) {
            return error;
        }
        switching::arm_window(leaves.backoffs, target);
        let failed = GatewayError::SwitchFailed {
            model: target.model_key.clone(),
            cause: "the launch ended before it became ready".to_owned(),
        };
        switching::naming_the_window(failed, leaves.backoffs, leaves.length, target)
    }
}

/// The switch target a wake of `remembered` is, for its backoff window: the port and the model,
/// which are the window's key.
fn target_of(remembered: &RememberedTarget) -> SwitchTarget {
    SwitchTarget {
        public: remembered.public_port,
        model_key: remembered.command.model_key.clone(),
        mode: remembered.mode.clone(),
        overridden: false,
        lock_budget: Duration::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::hibernation::RestoreMode;
    use crate::hibernation_policy::HibernationPolicy;
    use crate::launch::LaunchCommand;
    use crate::sync::LockExt;
    use crate::units::Port;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn remembered(key: &str) -> RememberedTarget {
        RememberedTarget {
            command: LaunchCommand {
                program: "/bin/false".into(),
                args: vec![],
                env: vec![],
                model_key: key.into(),
                port: Port::from(8081),
                backend: BackendKind::LlamaCpp,
                backend_label: "fixture".into(),
            },
            preset: "balanced".into(),
            mode: None,
            public_port: Port::from(8081),
            restore_mode: RestoreMode::None,
        }
    }

    fn key(public: Port, model: &str) -> (Port, String) {
        (public, model.to_owned())
    }

    fn watch<'a>(gate: &'a Hibernation, backoffs: &'a Backoffs) -> WakeWatch<'a> {
        WakeWatch {
            leaves: Some(Leaves {
                admission: gate,
                backoffs,
                length: Duration::from_secs(30),
            }),
            waited: None,
        }
    }

    /// The port parked on the model whose start failed. The request that wakes it and
    /// waits while the launch ends hears the switch failed and arms the window; the next request
    /// is refused for the window instead of starting the engine again.
    #[test]
    fn a_wake_whose_launch_never_became_ready_arms_the_window_and_the_next_wake_is_refused() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs: Backoffs = Mutex::new(HashMap::new());
        gate.loading(remembered("broken"));
        assert!(gate.park_after_failed_load(remembered("broken")));

        let mut first = watch(&gate, &backoffs);
        first
            .before_wake()
            .expect("no window yet: the wake is tried");
        let waiting = gate
            .admit(Port::from(8081))
            .expect("admitted on the parked port");
        assert!(waiting.claim_wake().expect("the wake").is_some());
        assert!(gate.park_after_failed_load(remembered("broken")));
        let ended = waiting.claim_wake().expect_err("the launch ended");
        let answer = first.after(GatewayError::Admission(ended));
        assert_eq!(
            answer.to_string(),
            "this port could not start broken; the daemon's log says why"
        );
        assert_eq!(answer.status(), 503);
        // The first answer names the window it armed, as the refusals after it do.
        let reply = super::super::super::reply::error_reply(&answer, &gate);
        assert_eq!(reply.headers()[hyper::header::RETRY_AFTER], "30");
        assert!(
            backoffs
                .lock_recover()
                .contains_key(&key(Port::from(8081), "broken"))
        );

        let refused = watch(&gate, &backoffs)
            .before_wake()
            .expect_err("inside the window");
        assert!(
            matches!(&refused, GatewayError::SwitchBackoff { model, secs } if model == "broken" && *secs > 0),
            "{refused:?}"
        );
    }

    /// A request waits on a launch that fails, and the port falls asleep on the healthy fallback:
    /// the fallback is not blamed, and the next request may wake it.
    #[test]
    fn a_failed_launch_does_not_blame_the_fallback_the_port_falls_asleep_on() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs: Backoffs = Mutex::new(HashMap::new());
        gate.loading(remembered("broken"));
        let waiting = gate
            .admit(Port::from(8081))
            .expect("admitted while loading");
        let mut first = watch(&gate, &backoffs);
        first.before_wait(&waiting).expect("the launch is up");
        assert!(gate.park_after_failed_load(remembered("fallback")));

        first.before_wait(&waiting).expect("nothing to refuse");
        let ended = waiting.claim_wake().expect_err("the launch ended");
        let answer = first.after(GatewayError::Admission(ended));
        assert!(!answer.to_string().contains("fallback"), "{answer}");
        assert!(backoffs.lock_recover().is_empty(), "no window is armed");
    }

    /// A wake that lands, and a wait a switch to another model moved past, keep their own answer
    /// and arm nothing.
    #[test]
    fn a_wake_that_lands_or_a_wait_another_launch_moved_past_is_no_failed_wake() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs: Backoffs = Mutex::new(HashMap::new());
        gate.loading(remembered("model"));
        assert!(gate.park_after_failed_load(remembered("model")));
        let mut waited = watch(&gate, &backoffs);
        waited.before_wake().expect("no window");
        gate.loading(remembered("other"));
        let stale = GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting);
        let answer = waited.after(stale);
        assert!(
            matches!(
                answer,
                GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting)
            ),
            "{answer:?}"
        );
        assert!(backoffs.lock_recover().is_empty());

        let mut idle = watch(&gate, &backoffs);
        idle.before_wake().expect("nothing sleeps");
        assert!(matches!(
            idle.after(GatewayError::QueueTimedOut),
            GatewayError::QueueTimedOut
        ));
    }

    /// M-6: a lease or a stop that takes the port while a wake loads is a state, not a failed
    /// start. The waiter keeps the authority word, and no window holds the healthy model back.
    #[test]
    fn a_lease_or_a_stop_during_a_wake_arms_nothing() {
        for (phase, reason) in [
            (
                Phase::Leased,
                crate::hibernation::BlockReason::GpuLeaseActive,
            ),
            (
                Phase::Stopped,
                crate::hibernation::BlockReason::ManuallyUnloaded,
            ),
        ] {
            let gate = Hibernation::new(HibernationPolicy::default());
            let backoffs: Backoffs = Mutex::new(HashMap::new());
            gate.loading(remembered("model"));
            gate.mark_ready();
            gate.return_to_sleep();
            let mut waited = watch(&gate, &backoffs);
            waited.before_wake().expect("no window");
            let waiting = gate.admit(Port::from(8081)).expect("admitted");
            assert!(waiting.claim_wake().expect("the wake").is_some());
            gate.block(phase, reason, false);
            let ended = waiting.claim_wake().expect_err("the wake was taken over");
            let answer = waited.after(GatewayError::Admission(ended));
            assert!(
                matches!(
                    answer,
                    GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting)
                ),
                "{phase:?}: {answer:?}"
            );
            assert!(backoffs.lock_recover().is_empty(), "{phase:?}");
        }
    }
}
