//! The supervisor's side of the inference gateway: `GatewayHost` for the lifecycle lock.
//!
//! Every call takes the Supervisor lock (`lock_recover`, so a poisoned lock still serves),
//! except `refresh_readiness`, which only uses `try_lock` because the gateway calls it from an
//! async task.
//!
//! `prepare_context` is the one host call that reads the client's body, and the peak its parse
//! stands up is memory the gateway has decided to bound. The order is fixed and it is one order:
//! count the body — one pass that builds no tree, run **before** the lifecycle lock is taken —
//! and hand the count to the preparation, which takes the room for the counted peak against the
//! reservation of that body **only when it will build a tree at all**. The
//! decision is the launch and caching one of `prepare_inference_context`: hibernation on, a
//! backend whose context is prepared, the archive open. A request the archive does not serve —
//! the policy off, which is the default, a backend without preparation — is charged as the body
//! it is, parsed into nothing, and refused for no tree. A body the count **refuses** — not one
//! JSON document, text behind the value included — is answered before any of it, as a body the
//! archive cannot parse: no room is asked for a tree, no parse runs, the archive captures its
//! active context and the endpoint's activity is unknown (C-N1).
//!
//! There is no room for the peak of a tree that **is** to be built: the call answers the 503 of a
//! full budget with its `Retry-After: 1`, the request is **not forwarded**, the archive prepares
//! nothing, and the endpoint's activity is left as it was — no `unknown_activity` is recorded for
//! a capacity the budget ran out of, and the budget's own event is the record. A
//! refusal takes nothing of the room. The parts of a peak that *is* paid for are given back by
//! their own guards: with the tree, with the request's completion, and with the archive's live
//! context.
//!
//! `switch_to` is the **one host call of one routed switch attempt** (C-1): the
//! gateway's flow (`inference_gateway::switching`) takes the fence on the hibernation `State`,
//! drains the endpoint with leaf reads, and asks this host only when the endpoint is quiet
//! under its fence. The host's checks are ordered by their cost: the state reads (what the
//! port answers for, a moving transition, the fence) come first and under a short lock, and a
//! call that finds no fence standing for its model reads no credential, resolves no plan and
//! measures no machine. The keyring and the machine are read **before** the lifecycle lock is
//! taken again (the `credentials_before_lock` shape of `control_protocol` and
//! `supervisor::prepared`), once per round that reaches them — the `Waiting` answer comes from
//! the cheap checks, before any of this — and the lock is taken within the
//! `SwitchTarget::lock_budget` the gateway hands with the rest of its bound.
//!
//! The fence is the gateway's token and the flow owns it: this host never hands one back — the
//! guard that carried it into this one call commits a switch that landed and hands every other
//! back when the call has returned, and the state a switch never starts from is
//! answered with the words the gate itself gives a request (`would_refuse`), not with words
//! invented here. A switch that ends in the fallback answers `SwitchFellBack` and launches
//! nothing more: the fallback's own launch moved the epoch, and the port keeps the fallback.
//! The control error a step leaves behind is split by its class: the preflight block
//! keeps the control API's verbatim 409 (its sentence names MiB and the model key, no local
//! paths), a control 4xx becomes `SwitchRejected`, and everything else `SwitchFailed` — the
//! last two carry the control text for the event log and answer the client a generic sentence.

use super::hibernation::Preparation;
use super::prepared::LaunchInputs;
use super::{
    PreflightAsk, Supervisor, SupervisorError, SwitchAsk, ask_for_switch, is_preflight_block,
};
use crate::control_error::{Cause, ControlError};
use crate::hibernation::{AdmissionError, Phase, RememberedTarget, SwitchFenced};
use crate::inference_gateway::{
    ContextPrepared, ContextRequest, GatewayError, GatewayHost, SwitchAnswer, SwitchTarget,
};
use crate::launch::LaunchRequest;
use crate::protocol::routing::RoutingView;
use crate::supervisor::Credentials;
use crate::sync::LockExt;
use crate::telemetry::EventKind;
use std::sync::{Arc, Mutex};

impl GatewayHost for Mutex<Supervisor> {
    fn prepare_context(&self, request: &ContextRequest) -> Result<ContextPrepared, GatewayError> {
        // The counted peak of this body, read off its bytes and building no tree. It runs before
        // the lifecycle lock on purpose: the pass is bounded by the body alone, and no state of
        // the daemon enters into it. A body the pass refuses — not one JSON document — is handed
        // to the preparation as that refusal, and answered as an unparseable body: no room, no
        // parse (C-N1).
        let counted = request.count();
        let mut supervisor = self.lock_recover();
        // Under the lock, so a stale generation is refused before the supervisor changes state.
        if !request.is_current() {
            return Err(GatewayError::StaleAuthority);
        }
        // The room for a tree is the **preparation's** to ask for, and it asks only when it will
        // build one: the launch and caching decision is inside `prepare_inference_context`, ahead
        // of the parse. A request the archive does not serve is charged as its body and
        // refused for no tree; a body the count refused is answered before any of it.
        match supervisor.prepare_inference_context(request, &counted) {
            Ok(Some(prepared)) => Ok(ContextPrepared::of(prepared.launch, prepared.context)
                .with_identity(prepared.identity)),
            Ok(None) => Ok(ContextPrepared::nothing()),
            // The budget's own refusal of a tree this host **will** build: the 503 with the
            // body-budget code and `Retry-After: 1`, forwarded by the seam unchanged, with the
            // lifecycle left with the activity it had.
            Err(Preparation::NoRoom(error)) => Err(error),
            // A refusal is a conflict while the request still owns the lifecycle, and an
            // outdated request once it does not.
            Err(Preparation::Lifecycle(error)) if request.is_current() => {
                Err(GatewayError::Conflict(Cause::new(error)))
            }
            Err(Preparation::Lifecycle(error)) => Err(GatewayError::Unavailable(Cause::new(error))),
        }
    }

    fn complete_context(&self, epoch: u64, prepared: &ContextPrepared) {
        if let Some((launch, context)) = prepared.conversation() {
            self.lock_recover()
                .sleep
                .complete_inference_context(epoch, launch, context);
        }
    }

    fn wake_hibernated(&self, target: RememberedTarget, epoch: u64) -> Result<(), GatewayError> {
        let mut supervisor = self.lock_recover();
        let admission = supervisor.sleep.admission();
        if admission.model_loading_paused() {
            return Err(AdmissionError::LoadingPaused.into());
        }
        if !admission.is_epoch(epoch) {
            return Err(AdmissionError::AuthorityChangedWhileWaiting.into());
        }
        supervisor
            .wake_hibernated(target)
            .map_err(|error| GatewayError::Unavailable(Cause::new(error)))
    }

    fn refresh_readiness(&self) {
        if let Some(mut supervisor) = self.try_lock_recover() {
            supervisor.refresh_hibernation_readiness();
        }
    }

    fn routing_view(&self) -> Arc<RoutingView> {
        // Under the lifecycle lock, like every call but `refresh_readiness`: the gateway asks on a
        // blocking thread. The model of the child that runs is the one the view marks loaded, and
        // the version it carries is taken here, under the same lock the publishers hold.
        let supervisor = self.lock_recover();
        supervisor.routing_view()
    }

    fn switch_to(&self, target: &SwitchTarget) -> Result<SwitchAnswer, GatewayError> {
        // The cheap checks first, under one short lock and no more (C-1): what this port already
        // answers for, whether a lifecycle transition is moving, and the state of the gate's
        // fence for this model. A call that finds no fence standing reads no credential, resolves
        // no plan and measures no machine — the polling answer is `Waiting`, and the fence's own
        // state answers with the gate's words.
        let (answers, paused, moving, fenced) = {
            let supervisor = self.lock_recover();
            let admission = supervisor.sleep.admission();
            (
                supervisor.answers_for(target),
                admission.model_loading_paused(),
                // The rule the control plane's worker applies before it fences a lifecycle
                // mutation (`check_quiescent` of `control_protocol::conditional_unload`, which
                // refuses a mutation whose `transition.phase.is_moving()`): a moving transition
                // is not a state to start a switch from. The gateway's switch bypasses that
                // worker's queue, so it applies the rule itself.
                supervisor.transition.lock_recover().phase.is_moving(),
                admission.switch_fenced_for(target.public, &target.model_key),
            )
        };
        if answers {
            return Ok(SwitchAnswer::Served);
        }
        if paused {
            return Err(GatewayError::Admission(AdmissionError::LoadingPaused));
        }
        if moving {
            return Ok(SwitchAnswer::Waiting);
        }
        match fenced {
            SwitchFenced::Ready => {}
            SwitchFenced::Draining => return Ok(SwitchAnswer::Waiting),
            SwitchFenced::Lost(phase) => return gate_state(self, target, phase),
        }
        // The keyring is read, and the machine measured, with no lifecycle lock held: the
        // `credentials_before_lock` order of the control routes, so an unlock prompt of ten
        // seconds never blocks the Supervisor while the old model serves. Once per round: the
        // host that answers `Waiting` asks again, and the next round reads them again.
        let (inputs, request, reserved) = {
            let supervisor = self.lock_recover();
            (
                supervisor.launch_inputs(),
                supervisor.gateway_switch(target),
                supervisor.ensure_primary_lifecycle_available().is_err(),
            )
        };
        // The role's mode, resolved to the arguments of the row's profile, before any lock, any
        // keyring and any stop: a mode the model cannot apply is the refusal of the request, and
        // the model that serves is left serving (R-7).
        let request = request?;
        let credentials = read_credentials(self, &inputs, &request, reserved, &target.model_key)?;
        let preflight = ask_for_switch(self, &request, target.overridden);
        // The lifecycle lock, bounded by what the gateway's switch has left of its bound:
        // a long control operation past that budget costs this attempt the answer, not a worker
        // stood behind the lock forever.
        let Some(mut supervisor) = self.lock_recover_within(target.lock_budget) else {
            return Ok(SwitchAnswer::Waiting);
        };
        // Under the lock: the host starts only on the endpoint quiet under the fence the gateway
        // took; a state that moved in between is the gate's own refusal (the lease keeps
        // `gpu_lease_active` + 30 s, the stop keeps `stopped_by_user` with none, read before
        // any keyring), and the fence that simply lost its place is `Waiting`.
        let admission = supervisor.sleep.admission();
        if admission.model_loading_paused() {
            return Err(GatewayError::Admission(AdmissionError::LoadingPaused));
        }
        match admission.switch_fenced_for(target.public, &target.model_key) {
            SwitchFenced::Ready => {
                launched(&mut supervisor, request, credentials, preflight, target)
            }
            SwitchFenced::Draining => Ok(SwitchAnswer::Waiting),
            SwitchFenced::Lost(phase) => {
                drop(supervisor);
                gate_state(self, target, phase)
            }
        }
    }
}

/// The gate's own answer for a state that is not this switch's fence any more: the words a
/// request of this endpoint hears in this state at any other time — `would_refuse`, so the
/// lease's and the stop's answers do not move — and `Waiting` where the state admits: the
/// `Phase` the gate carries names which of the two the client is being told about, and says
/// the fence was lost by a launch coming up as well as by a lease or a stop. No keyring, no
/// plan, no machine measure on this path.
fn gate_state(
    supervisor: &Mutex<Supervisor>,
    target: &SwitchTarget,
    phase: Phase,
) -> Result<SwitchAnswer, GatewayError> {
    let admission = supervisor.lock_recover().sleep.admission();
    match (phase, admission.would_refuse(target.public)) {
        // A state a switch never starts from answers with the gate's own words, read before
        // the keyring: the lease keeps `gpu_lease_active` + 30 s, the stop keeps
        // `stopped_by_user` with none.
        (Phase::Stopped | Phase::Leased | Phase::Unavailable | Phase::Shutdown, Some(refusal)) => {
            Err(GatewayError::Admission(refusal))
        }
        // Any other move — a launch that landed, the fence handed back, another switch fenced
        // over — is the gateway's word to ask again inside its bound.
        _ => Ok(SwitchAnswer::Waiting),
    }
}

/// The credentials of the switch's launch, read outside the lifecycle lock from the catalog
/// snapshot the caller took with it. A lifecycle that is reserved (a lease, a context probe, a
/// daemon that is going down) reads nothing, and a hold that began while the keyring was read
/// still loses to the locked step, which says so first. A credential that cannot be read is the
/// refusal, and the model that serves keeps serving — the fence is the gateway's token, and its
/// guard hands the endpoint back. The refusal is `CredentialRefused`, **not** the `SwitchFailed`
/// of a launch that died after the stop: this one is said before the lock, before the stop and
/// before the plan, so the attempt started no switch and the switch window takes its place back
/// (N-m2). The client's words and code are the host refusal's, unchanged.
fn read_credentials(
    supervisor: &Mutex<Supervisor>,
    inputs: &LaunchInputs,
    request: &LaunchRequest,
    reserved: bool,
    model: &str,
) -> Result<Credentials, GatewayError> {
    if reserved {
        return Ok(Credentials::BeforeStop);
    }
    match inputs.credentials_for(request) {
        Ok(credentials) => Ok(credentials),
        Err(_)
            if supervisor
                .lock_recover()
                .ensure_primary_lifecycle_available()
                .is_err() =>
        {
            Ok(Credentials::BeforeStop)
        }
        // The only failure `credentials_for` leaves is the keyring's: a plan it cannot build is
        // `BeforeStop`, and the preflight is asked later. So this is the read, and its sentence
        // is the keyring's, for the event log and for no client.
        Err(error) => Err(GatewayError::CredentialRefused {
            model: model.to_owned(),
            cause: error.to_string(),
        }),
    }
}

impl Supervisor {
    /// The launch a routed switch asks for: the model the request named, on the port the request
    /// came in, with the catalog's preset and no extra arguments of the client's — and, when the
    /// request named a **role** that asked a mode, the arguments of that mode (R-7).
    fn gateway_switch(&self, target: &SwitchTarget) -> Result<LaunchRequest, GatewayError> {
        Ok(LaunchRequest {
            model: target.model_key.clone(),
            preset: self.config.settings.default_preset.clone(),
            port: Some(target.public),
            extra_args: self.role_mode_args(target)?,
        })
    }

    /// The arguments of the mode the request's role asked for, read off the row's own mode table,
    /// with the history policy the **catalog row's** arguments state: the catalog's reading, not the
    /// running launch's. (`POST /mode` asks the same table with a different first choice: the
    /// request's own `preserve_thinking`, then the arguments of the launch that runs, then the
    /// row's.) No mode is no arguments, and the launch is the preset's, as it always was. A mode
    /// the model cannot apply — no profile, a backend that takes its mode per request, a name the
    /// profile's table has no row for — is 409 `mode_not_applied`, said **before** this host stops
    /// anything (R-7). The catalog checked the same pair when it read the role; this is the door
    /// the lifecycle step answers on, for a pair the layers of two catalogs put together.
    fn role_mode_args(&self, target: &SwitchTarget) -> Result<Vec<String>, GatewayError> {
        let Some(mode) = target.mode.as_deref() else {
            return Ok(Vec::new());
        };
        let refused = |cause: String| GatewayError::ModeNotApplied {
            model: target.model_key.clone(),
            mode: mode.to_owned(),
            cause,
        };
        let Some(model) = self.config.model(&target.model_key) else {
            return Err(refused("the catalog has no row of that key".to_owned()));
        };
        let preserve =
            crate::runtime_modes::preserve_thinking_from_args(&model.args).unwrap_or(true);
        crate::runtime_modes::preset_mode_launch_for_model_with_preserve(model, mode, preserve)
            .map(|launch| launch.args)
            .map_err(|error| refused(error.to_string()))
    }

    /// Whether this endpoint already answers for the model the request named: the launch that
    /// runs it, or the launch of it that is coming up. Another request made this switch, so
    /// this one switches nothing. A `Loading` phase under a fence — the gate's reason names a
    /// switch in progress — is no launch coming up for anybody: it is the fenced endpoint
    /// draining, and a request naming the model under that fence is answered by the fence's
    /// own word, not `Served`.
    fn answers_for(&self, target: &SwitchTarget) -> bool {
        // A mode the launch does not run is not the pair the request asked for: the role's mode
        // rides the switch, and the model that serves is relaunched in it (R-7). `Served` is the
        // answer only for a launch that is already in the mode the role named, which is what keeps
        // one request of a role from relaunching the card on every request.
        if target.mode.is_some() && self.current_mode != target.mode {
            return false;
        }
        if self.served_model_key() == Some(target.model_key.as_str()) {
            return true;
        }
        let admission = self.sleep.admission();
        matches!(admission.phase(), Phase::Loading | Phase::Waking)
            && admission.blocked_reason().is_none()
            && admission.target().is_some_and(|remembered| {
                remembered.public_port == target.public
                    && remembered.command.model_key == target.model_key
            })
    }
}

/// The switch, fenced and drained and quiet: the lifecycle step the control routes share,
/// entered under the lifecycle lock. The fence is the gateway's token (§2, §4): this host hands
/// nothing back — the flow's guard does, on every path that did not start a launch. A named
/// model that failed after the stop leaves the fallback serving: the answer is `SwitchFellBack`
/// and nothing is launched more.
///
/// The ask carries the role's **mode** into the start, so the install, the routing view
/// it publishes, the hibernation target and the arguments of the launch all name the pair the
/// request asked for. Nothing is written into the supervisor's state after the launch: a mode set
/// at the end of this call is a mode the publish, the sleep and the wake never saw.
fn launched(
    supervisor: &mut Supervisor,
    request: LaunchRequest,
    credentials: Credentials,
    preflight: PreflightAsk,
    target: &SwitchTarget,
) -> Result<SwitchAnswer, GatewayError> {
    match supervisor.switch_selected_model_ask(SwitchAsk {
        request,
        credentials,
        preflight,
        event: EventKind::Switched,
        mode: target.mode.clone(),
    }) {
        Ok(outcome) if outcome.fallback_cause.is_none() => {
            // The model a client's request switched to is the one that serves now: the next
            // daemon start parks it, as it parks one a control route started.
            supervisor.remember_served_model(&outcome.active_model);
            Ok(SwitchAnswer::Switched)
        }
        Ok(outcome) => {
            // The named model did not start, and the fallback is serving: the fence was consumed
            // by the fallback's launch, the port answers for the fallback, and this request is
            // refused, not served by a model it did not ask for.
            Err(GatewayError::SwitchFellBack {
                model: target.model_key.clone(),
                cause: outcome
                    .fallback_cause
                    .unwrap_or_else(|| "the model did not start".to_owned()),
                serving: outcome.active_model,
            })
        }
        Err(error) => Err(host_refusal(error, target.model_key.clone())),
    }
}

/// The refusal a lifecycle step left behind, split by its class. The
/// memory preflight's block is the control API's own sentence, verbatim: it names MiB and the
/// model key and the override to send (`ib switch --override`), and no local path — that is the
/// one detail this port tells its client directly, because it is the client's own decision.
/// A control 4xx — a request this catalog row cannot start — answers `SwitchRejected` (409: the
/// request itself, not a retryable state). Everything else — a launch that failed, a program
/// that is not there, a weights file that cannot be read, a daemon going down — answers
/// `SwitchFailed`, a generic sentence naming the model. The control text rides both as the
/// `cause` for the event log and never on the wire: its sentences carry absolute paths.
/// `pub(super)` for the tests of this host, which live in `gateway_host_tests.rs`.
pub(super) fn host_refusal(error: ControlError, model: String) -> GatewayError {
    if is_preflight_block(&error) {
        return GatewayError::Conflict(Cause::new(error));
    }
    let text = error.to_string();
    // The under-lock credential read runs **before** the stop of the model that serves, so a
    // keyring that refuses there is the same class as the pre-stop read: a refusal that started no
    // switch, and the attempt's place in the switch window goes back. The client's words,
    // status and code are the host refusal's, unchanged.
    if is_credential_before_stop(&error) {
        return GatewayError::CredentialRefused { model, cause: text };
    }
    if matches!(error, ControlError::RequestValidation(_)) {
        return GatewayError::SwitchRejected { model, cause: text };
    }
    GatewayError::SwitchFailed { model, cause: text }
}

/// Whether the lifecycle step refused on the **keyring** at the read that runs before any stop: the
/// pre-stop read answers `CredentialRefused` where it reads (N-m2), and this is the same sentence
/// from the re-read under the lifecycle lock (`start.rs`). Read from the typed error behind the
/// category, never from the text (rule 3).
fn is_credential_before_stop(error: &ControlError) -> bool {
    matches!(
        error
            .inner()
            .and_then(|cause| cause.downcast_ref::<SupervisorError>()),
        Some(SupervisorError::CredentialBeforeStop(_))
    )
}
