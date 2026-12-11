//! Authoritative inference admission and idle lifecycle, independent of telemetry.
//!
//! # Locking
//!
//! One lock: the `State` mutex. It is taken inside the Supervisor mutex (lifecycle code holds
//! the Supervisor lock while it admits) and by the gateway without it — the routed switch's
//! fence, `reserve_switch`, is taken by the gateway on the async side, and its reservation's
//! `Drop` hands the endpoint back. It takes no other lock; the only code that runs under it is
//! the injected clock, a plain time read in production. The quiet-endpoint rules —
//! `reserve_manual_unload` and the fence-then-drain `reserve_switch` — check the state and close
//! admission under that one lock, so nothing can start between the check and the lifecycle step
//! that follows; the fence of a switch is the `State`, not a lock of the gateway's, and a switch
//! never cuts a running stream: the fence lands first and the caller drains to quiet
//! (`switch_fenced_for`) before the switch starts.
//!
//! The routed switch's fence is `fence`'s: the state of a switch that fenced the endpoint
//! and has not started it, its owner token, the facts a writer records under it, and the
//! hand-back that applies them. That module states the fence-then-drain rule and the
//! rulings of a fence; the gate's `State` holds the
//! token (`fence_owner`, `next_fence`) and the fact (`fenced_fact`) it operates on.
//!
//! A poisoned mutex is recovered (`sync::LockExt`), so a section that writes several fields must
//! not leave them half written if it panics: whatever can fail or panic (the clock, `into()`,
//! clones) is computed first and assigned after, and `epoch`, `phase` and `target` change
//! together. The one exception runs the other way: `RequestPermit::drop` releases the
//! permit before it reads the clock, because a permit that is not released blocks sleep and
//! manual unload for good, while a stale `last_activity` only delays the next sleep.

use crate::clock::saturating_ms;
use crate::hibernation_policy::{HibernationPolicy, PolicyError};
use crate::launch::LaunchCommand;
use crate::protocol::hibernation::{
    CacheCountsDto, CacheEnforcement, CacheMeasuredDto, CacheUsageDto, HibernationPolicyDto,
};
use crate::protocol::status::{HibernationDto, HibernationState};
use crate::sync::LockExt;
use crate::units::Port;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(test)]
mod adopt_tests;
mod backend_port;
mod fence;
#[cfg(test)]
mod wire_tests;
mod words;
use fence::{FencedFact, record_fenced_fact};
pub(crate) use fence::{ManualUnloadReservation, SwitchFence, SwitchFenced, SwitchReservation};
pub(crate) use words::{BlockReason, RestoreMode};

/// Why an inference request is not admitted, or stops waiting for its turn. The `Display` text
/// of each variant is what the gateway answers the client with. A `Blocked` refusal **carries
/// the reason it was decided on**: the answer's code and `Retry-After` are read from
/// what the refusal states, not from a second look at the gate, whose state may have moved on
/// between the refusal and the answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AdmissionError {
    #[error("model loading is paused")]
    LoadingPaused,
    /// The model is stopped, leased, unavailable or shutting down, and said why: the reason
    /// itself, so its words are the `Display` text and its identity is readable.
    #[error("{0}")]
    Blocked(BlockReason),
    /// The same states, with no reason recorded.
    #[error("model is explicitly stopped")]
    Stopped,
    #[error("no model selected on this endpoint")]
    NoModelOnEndpoint,
    #[error("lifecycle authority changed while request waited")]
    AuthorityChangedWhileWaiting,
    #[error("request cancelled by lifecycle authority")]
    CancelledByAuthority,
    #[error("selected model disappeared")]
    SelectedModelGone,
}

#[derive(Clone, Debug)]
pub(crate) struct RememberedTarget {
    pub command: LaunchCommand,
    pub preset: String,
    pub mode: Option<String>,
    pub public_port: Port,
    pub restore_mode: RestoreMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Stopped,
    Loading,
    Loaded,
    Saving,
    Sleeping,
    Waking,
    Leased,
    Unavailable,
    Shutdown,
}

/// What a look at the archive of conversations found: how many contexts it holds and how many
/// bytes they take, whether the quota that caps them is in force, and why the look failed when
/// it did. The hibernation status serves this value (`protocol::hibernation`); the status of an
/// archive nobody has looked at carries the two counts alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArchiveUsage {
    pub contexts: u64,
    pub bytes: u64,
    /// The state of the quota, once the archive has been looked at.
    pub enforcement: Option<ArchiveEnforcement>,
    /// Why the last look failed, as the status tells it; `None` when it did not.
    pub error: Option<String>,
}

/// Whether the quota that caps the archive is in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArchiveEnforcement {
    /// The limits the policy sets are applied to the archive.
    Enforced,
    /// The policy is saved and the running daemon has not applied it; the reason it has not is
    /// the `error` of the usage.
    Pending,
}

impl From<&ArchiveUsage> for CacheUsageDto {
    fn from(usage: &ArchiveUsage) -> Self {
        Self::Known(CacheCountsDto {
            contexts: usage.contexts,
            bytes: usage.bytes,
            measured: usage.enforcement.map(|enforcement| CacheMeasuredDto {
                error: usage.error.clone(),
                enforcement: match enforcement {
                    ArchiveEnforcement::Enforced => CacheEnforcement::Enforced,
                    ArchiveEnforcement::Pending => CacheEnforcement::Pending,
                },
            }),
        })
    }
}

#[derive(Debug)]
struct State {
    policy: HibernationPolicy,
    model_loading_paused: bool,
    phase: Phase,
    target: Option<RememberedTarget>,
    last_activity: Duration,
    queued: VecDeque<u64>,
    running: usize,
    next_ticket: u64,
    epoch: u64,
    blocked_reason: Option<BlockReason>,
    /// The id of the `SwitchReservation` that owns the standing routed-switch fence, `None` when
    /// no fence stands. Ownership is this token and never the `Switching` text of
    /// `blocked_reason`: a writer that takes the state over clears it, a writer that
    /// does not own the fence leaves the reason it carries standing, and only the reservation
    /// whose id this is may hand the fence back.
    fence_owner: Option<u64>,
    /// The next id a fence is stamped with. One counter for the whole state, advanced under the
    /// same lock that takes the token, so two reservations never share one.
    next_fence: u64,
    /// What the archive of conversations holds, as the last look at it found it.
    cache_usage: ArchiveUsage,
    unsafe_activity: bool,
    /// What a writer of this state learned **while a routed switch's fence stood**, stamped with
    /// the id of that fence ([`FencedFact`]): the fact belongs to the
    /// reservation whose token it was recorded under, and only that hand-back applies it. `None`
    /// when nothing is recorded.
    fenced_fact: Option<(u64, FencedFact)>,
    /// When the loaded model became ready, as the clock read the transition into `Loaded`: the
    /// dwell of a routed switch counts from here. Set only by that transition, and
    /// cleared whenever the phase leaves `Loaded`, so no stale ready time ever holds a dwell.
    ready_at: Option<Duration>,
    /// The sleep that parked the model kept its conversation (a native capture that saved or
    /// retained one). Set by the sleep only; any start, park or block clears it.
    conversation_kept: bool,
    /// The endpoint sleeps because the launch it waited for ended before it became ready
    /// (`park_after_failed_load`), not because a model that served went to sleep. Set by that park
    /// only; any start, readiness, other park or block clears it.
    parked_after_failure: bool,
    /// The loopback port the engine of the launch listens on, when a launch has settled one
    /// (`backend_port`). Set after every stop and read by every forward, a request without a permit
    /// included, so `loading` and `block` leave it alone.
    backend_port: Option<Port>,
}

#[derive(Clone)]
pub(crate) struct Hibernation {
    shared: Arc<Mutex<State>>,
    clock: Arc<dyn Fn() -> Duration + Send + Sync>,
}

impl std::fmt::Debug for Hibernation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hibernation")
            .field("state", &self.snapshot())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ManualUnloadRejection {
    InferenceBusy,
    ActivityUnknown,
    LifecycleBusy,
}

pub(crate) struct RequestPermit {
    owner: Hibernation,
    ticket: u64,
    epoch: u64,
    running: bool,
    /// The catalog key of the model the gate admitted the request for.
    model_key: String,
}

impl Hibernation {
    pub(crate) fn new(policy: HibernationPolicy) -> Self {
        let origin = Instant::now();
        Self::with_clock(policy, Arc::new(move || origin.elapsed()))
    }
    pub(crate) fn with_clock(
        policy: HibernationPolicy,
        clock: Arc<dyn Fn() -> Duration + Send + Sync>,
    ) -> Self {
        let now = clock();
        Self {
            shared: Arc::new(Mutex::new(State {
                policy,
                model_loading_paused: false,
                phase: Phase::Stopped,
                target: None,
                last_activity: now,
                queued: VecDeque::new(),
                running: 0,
                next_ticket: 0,
                epoch: 0,
                blocked_reason: None,
                fence_owner: None,
                next_fence: 0,
                unsafe_activity: false,
                fenced_fact: None,
                cache_usage: ArchiveUsage::default(),
                ready_at: None,
                conversation_kept: false,
                parked_after_failure: false,
                backend_port: None,
            })),
            clock,
        }
    }
    #[cfg(test)]
    pub(crate) fn loaded(&self, target: RememberedTarget) {
        let mut state = self.shared.lock_recover();
        state.target = Some(target);
        state.phase = Phase::Loaded;
        state.blocked_reason = None;
        state.fence_owner = None;
    }
    pub(crate) fn policy(&self) -> HibernationPolicy {
        self.shared.lock_recover().policy.clone()
    }

    pub(crate) fn model_loading_paused(&self) -> bool {
        self.shared.lock_recover().model_loading_paused
    }

    /// Called under the supervisor lock. A queued wake that has claimed the
    /// gate but has yet to spawn loses its authority and leaves the target parked.
    pub(crate) fn set_model_loading_paused(
        &self,
        paused: bool,
        primary: Option<crate::units::Pid>,
    ) {
        let mut state = self.shared.lock_recover();
        state.model_loading_paused = paused;
        if paused && primary.is_none() && state.phase == Phase::Waking {
            state.phase = Phase::Sleeping;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// The epoch of the current launch: `loading` and `block` advance it, so a reader can tell
    /// knowledge of this launch from knowledge of one that is over. A leaf lock, for one read.
    pub(crate) fn epoch(&self) -> u64 {
        self.shared.lock_recover().epoch
    }
    pub(crate) fn set_policy(&self, policy: HibernationPolicy) -> Result<(), PolicyError> {
        policy.validate()?;
        let mut state = self.shared.lock_recover();
        let now = (self.clock)();
        if policy.enabled && !state.policy.enabled {
            state.last_activity = now;
        }
        state.policy = policy;
        // A routed switch's fence is not a policy update's to clear: the reservation
        // that took it owns the endpoint until it hands the fence back, and a reason dropped
        // here would leave the fence standing over a state no hand-back recognizes — the port
        // answering for a stopped model with nobody left to open it.
        if state.fence_owner.is_none() {
            state.blocked_reason = None;
        }
        Ok(())
    }
    pub(crate) fn loading(&self, target: RememberedTarget) {
        let mut state = self.shared.lock_recover();
        let now = (self.clock)();
        state.epoch = state.epoch.wrapping_add(1);
        state.target = Some(target);
        state.phase = Phase::Loading;
        state.blocked_reason = None;
        state.fence_owner = None;
        state.unsafe_activity = false;
        state.last_activity = now;
        state.ready_at = None;
        state.conversation_kept = false;
        state.parked_after_failure = false;
    }
    /// The launch became ready. A launch whose start had timed out (`startup_failed`) is taken
    /// as ready too: the backend was never stopped, and keeping a ready engine refused would hold
    /// its memory for nothing.
    pub(crate) fn mark_ready(&self) {
        let mut state = self.shared.lock_recover();
        let now = (self.clock)();
        let late = state.phase == Phase::Unavailable
            && state.blocked_reason == Some(BlockReason::StartupFailed);
        if (late || matches!(state.phase, Phase::Loading | Phase::Waking)) && state.target.is_some()
        {
            if late {
                state.blocked_reason = None;
            }
            state.phase = Phase::Loaded;
            state.last_activity = now;
            // The dwell of a routed switch counts from the transition into `Loaded`
            // and from nowhere else.
            state.ready_at = Some(now);
            state.parked_after_failure = false;
        }
    }
    pub(crate) fn block(&self, phase: Phase, reason: BlockReason, clear_target: bool) {
        let mut state = self.shared.lock_recover();
        state.epoch = state.epoch.wrapping_add(1);
        state.phase = phase;
        state.blocked_reason = Some(reason);
        // The state is this step's now: a routed switch's fence that stood here is ended, and
        // its reservation's hand-back declines on the token.
        state.fence_owner = None;
        state.ready_at = None;
        state.conversation_kept = false;
        state.parked_after_failure = false;
        if clear_target {
            state.target = None;
        }
    }
    pub(crate) fn admit(&self, public_port: Port) -> Result<RequestPermit, AdmissionError> {
        let mut state = self.shared.lock_recover();
        if let Some(refusal) = refusal(&state, public_port) {
            return Err(refusal);
        }
        let ticket = state.next_ticket.wrapping_add(1);
        let epoch = state.epoch;
        state.queued.push_back(ticket);
        state.next_ticket = ticket;
        // The key the gateway counts this request under (`inference_gateway::counters`). The
        // `refusal` above admits a request only to a target that stands on this public endpoint
        // — a state with no target is refused `NoModelOnEndpoint` — so the `None` arm cannot be
        // reached from here. It is a default rather than a panic because the style rules allow
        // none, and `counters_tests` pins that no request is ever counted under the empty key.
        let model_key = state
            .target
            .as_ref()
            .map(|target| target.command.model_key.clone())
            .unwrap_or_default();
        Ok(RequestPermit {
            owner: self.clone(),
            ticket,
            epoch,
            running: false,
            model_key,
        })
    }
    /// What [`Self::admit`] would refuse a request on `public_port` with right now, if anything,
    /// without taking a place in the queue. A request that is certain to be refused need not be
    /// received first; one that is not refused now may still be when it has been received, so
    /// this is a way to refuse early and never a way to admit.
    pub(crate) fn would_refuse(&self, public_port: Port) -> Option<AdmissionError> {
        refusal(&self.shared.lock_recover(), public_port)
    }
    /// Check quietness and close admission under the same lock. A request can
    /// either be admitted first (this refuses) or arrive after the fence (it
    /// refuses); no inference starts between a busy check and manual teardown. A routed
    /// switch's fence is a lifecycle step in flight: the teardown is refused
    /// `LifecycleBusy` while one owns the state, so it never captures a `Switching` reason it
    /// would then write back over a leaderless endpoint.
    pub(crate) fn reserve_manual_unload(
        &self,
    ) -> Result<ManualUnloadReservation, ManualUnloadRejection> {
        let mut state = self.shared.lock_recover();
        if state.running != 0 || !state.queued.is_empty() {
            return Err(ManualUnloadRejection::InferenceBusy);
        }
        if state.unsafe_activity {
            return Err(ManualUnloadRejection::ActivityUnknown);
        }
        if state.fence_owner.is_some()
            || matches!(
                state.phase,
                Phase::Loading | Phase::Saving | Phase::Waking | Phase::Leased | Phase::Shutdown
            )
        {
            return Err(ManualUnloadRejection::LifecycleBusy);
        }
        let epoch = state.epoch.wrapping_add(1);
        let reservation = ManualUnloadReservation {
            owner: self.clone(),
            epoch,
            phase: state.phase,
            target: state.target.clone(),
            blocked_reason: state.blocked_reason.clone(),
        };
        state.epoch = epoch;
        state.phase = Phase::Stopped;
        state.blocked_reason = Some(BlockReason::ManualUnloadReserved);
        Ok(reservation)
    }

    /// The reason admission is blocked right now, for a reader that must name the state it is
    /// answering for: a switch in progress and a stop are read apart here, not from the phase. A
    /// leaf lock, for one read.
    pub(crate) fn blocked_reason(&self) -> Option<BlockReason> {
        self.shared.lock_recover().blocked_reason.clone()
    }

    pub(crate) fn reserve_sleep(&self) -> Option<RememberedTarget> {
        let mut state = self.shared.lock_recover();
        if !state.policy.enabled
            || state.unsafe_activity
            || state.phase != Phase::Loaded
            || state.running != 0
            || !state.queued.is_empty()
            || (self.clock)().saturating_sub(state.last_activity)
                < Duration::from_secs(state.policy.idle_minutes * 60)
        {
            return None;
        }
        let target = state.target.clone()?;
        if !target.restore_mode.can_sleep() {
            return None;
        }
        if target.restore_mode == RestoreMode::ColdReload
            && state.policy.unsupported_backend
                == crate::hibernation_policy::UnsupportedBackendPolicy::KeepLoaded
        {
            state.blocked_reason = Some(BlockReason::Other(
                "backend has no qualified native context exporter; policy keeps it loaded".into(),
            ));
            return None;
        }
        state.phase = Phase::Saving;
        state.blocked_reason = None;
        Some(target)
    }
    pub(crate) fn finish_capture(&self) -> bool {
        let mut state = self.shared.lock_recover();
        if state.phase != Phase::Saving {
            return false;
        }
        if state.running != 0 || !state.queued.is_empty() {
            state.phase = Phase::Loaded;
            return false;
        }
        state.phase = Phase::Sleeping;
        true
    }
    /// Whether the sleep that has just parked the model kept its conversation, as the status
    /// says while it sleeps (`conversation_kept`).
    pub(crate) fn kept_conversation(&self, kept: bool) {
        self.shared.lock_recover().conversation_kept = kept;
    }
    pub(crate) fn capture_failed(&self, error: String) {
        let mut state = self.shared.lock_recover();
        let now = (self.clock)();
        if state.phase == Phase::Saving {
            state.phase = Phase::Loaded;
            state.last_activity = now;
            state.blocked_reason = Some(BlockReason::Other(error));
        }
    }
    /// Remember what the running launch is, as a wake and the archive's restore mode need it. A
    /// policy update reaches here on a **running** endpoint, and a routed switch's fence may stand
    /// under it: the write is recorded as the hand-back's to keep, so the new
    /// restore mode survives the attempt that restores the fence-time target.
    pub(crate) fn retarget(&self, target: RememberedTarget) {
        let mut state = self.shared.lock_recover();
        if state.fence_owner.is_some() {
            record_fenced_fact(
                &mut state,
                FencedFact {
                    activity: None,
                    note: None,
                    target: Some(target),
                },
            );
            return;
        }
        state.target = Some(target);
    }
    /// The model `target` names runs and is ready, so the gate stands on it: a gate that
    /// still says sleeping, waking or loading — for that launch or a stale one — is set loaded on
    /// it, so no request wakes another model over the one that serves. A routed switch's fence,
    /// a lease, a stop and an unavailable model are left as they are: those states are someone
    /// else's to end. A gate that stood on another model moves its epoch, so a request admitted
    /// for that model (a wake claimed for it) hears the authority moved and is routed again,
    /// instead of being forwarded to the model that runs. Answers whether the gate moved.
    pub(crate) fn adopt_running(&self, target: RememberedTarget) -> bool {
        let mut state = self.shared.lock_recover();
        let now = (self.clock)();
        let stale = state.fence_owner.is_none()
            && matches!(
                state.phase,
                Phase::Sleeping | Phase::Waking | Phase::Loading
            );
        if !stale {
            return false;
        }
        let other_model = state
            .target
            .as_ref()
            .is_none_or(|old| old.command.model_key != target.command.model_key);
        if other_model {
            state.epoch = state.epoch.wrapping_add(1);
        }
        state.target = Some(target);
        state.phase = Phase::Loaded;
        state.blocked_reason = None;
        state.last_activity = now;
        state.ready_at = Some(now);
        state.conversation_kept = false;
        state.parked_after_failure = false;
        true
    }
    pub(crate) fn begin_wake(&self) {
        let mut state = self.shared.lock_recover();
        state.phase = Phase::Waking;
        // A wake that starts takes the endpoint over: a switch fence that stood here is ended,
        // and its hand-back declines on the token.
        state.fence_owner = None;
    }
    /// Parks `target` on a gate nothing has touched yet (stopped, for no reason, with no fence):
    /// the endpoint sleeps on it, so the first request starts it as a wake does. Any other state
    /// is left as it is, and the answer says whether the target was parked.
    pub(crate) fn park(&self, target: RememberedTarget) -> bool {
        let mut state = self.shared.lock_recover();
        let untouched = state.phase == Phase::Stopped
            && state.blocked_reason.is_none()
            && state.fence_owner.is_none()
            && state.target.is_none();
        if untouched {
            state.target = Some(target);
            state.phase = Phase::Sleeping;
            state.conversation_kept = false;
            state.parked_after_failure = false;
        }
        untouched
    }
    /// Park the target once an ordinary unload has stopped the previous model. The unload has
    /// already invalidated its request permits; the next request can claim a fresh wake.
    pub(crate) fn park_after_unload(&self, target: RememberedTarget) -> bool {
        let mut state = self.shared.lock_recover();
        let unloaded = state.phase == Phase::Stopped
            && state.blocked_reason == Some(BlockReason::ManuallyUnloaded)
            && state.fence_owner.is_none()
            && state.target.is_none();
        if unloaded {
            state.phase = Phase::Sleeping;
            state.target = Some(target);
            state.blocked_reason = None;
            state.unsafe_activity = false;
        }
        unloaded
    }
    /// The launch the gate was waiting for ended before it became ready: the endpoint
    /// parks `target` in its place, so the next request starts it as a wake does, instead of
    /// refusing every request until an explicit start. The epoch moves, so a request that waited on
    /// the failed launch hears that it is over. Only a gate still `Loading` or `Waking` with no
    /// fence standing is parked over; any other state is left as it is.
    pub(crate) fn park_after_failed_load(&self, target: RememberedTarget) -> bool {
        let mut state = self.shared.lock_recover();
        let loading =
            matches!(state.phase, Phase::Loading | Phase::Waking) && state.fence_owner.is_none();
        if loading {
            state.epoch = state.epoch.wrapping_add(1);
            state.target = Some(target);
            state.phase = Phase::Sleeping;
            state.blocked_reason = None;
            state.unsafe_activity = false;
            state.ready_at = None;
            state.conversation_kept = false;
            state.parked_after_failure = true;
        }
        loading
    }
    /// Whether the launch the gate waited for failed to start, as the gate states it: the endpoint
    /// is parked asleep after a failed load, or the model is unavailable (a wake or a start that
    /// failed). A lease, a stop and a shutdown are not a failed start: each keeps its own refusal,
    /// and none arms a switch's backoff. One leaf read.
    pub(crate) fn launch_failed(&self) -> bool {
        let state = self.shared.lock_recover();
        match state.phase {
            Phase::Sleeping => state.parked_after_failure,
            Phase::Unavailable => true,
            _ => false,
        }
    }
    /// The catalog lost the row the gate remembers while nothing runs: the gate forgets
    /// it, so no request wakes and no Start offers a model that is gone. A sleep on it becomes
    /// `Stopped`; a gate that runs, loads or stands under a fence is left as it is. Returns whether
    /// it forgot.
    pub(crate) fn forget_gone_target(&self, gone: impl Fn(&str) -> bool) -> bool {
        let mut state = self.shared.lock_recover();
        let idle = matches!(
            state.phase,
            Phase::Stopped | Phase::Sleeping | Phase::Unavailable
        ) && state.fence_owner.is_none();
        let forget = idle
            && state
                .target
                .as_ref()
                .is_some_and(|target| gone(&target.command.model_key));
        if forget {
            state.epoch = state.epoch.wrapping_add(1);
            state.target = None;
            state.conversation_kept = false;
            if state.phase == Phase::Sleeping {
                state.phase = Phase::Stopped;
            }
        }
        forget
    }
    pub(crate) fn return_to_sleep(&self) {
        let mut state = self.shared.lock_recover();
        state.ready_at = None;
        state.fence_owner = None;
        state.parked_after_failure = false;
        if state.target.is_some() {
            state.phase = Phase::Sleeping;
        } else {
            state.phase = Phase::Stopped;
        }
    }
    /// The activity on the card cannot be named: sleeping, a manual unload and a routed switch
    /// all refuse, and admission carries the reason as its note. Under a routed switch's fence the
    /// fact is **recorded, not written**: the fence keeps the word a client reads, the
    /// drain keeps reading its own fence, and the hand-back of the reservation that owns the fence
    /// applies this. Clearing the token here is what left an endpoint `Stopped` with no owner.
    pub(crate) fn unknown_activity(&self, reason: String) {
        let reason = BlockReason::Other(reason);
        let mut state = self.shared.lock_recover();
        if state.fence_owner.is_some() {
            record_fenced_fact(
                &mut state,
                FencedFact {
                    activity: Some(true),
                    note: Some(Some(reason)),
                    target: None,
                },
            );
            return;
        }
        state.unsafe_activity = true;
        state.blocked_reason = Some(reason);
    }
    /// The activity on the card is known again (a validated generation request reached it): the
    /// note goes, the flag goes, and the ready time goes with the state the probe speaks of. A
    /// fence the probe does not own stands untouched, and its hand-back applies the fact
    /// — the endpoint opens **with** its ready time, because the dwell is the model's
    /// and the fence carried it, not the probe's to drop.
    pub(crate) fn confirm_known_activity(&self) {
        let mut state = self.shared.lock_recover();
        if state.fence_owner.is_some() {
            record_fenced_fact(
                &mut state,
                FencedFact {
                    activity: Some(false),
                    note: Some(None),
                    target: None,
                },
            );
            return;
        }
        state.unsafe_activity = false;
        state.blocked_reason = None;
        state.ready_at = None;
    }
    /// The lifecycle's own note on why inference is blocked. A routed switch's fence is not
    /// this writer's to overwrite: the reservation that took it owns the endpoint
    /// until it hands the fence back, so a note that would strand the fence is not written.
    /// The note is **dropped** there: a lifecycle note about a `Stopped` endpoint has no meaning
    /// once the endpoint is the model's again, and the hand-back's reason is the one the fence
    /// found: a note written for a fenced endpoint is the fence's to drop.
    pub(crate) fn set_blocked_reason(&self, reason: String) {
        let mut state = self.shared.lock_recover();
        if state.fence_owner.is_some() {
            return;
        }
        state.blocked_reason = Some(BlockReason::Other(reason));
    }
    pub(crate) fn wake_failed(&self, error: String) {
        self.block(Phase::Unavailable, BlockReason::Other(error), false);
    }
    /// The running launch did not become ready in its time: refused until it does.
    pub(crate) fn startup_failed(&self) {
        self.block(Phase::Unavailable, BlockReason::StartupFailed, false);
    }
    pub(crate) fn is_epoch(&self, epoch: u64) -> bool {
        self.shared.lock_recover().epoch == epoch
    }
    pub(crate) fn target(&self) -> Option<RememberedTarget> {
        self.shared.lock_recover().target.clone()
    }
    pub(crate) fn phase(&self) -> Phase {
        self.shared.lock_recover().phase
    }
    /// Publishes what a look at the archive of conversations found.
    pub(crate) fn usage(&self, usage: ArchiveUsage) {
        self.shared.lock_recover().cache_usage = usage;
    }
    /// The hibernation state as `/status` carries it.
    pub(crate) fn status(&self) -> HibernationDto {
        let state = self.shared.lock_recover();
        let phase = match state.phase {
            Phase::Stopped => HibernationState::Stopped,
            Phase::Loading | Phase::Waking => HibernationState::Waking,
            Phase::Loaded if !state.policy.enabled => HibernationState::Disabled,
            Phase::Loaded => HibernationState::Loaded,
            Phase::Saving => HibernationState::Saving,
            Phase::Sleeping => HibernationState::Sleeping,
            Phase::Leased => HibernationState::Leased,
            Phase::Unavailable => HibernationState::Unavailable,
            Phase::Shutdown => HibernationState::Shutdown,
        };
        let count = |requests: usize| u64::try_from(requests).unwrap_or(u64::MAX);
        HibernationDto {
            policy: Some(HibernationPolicyDto::from(&state.policy)),
            state: phase,
            remembered_model: state
                .target
                .as_ref()
                .map(|target| target.command.model_key.clone()),
            public_port: state.target.as_ref().map(|target| target.public_port.get()),
            restore_mode: state
                .target
                .as_ref()
                .map_or(RestoreMode::None, |target| target.restore_mode)
                .reported()
                .to_string(),
            queued_requests: count(state.queued.len()),
            running_requests: count(state.running),
            admitted_requests: count(state.queued.len().saturating_add(state.running)),
            idle_ms: saturating_ms(
                (self.clock)()
                    .saturating_sub(state.last_activity)
                    .as_millis(),
            ),
            cache_usage: Some(CacheUsageDto::from(&state.cache_usage)),
            blocked_reason: state.blocked_reason.as_ref().map(ToString::to_string),
            conversation_kept: state.conversation_kept
                && matches!(state.phase, Phase::Sleeping | Phase::Waking | Phase::Leased),
        }
    }

    pub(crate) fn snapshot(&self) -> serde_json::Value {
        crate::protocol::to_value(&self.status())
    }

    /// How many requests the gate holds: the queued and the running, the number the status
    /// publishes as `admitted_requests`. One leaf read that builds nothing, for a caller on a
    /// request's path that asks how busy the endpoint is — the switch records it at its fence and
    /// at its host call — and for a test that waits on it. `snapshot()` is the same number inside
    /// a whole document for the wire, and costs that document.
    pub(crate) fn admitted_requests(&self) -> u64 {
        let state = self.shared.lock_recover();
        u64::try_from(state.queued.len().saturating_add(state.running)).unwrap_or(u64::MAX)
    }
}

/// Why admission turns a request on `public_port` away in the state `state`, if it does. The
/// refusal **carries the reason** it is decided on: the answer's code and `Retry-After`
/// are read from what it states, not from a second look at a gate that may have moved.
fn refusal(state: &State, public_port: Port) -> Option<AdmissionError> {
    if state.model_loading_paused && matches!(state.phase, Phase::Sleeping | Phase::Stopped) {
        return Some(AdmissionError::LoadingPaused);
    }
    if matches!(
        state.phase,
        Phase::Stopped | Phase::Leased | Phase::Unavailable | Phase::Shutdown
    ) {
        return Some(match state.blocked_reason.as_ref() {
            Some(reason) => AdmissionError::Blocked(reason.clone()),
            None => AdmissionError::Stopped,
        });
    }
    state
        .target
        .as_ref()
        .is_none_or(|target| target.public_port != public_port)
        .then_some(AdmissionError::NoModelOnEndpoint)
}
impl RequestPermit {
    /// The catalog key of the model the gate admitted this request for.
    pub(crate) fn model_key(&self) -> &str {
        &self.model_key
    }
    pub(crate) fn claim_wake(&self) -> Result<Option<RememberedTarget>, AdmissionError> {
        let mut state = self.owner.shared.lock_recover();
        if state.epoch != self.epoch {
            return Err(AdmissionError::AuthorityChangedWhileWaiting);
        }
        if state.phase == Phase::Sleeping {
            if state.model_loading_paused {
                return Err(AdmissionError::LoadingPaused);
            }
            state.phase = Phase::Waking;
            state.fence_owner = None;
            return Ok(state.target.clone());
        }
        Ok(None)
    }
    /// The permit's turn to run. A routed switch's fence is **not** an authority that cancels a
    /// request that was queued when the fence was taken: under a fence the ticket keeps
    /// waiting, and the switch's outcome answers it — the launch that lands moves the epoch and
    /// ends the wait with the authority word, and a fence handed back with nothing moved lets the
    /// ticket run on the model it was routed to. A stop, a lease, a shutdown, an unavailable
    /// model and a moved epoch cancel it, as they always did.
    pub(crate) fn try_start(&mut self) -> Result<Option<RememberedTarget>, AdmissionError> {
        let mut state = self.owner.shared.lock_recover();
        let fenced = state.fence_owner.is_some();
        if state.epoch != self.epoch
            || (!fenced
                && matches!(
                    state.phase,
                    Phase::Stopped | Phase::Leased | Phase::Unavailable | Phase::Shutdown
                ))
        {
            return Err(AdmissionError::CancelledByAuthority);
        }
        if fenced || state.phase != Phase::Loaded {
            return Ok(None);
        }
        let target = state
            .target
            .clone()
            .ok_or(AdmissionError::SelectedModelGone)?;
        let serial = state.policy.enabled && target.restore_mode == RestoreMode::NativeCache;
        if serial && (state.running != 0 || state.queued.front() != Some(&self.ticket)) {
            return Ok(None);
        }
        state.queued.retain(|id| *id != self.ticket);
        state.running += 1;
        self.running = true;
        Ok(Some(target))
    }
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }
    /// The gate's place of this request in its queue: the ticket, from the gate's one counter of
    /// admissions and therefore monotonic. The slot ledger orders its line by it and
    /// takes the place only **after** [`Self::try_start`] granted the turn: the ledger
    /// numbers no slot for a request the gate has not started, the serial native-cache rule of
    /// [`Self::try_start`] never waits on a place the ledger is holding back, and a request that
    /// waits for a slot counts here as running — a request the ledger turned away is a request the
    /// gate started, and the two FIFOs are kept in one order by that order of steps.
    pub(crate) fn ticket(&self) -> u64 {
        self.ticket
    }
    /// The response of this request ended in a way that leaves the gate unable to name what ran
    /// on the card: automatic unload is blocked until an explicit launch. The epoch is the permit's
    /// authority, and a routed switch's fence is not its writer's to take over: under a
    /// standing fence the fact is recorded for the hand-back, which reopens admission over the
    /// stream that wrote it. Writing it over the fence left the endpoint `Stopped` with a token no
    /// living reservation owned, and every queued ticket waiting out the queue's bound on it.
    pub(crate) fn uncertain(&self, reason: &str) {
        let reason = BlockReason::Other(reason.to_owned());
        let mut state = self.owner.shared.lock_recover();
        if state.epoch != self.epoch {
            return;
        }
        if state.fence_owner.is_some() {
            record_fenced_fact(
                &mut state,
                FencedFact {
                    activity: Some(true),
                    note: Some(Some(reason)),
                    target: None,
                },
            );
            return;
        }
        state.unsafe_activity = true;
        state.blocked_reason = Some(reason);
    }
    pub(crate) fn is_current(&self) -> bool {
        self.owner.shared.lock_recover().epoch == self.epoch
    }
}
impl Drop for RequestPermit {
    fn drop(&mut self) {
        let mut state = self.owner.shared.lock_recover();
        // Release first: a clock that panics below must leave the permit released, or the
        // request would count as admitted forever and block sleep and manual unload.
        if self.running {
            state.running = state.running.saturating_sub(1);
        } else {
            state.queued.retain(|id| *id != self.ticket);
        }
        state.last_activity = (self.owner.clock)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    pub(super) fn fixture() -> (Hibernation, Arc<Mutex<Duration>>) {
        let clock = Arc::new(Mutex::new(Duration::ZERO));
        let reader = Arc::clone(&clock);
        let policy = HibernationPolicy {
            enabled: true,
            ..HibernationPolicy::default()
        };
        let state = Hibernation::with_clock(policy, Arc::new(move || *reader.lock_recover()));
        state.loaded(remembered_target());
        (state, clock)
    }
    pub(super) fn remembered_target() -> RememberedTarget {
        RememberedTarget {
            command: LaunchCommand {
                program: "/bin/false".into(),
                args: vec!["--port".into(), "8081".into()],
                env: vec![],
                model_key: "fixture".into(),
                port: Port::from(8081),
                backend: BackendKind::Strata,
                backend_label: "fixture".into(),
            },
            preset: "exact-preset".into(),
            mode: Some("coding".into()),
            public_port: Port::from(8081),
            restore_mode: RestoreMode::NativeCache,
        }
    }
    #[test]
    fn error_text_is_unchanged() {
        let cases = [
            (
                AdmissionError::Blocked(BlockReason::GpuLeaseActive),
                "GPU lease is active",
            ),
            (AdmissionError::Stopped, "model is explicitly stopped"),
            (
                AdmissionError::NoModelOnEndpoint,
                "no model selected on this endpoint",
            ),
            (
                AdmissionError::AuthorityChangedWhileWaiting,
                "lifecycle authority changed while request waited",
            ),
            (
                AdmissionError::CancelledByAuthority,
                "request cancelled by lifecycle authority",
            ),
            (
                AdmissionError::SelectedModelGone,
                "selected model disappeared",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn admission_refuses_with_the_recorded_reason_or_for_a_port_nobody_serves() {
        let (state, _) = fixture();
        assert_eq!(
            state.admit(Port::from(9999)).err(),
            Some(AdmissionError::NoModelOnEndpoint)
        );

        state.block(Phase::Stopped, BlockReason::ManuallyUnloaded, true);

        assert_eq!(
            state.admit(Port::from(8081)).err(),
            Some(AdmissionError::Blocked(BlockReason::ManuallyUnloaded))
        );
    }

    #[test]
    fn a_refusal_that_is_certain_is_known_without_taking_a_place_in_the_queue() {
        let (state, _) = fixture();
        // Open: nothing to refuse, and asking took no ticket.
        assert_eq!(state.would_refuse(Port::from(8081)), None);
        assert_eq!(
            state.would_refuse(Port::from(9999)),
            Some(AdmissionError::NoModelOnEndpoint)
        );
        assert_eq!(state.snapshot()["queued_requests"], 0);

        for (phase, reason) in [
            (Phase::Stopped, BlockReason::ManuallyUnloaded),
            (Phase::Leased, BlockReason::GpuLeaseActive),
            (Phase::Shutdown, BlockReason::ShuttingDown),
        ] {
            state.block(phase, reason, false);
            // The answer is the one `admit` gives.
            assert_eq!(
                state.would_refuse(Port::from(8081)),
                state.admit(Port::from(8081)).err(),
                "{phase:?}"
            );
            assert!(state.would_refuse(Port::from(8081)).is_some(), "{phase:?}");
        }
        assert_eq!(state.snapshot()["queued_requests"], 0);
    }

    #[test]
    fn manual_unload_fence_refuses_queued_running_and_unknown_activity() {
        let (state, _) = fixture();
        let mut request = state.admit(Port::from(8081)).unwrap();
        let before = state.snapshot();
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::InferenceBusy
        );
        assert_eq!(state.snapshot(), before);
        assert!(request.try_start().unwrap().is_some());
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::InferenceBusy
        );
        drop(request);
        state.unknown_activity("cannot establish native activity".into());
        assert_eq!(
            state.reserve_manual_unload().unwrap_err(),
            ManualUnloadRejection::ActivityUnknown
        );
        state.confirm_known_activity();
        state.reserve_manual_unload().unwrap();
        assert!(state.admit(Port::from(8081)).is_err());
        assert_eq!(state.phase(), Phase::Stopped);
    }

    #[test]
    fn manual_unload_fence_refuses_active_lifecycle_phases() {
        for phase in [
            Phase::Loading,
            Phase::Saving,
            Phase::Waking,
            Phase::Leased,
            Phase::Shutdown,
        ] {
            let (state, _) = fixture();
            state.shared.lock_recover().phase = phase;
            assert_eq!(
                state.reserve_manual_unload().unwrap_err(),
                ManualUnloadRejection::LifecycleBusy
            );
            assert_eq!(state.phase(), phase);
        }
    }

    #[test]
    fn failed_manual_unload_restores_target_without_rewinding_epoch() {
        let (state, _) = fixture();
        let original_epoch = state.shared.lock_recover().epoch;
        let reservation = state.reserve_manual_unload().unwrap();
        state.block(Phase::Stopped, BlockReason::ManuallyUnloaded, true);
        assert!(state.admit(Port::from(8081)).is_err());
        reservation.restore();
        assert_eq!(state.phase(), Phase::Loaded);
        assert_eq!(state.target().unwrap().command.model_key, "fixture");
        assert!(state.shared.lock_recover().epoch > original_epoch);
        let mut request = state.admit(Port::from(8081)).unwrap();
        assert!(request.try_start().unwrap().is_some());
    }

    #[test]
    fn manual_unload_rollback_cannot_supersede_shutdown_or_unknown_activity() {
        for shutdown in [false, true] {
            let (state, _) = fixture();
            let reservation = state.reserve_manual_unload().unwrap();
            if shutdown {
                state.block(Phase::Shutdown, BlockReason::ShuttingDown, true);
            } else {
                state.unknown_activity("native activity changed".into());
            }
            reservation.restore();
            assert!(state.admit(Port::from(8081)).is_err());
            assert_eq!(
                state.phase(),
                if shutdown {
                    Phase::Shutdown
                } else {
                    Phase::Stopped
                }
            );
        }
    }

    #[test]
    fn manual_unload_and_new_admission_have_one_atomic_winner() {
        for _ in 0..16 {
            let (state, _) = fixture();
            let barrier = Arc::new(std::sync::Barrier::new(3));
            let requester = state.clone();
            let request_barrier = Arc::clone(&barrier);
            let request = std::thread::spawn(move || {
                request_barrier.wait();
                requester.admit(Port::from(8081))
            });
            let unloader = state;
            let stop_barrier = Arc::clone(&barrier);
            let stopped = std::thread::spawn(move || {
                stop_barrier.wait();
                unloader.reserve_manual_unload()
            });
            barrier.wait();
            let request = request.join().unwrap();
            let stopped = stopped.join().unwrap();
            assert!(!(request.is_ok() && stopped.is_ok()));
            assert!(request.is_ok() || stopped.is_ok());
        }
    }

    #[test]
    fn metadata_polling_does_not_extend_idle_deadline_and_exact_target_survives() {
        let (state, clock) = fixture();
        *clock.lock_recover() = Duration::from_secs(599);
        assert!(state.reserve_sleep().is_none());
        let _ = state.snapshot();
        *clock.lock_recover() = Duration::from_secs(600);
        let target = state
            .reserve_sleep()
            .expect("idle target must become eligible");
        assert_eq!(target.preset, "exact-preset");
        assert_eq!(target.mode.as_deref(), Some("coding"));
        assert_eq!(target.command.args, ["--port", "8081"]);
    }
    #[test]
    fn queued_request_blocks_sleep_until_its_complete_lifetime_ends() {
        let (state, clock) = fixture();
        let request = state
            .admit(Port::from(8081))
            .expect("request must be admitted");
        *clock.lock_recover() = Duration::from_secs(1800);
        assert!(state.reserve_sleep().is_none());
        drop(request);
        *clock.lock_recover() = Duration::from_secs(2399);
        assert!(state.reserve_sleep().is_none());
        *clock.lock_recover() = Duration::from_secs(2400);
        assert!(state.reserve_sleep().is_some());
    }
    #[test]
    fn one_waker_and_native_fifo_hold_until_request_drop() {
        let (state, clock) = fixture();
        *clock.lock_recover() = Duration::from_secs(600);
        state.reserve_sleep().unwrap();
        assert!(state.finish_capture());
        let mut first = state.admit(Port::from(8081)).unwrap();
        let mut second = state.admit(Port::from(8081)).unwrap();
        assert!(first.claim_wake().unwrap().is_some());
        assert!(second.claim_wake().unwrap().is_none());
        assert!(first.try_start().unwrap().is_none());
        state.mark_ready();
        assert!(second.try_start().unwrap().is_none());
        assert!(first.try_start().unwrap().is_some());
        assert!(second.try_start().unwrap().is_none());
        drop(first);
        assert!(second.try_start().unwrap().is_some());
    }
    /// A launch that ended before it became ready parks the endpoint on another target,
    /// so a request waiting on it hears the authority moved and the next request wakes the parked
    /// one; a launch that serves, and a fenced endpoint, are never parked over.
    #[test]
    fn a_launch_that_failed_to_load_parks_the_endpoint_and_a_serving_one_is_not_parked_over() {
        let gate = Hibernation::new(HibernationPolicy::default());
        gate.loading(remembered_target());
        let mut waiting = gate.admit(Port::from(8081)).unwrap();
        let mut fallback = remembered_target();
        fallback.command.model_key = "fallback".into();
        assert!(gate.park_after_failed_load(fallback.clone()));
        assert_eq!(gate.phase(), Phase::Sleeping);
        assert_eq!(gate.target().unwrap().command.model_key, "fallback");
        assert!(gate.launch_failed(), "the park states the failed start");
        assert!(
            waiting.claim_wake().is_err(),
            "the wait on the failed launch ends"
        );
        assert!(waiting.try_start().is_err());
        let next = gate.admit(Port::from(8081)).unwrap();
        assert!(
            next.claim_wake().unwrap().is_some(),
            "the next request wakes it"
        );
        gate.mark_ready();
        assert!(
            !gate.launch_failed(),
            "a launch that became ready clears it"
        );

        let (serving, _) = fixture();
        assert!(!serving.park_after_failed_load(fallback));
        assert_eq!(serving.phase(), Phase::Loaded);
    }
    /// A sleep on a row the catalog lost forgets it and stops; a kept row and a model
    /// that serves are left as they are.
    #[test]
    fn a_gone_row_is_forgotten_by_an_idle_gate_and_a_serving_one_is_kept() {
        let gate = Hibernation::new(HibernationPolicy::default());
        assert!(gate.park(remembered_target()));
        let key = gate.target().unwrap().command.model_key;
        assert!(!gate.forget_gone_target(|_| false), "a kept row stays");
        assert_eq!(gate.phase(), Phase::Sleeping);
        assert!(gate.forget_gone_target(|gone| gone == key));
        assert_eq!(gate.phase(), Phase::Stopped);
        assert!(gate.target().is_none());

        let (serving, _) = fixture();
        assert!(!serving.forget_gone_target(|_| true));
        assert_eq!(serving.phase(), Phase::Loaded);
    }
    #[test]
    fn a_parked_target_is_woken_by_the_first_request_and_an_owned_state_is_not_parked() {
        let state = Hibernation::new(HibernationPolicy::default());
        assert_eq!(
            state.would_refuse(Port::from(8081)),
            Some(AdmissionError::Stopped),
            "a gate nobody parked refuses"
        );
        assert!(state.park(remembered_target()));
        assert_eq!(state.phase(), Phase::Sleeping);
        assert_eq!(state.would_refuse(Port::from(8081)), None);
        let request = state.admit(Port::from(8081)).unwrap();
        assert!(
            request.claim_wake().unwrap().is_some(),
            "the request wakes it"
        );

        let unloaded = Hibernation::new(HibernationPolicy::default());
        unloaded.block(Phase::Stopped, BlockReason::ManuallyUnloaded, true);
        assert!(
            !unloaded.park(remembered_target()),
            "an unload is the owner's"
        );
        assert_eq!(unloaded.phase(), Phase::Stopped);
        let (loaded, _) = fixture();
        assert!(
            !loaded.park(remembered_target()),
            "a launch is never parked over"
        );
        assert_eq!(loaded.phase(), Phase::Loaded);
    }
    #[test]
    fn admission_during_capture_aborts_sleep_and_failed_save_keeps_exact_target() {
        let (state, clock) = fixture();
        *clock.lock_recover() = Duration::from_secs(600);
        state.reserve_sleep().unwrap();
        let request = state.admit(Port::from(8081)).unwrap();
        assert!(!state.finish_capture());
        drop(request);
        *clock.lock_recover() = Duration::from_secs(1200);
        state.reserve_sleep().unwrap();
        state.capture_failed("SAVE failed".into());
        assert_eq!(state.phase(), Phase::Loaded);
        assert_eq!(state.target().unwrap().preset, "exact-preset");
        assert!(state.reserve_sleep().is_none());
    }
    #[test]
    fn explicit_stop_and_lease_cancel_waiters_without_auto_wake() {
        for phase in [Phase::Stopped, Phase::Leased, Phase::Shutdown] {
            let (state, _) = fixture();
            let mut request = state.admit(Port::from(8081)).unwrap();
            state.block(
                phase,
                BlockReason::Other("operator authority".into()),
                phase != Phase::Leased,
            );
            assert!(request.try_start().is_err());
            assert!(request.claim_wake().is_err());
            assert!(state.admit(Port::from(8081)).is_err());
        }
    }

    #[test]
    fn a_launch_ready_after_its_deadline_is_served_and_another_failure_stays_refused() {
        let (state, _) = fixture();
        state.loading(state.target().unwrap());
        state.startup_failed();
        assert_eq!(state.phase(), Phase::Unavailable);
        assert!(matches!(
            state.admit(Port::from(8081)),
            Err(AdmissionError::Blocked(BlockReason::StartupFailed))
        ));
        // The engine was never stopped and answers ready after all: it is the endpoint's again.
        state.mark_ready();
        assert_eq!(state.phase(), Phase::Loaded);
        assert!(state.admit(Port::from(8081)).is_ok());
        // A wake that failed for another reason waits for an explicit start.
        let (other, _) = fixture();
        other.wake_failed("owned backend exited; explicit start is required".into());
        other.mark_ready();
        assert_eq!(other.phase(), Phase::Unavailable);
    }

    #[test]
    fn stale_stream_error_cannot_poison_new_launch_idle_authority() {
        let (state, clock) = fixture();
        let request = state.admit(Port::from(8081)).unwrap();
        let target = state.target().unwrap();
        state.loading(target);
        state.mark_ready();
        request.uncertain("old socket terminated by switch");
        drop(request);
        *clock.lock_recover() = Duration::from_secs(600);
        assert!(state.reserve_sleep().is_some());
    }
    /// A clock that panics on demand: every mutator reads it, and a panic there must leave the
    /// fenced fields consistent.
    struct ArmedClock {
        armed: AtomicBool,
        seconds: AtomicU64,
    }
    impl ArmedClock {
        fn hibernation(clock: &Arc<Self>, policy_enabled: bool) -> Hibernation {
            let clock = Arc::clone(clock);
            let policy = HibernationPolicy {
                enabled: policy_enabled,
                ..HibernationPolicy::default()
            };
            Hibernation::with_clock(
                policy,
                Arc::new(move || {
                    assert!(!clock.armed.load(Ordering::SeqCst), "the clock failed");
                    Duration::from_secs(clock.seconds.load(Ordering::SeqCst))
                }),
            )
        }
        /// Runs `operation` with the clock armed; true when the clock's panic reached the caller.
        fn fails(&self, operation: Box<dyn FnOnce()>) -> bool {
            self.armed.store(true, Ordering::SeqCst);
            let outcome = catch_unwind(AssertUnwindSafe(operation));
            self.armed.store(false, Ordering::SeqCst);
            outcome.is_err()
        }
    }
    /// One mutator that reads the clock: `arrange` sets the state up with the clock disarmed and
    /// returns the call under test, `check` asserts what the interrupted call left behind.
    struct ClockCase {
        name: &'static str,
        policy_enabled: bool,
        arrange: fn(&Hibernation, &ArmedClock) -> Box<dyn FnOnce()>,
        check: fn(&Hibernation) -> Result<(), String>,
    }
    fn ensure(condition: bool, what: &str) -> Result<(), String> {
        condition.then_some(()).ok_or_else(|| what.to_owned())
    }
    #[test]
    fn a_panic_in_the_clock_leaves_the_fenced_fields_consistent() {
        let cases = [
            ClockCase {
                name: "loading",
                policy_enabled: true,
                arrange: |state, _| {
                    state.loaded(remembered_target());
                    let mut replacement = remembered_target();
                    replacement.preset = "replacement".into();
                    let state = state.clone();
                    Box::new(move || state.loading(replacement))
                },
                check: |state| {
                    ensure(state.is_epoch(0), "the epoch moved without the phase")?;
                    ensure(state.phase() == Phase::Loaded, "the phase moved")?;
                    ensure(
                        state.target().is_some_and(|t| t.preset == "exact-preset"),
                        "the target was replaced",
                    )
                },
            },
            ClockCase {
                name: "set_policy",
                policy_enabled: false,
                arrange: |state, _| {
                    state.loaded(remembered_target());
                    state.set_blocked_reason("keep".into());
                    let state = state.clone();
                    let enabled = HibernationPolicy {
                        enabled: true,
                        ..HibernationPolicy::default()
                    };
                    Box::new(move || state.set_policy(enabled).expect("a valid policy"))
                },
                check: |state| {
                    ensure(!state.policy().enabled, "the policy was replaced")?;
                    ensure(
                        state.snapshot()["blocked_reason"] == "keep",
                        "the blocked reason was cleared",
                    )
                },
            },
            ClockCase {
                name: "mark_ready",
                policy_enabled: true,
                arrange: |state, _| {
                    state.loading(remembered_target());
                    let state = state.clone();
                    Box::new(move || state.mark_ready())
                },
                check: |state| ensure(state.phase() == Phase::Loading, "the phase moved to Loaded"),
            },
            ClockCase {
                name: "capture_failed",
                policy_enabled: true,
                arrange: |state, clock| {
                    state.loaded(remembered_target());
                    clock.seconds.store(1000, Ordering::SeqCst);
                    state.reserve_sleep().expect("an idle model may sleep");
                    let state = state.clone();
                    Box::new(move || state.capture_failed("save failed".into()))
                },
                check: |state| {
                    ensure(state.phase() == Phase::Saving, "the phase left Saving")?;
                    ensure(
                        state.snapshot()["blocked_reason"].is_null(),
                        "the failure was recorded without its phase change",
                    )
                },
            },
            ClockCase {
                name: "RequestPermit::drop",
                policy_enabled: true,
                arrange: |state, _| {
                    state.loaded(remembered_target());
                    let permit = state.admit(Port::from(8081)).expect("an admitted request");
                    Box::new(move || drop(permit))
                },
                check: |state| {
                    ensure(
                        state.snapshot()["admitted_requests"] == 0,
                        "the permit stayed admitted, so sleep and manual unload stay busy",
                    )
                },
            },
        ];
        let mut failures = Vec::new();
        for case in cases {
            let clock = Arc::new(ArmedClock {
                armed: AtomicBool::new(false),
                seconds: AtomicU64::new(0),
            });
            let state = ArmedClock::hibernation(&clock, case.policy_enabled);
            let operation = (case.arrange)(&state, &clock);
            if !clock.fails(operation) {
                failures.push(format!(
                    "{}: the clock panic did not reach the caller",
                    case.name
                ));
            } else if let Err(why) = (case.check)(&state) {
                failures.push(format!("{}: {why}", case.name));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
    #[test]
    fn state_survives_a_poisoned_mutex() {
        let (state, _) = fixture();
        crate::testkit::poison(&state.shared);
        assert!(state.shared.is_poisoned());

        let request = state
            .admit(Port::from(8081))
            .expect("admission after the poison");
        assert_eq!(state.phase(), Phase::Loaded);
        assert_eq!(
            state.target().expect("remembered target").public_port,
            Port::from(8081)
        );
        assert_eq!(state.snapshot()["admitted_requests"], 1);
        drop(request);
        assert_eq!(state.snapshot()["admitted_requests"], 0);
    }
}
