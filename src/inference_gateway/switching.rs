//! The routed switch: one attempt per `(endpoint, model, mode)`, fence then drain, one host call.
//!
//! Start reading at [`switch_to`]: the request the routing table sent to a pair this port does
//! not answer for (R-6, BC-03) — another model, **or the model that runs in another mode**
//! (R-M3-34) — is switched here, on the gateway's own async path.
//!
//! What a reader must not break:
//!
//! * **The fence is taken and handed back here** (BC-19, R-M3-18): the fence is the hibernation
//!   `State` — a leaf the gateway takes without the Supervisor lock — and its reservation is a
//!   token whose `Drop` hands the endpoint back. The fence lands first, over any streams that
//!   run; the *drain* to quiet is this module's, a leaf read of the gate
//!   (`switch_fenced_for`) polled at `limits.poll_interval`, with no host call and no blocked
//!   thread (C-1). The fence is released only **when the host's switch attempt has finished** —
//!   success, refusal or error — and never while the blocking call is in flight (R-M3-21): the
//!   [`InFlight`] guard carries it into that task and settles the attempt there. A leader whose
//!   request future is dropped mid-call therefore **detaches**: the attempt runs to its end, its
//!   joiners are answered by its real outcome, and no second attempt opens at the same target.
//!   A host call that outlives **its deadline** (`limits.switch_deadline`,
//!   `[settings].gateway_switch_deadline_secs`, R-M3-50) detaches the same way, and the deadline
//!   is armed **beside the call**, never inside the request that started it (R-M3-57): its expiry
//!   answers the attempt's waiters with the switching word and writes the one event **even when the
//!   leader's client is gone**, and the call keeps the fence, the entry, the window's place and the
//!   settlement until the host returns.
//! * **The host is called at most once per round**, on a blocking thread, only when the
//!   endpoint is quiet under its fence (R-M3-15), and a round the host answered `Waiting` to is
//!   asked for again (R-M3-23) — never a second call for one round. Concurrent requests naming
//!   the same target *join* the one attempt through a watch channel and ask the host nothing.
//! * **A round that asks again is paced and bounded** (R-M3-23): after a host `Waiting`, and
//!   after a fence a lease, a stop or a launch took over, the attempt waits `limits.switch_retry`
//!   — clamped to what the switch's bound has left, so no round runs past the deadline (R-M3-23)
//!   — and gives up at `limits.switch_wait`. An endpoint fenced and reopened at the poll's
//!   pace is the flap this pause exists to stop.
//! * **An attempt is never kept without an owner** (R-M3-28): a leader that walks away **during**
//!   the host call leaves the attempt to the task that carries it, and that task settles it —
//!   commit, refusal, the switching word for a round the host answered `Waiting` to, and the
//!   registry entry removed. An attempt left `Running` in the registry with no leader to continue
//!   its rounds is a ghost every later request of that target joins until the daemon restarts.
//!   The handoff between the two guards is **one atomic state** (R-M3-31): `ATTACHED`, `DETACHED`
//!   and `KEPT`, moved only by compare-exchange, so exactly one side settles the attempt in every
//!   interleaving — including the one where the client walks away after the flight handed its
//!   round back and before the leader's task is polled again.
//! * **One attempt per `(public, model)`**: the registry leaf holds at most one in-flight
//!   attempt for a target, and a settled attempt removes **its own** entry, by the identity of the
//!   `Arc` and not by the key (NB-2): an entry a later request opened at the same key stands. A
//!   request for a target the endpoint is not fenced for is answered by the fence's word,
//!   `model_switching` (BC-16). The entry leaves with the attempt's **settlement**, not with the
//!   leader's answer: past the host call's deadline (R-M3-50) the entry stands while the call
//!   runs, so a later request for that target **joins the answered attempt** — the switching word
//!   at once — and asks the host nothing. A second launch at an endpoint a lifecycle step is
//!   stopping is the state R-6 ends.
//! * **No gateway leaf and no hibernation guard is held across an `.await`.** Every leaf here
//!   (`switches`, `switch_backoffs`, `switch_fences`, `switch_starts`) is taken for one
//!   statement. The reservation is a token, not a lock; the token is carried into the one
//!   blocking task, which is its owner there (R-M3-21).
//! * **The fence cancels nothing** (R-M3-24): it advances no epoch, so a ticket queued under it,
//!   a request prepared under it and a stream running under it keep the authority they had. A
//!   queued ticket waits for the switch's outcome — the launch that lands ends that wait with the
//!   authority word, a fence handed back with nothing moved runs the ticket — and the stream that
//!   outlives a handed-back fence keeps `complete_context` and the `uncertain` rule.
//! * **Anti-thrash** (BC-20, BC-21): a model that became ready less than `limits.switch_dwell`
//!   ago is not switched away while it runs requests (`switch_dwell`), and a target whose switch
//!   just failed is refused for `limits.switch_backoff` (`switch_backoff`). The two brakes read
//!   **different keys**: the dwell is away from the model *and* the mode the launch runs, so a mode
//!   change of the model that has just come ready is held by the same brake as a switch to another
//!   model (R-M3-34), and a request that asks **no** mode is held by it only while the endpoint runs
//!   *another model* — the mode that runs is the mode it is served by. The backoff window is keyed
//!   by **endpoint and model**, which means a failed switch of one mode refuses that model in its
//!   other modes, and by its plain key, for its window. A gate refusal (a
//!   lease, a stop) is a state, not a failure: it arms no backoff and is not logged as one (M-6).
//!   A row the host refused as not startable (a 409: the row, the mode, the preflight) arms a
//!   window that repeats that 409 instead of the 503 `switch_backoff` (WIN-193): asking again
//!   changes nothing, and a `Retry-After` would say it does.
//!   A pair this port already answers for is askable: the peek of the gate's own state reads the
//!   model **and** the mode, runs **before** the window, and a switch that ends `Served` clears it —
//!   a refusal of a pair the port is serving is the refusal of a switch nobody needs. A request
//!   naming the plain key asks for no mode, and the mode that runs is the pair it is served by. The
//!   dwell of a model a fence drained and handed back is read from the ready time the fence carried,
//!   not from a cleared one.
//! * **The window counts attempts that start** (R-M3-38, R-M3-46): the leader that opens a fresh
//!   attempt takes **one** place in the gateway's switch window, by the single operation
//!   `SwitchLimit::reserve`, which checks and records under one lock and runs **before the fence**.
//!   The place is the **attempt's**, never a round's: the host call is where the answer is read,
//!   and the place rides into that call, **keeping** its window entry when the endpoint moved (a
//!   switch that landed, a launch that failed after the stop) and giving it back when the answer
//!   started nothing (`Served`, a state of the gate, a preflight block, a row the host cannot
//!   start, a mode it applies not, a credential the keyring would not give). A `Waiting` round
//!   settles neither way and costs no second place: the place rides home with the answer, and the
//!   next round of the same attempt carries it, so the give-back belongs to **any** round and not
//!   only the first (N-m1). A leader that ends before its host call — the dwell, a gate state, a
//!   future dropped on the way — gives the place back with its guard, and a request refused at
//!   `reserve` fences and starts nothing.
//! * **The day's figures count one landing and one rule refusal** (T-09L): the switch that
//!   landed is written by the guard that carries the fence, on the host call's task, from the pair
//!   the endpoint ran **when the fence of that attempt was taken** (the same lock acquisition of
//!   the gate that fenced it, so no other switch sits between the pair and the move) and the name
//!   of the request that opened it; the dwell, the per-minute cap and the backoff each write one
//!   refusal **for the attempt that asked the rule**, so the joiners of a refused attempt add
//!   none, and the `Served` answer and the peek that skips a switch are in no count at all.
//! * **The client reads generic words** (BC-23, R-M3-16): a host refusal reaches the wire as the
//!   status, the code and the sentence of a `SwitchRefusal` — never the host's paths, programs
//!   or sentences; the cause goes to the event log, through `GatewayError::detail()`.
//!
//! A switch that cannot start inside `limits.switch_wait` answers 503 `model_switching` with
//! `Retry-After: 30`; the ticket is taken after the switch, so nothing the switch does can cancel
//! the wait of the request that triggered it. The one host call of an attempt is bounded by
//! `limits.switch_deadline` (R-M3-50), armed **beside the call** (R-M3-57): the same 503 and the
//! same 30 s for every waiter of the attempt, one `gateway_switch_failed` that names the deadline —
//! recorded past the throttle, at Error (M-1) — and the fence, the entry and the settlement left
//! with the call that ran past it.

use super::ConnectionContext;
use super::GatewayHost;
use super::error::GatewayError;
use super::notices::Notices;
use super::role_usage::{RoleUsage, Switched};
use super::switch_landing::{LandingWatch, switched};
use super::switch_limit::{Place, secs_rounded_up};
use crate::control_error::Cause;
use crate::hibernation::{
    AdmissionError, BlockReason, Hibernation, Phase, RememberedTarget, SwitchFence, SwitchFenced,
    SwitchReservation,
};
use crate::protocol::gateway::GatewayCode;
use crate::protocol::routing::{SwitchAnswer, SwitchRefusal, SwitchTarget};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Port;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// The key of one attempt: the endpoint, the model a request's name resolved to, **and the mode a
/// role asked for** (R-7). A request naming a model and a request naming a role that asks another
/// mode of that model are two asks of one endpoint: each leads an attempt of its own, and the
/// second is answered by the mode-aware host rule (`Supervisor::answers_for`), which starts the
/// launch of its pair or finds it serving. They never join one another's launch.
pub(super) type AttemptKey = (Port, String, Option<String>);

/// The pair an endpoint answers for, as the day's figure of a switch names it: the model's catalog
/// key and the mode of the launch that runs it. Each part is `None` while there is nothing to name:
/// no launch of its own (a cold start), and no mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pair {
    model: Option<String>,
    mode: Option<String>,
}

impl Pair {
    /// The pair of the launch a fence found running, in the words of its own command: only the
    /// key and the mode are copied, not the launch.
    fn of(target: Option<&RememberedTarget>) -> Self {
        target.map_or_else(Self::default, |remembered| Self {
            model: Some(remembered.command.model_key.clone()),
            mode: remembered.mode.clone(),
        })
    }
}

/// The registry of the attempts in flight: one entry per [`AttemptKey`], the leaf the gateway
/// shares with every `ConnectionContext`. The alias is the type's home; the fields that hold it
/// name it.
pub(super) type Attempts = Arc<Mutex<HashMap<AttemptKey, Arc<Attempt>>>>;

/// The attempts in flight for one endpoint and model, shared by every waiter of the one attempt.
#[derive(Debug)]
pub(super) struct Attempt {
    /// Where the attempt stands, watched by every waiter of it.
    state: watch::Sender<AttemptState>,
    /// R-M3-57: the deadline of the attempt's one host call is armed **beside the call**, and two
    /// sides can reach it — the leader's own bound, and that arming. This flag is the attempt's
    /// promise that its deadline is written to the log **once**, by whichever side got there first,
    /// and that a wedged lifecycle step reaches the log even when no leader is left to say so.
    deadline_recorded: AtomicBool,
}

/// Where the one attempt of a target stands: running, or done with the answer every waiter of it
/// gets.
#[derive(Clone, Debug)]
enum AttemptState {
    Running,
    Done(Result<(), Arc<SwitchRefusal>>),
}

impl Attempt {
    /// A fresh attempt: the watch sender, shared by every waiter of this target, and the deadline's
    /// event unclaimed.
    fn new() -> Arc<Self> {
        let (sender, _receiver) = watch::channel(AttemptState::Running);
        Arc::new(Self {
            state: sender,
            deadline_recorded: AtomicBool::new(false),
        })
    }

    /// Land the answer, once: the first finish wins, so a settled attempt never answers twice
    /// and a guard that drops after it changes nothing.
    fn finish(&self, outcome: Result<(), Arc<SwitchRefusal>>) {
        self.state.send_if_modified(|state| {
            if matches!(state, AttemptState::Running) {
                *state = AttemptState::Done(outcome);
                return true;
            }
            false
        });
    }

    /// Take the attempt's one deadline event: `true` for the side that reaches the deadline first
    /// (R-M3-57). The writing side is the leader's bound or the arming beside the call; the log
    /// reads one sentence either way.
    fn claim_the_deadline(&self) -> bool {
        !self.deadline_recorded.swap(true, Ordering::AcqRel)
    }
}

/// The routed switch: the gate's own answer first (a model this port already answers for switches
/// nothing, and keeps no window), then the backoff, then join, then lead (fence, drain, one host
/// call). A leader that walks away **before** the host call settles its attempt and hands its
/// fence back with its future ([`Leader::Drop`], M-7); one that walks away **during** the call
/// leaves the attempt to the task that holds it ([`InFlight`], R-M3-21).
pub(super) async fn switch_to(
    context: &ConnectionContext,
    target: &SwitchTarget,
    name: Option<&str>,
) -> Result<(), GatewayError> {
    let started = Instant::now();
    // The gateway's own peek, before the window, the join and the lead: the gate already runs, or
    // is bringing up, the **pair** the request named — the model key and the mode a role asked for
    // (R-M3-34). The decision rode a view of the state before it. No switch is needed, so no fence
    // is taken, the host is asked nothing, and **no window of a past failure is read**: a pair this
    // port answers for is askable, and the backoff of the switch that failed before it came up ends
    // here. The host's own `Served` answer clears the window for the race this peek cannot see.
    //
    // The mode is part of the identity of the port's launch, not a decoration of the request: the
    // same model in another mode — the mode a role asks for — is a switch through this same fence,
    // drain and backoff path, and the peek that skipped it served the launch in the wrong mode. A
    // request that names the plain key asks for no mode of its own: it is served by the mode the
    // model runs in, which is the pair this peek recognizes.
    if context.admission.target().is_some_and(|remembered| {
        remembered.command.model_key == target.model_key
            && (target.mode.is_none() || remembered.mode == target.mode)
    }) && matches!(
        context.admission.phase(),
        Phase::Loaded | Phase::Loading | Phase::Waking
    ) {
        clear_backoff(context, target);
        return Ok(());
    }
    // WIN-193: a row the host refused as not startable (a 409) answers that same refusal for the
    // window, not a 503 that asks the client to come back: asking again changes nothing. A switch
    // that failed after it started is the 503 `switch_backoff` with the seconds left.
    if let Some((secs, rejected)) = backoff(context, target) {
        if let Some(rejected) = rejected {
            return Err(GatewayError::SwitchRefused(rejected));
        }
        context.role_usage.note_refused();
        return Err(GatewayError::SwitchBackoff {
            model: target.model_key.clone(),
            secs,
        });
    }
    match open(context, target, name) {
        // A joiner asks the limiter nothing: it starts no switch, the attempt it joins has
        // already spent (or not yet spent) the window's place (R-M3-38, BC-24).
        Opened::Joined(receiver) => join(context, target, receiver).await,
        Opened::Leading(mut leader) => {
            // R-M3-46: the global rate limit is **one** operation, `reserve`, that checks and
            // records the fresh attempt's place under a single lock, before the fence is taken —
            // a request refused here starts nothing and fences nothing, and two leaders at two
            // endpoints cannot both pass the same count. The place rides the attempt: a `Waiting`
            // round costs no second one, the host call keeps it when it moved the endpoint, and
            // every path that ends the attempt having started nothing gives it back.
            let outcome = match context.switch_limit.reserve(Instant::now()) {
                Err(hint) => {
                    context.role_usage.note_refused();
                    Err(GatewayError::SwitchRateLimited {
                        max: context.limits.switch_max_per_minute,
                        secs: hint.secs(),
                    })
                }
                Ok(place) => {
                    leader.place = Some(place);
                    lead(context, target, &mut leader, started).await
                }
            };
            leader.settle(&outcome);
            outcome
        }
    }
}

/// The refusal from the head of an inference request, before its body is received: what
/// admission is certain to turn away is not worth receiving first. The one exception is the
/// fence of a routed switch in flight: the endpoint is closed under it, and a request naming
/// the switch's model must reach the attempt to join it (R-M3-15) — that refusal is answered
/// later, by the admission and the attempt, in the same carried word (BC-16).
pub(super) fn refuse_at_the_head(
    context: &ConnectionContext,
    admission: &Hibernation,
) -> Option<AdmissionError> {
    let refusal = admission.would_refuse(context.public)?;
    let fenced = matches!(
        refusal,
        AdmissionError::Blocked(BlockReason::Switching { .. })
    );
    let attempt = context
        .switches
        .lock_recover()
        .keys()
        .any(|key| key.0 == context.public);
    (!fenced || !attempt).then_some(refusal)
}

/// One attempt per [`AttemptKey`]: an entry in flight is joined; none is leading one.
enum Opened {
    Joined(watch::Receiver<AttemptState>),
    Leading(Leader),
}

/// The leaf lock is taken for the lookup and the insert, and released by the statement.
fn open(context: &ConnectionContext, target: &SwitchTarget, name: Option<&str>) -> Opened {
    let key = (target.public, target.model_key.clone(), target.mode.clone());
    let mut switches = context.switches.lock_recover();
    if let Some(attempt) = switches.get(&key) {
        return Opened::Joined(attempt.state.subscribe());
    }
    let attempt = Attempt::new();
    switches.insert(key.clone(), Arc::clone(&attempt));
    drop(switches);
    Opened::Leading(Leader {
        key,
        switches: Arc::clone(&context.switches),
        attempt,
        fence: None,
        // R-M3-31: no round is stood at the host call until `host_call` starts one.
        round: None,
        // R-M3-46: the window's place is taken by the leader that opens the attempt, right here.
        place: None,
        // The record the day's figures take if this attempt lands: who asked now, and where it
        // started once the fence is taken (`take_fence`).
        from: Pair::default(),
        role: name.map(str::to_owned),
        settled: false,
    })
}

/// The attempt in flight, as its leader holds it: the registry entry, the fence token, and the
/// answer. A client that walks away **before** the host call is dropped with this guard: the
/// joiners get the switching refusal, the fence goes back with it, and the entry is removed. A
/// client that walks away **during** the host call leaves the attempt to it (R-M3-21): the
/// [`InFlight`] guard that travelled into the blocking task owns the fence, the answer and the
/// entry, and none of them moves before the host's lifecycle step has finished. Which of the two
/// guards settles the attempt is the [`Handoff`]'s single atomic decision (R-M3-31).
#[derive(Debug)]
struct Leader {
    key: AttemptKey,
    switches: Attempts,
    attempt: Arc<Attempt>,
    /// The [`Handoff`] of the round stood at the host call, `None` while this leader owns the
    /// attempt. Its `Drop` moves the handoff by compare-exchange and nothing else (R-M3-31): a
    /// round the host answered `Waiting` to is continued by **this** loop, so with the loop over
    /// the attempt is settled, not kept (R-M3-28) — and the settlement is decided with the flight
    /// that carries it, not after reading what that flight did.
    round: Option<Arc<Handoff>>,
    fence: Option<Box<SwitchReservation>>,
    /// The window's place this attempt opened with (R-M3-46): `Some` while the leader owns it,
    /// `None` once the host call has taken it into the task that reads the host's answer. A
    /// leader that ends before that — a dwell answer, a gate state, a walked-away future — drops
    /// it, and the place goes back to the window.
    place: Option<Place>,
    /// The pair the endpoint ran when the fence of this attempt was taken, read from the fence
    /// itself and set again by every round that takes one (`take_fence`), and the name of the
    /// request that opened the attempt: the day's figure of the switch it lands (`role_usage`).
    from: Pair,
    role: Option<String>,
    settled: bool,
}

/// Who settles the attempt of one round stood at the host call: the leader's loop, or the guard
/// that carried the attempt into the blocking task. The three states are **one** atomic
/// (`R-M3-31`), moved only by `compare_exchange`, so the pair of guards that meet at the end of a
/// round decide it once: exactly one settles.
///
/// A plain read by the flight and a plain write by the leader are two decisions, and the
/// interleaving that lands in the gap between them settles nothing: the flight keeps the round for
/// a leader it believes is there, the leader leaves the attempt to a flight that has already gone,
/// and the entry stands `Running` in the registry with no owner — the ghost every later request of
/// that target joins for the whole of `switch_wait`.
#[derive(Debug)]
struct Handoff(AtomicU8);

impl Handoff {
    /// The leader's loop stands: it runs the round's next step, and it settles the attempt.
    const ATTACHED: u8 = 0;
    /// The leader walked away while the host call ran: the flight settles the attempt.
    const DETACHED: u8 = 1;
    /// The flight handed a round that asks the host again back to the leader: the leader settles it.
    const KEPT: u8 = 2;

    /// A round the leader is attached to, as `host_call` starts it.
    fn attached() -> Self {
        Self(AtomicU8::new(Self::ATTACHED))
    }

    /// The flight's side (R-M3-31): the host answered `Waiting`, so the next step is the leader's
    /// loop's. `true` says the leader stands to run it, and this guard settles nothing; `false`
    /// says the leader is gone, and this guard settles the attempt.
    fn hand_round_back(&self) -> bool {
        self.0
            .compare_exchange(
                Self::ATTACHED,
                Self::KEPT,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// The leader's side (R-M3-31): its future is gone while the host call stands. `true` says the
    /// flight owns the settlement, and this guard hands it the attempt; `false` says the round is
    /// already back with the leader (`KEPT`), whose loop will never run it — this guard settles.
    fn leader_walked_away(&self) -> bool {
        self.0
            .compare_exchange(
                Self::ATTACHED,
                Self::DETACHED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }
}

impl Leader {
    /// Land the answer and unregister: the leader's path ends, and its fence goes back — a
    /// committed fence opens nothing, an uncommitted one reopens the endpoint.
    fn settle(&mut self, outcome: &Result<(), GatewayError>) {
        self.settled = true;
        if self.flight_owns_the_settlement() {
            // R-M3-50, and R-M3-21's rule read the same way (R-M3-31): the round of this attempt
            // stands at a host call that has not come back to this leader. The [`InFlight`]
            // guard carries the fence, the answer, the window's place and the registry entry,
            // and its `Drop` is the settlement. A leader that settled here would land an answer
            // the call's own outcome cannot replace, hand back nothing (its fence left with the
            // call) and — the part that matters — **remove the entry the call is answering
            // under**, which opens a second host call at an endpoint a lifecycle step is
            // stopping (R-6).
            return;
        }
        self.attempt.finish(match outcome {
            Ok(()) => Ok(()),
            Err(error) => Err(shared_refusal(error)),
        });
        // The fence goes back before the entry leaves: a head check between the two steps
        // reads either a fence with its attempt (and joins it) or an open endpoint (and
        // routes), never a fence standing over no attempt — which answers `model_switching`
        // with nothing left to join (BC-16).
        self.fence.take();
        unregister(&self.switches, &self.key, &self.attempt);
    }

    /// The fence this attempt holds, taken into the host call's keeping (R-M3-21).
    fn fence_for_host_call(&mut self) -> Option<Box<SwitchReservation>> {
        self.fence.take()
    }

    /// Whether the [`InFlight`] guard of a stood round owns this attempt's settlement: the leader
    /// that ends here lands nothing and unregisters nothing (R-M3-21, R-M3-31). Today only a call
    /// that ran past its deadline reaches the leader's paths with a round standing; a caller that
    /// did not ask first would remove the entry the call is answering under (R-6), so the question
    /// has one name and a doc, not a bare `if` on a field.
    fn flight_owns_the_settlement(&self) -> bool {
        self.round.is_some()
    }

    /// The window's place this attempt opened with, taken into the host call's keeping
    /// (R-M3-46): the host call is the only step that can tell whether the attempt started a
    /// switch, and the answer is read on the task. A round the host answered `Waiting` to hands
    /// the place back to this leader (N-m1), so every round of the one attempt carries the same
    /// place and no round takes a new one.
    fn place_for_host_call(&mut self) -> Option<Place> {
        self.place.take()
    }

    /// Says the blocking task holds the attempt, so this guard hands back nothing for as long as
    /// the round stands: the handoff travels with it (R-M3-31).
    fn detach(&mut self, round: Arc<Handoff>) {
        self.round = Some(round);
    }

    /// Says the host call returned: this leader owns the attempt again (the entry and the answer
    /// landed with the task's guard), and a drop from here on settles it as an abandoned attempt.
    fn reattach(&mut self) {
        self.round = None;
    }
}

impl Drop for Leader {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        if let Some(round) = self.round.take() {
            // Detach (R-M3-21): the host call is a lifecycle step in flight, and its own guard
            // carries the fence, the answer every waiter reads, and the registry entry to its
            // end. A client that walked away opens no endpoint under a step that is stopping the
            // model it is serving, and starts no second attempt at the same target: the switch
            // lands, and the joiners are served by it.
            //
            // R-M3-28: an attempt kept for a leader that is gone is a ghost every later request
            // of the target joins for the whole of `switch_wait`, because the rounds are this
            // loop's. R-M3-31: say so **in the handoff**, and let the flight settle.
            if round.leader_walked_away() {
                return;
            }
            // The flight handed its `Waiting` round back and is gone: its `Drop` settled nothing,
            // because the leader stood then. With this future ending, nobody runs the round, so
            // this guard settles it — the same abandoned attempt as below (R-M3-31).
        }
        self.attempt
            .finish(Err(model_switching_refusal(&self.key.1)));
        self.fence.take();
        unregister(&self.switches, &self.key, &self.attempt);
    }
}

/// The lead loop: fence, drain, host; a lost fence is asked for again inside the bound.
async fn lead(
    context: &ConnectionContext,
    target: &SwitchTarget,
    leader: &mut Leader,
    started: Instant,
) -> Result<(), GatewayError> {
    loop {
        take_fence(context, target, leader, started).await?;
        match drain_and_host(context, target, leader, started).await {
            Ok(Round::Done) => return Ok(()),
            Ok(Round::Again) => {
                // R-M3-23: **every** round that asks again — the host's `Waiting`, a fence a
                // lease or a launch took over — is bounded by `switch_wait` and paced by
                // `switch_retry`, the longer pause of the two. A round ends with its fence handed
                // back, so an endpoint that flaps closed and open at the poll's 20 ms is the bug
                // this pause exists to stop: it costs the gate one epoch-free fence per round, one
                // blocking task, and the host its cheap checks at full speed.
                if past_bound(context, started) {
                    return Err(model_switching(target));
                }
                tokio::time::sleep(pace_before_next_round(context, started)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

/// The pause between two rounds of one attempt: `switch_retry`, **clamped to what the switch's own
/// bound has left** (R-M3-23). A pause that runs past the deadline is a round the client
/// was told would not happen: the attempt gives the switching word at `switch_wait`, and the round
/// it slept into spends its `lock_budget` of zero reading the keyring and measuring the machine
/// before the lifecycle lock gives up.
fn pace_before_next_round(context: &ConnectionContext, started: Instant) -> Duration {
    let left = context.limits.switch_wait.saturating_sub(started.elapsed());
    context.limits.switch_retry.min(left)
}

/// What one drain-and-host round left: the switch is done, or the round is asked for again.
enum Round {
    Done,
    Again,
}

/// Take the fence, asking again at `poll_interval` while a lifecycle step is mid-flight. The
/// dwell, the unknown activity and a state a switch never starts from answer at once (M-2).
async fn take_fence(
    context: &ConnectionContext,
    target: &SwitchTarget,
    leader: &mut Leader,
    started: Instant,
) -> Result<(), GatewayError> {
    loop {
        let fence = context.admission.reserve_switch(
            target.public,
            &target.model_key,
            target.mode.as_deref(),
            context.limits.switch_dwell,
        );
        match fence {
            SwitchFence::Fenced(reservation) => {
                record_admitted(context, &context.switch_fences);
                // The pair the switch under this fence moves away from: the one the gate held at the
                // instant it fenced, and not an earlier read that another switch may have outdated.
                leader.from = Pair::of(reservation.target());
                leader.fence = Some(reservation);
                return Ok(());
            }
            SwitchFence::Dwell { remaining } => {
                // The minimum run time of the model that runs turned this switch away: one refusal of
                // the day's figures, for the attempt that asked the gate (the joiners of it are
                // answered by the same refusal and ask the gate nothing).
                context.role_usage.note_refused();
                return Err(GatewayError::SwitchDwell {
                    model: target.model_key.clone(),
                    secs: secs_rounded_up(remaining),
                });
            }
            SwitchFence::ActivityUnknown => return Err(activity_refusal(context)),
            SwitchFence::Blocked(phase) => return Err(gate_words(context, phase)),
            SwitchFence::Waiting => {
                if past_bound(context, started) {
                    return Err(model_switching(target));
                }
                tokio::time::sleep(context.limits.poll_interval).await;
            }
        }
    }
}

/// Drain to quiet, then the one host call. `Draining` past the bound hands the fence back (the
/// leader's settle drops it) and answers the switching word; `Lost` hands it back and asks for
/// the fence again — the rare race that a lease, a stop or a launch landed in between.
async fn drain_and_host(
    context: &ConnectionContext,
    target: &SwitchTarget,
    leader: &mut Leader,
    started: Instant,
) -> Result<Round, GatewayError> {
    loop {
        match context
            .admission
            .switch_fenced_for(target.public, &target.model_key)
        {
            SwitchFenced::Ready => {
                // The bound is checked **before** the call: a round that starts at the deadline
                // carries a `lock_budget` of zero, and the real host reads the keyring and
                // measures the machine before that budget gives up (R-M3-23).
                if past_bound(context, started) {
                    return Err(model_switching(target));
                }
                return host_call(context, target, leader, started).await;
            }
            SwitchFenced::Draining => {
                if past_bound(context, started) {
                    return Err(model_switching(target));
                }
                tokio::time::sleep(context.limits.poll_interval).await;
            }
            SwitchFenced::Lost(phase) => {
                leader.fence.take(); // hand the fence back: its Drop reopens what is still its own
                // A state a switch never starts from is answered at once, in the gate's own
                // words; any other move is the rare race to ask the fence for again.
                if matches!(
                    phase,
                    Phase::Stopped | Phase::Leased | Phase::Unavailable | Phase::Shutdown
                ) {
                    return Err(gate_words(context, phase));
                }
                return Ok(Round::Again);
            }
        }
    }
}

/// The one host call of the attempt, on a blocking thread: the endpoint is quiet under its
/// fence, and the host reads the credentials, runs the preflight and starts the launch — once
/// (R-M3-15). The lifecycle-lock budget is what is left of the drain bound (M-7), so a long
/// control operation cannot make the switch's bound unbounded.
///
/// The fence goes into that task **with** the attempt (R-M3-21): the [`InFlight`] guard that
/// carries it commits a switch that landed and hands every other back when the host has returned,
/// and it is the guard that lands the answer, arms the window and unregisters the entry. The
/// leader marks itself detached for the duration: a client that walks away mid-call leaves the
/// attempt to its end and opens no endpoint under a lifecycle step that is stopping the model the
/// port serves.
///
/// The call is **bounded** by `limits.switch_deadline` (R-M3-50), armed beside it and not inside
/// the request that started it (R-M3-57): a call that runs past the deadline cancels nothing — the
/// task keeps running, keeps the fence, the entry, the window's place and the settlement, and
/// answers itself when the host returns. [`SwitchDeadline`] is that arming and [`SwitchDeadline::expire`]
/// what its expiry leaves; [`deadline_exceeded`] is the leader's reading of the same instant, and a
/// call that answers inside the bound is [`host_answer`], exactly as it always was.
async fn host_call(
    context: &ConnectionContext,
    target: &SwitchTarget,
    leader: &mut Leader,
    started: Instant,
) -> Result<Round, GatewayError> {
    record_admitted(context, &context.switch_starts);
    let owner = context.host.upgrade().ok_or(GatewayError::HostStopped)?;
    let Some(fence) = leader.fence_for_host_call() else {
        return Err(GatewayError::Internal(Cause::message(
            "the switch reached its host call holding no fence",
        )));
    };
    // R-M3-46: the window's place for this attempt — taken once, when the leader opened it. The
    // host call is the only step that can tell whether the attempt started a switch, so the
    // place travels into the task with the fence and is kept or given back there: a leader whose
    // future is dropped mid-call loses neither half of the deal.
    let place = leader.place_for_host_call();
    let mut asked = target.clone();
    asked.lock_budget = context.limits.switch_wait.saturating_sub(started.elapsed());
    let round = Arc::new(Handoff::attached());
    // R-M3-57: the deadline is **armed beside the call**, not awaited inside the request that
    // started it. A leader whose client walked away leaves the call running, and a timer that died
    // with its future is a wedged lifecycle step no operator ever hears of: this one lands the
    // attempt's answer for every waiter of it and writes the event whoever is left to read it. The
    // flight's `Drop` is the call's return: it closes this channel, and the arming, waiting on it,
    // stands down.
    let (cancel_watchdog, watched) = tokio::sync::oneshot::channel();
    tokio::spawn(
        SwitchDeadline {
            deadline: context.limits.switch_deadline,
            attempt: Arc::clone(&leader.attempt),
            notices: Arc::clone(&context.notices),
            target: asked.clone(),
            cancel: watched,
        }
        .run(),
    ); // the handle is dropped: the task stands down early when the call has returned, and runs to the deadline only when it has not
    let flight = InFlight {
        key: leader.key.clone(),
        from: leader.from.clone(),
        role: leader.role.clone(),
        switches: Arc::clone(&leader.switches),
        attempt: Arc::clone(&leader.attempt),
        handoff: Arc::clone(&round),
        fence: Some(fence),
        place,
        notices: Arc::clone(&context.notices),
        usage: Arc::clone(&context.role_usage),
        backoffs: Arc::clone(&context.switch_backoffs),
        landing: Some(LandingWatch::new(context, &asked)),
        target: asked,
        cancel_watchdog: Some(cancel_watchdog),
        keeps: false,
        outcome: None,
    };
    leader.detach(round);
    let call = tokio::time::timeout(
        context.limits.switch_deadline,
        tokio::task::spawn_blocking(move || flight.run(&owner)),
    )
    .await;
    match call {
        Ok(answer) => host_answer(leader, answer),
        Err(_elapsed) => Err(deadline_exceeded(context, target, leader)),
    }
}

/// The deadline of the one host call, standing **beside the call** (R-M3-57 with R-M3-50): it is
/// armed when the call starts, so the state it answers — a lifecycle step that has not come back —
/// is the same whether or not the request that started it is still connected. It waits on the
/// channel the [`InFlight`] guard's `Drop` sends to, or drops: a call that ends before the deadline
/// cancels the arming early, and the deadline on a call that has not come back is its answer.
///
/// The event has **one writer**: the attempt's own claim (R-M3-57) says so. The leader whose bound
/// fires first writes it, and this arming writes it when the leader is gone. `Attempt::finish` is
/// first-wins, so the switching word reaches the waiters from whichever side lands it, and the
/// fence, the entry, the window's place and the settlement stay with the call (R-M3-21).
struct SwitchDeadline {
    deadline: Duration,
    attempt: Arc<Attempt>,
    notices: Arc<Notices>,
    target: SwitchTarget,
    /// The flight's side: a send, or a dropped sender, says the host call has returned.
    cancel: tokio::sync::oneshot::Receiver<()>,
}

impl SwitchDeadline {
    async fn run(mut self) {
        // The channel the guard's `Drop` closes is a future: a send, or a dropped sender, is the
        // call's return, and the arming stands down early (R-M3-57). `Elapsed` is the deadline on
        // a call that has not come back, and the deadline's answer is what it leaves behind.
        if tokio::time::timeout(self.deadline, &mut self.cancel)
            .await
            .is_err()
        {
            self.expire();
        }
    }

    /// The deadline landed on the call: the event, claimed once by the attempt (M-1: recorded past
    /// the throttle, at **error**, because one wedged lifecycle step per endpoint per deadline is a
    /// fault of the deployment and no client can flood it), and the switching word as the attempt's
    /// answer for every waiter of it — the leader's request, and every joiner of this instant and of
    /// every one after, until the host returns. The claim is the event's one writer, and not an
    /// order: the answer and the record are two steps, so on the rare interleaving where the side
    /// that claimed is preempted between them, the other side's 503 can leave before the event is
    /// written — one of the two orders, and the log says why either way.
    fn expire(&self) {
        if self.attempt.claim_the_deadline() {
            self.notices.record(
                EventKind::GatewaySwitchFailed,
                EventSeverity::Error,
                deadline_words(&self.target, self.deadline),
            );
        }
        self.attempt
            .finish(Err(model_switching_refusal(&self.target.model_key)));
    }
}

/// The deadline's sentence in the log: the seconds, the port and the model's catalog key. Nothing of
/// a client and no host detail is in it (BC-23).
fn deadline_words(target: &SwitchTarget, deadline: Duration) -> String {
    format!(
        "public inference port {} is past its {} s switch deadline, still switching to {}: its host call keeps the fence until the host returns",
        target.public,
        deadline.as_secs(),
        target.model_key
    )
}

/// The host call came back **inside its deadline**: the leader owns the attempt again — the
/// [`InFlight`] guard settled it on the task, or handed a `Waiting` round back to this loop —
/// and reads the answer as it always did.
fn host_answer(
    leader: &mut Leader,
    answer: Result<FlightAnswer, tokio::task::JoinError>,
) -> Result<Round, GatewayError> {
    leader.reattach();
    let answer = answer.map_err(|task| GatewayError::Internal(Cause::new(task)))?;
    // R-M3-46 with N-m1: the round that asks the host again travels home **with the place**. The
    // attempt owns that one place over every round, so a refusal of a later round — the lease,
    // the stop, the preflight's 409, a row the host cannot start, the mode it applies not,
    // `Served`, a credential the keyring would not give — gives it back, and the leader that ends
    // here without a host call gives it back by its guard's `Drop`.
    if let Some(place) = answer.place {
        leader.place = Some(place);
    }
    match answer.answer {
        // The switch landed, its fence was committed inside the task, and the endpoint is the
        // launch's; `Served` is the same answer from a port that already serves the target, its
        // fence handed back by the task.
        Ok(SwitchAnswer::Switched) | Ok(SwitchAnswer::Served) => Ok(Round::Done),
        // The host found the endpoint not its quiet fenced self: the task handed the fence back,
        // and the round is asked for again — paced and bounded by `lead` (R-M3-23).
        Ok(SwitchAnswer::Waiting) => Ok(Round::Again),
        Err(error) => {
            // The task armed the window, wrote the event, landed the shared refusal and handed
            // the fence back. The leader reads that same refusal (BC-23, R-M3-16).
            Err(GatewayError::SwitchRefused(shared_refusal(&error)))
        }
    }
}

/// R-M3-50 with R-M3-57: the leader's side of a host call that ran past its deadline. **The leader
/// takes nothing back**: the call is a lifecycle step in flight, and the fence it carries is the
/// endpoint's, the window's place its attempt's, and the registry entry the one every later request
/// for that target joins (R-6, R-M3-21) — the endpoint stays closed under it, a later request for
/// that target joins the answered attempt, and no second host call opens at the target. The
/// deadline's event has **one writer**: the attempt's claim (R-M3-57) says which side reached it
/// first, this leader or the [`SwitchDeadline`] beside the call. `Attempt::finish` is first-wins, so
/// the switching word — the 503 with its 30 s — reaches the leader and every joiner of this instant
/// and of every one after, until the host returns, from whichever side landed it, and the call's own
/// settlement is unchanged (R-M3-21, R-M3-31). A call that had already handed its round back
/// (`KEPT`) is settled here, as for a leader that walked away with no round standing.
fn deadline_exceeded(
    context: &ConnectionContext,
    target: &SwitchTarget,
    leader: &mut Leader,
) -> GatewayError {
    if leader.attempt.claim_the_deadline() {
        context.notices.record(
            EventKind::GatewaySwitchFailed,
            EventSeverity::Error,
            deadline_words(target, context.limits.switch_deadline),
        );
    }
    // The answer lands **before** the handoff moves on: a flight that returns in the gap settles an
    // attempt its leader has already answered, and first-wins keeps the word the waiters read.
    leader
        .attempt
        .finish(Err(model_switching_refusal(&target.model_key)));
    let stood = leader.round.clone();
    if stood.is_some_and(|round| round.leader_walked_away()) {
        // The flight owns the attempt's end: the entry, the fence and the window's place.
        return model_switching(target);
    }
    leader.reattach();
    leader.settle(&Err(model_switching(target)));
    model_switching(target)
}

/// The attempt's keeping across the one host call (R-M3-21): the fence, the answer every waiter
/// of the attempt reads, the target's window, the event of the outcome and the registry entry —
/// carried into the blocking task, and settled there once the host's lifecycle step has finished.
/// Its `Drop` is the settlement, so the same rules hold when the host panics: the fence is
/// handed back (or committed, for a switch that landed) **after** the host returned, never while
/// the call is in flight, and the joiners are answered by the attempt's real outcome.
struct InFlight {
    key: AttemptKey,
    /// The pair the endpoint ran when this round's fence was taken, and the name that asked for
    /// the switch: written into the day's figures when this call lands (T-09L).
    from: Pair,
    role: Option<String>,
    switches: Attempts,
    attempt: Arc<Attempt>,
    /// The handoff of this round (R-M3-31): the leader's `Drop` and this guard's `Drop` move it by
    /// compare-exchange, so exactly one of the two settles the attempt.
    handoff: Arc<Handoff>,
    fence: Option<Box<SwitchReservation>>,
    /// The window's place of this attempt (`switch_limit`, R-M3-46), `None` once an answer has
    /// settled it — kept for the window, or given back. A `Waiting` answer settles neither way:
    /// the place rides home with the [`FlightAnswer`] and the leader carries it into the next
    /// round (N-m1).
    place: Option<Place>,
    notices: Arc<Notices>,
    /// The port's day figures, shared with every connection (`role_usage`): the leaf this guard
    /// writes on the host call's task, taken for one statement.
    usage: Arc<RoleUsage>,
    backoffs: Arc<Backoffs>,
    target: SwitchTarget,
    /// R-M3-57: the arming of this round's deadline. This guard's `Drop` is the moment the host
    /// call has returned, so it is where the watchdog standing beside the call is told so: a call
    /// that answered itself never has a deadline of its own land on it.
    cancel_watchdog: Option<tokio::sync::oneshot::Sender<()>>,
    /// The watch of the launch a `Switched` answer started (`switch_landing`, WIN-197): it writes
    /// `gateway_switched` once that launch is ready, or the failure and the target's window when
    /// it ends first. `None` in a guard a test builds by hand.
    landing: Option<LandingWatch>,
    /// The round continues (the host's `Waiting`): the attempt and its registry entry stay the
    /// flow's, and this guard lands no answer and unregisters nothing — **only while the leader
    /// that runs the rounds takes the round back** (R-M3-28, R-M3-31).
    keeps: bool,
    /// The answer to land, set for a terminal outcome. `None` at the settlement is an attempt
    /// that ended without one — a panic in the host, or a fence the flow never asked it over —
    /// and is answered by the switching word, the same word a leader that walked away leaves.
    outcome: Option<Result<(), Arc<SwitchRefusal>>>,
}

/// What the host call of one round leaves the attempt: the host's answer, and the window's place
/// the attempt **still owns**. R-M3-46 gives one place to an attempt, and N-m1 keeps that promise
/// over the rounds: a `Waiting` answer moved no endpoint and started no switch, so it is neither
/// the window's to keep nor the moment's to give back — the place rides home with this answer,
/// the leader carries it into the next round, and the answer of **that** round settles it.
/// `place` is `Some` only for a round that asks the host again; every settling answer has taken
/// the place out of the guard, kept or released, and leaves `None`.
#[derive(Debug)]
struct FlightAnswer {
    place: Option<Place>,
    answer: Result<SwitchAnswer, GatewayError>,
}

impl InFlight {
    /// The host's one call, and the outcome of the attempt read out of its answer. Every side
    /// effect of the answer runs here, on the task, so that a leader whose future is dropped
    /// mid-call loses none of it: the fence, the window's place, the event, the answer to the
    /// joiners.
    ///
    /// The place (R-M3-46) is kept for the window by the two answers that **moved the endpoint**
    /// — a switch that landed, and a launch that failed after the stop — and given back by the
    /// answers that started nothing: `Served` (the port already answers for the target, so this
    /// attempt switched nothing) and a refusal the host gave before it stopped anything (a state
    /// of the gate, a preflight block, a row it cannot start, a mode it applies not, a credential
    /// the keyring would not give). A `Waiting` answer settles **neither** way: the attempt is
    /// still running, and it has started nothing *yet*, so the place leaves this task with the
    /// answer and the leader carries it into the next round — where the same rule is read again
    /// (N-m1: the give-back belongs to the attempt, not to its first round).
    fn run(mut self, owner: &Arc<dyn GatewayHost>) -> FlightAnswer {
        let answer = owner.switch_to(&self.target);
        match &answer {
            Ok(SwitchAnswer::Switched) => {
                if let Some(fence) = self.fence.as_mut() {
                    fence.commit();
                }
                clear_window(&self.backoffs, &self.target);
                self.keep_place();
                self.outcome = Some(Ok(()));
                // A switch that landed is a fact of the day it landed in: how many, the last
                // one, and the name that caused it (`role_usage`). The `Served` answer below
                // switched nothing and is in no count; a `Waiting` round is asked again.
                self.usage.note_switch(&Switched {
                    from: self.from.model.clone(),
                    from_mode: self.from.mode.clone(),
                    to: self.target.model_key.clone(),
                    to_mode: self.target.mode.clone(),
                    role: self.role.clone(),
                });
                // The host answered once the engine was spawned: `gateway_switched` is written
                // when the launch is ready, and a launch that ends first is the switch failing
                // (WIN-197). Without a watch (a guard built by a test) it is written now.
                match self.landing.take() {
                    Some(watch) => watch.start(),
                    None => switched(&self.notices, &self.target),
                }
            }
            Ok(SwitchAnswer::Served) => {
                // The port answers for the target already, so the target is askable: a window
                // armed by an earlier failure of the same target ends here, as it ends for a
                // switch that landed. No event: no switch of this attempt happened.
                clear_window(&self.backoffs, &self.target);
                // R-M3-46: and no switch of this attempt started, so its place goes back.
                self.release_place();
                self.outcome = Some(Ok(()));
            }
            Ok(SwitchAnswer::Waiting) => {
                // N-m1: not kept, not given back — handed to the leader, which runs the next
                // round. The window's entry stands while the attempt holds it.
                self.keeps = true;
            }
            Err(error) => {
                // A state of the gate — a lease, a stop, a shutdown — is not a switch that
                // failed: it arms no window, reaches no failure event, and its own words are the
                // refusal every waiter reads (R-M3-15, M-6).
                self.note_failure(error);
                // R-M3-46: the host refused, and said so **before it stopped anything** — the
                // attempt started no switch, and the window takes it back.
                if stopped_nothing(error) {
                    self.release_place();
                } else {
                    self.keep_place();
                }
                self.outcome = Some(Err(shared_refusal(error)));
            }
        }
        FlightAnswer {
            place: self.place.take(),
            answer,
        }
    }

    /// A switch failure is logged, and refuses its target for the backoff window unless it is the
    /// preflight's refusal (`arms_window`): a rejected row's window repeats its 409 (WIN-193), one
    /// of a start that failed answers 503 `switch_backoff`. A state of the gate is neither
    /// (`is_switch_failure`).
    fn note_failure(&self, error: &GatewayError) {
        if !is_switch_failure(error) {
            return;
        }
        if arms_window(error) {
            arm(
                &self.backoffs,
                &self.target,
                is_rejection(error).then(|| shared_refusal(error)),
            );
        }
        failed(&self.notices, &self.target, error);
    }

    /// The window keeps this attempt's place: the guard is taken out and told to stay, so this
    /// task's end gives it back to nobody.
    fn keep_place(&mut self) {
        if let Some(place) = self.place.take() {
            place.keep();
        }
    }

    /// The attempt started no switch: the place goes back to the window, so the next attempt
    /// takes it (`switch_limit::Place::release`).
    fn release_place(&mut self) {
        if let Some(place) = self.place.take() {
            place.release();
        }
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        // R-M3-57: the call is over, so the deadline armed beside it is off. The send is the only
        // thing this does: a watchdog that already fired has nothing left to stop, and its answer
        // stands for the waiters of the attempt.
        if let Some(cancel) = self.cancel_watchdog.take() {
            // best effort: a deadline that already landed needs no cancellation
            let _ = cancel.send(());
        }
        // The fence first: a joiner woken by the answer must find the endpoint the answer says it
        // is — the launch of a switch that landed, or the reopened one of a fence handed back.
        // With the host call returned, this is the only moment the fence may leave (R-M3-21).
        drop(self.fence.take());
        if self.keeps && self.handoff.hand_round_back() {
            // The leader took the round back and is here to run the next one: the attempt stays
            // the flow's (R-M3-31). A `false` says the leader is gone, or that its future is
            // already being dropped, and this guard settles.
            return;
        }
        let outcome = self
            .outcome
            .take()
            .unwrap_or_else(|| Err(model_switching_refusal(&self.key.1)));
        self.attempt.finish(outcome);
        unregister(&self.switches, &self.key, &self.attempt);
    }
}

/// Remove one attempt's own registry entry (NB-2): the entry is the one this `Arc` is in, not the
/// key it was opened under. `InFlight`'s settlement and the leader's own `settle` are two moments
/// on the same key, and between them a later request can open a fresh entry at the target: a
/// removal by key deleted that entry, and a third request opened a second concurrent attempt.
fn unregister(switches: &Attempts, key: &AttemptKey, attempt: &Arc<Attempt>) {
    let mut entries = switches.lock_recover();
    if entries
        .get(key)
        .is_some_and(|entry| Arc::ptr_eq(entry, attempt))
    {
        entries.remove(key);
    }
}

/// The waiter's side of the one attempt: watch it to its answer, bounded by `switch_wait`, and
/// ask the host nothing on the way (zero host calls, R-M3-15).
async fn join(
    context: &ConnectionContext,
    target: &SwitchTarget,
    receiver: watch::Receiver<AttemptState>,
) -> Result<(), GatewayError> {
    let answer =
        tokio::time::timeout(context.limits.switch_wait, watch_the_attempt(receiver)).await;
    match answer {
        Ok(Some(Ok(()))) => Ok(()),
        Ok(Some(Err(refusal))) => Err(GatewayError::SwitchRefused(refusal)),
        // The sender dropped, or the attempt outlived the bound: the switching word.
        Ok(None) | Err(_) => Err(model_switching(target)),
    }
}

/// The watch loop of [`join`]: `None` for a dropped sender, `Some` for the attempt's answer. The
/// value the attempt stands at **now** is read before the watch is waited on, so a request that
/// subscribes in the gap between the answer landing and the registry entry leaving — the gap a
/// detached attempt opens on purpose (R-M3-21) — is answered by that answer and not by the
/// sender's drop. The borrow ends with the statement: the watch's guard is not carried into the
/// `if let`, which would hold it across the return of the loop body.
async fn watch_the_attempt(
    mut receiver: watch::Receiver<AttemptState>,
) -> Option<Result<(), Arc<SwitchRefusal>>> {
    loop {
        let stood = receiver.borrow_and_update().clone();
        if let AttemptState::Done(outcome) = stood {
            return Some(outcome);
        }
        if receiver.changed().await.is_err() {
            return None;
        }
    }
}

/// Whether the drain bound is out.
fn past_bound(context: &ConnectionContext, started: Instant) -> bool {
    started.elapsed() > context.limits.switch_wait
}

/// The switching word, in the shape every waiter of an abandoned attempt reads.
fn model_switching(target: &SwitchTarget) -> GatewayError {
    GatewayError::ModelSwitching {
        model: target.model_key.clone(),
    }
}

/// The switching refusal of a dropped leader: the same word, shared by value.
fn model_switching_refusal(model: &str) -> Arc<SwitchRefusal> {
    Arc::new(SwitchRefusal {
        status: 503,
        code: GatewayCode::ModelSwitching,
        message: GatewayError::ModelSwitching {
            model: model.to_owned(),
        }
        .to_string(),
        retry_after: None,
    })
}

/// The answer every waiter of the one attempt shares: the leader's failure in the shape of the
/// struct — status, code, and the generic sentence. The host's detail never enters it (R-M3-16).
fn shared_refusal(error: &GatewayError) -> Arc<SwitchRefusal> {
    match error {
        GatewayError::SwitchRefused(shared) => Arc::clone(shared),
        other => Arc::new(SwitchRefusal {
            status: other.status(),
            code: other.code(),
            message: other.to_string(),
            retry_after: named_wait(other),
        }),
    }
}

/// The seconds a refusal names itself — the dwell's, the backoff's and the per-minute cap's —
/// which the shared answer carries to every joiner of the attempt (WIN-195): a request held through
/// a switch and then refused by the dwell reads the same `Retry-After` as one refused at once.
fn named_wait(error: &GatewayError) -> Option<u32> {
    match error {
        GatewayError::SwitchDwell { secs, .. }
        | GatewayError::SwitchBackoff { secs, .. }
        | GatewayError::SwitchRateLimited { secs, .. } => Some(*secs),
        _ => None,
    }
}

/// The gate's own refusal of the unknown-activity state, read from the reason it states and
/// answered at once (M-2): the phase's words, not a wait in front of them.
fn activity_refusal(context: &ConnectionContext) -> GatewayError {
    match context.admission.blocked_reason() {
        Some(reason) => GatewayError::Admission(AdmissionError::Blocked(reason)),
        None => GatewayError::Admission(AdmissionError::Stopped),
    }
}

/// The words of a state a switch never starts from: `would_refuse` answers the same refusal a
/// request of this endpoint hears in this state at any other time (the lease's 30 s and the
/// stop's no-time both come from the reason the refusal carries, BC-25).
fn gate_words(context: &ConnectionContext, phase: Phase) -> GatewayError {
    let refusal =
        context
            .admission
            .would_refuse(context.public)
            .unwrap_or(if phase == Phase::Stopped {
                AdmissionError::Stopped
            } else {
                AdmissionError::NoModelOnEndpoint
            });
    GatewayError::Admission(refusal)
}

/// The switch the host refused, in the log with the host's own detail (the cause, never the
/// wire): throttled once a minute per kind, because the rate of these is the client's to set
/// (M-6). A gate refusal is not a switch failure and never reaches this door.
fn failed(notices: &Notices, target: &SwitchTarget, error: &GatewayError) {
    if !is_switch_failure(error) {
        return;
    }
    let detail = error.detail().unwrap_or_else(|| error.to_string());
    notices.report(
        EventKind::GatewaySwitchFailed,
        EventSeverity::Warn,
        format!(
            "public inference port {} could not switch to {}: {detail}",
            target.public, target.model_key
        ),
    );
}

/// Whether the host's `Err` says the **switch** failed. A `GatewayError::Admission` is the gate's
/// own state — a lease, a stop, a shutdown, an endpoint this gateway does not serve — and a state
/// is not a failure: it arms no window, it is not logged as a switch failure, and the client hears
/// that state's words (R-M3-15, M-6). Anything else is the host's answer about the launch, and the
/// target is refused for the window's length.
fn is_switch_failure(error: &GatewayError) -> bool {
    !matches!(error, GatewayError::Admission(_))
}

/// Whether a switch failure refuses its target for the backoff window. The memory preflight's
/// block (409 `conflict`) is not a start that failed: it is the same answer, with the same words
/// and the override to send, every time it is asked, and asked before anything was started. A
/// window armed by it answered the next request `switch_backoff` "failed to start … recently"
/// for a model nothing had tried to start (WIN-223). It is still logged as the refused switch.
fn arms_window(error: &GatewayError) -> bool {
    !matches!(error, GatewayError::Conflict(_))
}

/// Whether the host refused **before it stopped anything** (R-M3-46): a state of the gate (the
/// lease, the stop, the shutdown, an endpoint this gateway serves no model on), the memory
/// preflight's block (409 `conflict`, asked before the lifecycle lock and before any stop), a
/// catalog row this host cannot start (409 `switch_rejected`), a mode the model applies not (409
/// `mode_not_applied`, said before the keyring, the plan and any stop) and a credential the
/// keyring would not give (the host reads it outside the lifecycle lock, and the model that
/// serves is left serving — N-m2). None of them moved the endpoint, so the attempt's place in the
/// switch window goes back. A launch that failed after the stop — `switch_failed`, the fallback's
/// `model_unavailable` — did move it, and the window keeps that attempt.
fn stopped_nothing(error: &GatewayError) -> bool {
    matches!(
        error,
        GatewayError::Admission(_)
            | GatewayError::Conflict(_)
            | GatewayError::SwitchRejected { .. }
            | GatewayError::ModeNotApplied { .. }
            | GatewayError::CredentialRefused { .. }
    )
}

/// The backoff windows of the routed switches, keyed by endpoint and model.
pub(super) type Backoffs = Mutex<HashMap<(Port, String), Window>>;

/// One target's backoff window: the moment its switch failed, and — for a row the host refused
/// as not startable, a 409 that asking again does not change — the refusal every request naming
/// it hears for the window (WIN-193). The length a reader compares the moment against is the
/// gateway's `Limits.switch_backoff` (see [`backoff`]), which arms nothing of its own.
#[derive(Clone, Debug)]
pub(super) struct Window {
    at: Instant,
    rejected: Option<Arc<SwitchRefusal>>,
}

/// The window a failed switch arms for its target: the moment it failed, and nothing to repeat.
pub(super) fn arm_window(backoffs: &Backoffs, target: &SwitchTarget) {
    arm(backoffs, target, None);
}

/// The window of a failed switch, with the refusal to repeat for a rejected row.
fn arm(backoffs: &Backoffs, target: &SwitchTarget, rejected: Option<Arc<SwitchRefusal>>) {
    backoffs.lock_recover().insert(
        (target.public, target.model_key.clone()),
        Window {
            at: Instant::now(),
            rejected,
        },
    );
}

/// Whether the host's refusal says the row cannot start as asked — the catalog row
/// (`switch_rejected`, 409 `conflict`) or the mode (`mode_not_applied`): asking again changes
/// nothing, so the window repeats that 409. The memory preflight's block arms no window at all
/// (`arms_window`): it is asked again and answers its 409 itself.
fn is_rejection(error: &GatewayError) -> bool {
    matches!(
        error,
        GatewayError::SwitchRejected { .. } | GatewayError::ModeNotApplied { .. }
    )
}

/// A switch that landed clears the window: the target is askable again.
fn clear_window(backoffs: &Backoffs, target: &SwitchTarget) {
    backoffs
        .lock_recover()
        .remove(&(target.public, target.model_key.clone()));
}

/// A switch that landed clears the window: the target is askable again.
fn clear_backoff(context: &ConnectionContext, target: &SwitchTarget) {
    clear_window(&context.switch_backoffs, target);
}

/// The seconds left of a failed target's window, if it is inside it, and the refusal it repeats.
fn backoff(
    context: &ConnectionContext,
    target: &SwitchTarget,
) -> Option<(u32, Option<Arc<SwitchRefusal>>)> {
    window_left(
        &context.switch_backoffs,
        context.limits.switch_backoff,
        target,
    )
}

/// [`backoff`] over the windows and their length; a wake reads it too (`routing::wake_backoff`).
pub(super) fn window_left(
    backoffs: &Backoffs,
    length: Duration,
    target: &SwitchTarget,
) -> Option<(u32, Option<Arc<SwitchRefusal>>)> {
    let key = (target.public, target.model_key.clone());
    let window = backoffs.lock_recover().get(&key)?.clone();
    let elapsed = window.at.elapsed();
    (elapsed < length).then(|| {
        (
            secs_rounded_up(length.saturating_sub(elapsed)),
            window.rejected,
        )
    })
}

/// The first answer of a start that failed names its window (WIN-303): "this port could not start
/// MODEL" (503 `model_unavailable`) for a target whose backoff window stands carries the seconds
/// left of that window as its `Retry-After` — the wait every `switch_backoff` after it names, so a
/// client that only sees the first answer knows when asking again starts the model again. Its
/// status, code and words are the failure's. The fallback's answer is not one: the port serves the
/// fallback, and asking again cures nothing (BC-18); nor is any other answer, or one that names a
/// wait already.
pub(super) fn naming_the_window(
    error: GatewayError,
    backoffs: &Backoffs,
    length: Duration,
    target: &SwitchTarget,
) -> GatewayError {
    if !could_not_start(&error, &target.model_key) {
        return error;
    }
    let Some((secs, None)) = window_left(backoffs, length, target) else {
        return error;
    };
    GatewayError::SwitchRefused(Arc::new(SwitchRefusal {
        status: 503,
        code: GatewayCode::ModelUnavailable,
        message: error.to_string(),
        retry_after: Some(secs),
    }))
}

/// Whether `error` is the answer "this port could not start `model`" with no wait of its own: the
/// host's failure, the keyring's refusal in the same words, or the shared answer every waiter of the
/// attempt reads, which carries those words.
fn could_not_start(error: &GatewayError, model: &str) -> bool {
    match error {
        GatewayError::SwitchFailed { .. } | GatewayError::CredentialRefused { .. } => true,
        GatewayError::SwitchRefused(shared) => {
            let words = GatewayError::SwitchFailed {
                model: model.to_owned(),
                cause: String::new(),
            };
            shared.retry_after.is_none()
                && shared.code == GatewayCode::ModelUnavailable
                && shared.message == words.to_string()
        }
        _ => false,
    }
}

/// Record the admitted count a leaf of the tests reads: the fence at its taking, the attempt at
/// the host call. One leaf lock and one number: a request's path builds no JSON document, and
/// `snapshot()` is the whole status for the wire.
fn record_admitted(context: &ConnectionContext, leaf: &Arc<Mutex<Vec<u64>>>) {
    leaf.lock_recover()
        .push(context.admission.admitted_requests());
}

#[cfg(all(test, unix))]
impl super::GatewayPorts {
    /// The targets that stand inside a failed switch's backoff window, as `port:model`: the
    /// test's eye on `switch_backoffs`, the leaf this module arms and clears. A state of the gate
    /// arms none, and a target the port has come to answer for keeps none.
    pub(crate) fn switch_windows(&self) -> Vec<String> {
        self.switch_backoffs
            .lock_recover()
            .iter()
            .map(|((public, model), _)| format!("{public}:{model}"))
            .collect()
    }

    /// The targets that stand in the registry of the attempts in flight, as `port:model:mode`
    /// (`-` for a request that asked no mode): the leaf the tests read to see that a settled
    /// attempt removed **its own** entry (NB-2), that a call past its deadline leaves it standing
    /// while the call runs, and that the call's own return takes it (R-M3-57).
    pub(crate) fn switch_attempts(&self) -> Vec<String> {
        self.switches
            .lock_recover()
            .iter()
            .map(|((public, model, mode), _)| {
                format!("{public}:{model}:{}", mode.as_deref().unwrap_or("-"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::EventLog;

    /// WIN-193: a row the host refused as not startable answered 409 `conflict` ("asking again
    /// changes nothing") once, then 503 `switch_backoff` with `Retry-After: 30` for the window,
    /// then the 409 again — a client honouring `Retry-After` looped. The window of a rejected row
    /// repeats its 409, with no `Retry-After`; a switch that failed after it started keeps the 503;
    /// and the memory preflight's 409 arms no window at all (WIN-223), so it is asked again.
    #[test]
    fn a_rejected_row_answers_its_409_for_the_whole_window() {
        let preflight = GatewayError::Conflict(Cause::message(String::from("cannot fit")));
        assert!(is_switch_failure(&preflight) && !arms_window(&preflight));
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        let backoffs: Backoffs = Mutex::new(HashMap::new());
        let target = SwitchTarget {
            public: Port::from(8081),
            model_key: "missing-file".into(),
            mode: None,
            overridden: false,
            lock_budget: Duration::from_secs(60),
        };
        let rejected = GatewayError::SwitchRejected {
            model: "missing-file".into(),
            cause: "synthetic".into(),
        };
        assert!(is_switch_failure(&rejected) && arms_window(&rejected) && is_rejection(&rejected));
        arm(
            &backoffs,
            &target,
            is_rejection(&rejected).then(|| shared_refusal(&rejected)),
        );
        let (_, repeated) = window_left(&backoffs, Duration::from_secs(30), &target)
            .expect("the row is inside its window");
        let again = GatewayError::SwitchRefused(repeated.expect("the 409 is repeated"));
        let answer = super::super::reply::error_reply(&again, &gate);
        assert_eq!(answer.status(), 409);
        assert_eq!(again.to_string(), rejected.to_string());
        assert!(answer.headers().get(hyper::header::RETRY_AFTER).is_none());

        let failed = GatewayError::SwitchFailed {
            model: "missing-file".into(),
            cause: "synthetic".into(),
        };
        assert!(arms_window(&failed) && !is_rejection(&failed));
        arm_window(&backoffs, &target);
        let (secs, repeated) = window_left(&backoffs, Duration::from_secs(30), &target).unwrap();
        assert!(
            repeated.is_none(),
            "a start that failed is the backoff's 503"
        );
        assert!(secs > 0 && secs <= 30);
    }

    /// WIN-303: the 503 `model_unavailable` of a start that failed — the host's own failure, or
    /// the shared answer every waiter of the attempt reads — carries the seconds left of the window
    /// it armed, like the `switch_backoff` after it; without a window, or with a wait of its own,
    /// an answer is unchanged.
    #[test]
    fn a_failed_start_names_the_window_it_armed() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        let backoffs: Backoffs = Mutex::new(HashMap::new());
        let target = SwitchTarget {
            public: Port::from(8081),
            model_key: "broken".into(),
            mode: None,
            overridden: false,
            lock_budget: Duration::from_secs(60),
        };
        let length = Duration::from_secs(30);
        let failed = || GatewayError::SwitchFailed {
            model: "broken".into(),
            cause: "synthetic".into(),
        };
        let wait = |error: &GatewayError| {
            super::super::reply::error_reply(error, &gate)
                .headers()
                .get(hyper::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok().map(str::to_owned))
        };
        let unarmed = naming_the_window(failed(), &backoffs, length, &target);
        assert!(matches!(unarmed, GatewayError::SwitchFailed { .. }));
        assert_eq!(wait(&unarmed), None);

        arm_window(&backoffs, &target);
        for error in [
            failed(),
            GatewayError::SwitchRefused(shared_refusal(&failed())),
        ] {
            let answer = naming_the_window(error, &backoffs, length, &target);
            assert_eq!(answer.status(), 503);
            assert_eq!(answer.code(), GatewayCode::ModelUnavailable);
            assert_eq!(
                answer.to_string(),
                "this port could not start broken; the daemon's log says why"
            );
            assert_eq!(wait(&answer).as_deref(), Some("30"));
        }
        let dwell = GatewayError::SwitchDwell {
            model: "broken".into(),
            secs: 7,
        };
        let kept = naming_the_window(dwell, &backoffs, length, &target);
        assert_eq!(wait(&kept).as_deref(), Some("7"));
        // BC-18: the port serves the fallback, and its answer names no time to wait.
        let fell_back = || GatewayError::SwitchFellBack {
            model: "broken".into(),
            cause: "synthetic".into(),
            serving: "alpha".into(),
        };
        for error in [
            fell_back(),
            GatewayError::SwitchRefused(shared_refusal(&fell_back())),
        ] {
            assert_eq!(
                wait(&naming_the_window(error, &backoffs, length, &target)),
                None
            );
        }
    }

    /// WIN-195: a request held through a switch and then refused by the dwell (or the backoff, or
    /// the per-minute cap) joined the attempt and read its shared answer, which had lost the
    /// seconds: its 503 carried no `Retry-After`. The shared answer carries the wait the refusal
    /// named, and every waiter's answer says it.
    #[test]
    fn a_joiner_refused_by_the_dwell_reads_the_seconds_left_like_the_leader() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        for (refused, secs) in [
            (
                GatewayError::SwitchDwell {
                    model: "old".into(),
                    secs: 28,
                },
                28,
            ),
            (
                GatewayError::SwitchBackoff {
                    model: "old".into(),
                    secs: 12,
                },
                12,
            ),
            (GatewayError::SwitchRateLimited { max: 2, secs: 45 }, 45),
        ] {
            let shared = GatewayError::SwitchRefused(shared_refusal(&refused));
            let answer = super::super::reply::error_reply(&shared, &gate);
            assert_eq!(
                answer
                    .headers()
                    .get(hyper::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()),
                Some(secs.to_string().as_str()),
                "{refused:?}"
            );
        }
        let failed = GatewayError::SwitchRefused(shared_refusal(&GatewayError::SwitchFailed {
            model: "old".into(),
            cause: "synthetic".into(),
        }));
        assert!(
            super::super::reply::error_reply(&failed, &gate)
                .headers()
                .get(hyper::header::RETRY_AFTER)
                .is_none(),
            "a failed start names no wait"
        );
    }

    /// The two guards of one attempt stood at the host call, exactly as `open` and `host_call`
    /// leave them: the registry holds the attempt, the leader has handed its fence into the
    /// blocking task and marked the call in flight, and the flight carries the shared handoff and
    /// the host's `Waiting` — a round it asked the leader to run again. The fence is `None` on the
    /// flight here: the hand-back of a real reservation is pinned by `hibernation::tests` and, at
    /// the port, by the walked-away tests of `switch_tests`; what races in this test is the
    /// settlement of the attempt and its registry entry.
    fn an_attempt_stood_at_the_host_call() -> (Leader, InFlight, Attempts, Arc<Attempt>) {
        let key = (Port::from(8081), "beta".to_owned(), None);
        let switches: Attempts = Arc::new(Mutex::new(HashMap::new()));
        let attempt = Attempt::new();
        switches
            .lock_recover()
            .insert(key.clone(), Arc::clone(&attempt));
        let target = SwitchTarget {
            public: Port::from(8081),
            model_key: "beta".to_owned(),
            mode: None,
            overridden: false,
            lock_budget: Duration::ZERO,
        };
        let handoff = Arc::new(Handoff::attached());
        let leader = Leader {
            key: key.clone(),
            switches: Arc::clone(&switches),
            attempt: Arc::clone(&attempt),
            round: Some(Arc::clone(&handoff)),
            fence: None,
            place: None,
            from: Pair::default(),
            role: None,
            settled: false,
        };
        let flight = InFlight {
            key,
            from: Pair::default(),
            role: None,
            switches: Arc::clone(&switches),
            attempt: Arc::clone(&attempt),
            handoff,
            fence: None,
            place: None,
            notices: Arc::new(Notices::new(Arc::new(Mutex::new(EventLog::new(8))))),
            usage: RoleUsage::new(),
            backoffs: Arc::new(Mutex::new(HashMap::new())),
            target,
            cancel_watchdog: None,
            landing: None,
            keeps: true,
            outcome: None,
        };
        (leader, flight, switches, attempt)
    }

    /// The ghost, named: a registry entry that stands with its attempt `Running` and no guard left
    /// to settle it. Every later request for the target joins it and waits out `switch_wait` under
    /// the switching word, for the life of the daemon.
    fn assert_the_attempt_is_settled(switches: &Attempts, attempt: &Arc<Attempt>) {
        let key = (Port::from(8081), "beta".to_owned(), None);
        assert!(
            switches.lock_recover().get(&key).is_none(),
            "exactly one side settled the attempt, and its own entry left the registry"
        );
        assert!(
            matches!(attempt.state.borrow().clone(), AttemptState::Done(Err(_))),
            "the watchers of the attempt read a landed answer, not a round that never ends"
        );
    }

    /// R-M3-31 (N1): the leader's `Drop` and the flight's `Drop` are **one** atomic decision. The
    /// flight handed its `Waiting` round back to the leader, and the client walked away in the gap
    /// before `reattach()` ran. A plain read of `attached` by the flight and a plain write by the
    /// leader, in that order, settle nothing: the flight keeps a round for a leader it believes is
    /// there, the leader leaves the attempt to a flight that has already gone.
    #[test]
    fn a_leader_gone_after_the_flight_handed_its_round_back_settles_the_attempt() {
        let (leader, flight, switches, attempt) = an_attempt_stood_at_the_host_call();

        // The host returns on the blocking thread: the flight's check runs, and hands the round
        // back. The channel is the barrier — the leader's drop is witnessed to come after it.
        let (settled, settlement) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(flight);
            // best effort: a test whose thread died needs no report
            let _ = settled.send(());
        })
        .join()
        .expect("the flight's settlement runs");
        settlement
            .recv_timeout(crate::testkit::PATIENCE)
            .expect("the flight settled its round");

        // The client is gone, in the gap between the flight's check and the leader's `reattach()`.
        drop(leader);
        assert_the_attempt_is_settled(&switches, &attempt);
    }

    /// R-M3-31, the other order of the same pair (R-M3-28's case, pinned at the guard level): the
    /// leader walks away **while** the host call stands, and the flight settles the attempt when
    /// the host answers `Waiting` to a leader that is gone.
    #[test]
    fn a_leader_gone_before_the_flight_settles_leaves_the_flight_to_settle() {
        let (leader, flight, switches, attempt) = an_attempt_stood_at_the_host_call();

        drop(leader);
        drop(flight);
        assert_the_attempt_is_settled(&switches, &attempt);
    }

    /// NB-2: a settled attempt removes **its own** entry. `InFlight`'s settlement and the leader's
    /// `settle` are two moments on one target, and a request that arrives between them opens a
    /// fresh entry at the same key. The removal by key deleted that entry, so the request behind it
    /// opened a second concurrent attempt at the target — a second fence, a second host round, and
    /// an answer for a switch nobody asked for.
    #[test]
    fn a_settled_attempt_removes_its_own_entry_and_not_the_targets_next() {
        let switches: Attempts = Arc::new(Mutex::new(HashMap::new()));
        let key = (Port::from(8081), "beta".to_owned(), None);
        let first = Attempt::new();
        let second = Attempt::new();
        switches
            .lock_recover()
            .insert(key.clone(), Arc::clone(&first));

        // The first attempt's entry left with the guard that carried it, and a later request
        // opened a fresh attempt at the same key.
        unregister(&switches, &key, &first);
        switches
            .lock_recover()
            .insert(key.clone(), Arc::clone(&second));

        // The stale removal of the first attempt runs now.
        unregister(&switches, &key, &first);
        assert_eq!(
            switches.lock_recover().get(&key).map(Arc::as_ptr),
            Some(Arc::as_ptr(&second)),
            "the second attempt's entry stands: the removal reads the identity, not the key"
        );

        // Its own settlement takes it, and the target is left with no entry to join.
        unregister(&switches, &key, &second);
        assert!(switches.lock_recover().is_empty());

        // The mode is part of the key (R-7): the same model asked for in two modes is two
        // attempts, and settling one leaves the other's entry standing.
        let plain = (Port::from(8081), "beta".to_owned(), None);
        let mode = (
            Port::from(8081),
            "beta".to_owned(),
            Some("thinking".to_owned()),
        );
        let plain_attempt = Attempt::new();
        let mode_attempt = Attempt::new();
        switches
            .lock_recover()
            .insert(plain.clone(), Arc::clone(&plain_attempt));
        switches
            .lock_recover()
            .insert(mode.clone(), Arc::clone(&mode_attempt));
        unregister(&switches, &plain, &plain_attempt);
        assert!(
            switches.lock_recover().contains_key(&mode),
            "the request that asked a mode keeps its own attempt"
        );
    }

    /// R-M3-57: the arming stands down early when the call it arms beside has returned. The
    /// channel the [`InFlight`] guard's `Drop` sends to is a future, so a call that ends before
    /// the deadline cancels the arming at once: the task ends with it instead of sleeping the
    /// deadline out — a call that returned in a tenth of a second must not hold its arming for
    /// the other ten seconds.
    #[test]
    fn an_arming_cancelled_before_its_deadline_stands_down_early() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the runtime of the test starts");
        let within = runtime.block_on(async {
            let (cancel, watched) = tokio::sync::oneshot::channel::<()>();
            let target = SwitchTarget {
                public: Port::from(8081),
                model_key: "beta".to_owned(),
                mode: None,
                overridden: false,
                lock_budget: Duration::ZERO,
            };
            let task = tokio::spawn(
                SwitchDeadline {
                    deadline: Duration::from_secs(10),
                    attempt: Attempt::new(),
                    notices: Arc::new(Notices::new(Arc::new(Mutex::new(EventLog::new(8))))),
                    target,
                    cancel: watched,
                }
                .run(),
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
            // The end of the host call: the sender of the channel is dropped, as the guard's
            // `Drop` sends to it.
            drop(cancel);
            tokio::time::timeout(Duration::from_millis(2_000), task).await
        });
        assert!(
            within.is_ok(),
            "the arming stood down when the call ended, and not when its ten-second deadline \
             passed"
        );
    }
}
