//! Whether a routed switch landed: the launch it started became ready, or ended before it did.
//!
//! The host answers a routed switch once the new engine is spawned, not once it serves
//! (`switching`): a launch that exits during its load — a truncated weights file, an engine that
//! refuses the model — is a switch that failed after its host call returned (WIN-197). Two readers
//! ask the gate the same question, [`landing`]:
//!
//! * the **request that asked for the switch** ([`switch`], [`after_wait`]): a wait for its turn
//!   that ended because the gate moved off the launch it switched to is answered "this port could
//!   not start MODEL" (503 `model_unavailable`), or the fallback's words when another model came
//!   up in its place — never the bare `stale_authority` of a request whose route is only old;
//! * the **watch beside the attempt** ([`LandingWatch`]), which runs whether or not that request is
//!   still connected: it writes `gateway_switched` when the launch is ready, and for a launch that
//!   never became ready `gateway_switch_failed` and the target's backoff window, so the next
//!   request naming that row is refused for the window and does not stop the port again.
//!
//! A launch fails only as the gate states it (`Hibernation::launch_failed`): parked asleep after a
//! failed load — also on itself, when it is the fallback — or unavailable. A lease, a stop or a
//! shutdown that takes the port while the launch loads is no failed switch: it keeps its own
//! refusal, writes neither event and arms no window (M-6).
//!
//! Both arm the same window (`switching::arm_window`); arming it twice is one window. No lock is
//! held across an `.await`: every read of the gate is one leaf lock for one statement.

use super::ConnectionContext;
use super::error::GatewayError;
use super::notices::Notices;
use super::routing;
use super::switching::{self, Backoffs};
use crate::hibernation::{AdmissionError, Hibernation, Phase};
use crate::protocol::routing::SwitchTarget;
use crate::telemetry::{EventKind, EventSeverity};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where the launch of a switch to one model stands, as the gate states it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Landing {
    /// The gate still waits for that model's launch.
    Pending,
    /// The model became ready on the endpoint (it may since sleep).
    Landed,
    /// A lease, a stop or a shutdown took the endpoint before the launch was ready: no failure of
    /// the launch, and the gate's own refusal answers.
    Interrupted,
    /// The gate moved off that launch before it was ready: `serving` is the model the gate is now
    /// bringing up or running in its place, if any.
    Failed { serving: Option<String> },
}

/// The gate's word on the launch of `model`. One leaf read each of the target, the phase and
/// whether the launch failed. A sleep on `model` is a landing only when it is not the park after
/// that launch failed.
pub(super) fn landing(admission: &Hibernation, model: &str) -> Landing {
    let target = admission.target().map(|target| target.command.model_key);
    let phase = admission.phase();
    if matches!(phase, Phase::Leased | Phase::Stopped | Phase::Shutdown) {
        return Landing::Interrupted;
    }
    if target.as_deref() == Some(model) {
        match phase {
            Phase::Loading | Phase::Waking => return Landing::Pending,
            Phase::Loaded | Phase::Saving => return Landing::Landed,
            Phase::Sleeping if !admission.launch_failed() => return Landing::Landed,
            _ => {}
        }
    }
    let serving =
        target.filter(|_| matches!(phase, Phase::Loading | Phase::Waking | Phase::Loaded));
    Landing::Failed { serving }
}

/// The routed switch of one request, and the check that the endpoint answers for the **pair** it
/// switched to (M-1, R-M3-34): the model and, when the request asked one, the mode. A plain key
/// asks no mode, and the mode that runs is the answer to it. A launch that already ended is this
/// request's switch failing; any other move is the authority word, as before.
pub(super) async fn switch(
    context: &ConnectionContext,
    target: &SwitchTarget,
    name: Option<&str>,
) -> Result<(), GatewayError> {
    landed(context, target, name)
        .await
        .map_err(|error| naming_the_window(context, target, error))
}

/// [`switch`] before its failure names the target's window.
async fn landed(
    context: &ConnectionContext,
    target: &SwitchTarget,
    name: Option<&str>,
) -> Result<(), GatewayError> {
    switching::switch_to(context, target, name).await?;
    if context.admission.target().is_none_or(|remembered| {
        remembered.command.model_key != target.model_key
            || (target.mode.is_some() && remembered.mode != target.mode)
    }) {
        return Err(
            failed(context, target).unwrap_or(AdmissionError::AuthorityChangedWhileWaiting.into())
        );
    }
    Ok(())
}

/// A start that failed answers with the seconds left of the window it armed (WIN-303).
fn naming_the_window(
    context: &ConnectionContext,
    target: &SwitchTarget,
    error: GatewayError,
) -> GatewayError {
    switching::naming_the_window(
        error,
        &context.switch_backoffs,
        context.limits.switch_backoff,
        target,
    )
}

/// The answer of a request whose wait for its turn ended: a request that asked for a switch and
/// whose launch the gate moved off before it was ready hears the switch failed. Any other request
/// whose wait the gate moved past while another launch is still coming up — a switch fenced and
/// started over the launch it waited on — hears that switch's 503 `model_switching` with its
/// `Retry-After` (WIN-194), as a route read before such a launch does at its admission
/// (`routing::moved_past`). Every other error keeps its own word: a request whose launch moved on
/// to one that serves is only stale.
pub(super) fn after_wait(
    context: &ConnectionContext,
    switched: Option<&SwitchTarget>,
    error: GatewayError,
) -> GatewayError {
    let answer = answer_after_wait(
        &context.admission,
        &context.switch_backoffs,
        switched,
        error,
    );
    match switched {
        Some(target) => naming_the_window(context, target, answer),
        None => answer,
    }
}

/// [`after_wait`] over the two leaves it reads and writes: the gate, and the backoff windows.
fn answer_after_wait(
    admission: &Hibernation,
    backoffs: &Backoffs,
    switched: Option<&SwitchTarget>,
    error: GatewayError,
) -> GatewayError {
    let moved = matches!(
        error,
        GatewayError::Admission(
            AdmissionError::AuthorityChangedWhileWaiting | AdmissionError::CancelledByAuthority
        )
    );
    if !moved {
        return error;
    }
    if let Some(target) = switched
        && let Some(refused) = refusal(admission, backoffs, target)
    {
        return refused;
    }
    match routing::moved_past(admission) {
        switching @ GatewayError::ModelSwitching { .. } => switching,
        _ => error,
    }
}

/// The refusal of a switch whose launch never became ready, with the target's window armed; `None`
/// while the launch is still coming up or has landed.
fn failed(context: &ConnectionContext, target: &SwitchTarget) -> Option<GatewayError> {
    refusal(&context.admission, &context.switch_backoffs, target)
}

/// [`failed`] over the two leaves it reads and writes: the gate, and the backoff windows.
fn refusal(
    admission: &Hibernation,
    backoffs: &Backoffs,
    target: &SwitchTarget,
) -> Option<GatewayError> {
    let Landing::Failed { serving } = landing(admission, &target.model_key) else {
        return None;
    };
    switching::arm_window(backoffs, target);
    let cause = "the launch ended before it became ready".to_owned();
    Some(match serving {
        Some(serving) => GatewayError::SwitchFellBack {
            model: target.model_key.clone(),
            cause,
            serving,
        },
        None => GatewayError::SwitchFailed {
            model: target.model_key.clone(),
            cause,
        },
    })
}

/// The switch that landed: `gateway_switched`, past the gate (a lifecycle fact, not a client
/// notice), naming the model and the public port. Nothing of the client's text is in it.
pub(super) fn switched(notices: &Notices, target: &SwitchTarget) {
    notices.record(
        EventKind::GatewaySwitched,
        EventSeverity::Info,
        format!(
            "public inference port {} switched to {}",
            target.public, target.model_key
        ),
    );
}

/// The launch a switch started ended before it became ready: one `gateway_switch_failed`,
/// throttled like every switch failure (M-6), naming the port and the model.
fn never_ready(notices: &Notices, target: &SwitchTarget) {
    notices.report(
        EventKind::GatewaySwitchFailed,
        EventSeverity::Warn,
        format!(
            "public inference port {} could not switch to {}: its launch ended before it became ready; the daemon's log says why",
            target.public, target.model_key
        ),
    );
}

/// The watch of one switch's launch, standing beside the attempt: it writes the landing or the
/// failure whether or not the request that asked for the switch is still there. It ends at the
/// first of the two, or at `bound` (the readiness bound of a request) with nothing written.
pub(super) struct LandingWatch {
    admission: Hibernation,
    notices: Arc<Notices>,
    backoffs: Arc<Backoffs>,
    target: SwitchTarget,
    pace: Duration,
    bound: Duration,
}

impl LandingWatch {
    pub(super) fn new(context: &ConnectionContext, target: &SwitchTarget) -> Self {
        Self {
            admission: context.admission.clone(),
            notices: Arc::clone(&context.notices),
            backoffs: Arc::clone(&context.switch_backoffs),
            target: target.clone(),
            pace: context
                .limits
                .switch_retry
                .max(context.limits.poll_interval),
            bound: context.limits.queue_timeout,
        }
    }

    /// The host answered `Switched`: settle at once what the gate already says, and watch the rest
    /// on the runtime. A launch the host marked ready in the same call is written here, before the
    /// call's guard lets anything else run. Without a runtime, the landing is written as the host
    /// answered it.
    pub(super) fn start(self) {
        if self.settled() {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                // The handle is dropped: the task ends at the landing, the failure or the bound.
                drop(runtime.spawn(self.run()));
            }
            Err(_) => switched(&self.notices, &self.target),
        }
    }

    async fn run(self) {
        let started = Instant::now();
        while started.elapsed() <= self.bound {
            tokio::time::sleep(self.pace).await;
            if self.settled() {
                return;
            }
        }
    }

    /// Write what the gate says of the launch, if it says anything final: `true` once written.
    fn settled(&self) -> bool {
        match landing(&self.admission, &self.target.model_key) {
            Landing::Pending => false,
            Landing::Interrupted => true,
            Landing::Landed => {
                switched(&self.notices, &self.target);
                true
            }
            Landing::Failed { .. } => {
                switching::arm_window(&self.backoffs, &self.target);
                never_ready(&self.notices, &self.target);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::hibernation::{RememberedTarget, RestoreMode};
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

    /// WIN-197: the gate's word on a switch's launch — pending while it loads, landed once ready,
    /// failed when the gate parked another model in its place (nothing serves) or brought the
    /// fallback up (the fallback serves).
    #[test]
    fn a_launch_that_ends_before_it_is_ready_is_a_failed_landing() {
        let gate = Hibernation::new(HibernationPolicy::default());
        gate.loading(remembered("broken"));
        assert_eq!(landing(&gate, "broken"), Landing::Pending);
        assert!(gate.park_after_failed_load(remembered("healthy")));
        assert_eq!(landing(&gate, "broken"), Landing::Failed { serving: None });

        gate.loading(remembered("broken"));
        gate.loading(remembered("healthy"));
        assert_eq!(
            landing(&gate, "broken"),
            Landing::Failed {
                serving: Some("healthy".into())
            }
        );
        gate.mark_ready();
        assert_eq!(landing(&gate, "healthy"), Landing::Landed);
        gate.startup_failed();
        assert_eq!(landing(&gate, "healthy"), Landing::Failed { serving: None });
    }

    /// The fallback model's own launch fails and the port parks it asleep on itself: that sleep is
    /// the failed start, not a landing. A model that became ready and then went to sleep landed.
    #[test]
    fn the_fallback_parked_on_itself_after_a_failed_load_is_no_landing() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs = Mutex::new(HashMap::new());
        let target = SwitchTarget {
            public: Port::from(8081),
            model_key: "fallback".into(),
            mode: None,
            overridden: false,
            lock_budget: Duration::from_secs(60),
        };
        gate.loading(remembered("fallback"));
        assert!(gate.park_after_failed_load(remembered("fallback")));
        assert_eq!(gate.phase(), Phase::Sleeping);
        assert_eq!(
            landing(&gate, "fallback"),
            Landing::Failed { serving: None }
        );
        let refused = refusal(&gate, &backoffs, &target).expect("the start failed");
        assert!(
            matches!(refused, GatewayError::SwitchFailed { .. }),
            "{refused:?}"
        );
        assert!(
            backoffs
                .lock_recover()
                .contains_key(&(Port::from(8081), "fallback".to_owned())),
            "the failed fallback is on its backoff"
        );

        gate.loading(remembered("fallback"));
        gate.mark_ready();
        gate.return_to_sleep();
        assert_eq!(landing(&gate, "fallback"), Landing::Landed);
    }

    /// M-6: a lease, a stop or a shutdown that takes the port while the switch's launch loads is
    /// no failed switch: no refusal of the switch's own, no window, and the watch ends with
    /// nothing written.
    #[test]
    fn a_lease_or_a_stop_during_a_switch_is_no_failed_launch() {
        for (phase, reason, clear) in [
            (
                Phase::Leased,
                crate::hibernation::BlockReason::GpuLeaseActive,
                false,
            ),
            (
                Phase::Stopped,
                crate::hibernation::BlockReason::ManuallyUnloaded,
                true,
            ),
            (
                Phase::Shutdown,
                crate::hibernation::BlockReason::ShuttingDown,
                true,
            ),
        ] {
            let gate = Hibernation::new(HibernationPolicy::default());
            let backoffs = Mutex::new(HashMap::new());
            let target = SwitchTarget {
                public: Port::from(8081),
                model_key: "model".into(),
                mode: None,
                overridden: false,
                lock_budget: Duration::from_secs(60),
            };
            gate.loading(remembered("model"));
            gate.block(phase, reason, clear);
            assert_eq!(landing(&gate, "model"), Landing::Interrupted, "{phase:?}");
            assert!(refusal(&gate, &backoffs, &target).is_none(), "{phase:?}");
            let cancelled = GatewayError::Admission(AdmissionError::CancelledByAuthority);
            let answer = answer_after_wait(&gate, &backoffs, Some(&target), cancelled);
            assert!(
                matches!(
                    answer,
                    GatewayError::Admission(AdmissionError::CancelledByAuthority)
                ),
                "{phase:?}: {answer:?}"
            );
            assert!(backoffs.lock_recover().is_empty(), "{phase:?}");
        }
    }

    /// WIN-197: the request that asked for a switch to a row whose launch ended while it waited
    /// hears "this port could not start MODEL" (503 `model_unavailable`, no `Retry-After`), not
    /// `stale_authority`, and the row is on its backoff window, so the next request naming it is
    /// refused there instead of stopping the port again. A launch still loading is no refusal.
    #[test]
    fn the_requester_of_a_launch_that_never_became_ready_hears_the_switch_failed() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs = Mutex::new(HashMap::new());
        let target = SwitchTarget {
            public: Port::from(8081),
            model_key: "broken".into(),
            mode: None,
            overridden: false,
            lock_budget: Duration::from_secs(60),
        };
        gate.loading(remembered("broken"));
        assert!(
            refusal(&gate, &backoffs, &target).is_none(),
            "still loading"
        );
        assert!(backoffs.lock_recover().is_empty());

        assert!(gate.park_after_failed_load(remembered("healthy")));
        let refused = refusal(&gate, &backoffs, &target).expect("the launch ended");
        assert_eq!(
            refused.to_string(),
            "this port could not start broken; the daemon's log says why"
        );
        assert_eq!(refused.status(), 503);
        assert_eq!(
            refused.code(),
            crate::protocol::gateway::GatewayCode::ModelUnavailable
        );
        assert!(
            backoffs
                .lock_recover()
                .contains_key(&(Port::from(8081), "broken".to_owned())),
            "the failed row is on its backoff"
        );

        gate.loading(remembered("healthy"));
        let fell_back = refusal(&gate, &backoffs, &target).expect("the fallback came up");
        assert!(
            matches!(&fell_back, GatewayError::SwitchFellBack { serving, .. } if serving == "healthy"),
            "{fell_back:?}"
        );
    }

    /// WIN-194, at the routing level: a request admitted to a launch that is loading (one that
    /// names no model, or the model that ran before) waits for its turn; a routed switch starts
    /// another launch over it. While that launch is coming up the wait ends with the switch's 503
    /// `model_switching` and its `Retry-After: 30`, not an immediate `stale_authority` with none;
    /// once the new launch serves, a request it moved past is only stale.
    #[test]
    fn a_wait_a_switch_moved_past_hears_model_switching_while_the_switch_loads() {
        let gate = Hibernation::new(HibernationPolicy::default());
        let backoffs = Mutex::new(HashMap::new());
        gate.loading(remembered("old"));
        let waiting = gate.admit(Port::from(8081)).unwrap();
        gate.loading(remembered("new"));
        let ended = waiting.claim_wake().expect_err("the launch moved");

        let answer = answer_after_wait(&gate, &backoffs, None, GatewayError::Admission(ended));
        assert!(
            matches!(&answer, GatewayError::ModelSwitching { model } if model == "new"),
            "{answer:?}"
        );
        let reply = super::super::reply::error_reply(&answer, &gate);
        assert_eq!(reply.status(), 503);
        assert_eq!(
            reply.headers().get(hyper::header::RETRY_AFTER).unwrap(),
            "30"
        );

        gate.mark_ready();
        let stale = answer_after_wait(
            &gate,
            &backoffs,
            None,
            GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting),
        );
        assert!(
            matches!(
                stale,
                GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting)
            ),
            "{stale:?}"
        );
    }
}
