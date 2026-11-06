//! The routed switch's fence: the state of a switch that has fenced the endpoint and has not
//! started it, and the operations on that state.
//!
//! The rule is **fence, then drain, then switch** (BC-19, R-M3-15): `reserve_switch` checks the
//! endpoint and closes admission under that one lock, so no inference starts between the check
//! and the fence. The fence is taken **first**, over any streams that run; draining the endpoint
//! to quiet is the caller's, read through `switch_fenced_for` as `Ready`, `Draining` or `Lost`,
//! and the switch starts only from a fence that reads `Ready`. The dwell (BC-20, R-M3-17a) keeps
//! a model that became ready less than `dwell` ago and is at work from being switched away,
//! counted from the pair the endpoint runs — the model and the mode (R-M3-34). A fence carries
//! the state it found: its `Drop` hands the endpoint back, and `commit` hands it to the launch
//! that follows. Start at [`Hibernation::reserve_switch`].
//!
//! # Locking
//!
//! One lock: the `State` mutex that `hibernation` owns. It is taken here by `reserve_switch`
//! (the gateway on the async side, inside the Supervisor mutex on a lifecycle path and without
//! it on the drain), by a reservation's `Drop` (the hand-back), by `switch_fenced_for` (the
//! gateway's drain poll and the host's one check) and by `ManualUnloadReservation::restore` (a
//! failed teardown's rollback, which reads the fence's token and writes nothing under a fence it
//! does not own). It takes no other lock; the only code that runs under it is the injected clock,
//! a plain time read in production. A section of it writes several fields of that state —
//! `phase`, `blocked_reason`, `fence_owner`, `next_fence`, `fenced_fact`, `ready_at` — under the
//! one lock, so the poison rule of `hibernation`'s header holds here as it does there: whatever
//! can fail or panic (the clock, `into()`, clones) is computed first and assigned after, and no
//! fence is ever left half-taken.
//!
//! The fence has an owner (`R-M3-22`): `fence_owner` carries the id of the one
//! `SwitchReservation` that took the standing fence, and that id — not the `Switching` text of
//! `blocked_reason` — is what its `Drop` recognizes. **Every** writer of the state is
//! fence-aware (`R-M3-29`). A writer that is not the fence's owner leaves the fence standing and
//! records its fact for the hand-back: `confirm_known_activity`, `unknown_activity`,
//! `RequestPermit::uncertain` and `retarget` write their fields into `fenced_fact`, which
//! the hand-back applies to the endpoint it opens (and a `commit()` drops); `set_policy` keeps
//! the reason it cannot take over; `set_blocked_reason` writes no note across a fence. A fact is
//! stamped with the id of the fence it was recorded under, and is applied at the hand-back of
//! **that** fence only (`R-M3-32`): a state a lease, a stop, a launch or a wake took over drops
//! the fact of the fence that ended there, because every take-over ends in a launch or an explicit
//! start that reads the activity of the model it began, and the taker's words are what a client of
//! that state acts on. A writer that takes the endpoint over — a launch (`loading`), a lease, a
//! stop or a shutdown (`block`), a wake, a return to sleep, a manual unload's own fence — clears
//! the token, so the reservation whose fence was taken over hands back nothing. Every hand-back
//! therefore leaves a valid owner and phase: no fence is stranded on a reason nobody owns, no
//! endpoint is left `Stopped` under a token that outlived its reservation, and no activity fact of
//! a gone endpoint outlives the launch that replaced it. `reserve_manual_unload` is refused while a
//! fence stands. A fence advances no epoch: a ticket queued, a request prepared and a stream
//! running under it keep the authority they had (`R-M3-24`), and only a launch that lands ends them.

use super::{BlockReason, Hibernation, Phase, RememberedTarget, State};
use crate::sync::LockExt;
use crate::units::Port;
use std::time::Duration;

/// A failed teardown may reopen only this reservation's unchanged admission state.
/// The epoch stays advanced, so pre-fence permits can never become valid again. A routed
/// switch's fence is not this writer's to reopen: while one owns the state (`fence_owner`), the
/// teardown's rollback writes nothing (R-M3-22).
#[derive(Debug)]
pub(crate) struct ManualUnloadReservation {
    pub(super) owner: Hibernation,
    pub(super) epoch: u64,
    pub(super) phase: Phase,
    pub(super) target: Option<RememberedTarget>,
    pub(super) blocked_reason: Option<BlockReason>,
}

impl ManualUnloadReservation {
    pub(crate) fn restore(self) {
        let mut state = self.owner.shared.lock_recover();
        let own_fence = state.epoch == self.epoch
            && state.blocked_reason == Some(BlockReason::ManualUnloadReserved);
        let own_unload = state.epoch == self.epoch.wrapping_add(1)
            && state.blocked_reason == Some(BlockReason::ManuallyUnloaded);
        if state.phase == Phase::Stopped
            && state.fence_owner.is_none()
            && (own_fence || own_unload)
            && state.running == 0
            && state.queued.is_empty()
            && !state.unsafe_activity
        {
            state.phase = self.phase;
            state.target = self.target;
            state.blocked_reason = self.blocked_reason;
        }
    }
}

/// What the fence-then-drain rule ([`Hibernation::reserve_switch`]) answered for one routed
/// switch. The fence is taken **first**, on a quiet endpoint the caller has fenced over;
/// draining the endpoint to quiet is the caller's, and the switch starts from there.
#[derive(Debug)]
pub(crate) enum SwitchFence {
    /// Admission is fenced for this model: the caller drains the endpoint, then starts.
    /// The reservation is boxed: it carries the whole remembered target, and the four answers a
    /// caller gets without it (`Waiting`, `Blocked`, `ActivityUnknown`, `Dwell`) are a word each.
    Fenced(Box<SwitchReservation>),
    /// A lifecycle step is mid-flight (`Loading`/`Saving`/`Waking`): ask again inside the bound.
    Waiting,
    /// A state a switch never starts from (`Leased`, `Unavailable`, `Shutdown`, `Stopped`, and
    /// an endpoint this gate does not serve): answer with that state's own words.
    Blocked(Phase),
    /// The gate cannot say what runs on it (`unsafe_activity`): answer at once, not after a
    /// wait (M-2). The gate's reason is the text of the answer.
    ActivityUnknown,
    /// The loaded model became ready less than `dwell` ago and is not idle: the switch is
    /// refused for `remaining` (BC-20, R-M3-17a).
    Dwell { remaining: Duration },
}

/// The fence of one routed switch, as the gate states it: the gateway's drain poll and the
/// host's one check, both under the same leaf lock.
#[derive(Debug)]
pub(crate) enum SwitchFenced {
    /// Fenced for this model, and nothing runs and nothing is queued: the switch can start.
    Ready,
    /// Fenced for this model, and inference still runs or waits: keep draining.
    Draining,
    /// Not fenced for this model any more (a lease, a stop, a launch, another switch).
    Lost(Phase),
}

/// What a writer of the endpoint's state learned **while a routed switch's fence stood**
/// (R-M3-29): the activity of the card, the note admission carries with it, and the target a
/// policy update remembered. `None` in a field says the writer settled nothing of that field.
///
/// A fence is the reservation's, and a writer that is not its owner may neither clear it nor
/// write over its word: a writer that took the state over left the endpoint `Stopped` with no
/// owner and no hand-back that recognized it — the port answering for a model it had stopped,
/// until an explicit launch. So the fact waits for the hand-back of the reservation that owns the
/// fence, stamped with that fence's **id** (R-M3-32): it is applied where the state still records
/// that id, and nowhere else. A fence whose switch committed drops it, and so does a state a
/// lease, a stop, a launch or a wake took over — every take-over ends in a launch or an explicit
/// start that reads the activity of the model it began, and landing a fact of the old endpoint on
/// the new one is the stale `ActivityUnknown` that refuses every later switch.
#[derive(Clone, Debug, Default)]
pub(super) struct FencedFact {
    /// `Some(true)` is activity the gate cannot name, `Some(false)` activity confirmed known.
    pub(super) activity: Option<bool>,
    /// `Some(None)` is "admission carries no note"; `Some(Some(reason))` is the note to carry.
    pub(super) note: Option<Option<BlockReason>>,
    /// The target a `retarget` wrote under the fence (R-M3-29): the hand-back restores **this**
    /// target, not the one the fence carried, so a policy's new restore mode survives the attempt.
    pub(super) target: Option<RememberedTarget>,
}

/// A fenced switch that has not happened yet. The fence is the gateway flow's token (BC-19):
/// its `Drop` reopens admission — hands the endpoint back — when the switch did not start, and
/// only while this reservation's **id** is the owner the state records (R-M3-22). A `commit()`ed
/// fence ends with the launch that follows. The fence advances no epoch (R-M3-24): a ticket
/// queued, a request prepared and a stream running under it are still what they were when the
/// fence is handed back, and only the launch the switch starts takes their authority away.
#[derive(Debug)]
pub(crate) struct SwitchReservation {
    owner: Hibernation,
    /// The id this fence was stamped with, the same value the state carries in `fence_owner`
    /// while it stands: ownership of a fence, and the only thing its hand-back reads.
    id: u64,
    phase: Phase,
    target: Option<RememberedTarget>,
    blocked_reason: Option<BlockReason>,
    /// The ready time the fence found, kept for the hand-back. The dwell is a property of the
    /// model that is serving, not of the switch that asked: a fence handed back at its drain bound
    /// must leave the model it drained under the same dwell it stood under, or the ping-pong the
    /// dwell exists to stop comes back in through the hand-back path.
    ready_at: Option<Duration>,
    /// The switch landed: the fence stands for the launch that follows it.
    committed: bool,
}

impl SwitchReservation {
    /// The launch the endpoint ran at the instant this fence was taken, under the gate's own lock:
    /// the one the switch under this fence moves **away from**, with no later change of the gate
    /// in it. `None` while it remembered none.
    pub(crate) fn target(&self) -> Option<&RememberedTarget> {
        self.target.as_ref()
    }

    /// The switch landed: hand the endpoint over to the launch. From now on, handing this fence
    /// back opens nothing.
    pub(crate) fn commit(&mut self) {
        self.committed = true;
        // R-M3-29: a fact a draining stream recorded under this fence is the hand-back's to
        // apply, and a committed fence hands back nothing. The launch that landed reads the
        // activity of the model it started; a note carried past the commit would be applied
        // late, by a later attempt's hand-back that never saw the request that wrote it.
        // R-M3-32: only **this** fence's fact leaves — a later fence recorded its own.
        drop_fenced_fact(&mut self.owner.shared.lock_recover(), self.id);
    }
}

impl Drop for SwitchReservation {
    /// The switch did not start: reopen admission, and leave the model that was serving in
    /// place. Only this fence is opened, and only while the state still records **this
    /// reservation's id** as its owner (R-M3-22).
    ///
    /// The dead `epoch == fence + 1` disjunct of the old `restore()` is gone with its reasons,
    /// and so is the epoch of the token's: a launch that lands moves the phase to
    /// `Loading` and clears the token, a lease, a stop, a policy note or an activity probe that
    /// took the state over clears the token, and a fence the flow committed opens nothing — in
    /// every one of those cases the id check declines, which is what keeps a fence from being
    /// stranded on a `Switching` text no living reservation owns (R-M3-22). What a stream does is
    /// not part of the condition either: the fence is taken **before** the drain, so a flow
    /// handing its fence back at its bound must reopen the endpoint over the streams it was
    /// draining, and a fence left standing there would keep the port answering `model_switching`
    /// with no switch in progress. The `!unsafe_activity` clause the old hand-back added is gone
    /// for the same reason: with every writer of the state fence-aware (R-M3-29) a flag set here
    /// is a write no model names, and declining on it strands the token on a `Stopped` endpoint
    /// whose queued tickets then wait out the queue's bound under a fence nobody owns.
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let mut state = self.owner.shared.lock_recover();
        if state.fence_owner != Some(self.id) {
            // The state was taken over: a lease, a stop, a launch, a wake. The fence owns nothing
            // to hand back, and its fact is not the taker's state to carry (R-M3-32): the launch
            // that follows the take-over reads the activity of the model it started, and a fact of
            // the endpoint that is gone would be an `ActivityUnknown` that outlives it.
            drop_fenced_fact(&mut state, self.id);
            return;
        }
        state.fence_owner = None;
        if state.phase == Phase::Stopped {
            state.phase = self.phase;
            state.target = self.target.clone();
            state.blocked_reason = self.blocked_reason.clone();
            // The model that was serving comes back with the ready time it had: the fence took it
            // out of the record for the duration of the attempt, and the dwell belongs to it.
            state.ready_at = self.ready_at;
        }
        apply_fenced_fact(&mut state, self.id);
    }
}

impl Hibernation {
    /// The eye on the flag the fence-aware writers set: what a test asserts lands, is applied or
    /// is dropped, without the door of one caller (`reserve_switch`, `reserve_manual_unload`)
    /// standing in the way.
    #[cfg(test)]
    pub(crate) fn activity_is_unknown(&self) -> bool {
        self.shared.lock_recover().unsafe_activity
    }
    /// The id the state's fence stands at, for a test that names whose fence a fact belongs to.
    #[cfg(test)]
    pub(crate) fn fence_id(&self) -> Option<u64> {
        self.shared.lock_recover().fence_owner
    }
    /// The id a recorded fact is stamped with, `None` when the state carries none.
    #[cfg(test)]
    pub(crate) fn fence_of_recorded_fact(&self) -> Option<u64> {
        self.shared
            .lock_recover()
            .fenced_fact
            .as_ref()
            .map(|(id, _)| *id)
    }
    /// A fact written on the state as a **later** fence's writer left it, stamped with `id`: the
    /// shape a hand-back meets in the field, reached through no door of a caller.
    #[cfg(test)]
    pub(crate) fn record_fact_of(&self, id: u64, activity: bool) {
        let mut state = self.shared.lock_recover();
        state.fenced_fact = Some((
            id,
            FencedFact {
                activity: Some(activity),
                note: None,
                target: None,
            },
        ));
    }

    /// The fence-then-drain rule of a routed switch (BC-19, R-M3-15), beside
    /// [`Self::reserve_manual_unload`]: check the state and close admission under one lock, so
    /// no inference starts between the check and the fence. The fence is taken **first**, over
    /// any streams that run: draining the endpoint to quiet is the caller's
    /// ([`Self::switch_fenced_for`]), and the switch starts only once the endpoint is quiet and
    /// fenced. A model that became ready less than `dwell` ago and is not idle is not switched
    /// away (BC-20): the answer is `Dwell` with the time left. The fence carries the model's ready
    /// time with it, and a fence handed back puts it back: the dwell is the model's, not the
    /// attempt's, so a drain that timed out leaves the model it drained under the dwell it stood
    /// under.
    ///
    /// The switch names a **pair** (R-M3-34): `model` and the `mode` a role asked for, and the
    /// dwell is away from the pair the endpoint runs. A mode change of the model that serves is a
    /// switch, and the brake the dwell exists for — two clients alternating two modes of one
    /// model — applies to it as to any other: a model that has just come ready and is at work is
    /// not restarted into another mode inside the window. A `mode` of `None` asks no mode of its
    /// own, which the running launch is the answer to: it fences, and the dwell keeps nothing
    /// ([`dwell_left`], the same rule the gateway's peek reads).
    ///
    /// The fence is stamped with an id, and the id — not the `Switching` text — is what its
    /// hand-back owns (R-M3-22). It advances **no epoch** (R-M3-24): a ticket queued under it, a
    /// request prepared under it and a stream running under it are not cancelled by it, and the
    /// permit that outlives a handed-back fence keeps `complete_context` and the `uncertain` rule.
    /// The poison rule of the header:
    /// the clock read and every clone run before the fields below are assigned.
    pub(crate) fn reserve_switch(
        &self,
        public_port: Port,
        model: &str,
        mode: Option<&str>,
        dwell: Duration,
    ) -> SwitchFence {
        let mut state = self.shared.lock_recover();
        let serving_here = state
            .target
            .as_ref()
            .is_some_and(|target| target.public_port == public_port);
        if !serving_here
            || matches!(
                state.phase,
                Phase::Stopped | Phase::Leased | Phase::Unavailable | Phase::Shutdown
            )
        {
            return SwitchFence::Blocked(state.phase);
        }
        if state.unsafe_activity {
            return SwitchFence::ActivityUnknown;
        }
        if matches!(state.phase, Phase::Loading | Phase::Saving | Phase::Waking) {
            return SwitchFence::Waiting;
        }
        if let Some(remaining) = dwell_left(&state, model, mode, dwell, (self.clock)()) {
            return SwitchFence::Dwell { remaining };
        }
        let id = state.next_fence;
        let reservation = SwitchReservation {
            owner: self.clone(),
            id,
            phase: state.phase,
            target: state.target.clone(),
            blocked_reason: state.blocked_reason.clone(),
            ready_at: state.ready_at,
            committed: false,
        };
        state.next_fence = id.wrapping_add(1);
        state.fence_owner = Some(id);
        // This fence carries no fact of an earlier one: its hand-back applies only what a writer
        // recorded while its own token stood (R-M3-29).
        state.fenced_fact = None;
        state.phase = Phase::Stopped;
        state.blocked_reason = Some(BlockReason::Switching {
            model: model.to_owned(),
        });
        state.ready_at = None;
        SwitchFence::Fenced(Box::new(reservation))
    }

    /// The fence of one routed switch, as the gate states it: the gateway's drain poll and the
    /// host's one check, both under the same leaf lock. `Ready` answers for the switch that may
    /// start; `Draining` for the fence that closes admission while inference runs out; `Lost`
    /// for a state the fence no longer stands in — a lease, a stop, a launch, another switch.
    /// A ticket that was queued when the fence was taken is not work to drain (R-M3-24): it waits
    /// for the switch's outcome under the fence, so quietness here is what **runs**, and admission
    /// is closed against anything new by the fence itself.
    pub(crate) fn switch_fenced_for(&self, public_port: Port, model: &str) -> SwitchFenced {
        let state = self.shared.lock_recover();
        let serving_here = state
            .target
            .as_ref()
            .is_some_and(|target| target.public_port == public_port);
        let fenced = serving_here
            && state.phase == Phase::Stopped
            && state.blocked_reason
                == Some(BlockReason::Switching {
                    model: model.to_owned(),
                });
        if !fenced {
            return SwitchFenced::Lost(state.phase);
        }
        if state.running == 0 {
            SwitchFenced::Ready
        } else {
            SwitchFenced::Draining
        }
    }
}

/// Record what a writer of the state learned **under a standing fence** (R-M3-29), stamped with
/// the id of the fence that stands (R-M3-32). The later writer settles the field it speaks of and
/// leaves the earlier fact's other field alone, so two writers of one drain — a stream that turns
/// uncertain and the probe that confirms the activity it was waiting for — land as the last word on
/// each, in the order they came. A fact of a fence that is not the one standing is replaced, never
/// merged: the two belong to different hand-backs.
pub(super) fn record_fenced_fact(state: &mut State, fact: FencedFact) {
    // The callers check the token first; a write with no fence standing is a fact of no hand-back,
    // and there is none to record it for.
    let Some(id) = state.fence_owner else {
        return;
    };
    let merged = match state.fenced_fact.take() {
        Some((earlier, fact_of_the_same_fence)) if earlier == id => FencedFact {
            activity: fact.activity.or(fact_of_the_same_fence.activity),
            note: fact.note.or(fact_of_the_same_fence.note),
            target: fact.target.or(fact_of_the_same_fence.target),
        },
        _ => fact,
    };
    state.fenced_fact = Some((id, merged));
}

/// Apply **this** fence's fact at the hand-back, after the endpoint is the model's again: the
/// phase, the target's ready time and the reason are the fence's, the activity, the note and a
/// retarget are the writer's. A fact stamped with another fence's id stands for that hand-back
/// (R-M3-32), which is the only one that may land it.
fn apply_fenced_fact(state: &mut State, id: u64) {
    let (_, fact) = match state.fenced_fact.take() {
        Some(stamped) if stamped.0 == id => stamped,
        other => {
            state.fenced_fact = other;
            return;
        }
    };
    if let Some(activity) = fact.activity {
        state.unsafe_activity = activity;
    }
    if let Some(note) = fact.note {
        state.blocked_reason = note;
    }
    if let Some(target) = fact.target {
        state.target = Some(target);
    }
}

/// Drop **this** fence's fact and no other's (R-M3-32): the fence committed, so its switch landed
/// and its writers are the launch's to replace; or the state was taken over, so its words are the
/// taker's and its activity is what the taker's launch reads. A newer fence's fact stands.
fn drop_fenced_fact(state: &mut State, id: u64) {
    if state
        .fenced_fact
        .as_ref()
        .is_some_and(|(stamped, _)| *stamped == id)
    {
        state.fenced_fact = None;
    }
}

/// The time the dwell still holds this endpoint (R-M3-17a, BC-20): the model that is `Loaded`, is
/// not idle (`running` or a queued ticket), is **not** the pair the switch names — the model and
/// the mode a role asked for (R-M3-34): a switch to the model that runs **in the mode it runs** is
/// no switch away from it, and a mode change of the model that runs is one — and became ready less
/// than `dwell` ago. `now` is the gate's clock, read by the caller before it assigns anything.
/// `None` says the dwell has nothing to protect: the switch may fence.
///
/// The mode is read as the gateway's own peek reads it, and not as a mode of its own: a switch that
/// asks **no** mode is answered by the mode that runs (R-M3-34), so it is no switch away from this
/// launch and the dwell has nothing to keep for it. A peek that asked the pair and a dwell that
/// asks the key are two rules on one endpoint, and the window between them is a 503 `switch_dwell`
/// — and past it a drain of a launch that already serves the request — for a plain-key request the
/// running launch serves.
fn dwell_left(
    state: &State,
    model: &str,
    mode: Option<&str>,
    dwell: Duration,
    now: Duration,
) -> Option<Duration> {
    let busy = state.running != 0 || !state.queued.is_empty();
    let away_from = state.target.as_ref().is_none_or(|running| {
        running.command.model_key != model || (mode.is_some() && running.mode.as_deref() != mode)
    });
    let age = state.ready_at.map(|ready| now.saturating_sub(ready))?;
    (state.phase == Phase::Loaded && busy && away_from && age < dwell)
        .then(|| dwell.saturating_sub(age))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hibernation::tests::{fixture, remembered_target};
    use crate::hibernation::{
        AdmissionError, BlockReason, ManualUnloadRejection, Phase, RestoreMode,
    };
    use crate::hibernation_policy::HibernationPolicy;
    use crate::sync::LockExt;
    use crate::units::Port;
    use std::time::Duration;

    /// The routed switch fences a quiet endpoint (BC-19): the phase is the fence's `Stopped`,
    /// the reason names the model the fence stands for, admission refuses, and the epoch **does
    /// not move** (R-M3-24): the permits the fence found standing keep the authority they had.
    /// Handing the fence back (its `Drop`) reopens the endpoint.
    #[test]
    fn a_quiet_endpoint_fences_for_the_model_a_routed_request_named() {
        let (state, _) = fixture();
        let before = state.epoch();
        let mut ticket = state.admit(Port::from(8081)).expect("a place in the queue");
        let SwitchFence::Fenced(reservation) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        assert_eq!(state.epoch(), before, "the fence advances no epoch");
        assert_eq!(state.phase(), Phase::Stopped);
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            })
        );
        assert!(
            ticket
                .try_start()
                .expect("no cancellation by the fence")
                .is_none(),
            "a ticket queued when the fence was taken waits for the switch, not for death"
        );
        let refused = state.admit(Port::from(8081)).err();
        assert_eq!(
            refused,
            Some(AdmissionError::Blocked(BlockReason::Switching {
                model: "beta".into()
            })),
            "the refusal carries the reason it was decided on (BC-25)"
        );
        assert_eq!(state.would_refuse(Port::from(8081)), refused);
        drop(reservation);
        assert_eq!(state.phase(), Phase::Loaded, "the fence is handed back");
        assert_eq!(state.blocked_reason(), None);
        assert!(state.admit(Port::from(8081)).is_ok());
        assert!(
            ticket.try_start().expect("the reopened endpoint").is_some(),
            "and the queued ticket runs on the model it was routed to"
        );
    }

    /// A lifecycle step mid-flight (`Loading`/`Saving`/`Waking`) is no state to fence: the
    /// answer is `Waiting`, the phase stays as it is, and admission is not closed.
    #[test]
    fn a_lifecycle_step_mid_flight_answers_the_switch_with_ask_again() {
        for phase in [Phase::Loading, Phase::Saving, Phase::Waking] {
            let (state, _) = fixture();
            state.shared.lock_recover().phase = phase;
            let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO);
            assert!(matches!(fence, SwitchFence::Waiting), "{phase:?}");
            assert_eq!(state.phase(), phase, "Waiting fences nothing ({phase:?})");
            assert_eq!(state.blocked_reason(), None);
        }
    }

    /// A state a switch never starts from — a lease, a stop, a shutdown, an unavailable
    /// model — is `Blocked` with that phase, and an endpoint this gate does not serve is
    /// `Blocked` with the phase it is in.
    #[test]
    fn a_switch_never_starts_from_a_state_it_is_blocked_on() {
        for (phase, reason) in [
            (Phase::Leased, BlockReason::GpuLeaseActive),
            (Phase::Stopped, BlockReason::ManuallyUnloaded),
            (Phase::Shutdown, BlockReason::ShuttingDown),
            (Phase::Unavailable, BlockReason::Other("wake failed".into())),
        ] {
            let (state, _) = fixture();
            state.block(phase, reason, false);
            let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO);
            assert!(
                matches!(fence, SwitchFence::Blocked(p) if p == phase),
                "{phase:?}"
            );
        }
        let (state, _) = fixture();
        let fence = state.reserve_switch(Port::from(9999), "beta", None, Duration::ZERO);
        assert!(
            matches!(fence, SwitchFence::Blocked(Phase::Loaded)),
            "an endpoint nobody serves is Blocked with the phase it is in"
        );
        assert_eq!(state.phase(), Phase::Loaded, "and fences nothing");
    }

    /// The gate cannot say what runs on it (`unsafe_activity`): the answer is at once, not
    /// after a 60 s wait (M-2), and the fence is not taken.
    #[test]
    fn unknown_activity_is_answered_at_once_and_fences_nothing() {
        let (state, _) = fixture();
        state.unknown_activity("cannot establish native activity".into());
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO);
        assert!(matches!(fence, SwitchFence::ActivityUnknown));
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the answer is at once, not after a wait"
        );
    }

    /// The dwell (BC-20): a model that became ready less than `dwell` ago and is not idle is
    /// not switched away — the answer is `Dwell` with the seconds left, and nothing fences.
    /// Idle (nothing running, nothing queued) the switch goes ahead inside the dwell; busy
    /// past the dwell it goes ahead too.
    #[test]
    fn the_dwell_holds_a_busy_new_model_and_fences_a_quiet_one() {
        let (state, clock) = fixture();
        let target = state.target().expect("the fixture target");
        *clock.lock_recover() = Duration::from_secs(10);
        state.loading(target);
        state.mark_ready();
        *clock.lock_recover() = Duration::from_secs(20);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");

        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Dwell { remaining } if remaining == Duration::from_secs(20)),
            "the dwell answers with the time left"
        );
        assert_eq!(state.phase(), Phase::Loaded, "the dwell fences nothing");

        // A queued ticket is not idle either.
        drop(running);
        let ticket = state.admit(Port::from(8081)).unwrap();
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Dwell { .. }),
            "queued is not idle"
        );
        drop(ticket);

        // Idle inside the dwell: the switch fences at once.
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Fenced(_)),
            "an idle endpoint is no use to keep"
        );

        // Busy past the dwell: the switch fences too.
        let (state, clock) = fixture();
        let target = state.target().expect("the fixture target");
        *clock.lock_recover() = Duration::from_secs(10);
        state.loading(target);
        state.mark_ready();
        *clock.lock_recover() = Duration::from_secs(45);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(matches!(fence, SwitchFence::Fenced(_)));
    }

    /// R-M3-34: the endpoint's identity is the **pair** (model, mode), and the dwell reads it the
    /// same way. A switch naming the model that runs, in a mode the launch is not in, is a switch
    /// away from it: the dwell of the model that just came ready holds it while the endpoint is at
    /// work, the answer is `Dwell` with the time left, and nothing fences. The switch that names
    /// the pair the launch runs is no switch away from it, and the dwell has nothing to keep.
    #[test]
    fn a_mode_change_of_the_ready_model_waits_for_its_dwell() {
        let (state, clock) = fixture();
        let target = state.target().expect("the fixture target");
        assert_eq!(
            target.mode.as_deref(),
            Some("coding"),
            "the fixture's launch runs a mode, so a mode change of it is a pair change"
        );
        *clock.lock_recover() = Duration::from_secs(10);
        state.loading(target);
        state.mark_ready();
        *clock.lock_recover() = Duration::from_secs(20);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");

        let fence = state.reserve_switch(
            Port::from(8081),
            "fixture",
            Some("fast"),
            Duration::from_secs(30),
        );
        assert!(
            matches!(fence, SwitchFence::Dwell { remaining } if remaining == Duration::from_secs(20)),
            "a mode change of the model that just came ready is a switch away from it: {fence:?}"
        );
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the dwell fences nothing: the launch keeps its mode"
        );

        // R-M3-34's wildcard, read by the dwell (C2 m2): a switch that asks **no** mode is
        // answered by the mode the launch runs, so it is no switch away from it and the dwell of
        // the busy, just-ready endpoint has nothing to keep. A dwell that read `None` as a mode of
        // its own answered this 503 `switch_dwell` for a request the running launch serves, where
        // the gateway's peek says the pair is its own — two rules on one endpoint.
        let fence =
            state.reserve_switch(Port::from(8081), "fixture", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Fenced(_)),
            "a plain key asks no mode, and the mode that runs is the answer to it: {fence:?}"
        );
        drop(fence);

        let fence = state.reserve_switch(
            Port::from(8081),
            "fixture",
            Some("coding"),
            Duration::from_secs(30),
        );
        assert!(
            matches!(fence, SwitchFence::Fenced(_)),
            "the pair the launch runs is what this endpoint answers for: {fence:?}"
        );
    }

    /// `mark_ready` sets `ready_at` only on the transition into `Loaded`; `loading`, `block`
    /// and the steps that leave `Loaded` clear it, so no stale ready time ever holds a dwell.
    #[test]
    fn the_ready_time_is_the_transition_into_loaded_and_nothing_else() {
        let (state, clock) = fixture();
        // The fixture's `loaded()` is a test setter, not a readiness transition: no dwell.
        *clock.lock_recover() = Duration::from_secs(1);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");
        assert!(
            matches!(
                state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30)),
                SwitchFence::Fenced(_)
            ),
            "no readiness transition, no dwell"
        );

        // The dwell counts from the latest transition into `Loaded`: a stop clears the old
        // ready time, and the next ready starts the window again.
        let (state, clock) = fixture();
        let target = state.target().expect("the fixture target");
        *clock.lock_recover() = Duration::from_secs(100);
        state.loading(target.clone());
        state.mark_ready();
        state.block(Phase::Stopped, BlockReason::ManuallyUnloaded, false);
        *clock.lock_recover() = Duration::from_secs(130);
        state.loading(target);
        state.mark_ready();
        *clock.lock_recover() = Duration::from_secs(135);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Dwell { remaining } if remaining == Duration::from_secs(25)),
            "the dwell counts from this ready transition"
        );
    }

    /// The dwell is a property of the model that serves, not of the switch that asked for it: a
    /// fence carries the model's ready time and hands it back with the endpoint, so a model that
    /// reopened and took work again is still held by the same window. A hand-back that left
    /// `ready_at` cleared lets the ping-pong the dwell exists to stop in through the timeout path.
    #[test]
    fn a_fence_handed_back_returns_the_ready_time_the_dwell_reads() {
        let (state, clock) = fixture();
        let target = state.target().expect("the fixture target");
        *clock.lock_recover() = Duration::from_secs(10);
        state.loading(target);
        state.mark_ready();

        // Idle inside the dwell: the dwell has nothing to protect, and the fence is taken.
        *clock.lock_recover() = Duration::from_secs(12);
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30))
        else {
            panic!("an idle endpoint fences at once");
        };
        assert_eq!(state.phase(), Phase::Stopped, "the fence closed admission");

        // The drain does not end in time and the flow hands the fence back: the endpoint opens.
        drop(fence);
        assert_eq!(state.phase(), Phase::Loaded, "the hand-back reopened it");

        // Work arrives on the reopened endpoint, inside the window the model came ready under.
        *clock.lock_recover() = Duration::from_secs(13);
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");

        // The next switch away from it is held by the dwell again, counted from the ready
        // transition at 10 s: 17 s of the 30 s window are left.
        *clock.lock_recover() = Duration::from_secs(23);
        let fence = state.reserve_switch(Port::from(8081), "beta", None, Duration::from_secs(30));
        assert!(
            matches!(fence, SwitchFence::Dwell { remaining } if remaining == Duration::from_secs(17)),
            "the hand-back left the dwell standing over the model it drained: {fence:?}"
        );
    }

    /// Handing a fence back (its `Drop`) reopens only its own fence: after the launch that
    /// the fence made room for (`loading`), and after another switch's fence, it opens
    /// nothing: the dead `epoch == fence + 1` disjunct is gone with the reasons (R-M3-22).
    #[test]
    fn handing_back_an_uncommitted_fence_reopens_only_its_own_fence() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(own) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        drop(own);
        assert_eq!(state.phase(), Phase::Loaded);
        assert_eq!(state.blocked_reason(), None);

        let (state, _) = fixture();
        let SwitchFence::Fenced(consumed) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        let target = state.target().expect("the fixture target");
        state.loading(target);
        drop(consumed);
        assert_eq!(
            state.phase(),
            Phase::Loading,
            "a fence the launch consumed opens nothing"
        );

        let (state, _) = fixture();
        let SwitchFence::Fenced(beta) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.block(
            Phase::Stopped,
            BlockReason::Switching {
                model: "gamma".into(),
            },
            false,
        );
        drop(beta);
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "gamma".into()
            }),
            "another switch's fence stands"
        );

        let (state, _) = fixture();
        let SwitchFence::Fenced(own) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.unknown_activity("native activity changed".into());
        drop(own);
        // R-M3-29: the writer of an unknown activity is no fence's owner, so the fence stands and
        // its hand-back reopens the endpoint **with** the fact applied. The old clause that
        // declined the hand-back on `unsafe_activity` left the endpoint `Stopped` with a token no
        // living reservation owned, which is the state nothing recovers from.
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the hand-back reopened the endpoint, and the activity it cannot name stays recorded"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Other("native activity changed".into())),
            "the writer's note is the hand-back's to apply"
        );
        assert!(
            matches!(
                state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO),
                SwitchFence::ActivityUnknown
            ),
            "and no switch starts from it"
        );
    }

    /// A `commit()`ed fence is the switch that landed: handing it back opens nothing, because
    /// the launch that follows owns the endpoint now.
    #[test]
    fn a_committed_fence_opens_nothing() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(mut reservation) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        reservation.commit();
        drop(reservation);
        assert_eq!(
            state.phase(),
            Phase::Stopped,
            "the committed fence stands until the launch lands"
        );
        assert!(state.admit(Port::from(8081)).is_err());
    }

    /// The fence of one routed switch, as the gate states it (BC-19): `Ready` when fenced for
    /// this model and quiet, `Draining` when fenced and inference runs, `Lost` when a lease,
    /// a stop, a launch or another switch ended the fence.
    #[test]
    fn the_fence_of_a_switch_reads_as_ready_draining_and_lost() {
        let (state, _) = fixture();
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "beta"),
                SwitchFenced::Lost(Phase::Loaded)
            ),
            "an open endpoint is not fenced"
        );
        let SwitchFence::Fenced(reservation) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        assert!(matches!(
            state.switch_fenced_for(Port::from(8081), "beta"),
            SwitchFenced::Ready
        ));
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "gamma"),
                SwitchFenced::Lost(_)
            ),
            "a fence for beta is no fence for gamma"
        );
        drop(reservation);

        let (state, _) = fixture();
        let mut running = state.admit(Port::from(8081)).unwrap();
        running.try_start().unwrap().expect("the endpoint is up");
        let SwitchFence::Fenced(_fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a busy endpoint fences first and drains after");
        };
        assert!(matches!(
            state.switch_fenced_for(Port::from(8081), "beta"),
            SwitchFenced::Draining
        ));

        let (state, _) = fixture();
        let SwitchFence::Fenced(reservation) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "beta"),
                SwitchFenced::Lost(Phase::Leased)
            ),
            "a lease ended the fence"
        );
        drop(reservation);
        assert_eq!(state.phase(), Phase::Leased, "and opens nothing");
    }

    /// Ownership of a fence is the id stamped on it, never the `Switching` text the state carries
    /// (R-M3-22): a writer that took the endpoint over cleared the token and left the text, and
    /// the reservation whose token is gone opens nothing — the text alone is no hand-back.
    #[test]
    fn the_token_of_a_fence_is_its_owner_and_its_text_alone_is_not() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.shared.lock_recover().fence_owner = None;
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the fence's words stand on in the state"
        );
        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Stopped,
            "the hand-back owns nothing and opened no endpoint"
        );
        assert!(
            state.admit(Port::from(8081)).is_err(),
            "a fence with no owner is not a hand-back's to open"
        );
    }

    /// A hibernation-policy update is not a fence's owner (R-M3-22): it writes its policy, leaves
    /// the `Switching` fence standing, and the endpoint opens when the reservation that owns the
    /// fence hands it back. A reason dropped here strands the fence on a state no hand-back
    /// recognizes, which is the port answering for a stopped model with nobody left to open it.
    #[test]
    fn a_policy_update_leaves_a_switch_fence_in_the_hands_that_took_it() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state
            .set_policy(HibernationPolicy {
                enabled: true,
                idle_minutes: 42,
                ..HibernationPolicy::default()
            })
            .expect("a valid policy");
        assert_eq!(
            state.phase(),
            Phase::Stopped,
            "the policy update left the fence standing"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "and no `Switching` reason of its own"
        );
        assert!(
            state.admit(Port::from(8081)).is_err(),
            "admission stays fenced, so no request starts under the drain"
        );

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the owner's hand-back opens the endpoint it fenced"
        );
        assert!(state.admit(Port::from(8081)).is_ok());
        assert_eq!(
            state.policy().idle_minutes,
            42,
            "and the policy the update carried is in force"
        );
    }

    /// A lifecycle note on why inference is blocked (`set_blocked_reason`) is no fence's owner
    /// either (R-M3-22): the note is not written over a fence it does not own, the fence keeps
    /// the word a client reads, and the hand-back opens the endpoint and its reason with it.
    #[test]
    fn a_blocked_reason_note_never_overwrites_a_fence_it_does_not_own() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };

        state.set_blocked_reason("the readiness probe is between looks".into());

        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the note left the fence's own word"
        );
        assert_eq!(state.phase(), Phase::Stopped, "and the fence itself");
        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the hand-back opened the endpoint the note could not take over"
        );
        assert_eq!(state.blocked_reason(), None, "with its reason");
        assert!(state.admit(Port::from(8081)).is_ok());
    }

    /// A manual unload asked for while a routed switch's fence stands is refused with the
    /// lifecycle's own busy word (R-M3-22): a teardown that captured a `Switching` state would
    /// write that fence back with no leader on a failed teardown, and every request would read
    /// `model_switching` until the daemon restarts.
    #[test]
    fn a_manual_unload_asked_under_a_switch_fence_is_refused() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };

        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::LifecycleBusy,
            "the switch's fence is a lifecycle step in flight"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the refused unload changed nothing about the fence"
        );

        drop(fence);
        state
            .reserve_manual_unload()
            .expect("unfenced and quiet, the unload is asked for again");
        assert!(
            state.admit(Port::from(8081)).is_err(),
            "and its own fence closed admission"
        );
    }

    /// A failed teardown restores only the admission state its own reservation fenced
    /// (R-M3-22): a switch fence the gate states over that endpoint is written over by nothing
    /// the rollback carries, and a token standing in the state declines the rollback outright.
    #[test]
    fn a_teardown_rollback_writes_back_no_fence_it_does_not_own() {
        let (state, _) = fixture();
        let reservation = state
            .reserve_manual_unload()
            .expect("a quiet endpoint reserves the unload");

        state.block(
            Phase::Stopped,
            BlockReason::Switching {
                model: "beta".into(),
            },
            false,
        );
        reservation.restore();

        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the rollback wrote no reason of the unload's over the switch's fence"
        );
        assert_eq!(state.phase(), Phase::Stopped, "and no target of its own");
        assert!(
            state.admit(Port::from(8081)).is_err(),
            "the endpoint stays closed under the fence it is under"
        );

        // The token is the second door: the unload's own reason with a fence owning the state is
        // not the rollback's to reopen.
        let (state, _) = fixture();
        let reservation = state
            .reserve_manual_unload()
            .expect("a quiet endpoint reserves the unload");
        state.shared.lock_recover().fence_owner = Some(9);
        reservation.restore();
        assert_eq!(
            state.phase(),
            Phase::Stopped,
            "the standing token declined it"
        );
        assert!(state.admit(Port::from(8081)).is_err());
    }

    /// The fence is quiet at once over a ticket that was queued when it was taken (R-M3-24): such
    /// a ticket waits for the switch's outcome, so the drain has nothing to wait for — only what
    /// **runs** is work to drain, and admission is closed against anything new by the fence.
    #[test]
    fn a_queued_ticket_is_nothing_the_drain_has_to_wait_for() {
        let (state, _) = fixture();
        let _ticket = state.admit(Port::from(8081)).expect("a place in the queue");
        let SwitchFence::Fenced(_fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "beta"),
                SwitchFenced::Ready
            ),
            "a fenced endpoint with a waiting ticket is ready, not draining"
        );
        assert_eq!(
            state.admit(Port::from(8081)).err(),
            Some(AdmissionError::Blocked(BlockReason::Switching {
                model: "beta".into()
            })),
            "the fence is what closes admission against anything new, not the drain's count"
        );
    }

    /// A permit the fence found running is current across the hand-back (R-M3-24): the stream
    /// that outlives a fence handed back keeps `complete_context` — which is gated on
    /// `is_current` — and keeps the `uncertain` rule, which is gated on the same epoch. A fence
    /// that advanced the epoch silently turned both of those into no-ops for every stream it
    /// drained.
    #[test]
    fn a_permit_taken_before_the_fence_is_current_across_the_hand_back() {
        let (state, _) = fixture();
        let mut running = state.admit(Port::from(8081)).expect("the stream's ticket");
        running
            .try_start()
            .expect("the endpoint is up")
            .expect("it runs");
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a busy endpoint fences first and drains after");
        };

        assert!(
            running.is_current(),
            "the fence left the stream's authority where it stood"
        );
        drop(fence);
        assert!(
            running.is_current(),
            "and the hand-back changes nothing of it"
        );

        running.uncertain("the backend's body ended in a transport error");
        drop(running);
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::ActivityUnknown,
            "the uncertain rule reached the gate across the fence"
        );
    }

    /// The switch's outcome, not the fence, answers a queued ticket (R-M3-24): under the fence it
    /// waits, a fence handed back with nothing moved lets it run on the model it was routed to,
    /// and the launch that lands ends the wait with the authority word of the routing table.
    #[test]
    fn a_queued_ticket_is_answered_by_the_switch_outcome_and_not_by_the_fence() {
        let (state, _) = fixture();
        let mut ticket = state.admit(Port::from(8081)).expect("a place in the queue");
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        assert!(
            ticket
                .try_start()
                .expect("the fence is no cancellation")
                .is_none(),
            "the ticket waits for the switch"
        );
        drop(fence);
        assert!(
            ticket.try_start().expect("the endpoint reopened").is_some(),
            "a fence handed back with nothing moved runs the ticket"
        );
        drop(ticket);

        let (state, _) = fixture();
        let mut ticket = state.admit(Port::from(8081)).expect("a place in the queue");
        let SwitchFence::Fenced(_fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        assert!(
            ticket
                .try_start()
                .expect("the fence is no cancellation")
                .is_none(),
            "the ticket waits for the switch"
        );
        let mut landed = state.target().expect("the fixture target");
        landed.command.model_key = "beta".into();
        state.loading(landed);
        assert_eq!(
            ticket.try_start().err(),
            Some(AdmissionError::CancelledByAuthority),
            "the launch that landed is the authority that ends the wait"
        );
    }

    /// R-M3-29, the activity probe's door. A `confirm_known_activity` that reaches the gate while
    /// a routed switch's fence stands is not that writer's to take over: it records its fact and
    /// leaves the fence's word standing, and the hand-back of the reservation that owns the fence
    /// opens the endpoint and applies the fact. A writer that cleared the token there left the
    /// endpoint `Stopped` with no owner and no hand-back that recognized it — the port answering
    /// for a model it had stopped, with nothing reopening it before an explicit launch.
    #[test]
    fn a_confirmed_activity_under_a_fence_is_the_hand_backs_to_apply() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };

        state.confirm_known_activity();

        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the writer left the fence's own word standing"
        );
        assert_eq!(state.phase(), Phase::Stopped, "and the fence itself");
        assert!(
            state.admit(Port::from(8081)).is_err(),
            "admission stays fenced: a probe does not reopen the drain"
        );

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the owner's hand-back reopened the endpoint it fenced"
        );
        assert_eq!(
            state.blocked_reason(),
            None,
            "and no stop word is left on it"
        );
        assert!(
            state.admit(Port::from(8081)).is_ok(),
            "and admission is open"
        );
        assert!(
            matches!(
                state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO),
                SwitchFence::Fenced(_)
            ),
            "no stale token stands: the endpoint fences for a switch again"
        );
    }

    /// R-M3-29, the other door of the host's `prepare_context`: activity that is **not** known (a
    /// request with no restart-safe native identity) is recorded under the fence and applied by
    /// the hand-back. The endpoint opens with the flag set — the note is not a stop, and admission
    /// keeps serving — and no switch starts from that state until an explicit launch.
    #[test]
    fn an_unknown_activity_under_a_fence_lands_at_the_hand_back() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        let note = "request has no restart-safe native prompt identity";

        state.unknown_activity(note.into());

        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the fence keeps the word a client reads"
        );
        assert_eq!(state.phase(), Phase::Stopped, "and the fence itself");

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the hand-back reopened the endpoint"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Other(note.into())),
            "and applied the fact the writer recorded under it"
        );
        assert!(
            state.admit(Port::from(8081)).is_ok(),
            "the note is not a stop: the served endpoint takes requests"
        );
        assert!(
            matches!(
                state.reserve_switch(Port::from(8081), "gamma", None, Duration::ZERO),
                SwitchFence::ActivityUnknown
            ),
            "and the gate will not switch away from activity it cannot name"
        );
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::ActivityUnknown,
            "nor unload out of it"
        );
    }

    /// R-M3-29, the stream's door: the draining stream that ends in a transport error turns its
    /// permit `uncertain` while the fence stands. The fact is recorded, not written over the
    /// fence: the drain keeps reading its own fence, and the hand-back reopens admission over the
    /// stream it was draining. The `!unsafe_activity` clause of the old hand-back declined there,
    /// stranding the token on a `Stopped` endpoint whose queued tickets then waited for the
    /// queue's 30 minutes under a fence no living reservation owned.
    #[test]
    fn a_permit_that_turns_uncertain_under_a_fence_lands_at_the_hand_back() {
        let (state, _) = fixture();
        let mut running = state.admit(Port::from(8081)).expect("the stream's ticket");
        running
            .try_start()
            .expect("the endpoint is up")
            .expect("it runs");
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a busy endpoint fences first and drains after");
        };
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "beta"),
                SwitchFenced::Draining
            ),
            "the fence is draining the stream"
        );

        running.uncertain("backend response ended with transport error; automatic unload blocked until explicit launch");

        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "beta".into()
            }),
            "the fence keeps its word while the drain runs"
        );
        assert!(
            matches!(
                state.switch_fenced_for(Port::from(8081), "beta"),
                SwitchFenced::Draining
            ),
            "and the drain still reads its own fence, not a lost one"
        );

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the hand-back reopened the endpoint over the stream it was draining"
        );
        assert!(
            state.admit(Port::from(8081)).is_ok(),
            "and admission is open with the stream running"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Other(
                "backend response ended with transport error; automatic unload blocked until explicit launch".into()
            )),
            "the uncertain fact landed with the hand-back"
        );
        drop(running);
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::ActivityUnknown,
            "and the gate knows it cannot name what ran"
        );
    }

    /// R-M3-32: a fact recorded under a fence is **dropped** when the state is taken over. A lease
    /// lands, the fence's owner is gone and the hand-back declines: the lease keeps the words a
    /// client acts on (`gpu_lease_active`, 30 s), and the fact the fence carried goes with it.
    /// Landing it was the stale flag that outlived the take-over: the launch that follows — every
    /// take-over ends in a launch or an explicit start — resets the flag itself, and the gate
    /// needs no `ActivityUnknown` of a model that is no longer on the endpoint.
    #[test]
    fn a_fact_recorded_under_a_taken_over_fence_is_dropped() {
        let (state, _) = fixture();
        let mut running = state.admit(Port::from(8081)).expect("the stream's ticket");
        running
            .try_start()
            .expect("the endpoint is up")
            .expect("it runs");
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a busy endpoint fences first and drains after");
        };

        running.uncertain("backend response ended with transport error");
        state.block(Phase::Leased, BlockReason::GpuLeaseActive, false);

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Leased,
            "the lease took the endpoint over"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::GpuLeaseActive),
            "and its words stand over the hand-back the token declines"
        );
        assert!(
            !state.activity_is_unknown(),
            "the fact the fence carried is dropped with it, not landed on the lease"
        );
        drop(running);
        assert_eq!(
            state.phase(),
            Phase::Leased,
            "and the lease is still the endpoint's state"
        );
    }

    /// R-M3-32, the commonest take-over: a **launch**. The driven shape of BC-18 — the named
    /// model's start fails after the stop and the fallback comes up (`loading`, then the flow's
    /// guard hands the fence back) — takes the endpoint over, and the fact the drain recorded
    /// under the fence is dropped with it. Landing it there was the stale `ActivityUnknown`: the
    /// fallback's own `loading` had reset the flag, the note landed on the new launch's state, and
    /// every later routed switch of that endpoint was refused until an explicit launch.
    #[test]
    fn a_fact_recorded_under_a_fence_a_launch_took_over_is_dropped() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.unknown_activity("request has no restart-safe native prompt identity".into());

        let mut landed = state.target().expect("the fenced target");
        landed.command.model_key = "fixture".into();
        state.loading(landed);
        state.mark_ready();

        drop(fence);
        assert_eq!(state.phase(), Phase::Loaded, "the fallback launch stands");
        assert_eq!(
            state.blocked_reason(),
            None,
            "with its own words, not the fence's note"
        );
        assert!(
            !state.activity_is_unknown(),
            "and no stale flag left by a fact of a fence that is not its owner's"
        );
        assert!(
            matches!(
                state.reserve_switch(Port::from(8081), "gamma", None, Duration::ZERO),
                SwitchFence::Fenced(_)
            ),
            "the endpoint switches again: no `ActivityUnknown` outlives the take-over"
        );
    }

    /// The stamp is the fence's **id**, not its word (R-M3-32): a fact belongs to the reservation
    /// that recorded it, and only that hand-back applies it. Reservation A's fence was taken over
    /// and its hand-back is late — a lease, then the launch that ends it, then a new fence B with
    /// a fact of its own. A's drop writes nothing: B keeps the fence word its client reads and the
    /// fact its own hand-back applies.
    #[test]
    fn a_taken_over_fences_late_hand_back_leaves_a_newer_fact_to_its_owner() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(a) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
        let mut landed = remembered_target();
        landed.command.model_key = "fixture".into();
        state.loading(landed);
        state.mark_ready();

        let SwitchFence::Fenced(b) =
            state.reserve_switch(Port::from(8081), "gamma", None, Duration::ZERO)
        else {
            panic!("the launch is quiet: the next switch fences at once");
        };
        let note = "request has no restart-safe native prompt identity";
        state.unknown_activity(note.into());

        drop(a);
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Switching {
                model: "gamma".into()
            }),
            "A's late hand-back wrote no note over B's fence"
        );

        drop(b);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "B's own hand-back reopened the endpoint it fenced"
        );
        assert_eq!(
            state.blocked_reason(),
            Some(BlockReason::Other(note.into())),
            "and applied the fact B recorded, which A left standing"
        );
        assert!(
            state.activity_is_unknown(),
            "the fact is the state's, applied by the hand-back that owns it"
        );
    }

    /// R-M3-29 ("every writer"), the writer the last round left out: `retarget`, reached by
    /// `Supervisor::set_hibernation_policy` on a running launch. Under a fence it records the new
    /// target as the hand-back's to keep, so the policy's restore mode survives the attempt that
    /// never moved the endpoint.
    #[test]
    fn a_retarget_under_a_fence_is_the_hand_backs_to_keep() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        let mut updated = state.target().expect("the fenced target");
        updated.restore_mode = RestoreMode::ColdReload;
        updated.preset = "policy-preset".into();

        state.retarget(updated);

        drop(fence);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "the hand-back reopened the endpoint"
        );
        let kept = state.target().expect("the endpoint has a target");
        assert_eq!(
            kept.restore_mode,
            RestoreMode::ColdReload,
            "the target the policy wrote under the fence outlives the hand-back, not the fence"
        );
        assert_eq!(
            kept.preset, "policy-preset",
            "the whole remembered target is the writer's, not the fence's clone"
        );
        assert_eq!(
            state.blocked_reason(),
            None,
            "and the fence's word left with the fence"
        );
    }

    /// R-M3-32, the field's own shape: a fact is stamped with the fence that recorded it, and a
    /// hand-back applies **only** a fact of its own fence. The state is written directly here,
    /// because the reachable paths clear the field when a new fence is taken — this is the rule
    /// that keeps a late hand-back from landing a newer fence's fact, and it lives in the hand-back.
    #[test]
    fn a_hand_back_applies_no_fact_of_another_fence() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        let own = state.fence_id().expect("the fence stands");
        state.record_fact_of(own + 1, true);

        drop(fence);
        assert!(
            !state.activity_is_unknown(),
            "the hand-back declined a fact its fence did not record"
        );
        assert_eq!(
            state.fence_of_recorded_fact(),
            Some(own + 1),
            "and left it standing for the hand-back that owns it"
        );
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "its own endpoint opens, as any hand-back leaves it"
        );
    }

    /// R-M3-29: a switch that commits owns the endpoint, and a fact a draining stream recorded
    /// under its fence is dropped by the commit — the launch that lands reads the activity of the
    /// model it started, and a note carried past the commit would be applied late, by a hand-back
    /// of a later attempt that never saw the request that wrote it.
    #[test]
    fn a_committed_fence_drops_the_fact_it_recorded() {
        let (state, _) = fixture();
        let SwitchFence::Fenced(mut fence) =
            state.reserve_switch(Port::from(8081), "beta", None, Duration::ZERO)
        else {
            panic!("a quiet endpoint fences at once");
        };
        state.unknown_activity("native activity changed".into());
        fence.commit();
        drop(fence);

        let mut landed = state.target().expect("the fixture target");
        landed.command.model_key = "beta".into();
        state.loading(landed);
        state.mark_ready();
        assert_eq!(state.phase(), Phase::Loaded, "the launch is up");
        assert_eq!(
            state.blocked_reason(),
            None,
            "and its own state, no old note"
        );

        let SwitchFence::Fenced(next) =
            state.reserve_switch(Port::from(8081), "gamma", None, Duration::ZERO)
        else {
            panic!("the committed fence carried its unknown activity into the next attempt");
        };
        drop(next);
        assert_eq!(
            state.phase(),
            Phase::Loaded,
            "and the next hand-back opens it"
        );
        assert_eq!(
            state.blocked_reason(),
            None,
            "with no note of the first attempt applied late"
        );
    }
}
