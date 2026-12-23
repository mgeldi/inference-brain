//! The gateway's routing cache, and the route a request takes out of it.
//!
//! The gateway is L3 and never imports `supervisor` (L4) or the catalog's owner, so what the
//! daemon knows of its models arrives here as a typed [`RoutingView`] (`protocol::routing`), the
//! one value that crosses the `GatewayHost` seam: `supervisor::views` builds it, and the daemon
//! publishes it when it configures the gateway, when a launch is installed, when a catalog reload
//! replaces what the view is built from, and when the model that ran stops, exits or is reaped.
//!
//! The async path reads that cache. A cache of an earlier launch is refreshed on a blocking thread
//! through the host trait, and its answer is published only if the cache has not moved past the
//! view the refresh read: the version of a view moves on every change of what the daemon is, and a
//! cache never takes a view of a lower version than the one it holds. One refresh runs at a time;
//! the readers behind it route from the cache, which is the newest view the daemon has published
//! to this gateway. The flag of that one refresh is held by the request that took it, as a guard:
//! it goes back when the refresh answers, and when the request is dropped on its way to the answer
//! — a client that resets its connection drops the request at its `.await`, and a flag left
//! standing by that drop leaves every later reader on the cache and asks the host nothing for the
//! life of the gateway.
//!
//! From a view that has rows, a request is routed: [`scan`] reads the top level of the body the
//! gateway owns (`model`, `stream`, `id_slot`, and whether a picture rides in `messages` or
//! `input`) and reads every other member's value past without building it, and [`route`] applies
//! the table of `docs/control-api.md` to what it read. The
//! `id_slot` is read as the three shapes the ledger acts on, and the number the ledger
//! chose is written into the body by `pinning`, not here. The scan
//! is for a body that is JSON: one its `Content-Type` declares — `application/json`, or any
//! structured type of the `application` tree whose subtype ends in `+json` with a name in front of
//! the `+`, its parameters cut at the first `;` and the type read without regard to case — or one
//! that names no content type at all and opens as an object.
//! An empty body, and a body of any other content type — a multipart upload, plain text, an
//! octet-stream upload, the slot mutations that carry no body — names no model and is not read:
//! the port forwards it as the client sent it, answered as a request that names none. Only a body
//! that is JSON and cannot be read is the 400.
//!
//! The key, the alias, the served id **and the role name** name a model, in that order (R-7,
//! BC-08). A **served id shared by several rows is a family name**: a request naming
//! it is served by the model that runs (or would wake) when that model is one of the rows
//! sharing the id — no switch, no mode change —, while a stranger runs the name resolves to
//! the member that aliases the id — the family's preferred member — and to the
//! catalog's default when no member aliases it and it is of the family, and by nothing else;
//! a name the port does not have is a 404 with the public list beside it; a routable name
//! that is not the model this port answers for is the switch, and the mode a role asked
//! for rides that switch to the launch the host starts; a role mode the model it names cannot
//! apply is a 409 `mode_not_applied`, written by the port before it fences anything (R-7); and a
//! request that names no model is the model this port answers for — the one that is
//! loaded, and while none is, the catalog's default, which the table answers the same way. A body
//! with more than one top-level `model`, and a JSON body whose top level cannot be read, are 400s:
//! which of two names the client meant is not the gateway's to guess, and the port does not fall
//! back to the model it has for a body it cannot read. That list, and the rows of the port's own
//! `GET /v1/models`, belong to `model_list`: this module hands it the view, and the 404 answers
//! with the rows it builds.
//!
//! What the port answers for is a **pair**: the model key, and the mode when the name is a role
//! that asks one. A plain key asks for no mode, and the request is served by the mode of
//! the launch that runs — nothing restarts for a name that asks nothing — and a role that asks the
//! same model in another mode names a pair this port does not answer for, which is the switch that
//! carries the mode. The row's `mode` is the fact the table reads, and `switching` reads the pair
//! the same way at its peek and at the fence.
//!
//! After the ticket comes the gate's **turn** ([`take_turn`]) and only then the ledger
//! (`inference_gateway::slots`, R-9): the claim is made on the permit's epoch, for a
//! request the gate has started, and the slot the ledger chose is written into the body the host
//! then prepares its conversation key from — the pin and the cache's identity are the same bytes.
//!
//! The `model` of the body the backend gets is the id that backend serves, spliced into the bytes
//! the client sent: the scan records the byte span of the top-level `model` value, and the splice
//! is one copy of `body[..start] + the id + body[end..]` ([`Plan`]). The body is never
//! re-serialized and no member of it is built, so a body of a million tiny members costs its own
//! bytes and not ten times them. The scan, the table and the plan run on a blocking thread, and
//! the copy the plan describes is charged to the body budget **before a byte of it is allocated**
//! ([`paid_splice`]) — and that charge is a [`Reservation`] guard the request owns, taken on the
//! async side, which travels into the blocking step that makes the copy and comes back out of it.
//! An async worker never builds a second body; a request whose two bodies the budget cannot hold is
//! refused with no second body ever existing; and a request whose client resets its connection
//! mid-route gives back the charge, and the share of the address that sent it, together with the
//! future that dies at its `.await`. A charge taken on a thread the request does not own is kept by
//! the budget for the life of the gateway, which is the leak that guard is there to prevent.
//!
//! Behind the routed id, the body is the client's. The scan owns three scalars (`model`, `stream`,
//! `id_slot`) and the ledger owns the number `pinning` writes into `id_slot`; the port **injects no
//! field of a request** (R-13). A client's `thinking_token_budget` — the word vLLM reads on the
//! request, declared as its engine's request field and refused as a start argument by
//! `backends::common::reject_request_fields` — and its `reasoning_effort`, which is a manual mode's
//! parameter of a launch (R-7), travel to the backend as the client wrote them, in their own
//! spelling and blank space. The port consults no request-field table and cannot: the routing view
//! names no backend, so a model whose engine declares nothing gets the same bytes and answers for
//! them itself. A mode's budget reaches a request through the mode's launch and the client's own
//! field, never through a rewrite here.
//!
//! A gateway whose view has no rows routes nothing: it forwards the body as it came, which is what
//! it did before routing existed.
//!
//! A request that carries a picture to the model the table would forward it to, or switch to, is a
//! 400 `vision_unavailable` when that model's row states it reads none: the refusal is the last
//! step of the decision (`routing/vision.rs`), written before anything is forwarded, fenced or
//! switched, and only a row that says `vision: false` is refused. A request the table refuses
//! itself keeps its own answer.
//!
//! A routable name this port does not answer for is the switch (R-6): the port has one model,
//! and a request naming another asks the host to move that one model out and the named one in.
//! The switch is a fenced lifecycle mutation and never a per-request event, and it is **fence
//! then drain**: the gateway takes the fence first (the endpoint admits no new request),
//! drains the running streams by leaf reads of the hibernation `State` with no host call, and
//! calls the host once per round, on the quiet fenced endpoint — a round the host
//! answers `Waiting` to is asked again, paced and bounded — while concurrent requests
//! naming one target join that one attempt and ask nothing. The decision runs after the body is read and
//! before the ticket is taken, which is what keeps the switch from cancelling the ticket of the
//! request that triggered it: that request is admitted under the new epoch, keeps
//! its admission permit over the whole stream, and has its answer verified against the routed
//! id. The flow is `switching::switch_to`; `limits.switch_wait` is its bound and
//! `limits.poll_interval` the pace the fence and the drain are asked at. A switch that will not
//! start in the bound is the 503 `model_switching` with `Retry-After: 30`, and every request the
//! fenced endpoint turns away while a switch runs answers that word. The anti-thrash
//! rules ride the same flow: the **dwell** refuses a switch away from a model that became ready
//! less than `limits.switch_dwell` ago while it is not idle (`switch_dwell`), and the
//! **backoff** refuses a target whose switch just failed for `limits.switch_backoff`
//! (`switch_backoff`). A state a switch never starts from (a lease, a stop, a shutdown,
//! an unavailable model) is answered with that state's own words, and a lease is refused before
//! the body is read at all. The client's `x-inference-brain-override` header is ignored on the
//! public port: the door to the preflight override is `ib switch --override` on the
//! control socket, until the token gains scopes; the header is the gateway's own and is
//! stripped from the forwarded request, and control never rides the body.
//!
//! An answer of a routed request that did not ask for a stream is read whole and its `model` is
//! verified against the routed id ([`verified`]): an answer that names another model is a 502
//! `identity_mismatch`, and the event log says so. A request that asked for a stream is never
//! buffered, never verified and never rewritten: its frames reach the client as the backend sent
//! them, which is the pinned rule of a client learning what it is talking to from `/v1/models`.
//!
//! A name of the client's own that the gateway repeats in a refusal is cut to [`ECHO_MAX`]
//! characters: the answer says which name it refused, and does not echo the whole of it.
//!
//! Locks: `routing` is a leaf of the gateway (`inference_gateway`'s header). A publisher takes it
//! under the lifecycle lock; a reader takes it for one statement. No guard of it is held across an
//! `.await`, and it takes no other lock. Nothing of the scan, the table or the splice touches a
//! lock at all: they run on a blocking thread over values handed to them. The single-flight flag of
//! the refresh is an atomic and not a lock, and its guard is the one thing carried across the
//! `.await` of the host call: it holds no lock, and it exists to be given back, by the answer and
//! by the drop of the request that asked.
//!
//! The port's own list is read by [`read_list_view`], and it never waits on the host: a stale cache
//! is answered from, and the refresh it asks for runs as a task of its own. Only a
//! gateway nobody has ever published to waits, and that wait is bounded by `FIRST_VIEW_WAIT`.
//!
//! The catalog's routing word (`[settings].gateway_routing`) decides what the table does with a
//! name the port does not answer for: `route` is the table as described, `fixed` turns the switch
//! into a 409 `model_not_served`, and `loaded` (`routing/loaded.rs`) leaves the table aside — the
//! model this port answers for serves any name, and nothing is switched, fenced or refused for it.
//!
//! The module splits by concern: `routing/view_cache.rs` is the cache of the view and its
//! publish and refresh, `routing/scan.rs` the reading of the body's scalars (`routing/messages.rs`
//! the part of it that reads `messages` and `input`), `routing/decide.rs` the decision table,
//! `routing/loaded.rs` the table of a `loaded` port, `routing/vision.rs` the refusal of a picture
//! for a model that reads none, and this file the flow of one routed request — the plan, the
//! splice, the ticket, the turn and the answer.

#[cfg(test)]
mod admit_tests;
#[cfg(all(test, unix))]
mod chat_tests;
mod decide;
#[cfg(test)]
mod fixed_tests;
mod loaded;
#[cfg(test)]
mod loaded_tests;
mod messages;
mod scan;
mod view_cache;
mod vision;
#[cfg(all(test, unix))]
mod vision_tests;
mod wake_backoff;

pub(super) use self::decide::Served;
use self::decide::{Decision, decide};
pub(super) use self::decide::{Expectation, Route, echoed};
pub(super) use self::scan::scan;
use self::scan::{Scan, declares_json, names_a_model};
pub(super) use self::view_cache::read_list_view;
use self::view_cache::read_view;
pub(super) use self::wake_backoff::WakeWatch;
use super::budget::{BodyBudget, Reservation};
use super::counters::{RequestMeter, count_answer};
use super::error::GatewayError;
use super::forward::Completion;
use super::limits::MAX_VERIFIED_ANSWER_BYTES;
use super::model_list;
use super::notices::Notices;
use super::reply::{error_object, mode_not_applied_reply, model_not_found_reply, reply};
use super::slots::{Claim, Demand, SlotPin, Ticket};
use super::{ConnectionContext, ContextRequest, GatewayHost, ProxyBody, is_inference};
use crate::control_error::Cause;
use crate::hibernation::{AdmissionError, Hibernation, Phase, RequestPermit};
use crate::protocol::gateway::GatewayCode;
use crate::protocol::routing::RoutingView;
use crate::protocol::routing::SwitchTarget;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Port;
use http_body_util::{BodyExt, Full};
use hyper::Response;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderValue};
use hyper::http::request::Parts as RequestParts;
use hyper::http::response::Parts as ResponseParts;
use std::net::IpAddr;
use std::ops::Range;
use std::sync::Arc;
use std::sync::Weak;
use std::time::{Duration, Instant};

/// Whether the answer's own `Content-Type` says JSON.
fn is_json(parts: &ResponseParts) -> bool {
    parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(declares_json)
}

/// Whether an answer of `declared` bytes is one the gateway reads whole. No declared length is no
/// bound to read by, and such an answer is relayed frame by frame as it always was.
fn within_cap(declared: Option<usize>) -> bool {
    declared.is_some_and(|length| length <= MAX_VERIFIED_ANSWER_BYTES)
}

/// The request as the route made it: the fields the gateway owns read, the model resolved, and the
/// id the backend serves spliced into the body. The scan, the table and the plan run on a blocking
/// thread, over copies of the bytes and of the view (both are refcounted, no body is copied to get
/// there); they take no lock and build nothing. The copy the plan describes is paid for by a guard
/// this request reserves on the async side, before a byte of it exists, and the guard travels with
/// the copy: its bytes leave with the request's reservation, and with the request's future when the
/// client walked away. The route comes back taken apart for the request path ([`Served`]), with the
/// client's own `bytes` standing in for a route that made none.
pub(super) async fn route(
    context: &ConnectionContext,
    parts: &RequestParts,
    bytes: &Bytes,
    reservation: &mut Reservation,
) -> Result<Served, GatewayError> {
    let (route, _) = routed(context, parts, bytes, reservation).await?;
    Ok(route.take(bytes.clone()))
}

/// The same, and the thread the scan, the table and the splice ran on, which a test compares with
/// the thread that polled the request.
#[cfg(all(test, unix))]
pub(super) async fn route_and_thread(
    context: &ConnectionContext,
    parts: &RequestParts,
    bytes: &Bytes,
    reservation: &mut Reservation,
) -> Result<(Route, std::thread::ThreadId), GatewayError> {
    routed(context, parts, bytes, reservation).await
}

/// [`route`], with the id of the thread its work ran on.
async fn routed(
    context: &ConnectionContext,
    parts: &RequestParts,
    bytes: &Bytes,
    reservation: &mut Reservation,
) -> Result<(Route, std::thread::ThreadId), GatewayError> {
    if !is_inference(parts.method.as_str(), parts.uri.path()) {
        return Ok((Route::Unrouted, std::thread::current().id()));
    }
    let view = read_view(context).await;
    let wake = model_list::wake_key(context);
    // The scan, the table and the plan, on a blocking thread: no byte of the copy is allocated and
    // no byte of the budget is taken by that step.
    let (decision, plan, ran_on) = plan_route(&view, context, parts, bytes, wake).await;
    // The copy the plan describes, paid for by a guard this request owns and made on a blocking
    // thread. The route's answer is refused here, before a byte of it exists, and a request whose
    // client walked away leaves its charge behind with its future.
    let spliced = paid_splice(plan, bytes, &context.budget, context.body_peer, reservation).await?;
    let announced = announcement(&decision, context, parts);
    loaded::say_other_name(&decision, context);
    let state = Routing {
        view: &view,
        bytes,
        context,
    };
    let route = decided(&state, decision, spliced)?;
    if let Some(message) = announced {
        state.context.notices.report(
            EventKind::GatewayRequestRouted,
            EventSeverity::Info,
            message,
        );
    }
    Ok((route, ran_on))
}

/// The scan, the table and the plan of one request, on a blocking thread, over copies of the bytes
/// and of the view (both are refcounted, no body is copied to get there); they take no lock and
/// allocate no second body. The `Plan` is the size of the copy the caller is offered, and the
/// thread it all ran on comes back for the test that names it.
async fn plan_route(
    view: &Arc<RoutingView>,
    context: &ConnectionContext,
    parts: &RequestParts,
    bytes: &Bytes,
    wake: Option<String>,
) -> (Decision, Option<Plan>, std::thread::ThreadId) {
    // Only a body that is JSON has a name to read out of it; every other body of this port is
    // forwarded as it came, answered by the rows of a request that names no model.
    let json = names_a_model(parts, bytes);
    let chat = json && super::routes::canonical(parts.uri.path()) == CHAT_COMPLETIONS;
    let body = bytes.clone();
    let scanned = Arc::clone(view);
    let notices = Arc::clone(&context.notices);
    let routing = context.limits.routing;
    let made = tokio::task::spawn_blocking(move || {
        let ran_on = std::thread::current().id();
        let scan = if json { scan(&body) } else { Scan::default() };
        let decision = match chat_refusal(chat, &scan) {
            Some(why) => Decision::InvalidMessages(why),
            None => decide(&scanned, &scan, wake.as_deref(), routing),
        };
        let plan = match &decision {
            Decision::Forward { id, .. } | Decision::Switch { id, .. } => {
                splice(&scan, id, &notices)
            }
            _ => None,
        };
        (decision, plan, ran_on)
    })
    .await;
    // best effort: a route that died in a panic forwards the body as the client sent it, which is
    // the answer of a gateway that routes nothing.
    made.unwrap_or((Decision::Unrouted, None, std::thread::current().id()))
}

/// The route whose JSON body must carry a list of messages with known roles.
const CHAT_COMPLETIONS: &str = "/v1/chat/completions";

/// Why a chat completion is refused before it is routed: its `messages` are missing, empty, not a
/// list, or hold a message without a known role. A body that cannot be read at all is the
/// table's `Malformed`, and every other route is not checked. A valid body is forwarded untouched.
fn chat_refusal(chat: bool, scan: &Scan) -> Option<&'static str> {
    (chat && !scan.malformed)
        .then(|| scan.messages.refusal())
        .flatten()
}

/// The header that is the control socket's door to the memory preflight override: the
/// `--override` of `ib switch` is honoured by the host, and the client's header on the public
/// port is **ignored until the token gains scopes**: the switch carries
/// `overridden: false` whatever the header says. The header is named here because it is the
/// gateway's own: it is stripped before the request reaches the backend (`backend_request`),
/// the backend is told nothing by it, and no control key rides the body.
pub(super) const OVERRIDE_HEADER: &str = "x-inference-brain-override";

/// The event a routed request is one of, made before the decision is consumed: one a minute, which
/// is what the routing of a busy port puts in the log. A switch is announced as the route it is,
/// and the switch itself is a lifecycle event of its own (`gateway_switched`).
fn announcement(
    decision: &Decision,
    context: &ConnectionContext,
    parts: &RequestParts,
) -> Option<String> {
    match decision {
        Decision::Forward { key, id, .. } => Some(format!(
            "public inference port {} routed {} {} to {key} as {id}",
            context.public,
            parts.method,
            parts.uri.path()
        )),
        Decision::Switch { key, id, .. } => Some(format!(
            "public inference port {} routed {} {} to the switch to {key} as {id}",
            context.public,
            parts.method,
            parts.uri.path()
        )),
        _ => None,
    }
}

/// One request's routing, at the point its decision is made.
struct Routing<'a> {
    /// The view the decision was read from: its rows are the list a refused name gets.
    view: &'a RoutingView,
    /// The body as the client sent it.
    bytes: &'a Bytes,
    context: &'a ConnectionContext,
}

/// The decision turned into what the request gets: the refusal the port answers with, the failure
/// it names, the body it forwards, or the body it forwards *after* a switch. The body is the copy
/// the route made — paid for by the request's own guard ([`paid_splice`]) and built on a blocking
/// thread — or the client's own bytes when the route made none; a refusal is never sent to the
/// backend.
fn decided(
    state: &Routing<'_>,
    decision: Decision,
    spliced: Option<Bytes>,
) -> Result<Route, GatewayError> {
    match decision {
        Decision::Unrouted => Ok(Route::Unrouted),
        Decision::NotFound { name } => Ok(Route::Refused(model_not_found_reply(
            &name,
            &model_list::rows(state.view, model_list::wake_key(state.context).as_deref()),
        ))),
        // R-7: the role routes, and its mode is a mode this model's launch cannot apply. The
        // refusal is the port's own, written before the endpoint is fenced: the pair the catalog
        // states, and nothing of what the client sent.
        Decision::ModeNotApplied { model, mode } => {
            Ok(Route::Refused(mode_not_applied_reply(&model, &mode)))
        }
        Decision::NotServed { name, served } => Err(GatewayError::ModelNotServed { name, served }),
        Decision::DuplicateName => Err(GatewayError::DuplicateModelKey),
        Decision::Malformed => Err(GatewayError::MalformedBody),
        Decision::InvalidMessages(why) => Err(GatewayError::InvalidMessages(why)),
        Decision::VisionUnavailable { model, why } => {
            Err(vision::refuse(state.context, &model, why))
        }
        Decision::Forward {
            key,
            id,
            stream,
            slot,
            name,
            ..
        } => {
            let demand = demanded(state, &key, slot);
            let (body, expectation) = forwarded(state, spliced, &id, stream);
            // The decision is bound to the epoch the view was read from: a gateway
            // switch that fences the endpoint between the read and the admission is caught
            // by the admission, which refuses the stale decision and re-routes the next.
            Ok(Route::Forward {
                body,
                expectation,
                epoch: state.view.epoch,
                demand,
                name,
            })
        }
        Decision::Switch {
            key,
            id,
            stream,
            mode,
            slot,
            name,
        } => {
            let demand = demanded(state, &key, slot);
            let (body, expectation) = forwarded(state, spliced, &id, stream);
            Ok(Route::Switch {
                name,
                body,
                target: SwitchTarget {
                    public: state.context.public,
                    model_key: key,
                    // The mode the request's role asked for, on its way to the launch the host
                    // starts (R-7). Nothing of the client's text is in it: the role's name is
                    // resolved to the catalog's pair.
                    mode,
                    // The public port ignores the override header: the host is
                    // asked with the control socket's own door closed. The lock budget is
                    // the switch's whole bound; the flow lowers it to what is left.
                    overridden: false,
                    lock_budget: state.context.limits.switch_wait,
                },
                expectation,
                demand,
            })
        }
    }
}

/// What the ledger is asked for, read off the row the request was routed to: the shape its slot
/// facts derive, the count they state, and what the client's body said of a slot (R-9).
/// A view with no row for the key — which the table cannot produce, and the type does not prevent
/// — asks for no limit.
fn demanded(state: &Routing<'_>, key: &str, slot: SlotPin) -> Demand {
    state
        .view
        .row(key)
        .map_or(Demand::unbounded(), |model| Demand::of(model, slot))
}

/// The slot of one admitted request, taken after the gate gave it its ticket (R-9). A request with
/// no ticket is no inference at all, and a launch that names no slot count is no limit: both come
/// back as `None`, and nothing is written into their bodies. The claim carries the gate's ticket,
/// which is the order of the ledger's line and the permit the ledger polls so that a
/// request whose launch moved on ends at once, the way the gate ends it.
pub(super) async fn claim(
    context: &ConnectionContext,
    permit: Option<&RequestPermit>,
    demand: Demand,
) -> Result<Option<Ticket>, GatewayError> {
    let Some(permit) = permit else {
        return Ok(None);
    };
    let at = Claim {
        public: context.public,
        epoch: permit.epoch(),
        ticket: permit.ticket(),
        demand,
        limits: context.limits,
    };
    context.slots.claim(&at, permit, &context.notices).await
}

/// The body the backend gets for a routed request, and the id its answer has to name: the copy the
/// route made, charged and built on the blocking thread, and the client's own bytes when it made
/// none. A request that asked for a stream is never read by the gateway, and so its answer is never
/// verified: its frames reach the client as the backend sent them.
fn forwarded(
    state: &Routing<'_>,
    spliced: Option<Bytes>,
    id: &str,
    stream: bool,
) -> (Bytes, Option<Expectation>) {
    let body = spliced.unwrap_or_else(|| state.bytes.clone());
    let expectation = (!stream).then(|| Expectation {
        routed: id.to_owned(),
        notices: Arc::clone(&state.context.notices),
    });
    (body, expectation)
}

/// The edit one routed request makes to the body the backend gets: the place of the `model` value
/// the scan read, and the JSON text of the id the routed backend serves. The new body is not built
/// where the plan is made, and it is not built before it is paid for: [`paid_splice`] reserves the
/// plan's [`cost`](Plan::cost) as a guard the request owns, on the async side, and only then does
/// [`Plan::apply`] make the one copy, on the blocking thread the guard travels into. A splice that
/// allocated before it charged hands a client memory the limit had already refused, a splice that
/// built the body member by member allocates many times the body for a charge of one copy of it,
/// and a charge taken on a thread the request does not own is kept by the budget when the client
/// walks away.
struct Plan {
    /// The span of the `model` value's own text, as the scan recorded it.
    at: Range<usize>,
    /// The JSON text that replaces it: the routed id, quoted and escaped as JSON spells it.
    value: String,
}

impl Plan {
    /// The bytes the copy costs: the body it copies, and the value that goes into it. This is the
    /// charge the budget is asked for, and it is never less than the allocation, which is the body
    /// with one span of it replaced.
    fn cost(&self, body: &Bytes) -> usize {
        body.len().saturating_add(self.value.len())
    }

    /// The one copy: `body` up to the span, the new value, and `body` behind it. Every other byte
    /// of the request — the order of the keys, the blank space, the escapes of the values — is the
    /// client's and is written out as it came.
    fn apply(&self, body: &Bytes) -> Bytes {
        let capacity = body
            .len()
            .saturating_sub(self.at.len())
            .saturating_add(self.value.len());
        let mut text = Vec::with_capacity(capacity);
        text.extend_from_slice(&body[..self.at.start]);
        text.extend_from_slice(self.value.as_bytes());
        text.extend_from_slice(&body[self.at.end..]);
        Bytes::from(text)
    }
}

/// The copy a splice is about to make pays for itself before a byte of it exists: on the async
/// side, in the request's own future, the budget is asked for the body it copies and the value
/// written into it, on top of what the request's reservation already holds, and a request the
/// budget cannot pay for is refused with the copy never allocated. The answer of that asking is an
/// owned [`Reservation`] guard, not a count of bytes: it travels into the blocking step that makes
/// the copy and comes back out of it, so the bytes it took — and the share of the address that
/// sent the body — leave with the request on every path it ends by: answered, refused, and
/// **dropped at the `.await`**, which is what a client that resets its connection does to a route
/// in flight. A charge taken outside a guard, on a thread the request does not own, is kept by the
/// budget for the life of the gateway when that future dies.
///
/// The copy still runs on a blocking thread, which is the rule the whole route keeps: no async
/// worker builds a second body.
async fn paid_splice(
    plan: Option<Plan>,
    body: &Bytes,
    budget: &Arc<BodyBudget>,
    peer: Option<IpAddr>,
    reservation: &mut Reservation,
) -> Result<Option<Bytes>, GatewayError> {
    let Some(plan) = plan else {
        return Ok(None);
    };
    // The whole charge, asked for here, where the request owns what it is given.
    let charge = budget.reserve_for(plan.cost(body), peer)?;
    let bytes = body.clone();
    #[cfg(all(test, unix))]
    let gate = Arc::clone(budget);
    let made = tokio::task::spawn_blocking(move || {
        // The budget's gate, for a test that needs the copy *standing*: charged and not yet
        // allocated. In the ordinary gateway nothing is installed here and this waits on nothing.
        #[cfg(all(test, unix))]
        gate.stand_still_before_the_copy();
        let applied = plan.apply(&bytes);
        (charge, applied)
    })
    .await;
    Ok(match made {
        // best effort: a copy that died on the blocking thread took its guard with it, and the
        // body the client sent goes to the backend as it came.
        Err(_) => None,
        Ok((charge, applied)) => {
            // The guard's bytes are the request's to hand back from here on.
            reservation.adopt(charge);
            Some(applied)
        }
    })
}

/// The plan for the body the backend gets: the routed id written over the `model` value the scan
/// read, in the one copy [`Plan::apply`] makes. `None` when no copy is to be made: a body that named
/// no model, and one that already named the id the routed backend serves, go to the backend as the
/// client sent them — the gateway rewrites a `model` that is there and invents none, which is what
/// keeps the body of a request byte for byte on the wake of a sleeping model and on the launch that
/// follows. A body whose `model` has no place the port can write — bytes that are not UTF-8 text,
/// an id that is not a JSON string — is the client's own name all the way to the backend, once in
/// the log: the answer of that request is checked against the routed id, which is where it shows.
fn splice(scan: &Scan, id: &str, notices: &Notices) -> Option<Plan> {
    let named = scan.model.as_deref()?;
    if named == id {
        return None;
    }
    match (scan.model_at.clone(), serde_json::to_string(id)) {
        (Some(at), Ok(value)) => Some(Plan { at, value }),
        _ => {
            notices.report(
                EventKind::GatewayRequestRouted,
                EventSeverity::Warn,
                format!(
                    "a request routed to the model served as {id} has a body the gateway cannot \
                     rewrite: it went to the backend as the client sent it"
                ),
            );
            None
        }
    }
}

/// The length the forwarded request's head declares, kept in step with a body the route spliced:
/// the backend reads a body by the length its head names, so a head of the old length would cut
/// the new body short. A request that came chunked names no length, and hyper frames it again.
pub(super) fn keep_length(parts: &mut RequestParts, body: &Bytes) {
    if parts.headers.contains_key(CONTENT_LENGTH) {
        let length = u64::try_from(body.len()).unwrap_or(u64::MAX);
        parts
            .headers
            .insert(CONTENT_LENGTH, HeaderValue::from(length));
    }
}

/// The machinery an answer is relayed through while the gateway reads it: the request's place on
/// the model, the slot of it the ledger holds, the task driving the backend connection, and the
/// conversation the host prepared.
pub(super) struct Relay {
    pub(super) permit: Option<RequestPermit>,
    /// The slot this request holds, given back with the answer: the verified path reads the
    /// backend's body to its end before it releases anything (R-9).
    pub(super) slot: Option<Ticket>,
    pub(super) driver: tokio::task::JoinHandle<()>,
    pub(super) completion: Option<Completion>,
    /// The request's count, finished with the answer the client gets (`counters`).
    pub(super) meter: Option<RequestMeter>,
}

/// The answer of a routed request that asked for one answer, read whole and verified: the
/// backend's own bytes when its `model` is the routed id, and a 502 `identity_mismatch` beside a
/// warning in the event log when it names another.
///
/// Nothing reaches the client before the answer has been read: an answer that contradicts the
/// route is refused, not partly delivered. The backend's body is drained to its end, so the place
/// on the model is released when the backend has finished, which is the rule the streaming path
/// keeps for every response. A body that ends in a transport error makes that place uncertain, as
/// it does on the streaming path, and the answer the client gets is the gateway's own failure.
pub(super) async fn verified(
    answer: Response<Incoming>,
    expectation: Expectation,
    relay: Relay,
) -> Result<Response<ProxyBody>, GatewayError> {
    let Relay {
        permit,
        slot,
        driver,
        completion,
        meter,
    } = relay;
    let (parts, mut incoming) = answer.into_parts();
    let bytes = match read_answer(&mut incoming, permit.as_ref()).await {
        Ok(bytes) => bytes,
        Err(error) => {
            driver.abort();
            return Err(error);
        }
    };
    driver.abort();
    let routed = expectation.routed.clone();
    let scanned = {
        let bytes = bytes.clone();
        tokio::task::spawn_blocking(move || scan(&bytes))
            .await
            // best effort: a scan that died names no model, and names no mismatch
            .unwrap_or_default()
    };
    let response = match scanned.model.filter(|name| name != &routed) {
        Some(answered) => {
            let answered = echoed(&answered);
            expectation.notices.record(
                EventKind::GatewayRequestRouted,
                EventSeverity::Warn,
                format!("a request routed as {routed} was answered as {answered}"),
            );
            let mismatch = GatewayError::IdentityMismatch { answered, routed };
            reply(
                502,
                &serde_json::json!({
                    "error": error_object(GatewayCode::IdentityMismatch, &mismatch.to_string()),
                }),
            )
        }
        None => {
            // A mismatch above drops the meter unfinished: the client got a 502, a failed request.
            count_answer(meter, &bytes);
            Response::from_parts(
                parts,
                Full::new(bytes)
                    .map_err(|never| match never {})
                    .boxed_unsync(),
            )
        }
    };
    released(permit, slot, completion).await;
    Ok(response)
}

/// The whole body of the backend's answer, to the byte its `Content-Length` promised: one buffer,
/// filled as the frames arrive, so the gateway holds the answer once and not twice. The permit is
/// kept for all of it, and a body that ends in a transport error makes it uncertain, as the
/// streaming relay does.
async fn read_answer(
    incoming: &mut Incoming,
    permit: Option<&RequestPermit>,
) -> Result<Bytes, GatewayError> {
    let mut answer: Vec<u8> = Vec::new();
    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(|error| {
            if let Some(permit) = permit {
                permit.uncertain("backend response ended with transport error; automatic unload blocked until explicit launch");
            }
            GatewayError::backend_request(error)
        })?;
        if let Some(data) = frame.data_ref() {
            answer.extend_from_slice(data);
        }
    }
    Ok(Bytes::from(answer))
}

/// The request is answered and the backend is done: the place on the model goes back, and the
/// host completes what it prepared for the request. This is the tail of the streaming path's
/// `ResponseDrain`, run here because this path has no drain task of its own: the verified path
/// releases its place when the backend has finished and the answer is in the gateway's hands,
/// which is before the client has read it, and it waits for nothing downstream.
async fn released(
    permit: Option<RequestPermit>,
    slot: Option<Ticket>,
    completion: Option<Completion>,
) {
    let epoch = permit
        .as_ref()
        .filter(|permit| permit.is_current())
        .map(|permit| permit.epoch());
    drop(permit);
    drop(slot);
    let Some(Completion { host, prepared }) = completion else {
        return;
    };
    let Some(host) = host.upgrade() else {
        return;
    };
    let Some(epoch) = epoch else { return };
    // best effort: a panic in the host hook must not fail a response that was already delivered
    let _ = tokio::task::spawn_blocking(move || host.complete_context(epoch, &prepared)).await;
}

/// The permit of an inference request, which waits for its turn; any other request has none.
/// The gate is asked first: a refusal it carries — a fenced switch, a lease, a stop — is the
/// word of this request, and a fence answers `model_switching` to every name. A
/// `Forward` decision is bound to the launch epoch it was read from: when the gate has
/// moved on under the decision — a switch fenced the endpoint and its launch landed in the gap
/// between the body and this admission — the ticket's own epoch says so, the request is refused
/// with the authority word, and the client's next request re-routes on the new view.
pub(super) fn admit(
    method: &hyper::Method,
    path: &str,
    public: Port,
    admission: &Hibernation,
    epoch: Option<u64>,
) -> Result<Option<RequestPermit>, GatewayError> {
    if !is_inference(method.as_str(), path) {
        return Ok(None);
    }
    let permit = admission.admit(public)?;
    if epoch.is_some_and(|epoch| permit.epoch() != epoch) {
        return Err(moved_past(admission));
    }
    Ok(Some(permit))
}

/// The answer to a decision read from a view the gate has moved past. While the launch that moved
/// it is still coming up (`Loading`, `Waking`: a switch stopped the old model and has not published
/// the new one) the port is switching, and the request hears the switch's own 503
/// `model_switching` with its `Retry-After`; a request that names no model is one of these. Once
/// that launch serves, the decision is only stale and says `stale_authority`.
pub(super) fn moved_past(admission: &Hibernation) -> GatewayError {
    match (admission.phase(), admission.target()) {
        (Phase::Loading | Phase::Waking, Some(target)) => GatewayError::ModelSwitching {
            model: target.command.model_key,
        },
        _ => GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting),
    }
}

/// The gate's turn of one admitted request: the queue and readiness bound and its pace are this
/// gateway's limits, so a test lowers them instead of waiting out a launch. The turn is taken
/// **before** the slot ledger's place: the ledger then numbers no request the gate has
/// not started, and a request that waits for a slot is one the gate counts as running, so the
/// serial native-cache rule and the `uncertain` accounting never under-count.
pub(super) async fn take_turn(
    permit: Option<&mut RequestPermit>,
    context: &ConnectionContext,
) -> Result<(), GatewayError> {
    let Some(permit) = permit else {
        return Ok(());
    };
    // A wait on a wake is watched as a switch is (`wake_backoff`).
    let mut watch = WakeWatch::of(context);
    let waited = wait_for_turn(
        permit,
        &context.host,
        context.limits.queue_timeout,
        context.limits.poll_interval,
        &mut watch,
    )
    .await;
    waited.map_err(|error| watch.after(error))
}

/// The conversation the host prepares for a request that has its gate turn and its place in the
/// ledger's line, from the body those two wrote; the completion finishes it once the response is
/// delivered. It asks the gate for nothing but the epoch its answer belongs to: the turn is
/// [`take_turn`], taken before this, and the permit is only read here.
///
/// The body's own reservation is the handle the host's peak is charged to ([`ContextRequest::room`],
/// BC-13): the counted peak of the parse is taken on top of the body's bytes, against the same cap
/// and the same share of the address, and each part is given back at the end of the thing it pays
/// for. The host asks for that room only when it will build the tree, after its launch and caching
/// decision, and a request the archive does not serve is charged as its body and
/// nothing more. No room is the 503 of a full budget — the request is not forwarded, the host
/// parses nothing, and the gate's activity is left as it was.
///
/// The blocking step owns a clone of the body, and a `spawn_blocking` step is not cancelled by the
/// death of the future that asked for it: the client can reset its connection while this thread
/// stands at the lifecycle lock, and then the request's own reservation is given back with the
/// future while the bytes are still held. So the step carries a guard of its own for the body's
/// bytes, taken before the hop and dropped with the buffer (I-5). The body of a request being
/// prepared is therefore charged **twice** for the length of that step — once by the request, once
/// by the thread that holds it — and the pair is given back in the order the memory leaves.
pub(super) async fn prepare_context(
    permit: &RequestPermit,
    context: &ConnectionContext,
    parts: &hyper::http::request::Parts,
    body: &Bytes,
    reservation: &Reservation,
) -> Result<Option<Completion>, GatewayError> {
    let host = &context.host;
    let owner = host.upgrade().ok_or(GatewayError::HostStopped)?;
    let caller_id = parts
        .headers
        .get("x-inference-brain-conversation-id")
        .map(|value| value.to_str().map(str::to_owned))
        .transpose()
        .map_err(|_| GatewayError::InvalidConversationHeader)?;
    let request = ContextRequest {
        path: parts.uri.path().to_string(),
        conversation_id: caller_id,
        body: body.clone(),
        epoch: permit.epoch(),
        admission: context.admission.clone(),
        allowance: reservation.allowance(),
    };
    // The bytes this thread is about to own, charged by this thread: a request whose future is
    // dropped at the `.await` below gives its own reservation back, and the body the host is
    // holding must not go uncharged with it.
    let held = context.budget.reserve_for(body.len(), context.body_peer)?;
    let prepared = tokio::task::spawn_blocking(move || {
        let answer = {
            // The body leaves this scope first, so the charge of these bytes is given back after
            // the last byte of them is dropped.
            let request = request;
            owner.prepare_context(&request)
        };
        drop(held);
        answer
    })
    .await
    .map_err(|e| GatewayError::Internal(Cause::new(e)))??;
    if !permit.is_current() {
        return Err(AdmissionError::CancelledByAuthority.into());
    }
    let has_conversation = prepared.conversation().is_some();
    Ok(has_conversation.then(|| Completion {
        host: host.clone(),
        prepared,
    }))
}

/// The turn and the readiness behind it: `timeout` is the bound of the wait, `poll` the pace it is
/// asked at, and both are this gateway's limits, so a test lowers them instead of waiting out a
/// launch.
pub(super) async fn wait_for_turn(
    permit: &mut RequestPermit,
    host: &Weak<dyn GatewayHost>,
    timeout: Duration,
    poll: Duration,
    watch: &mut WakeWatch<'_>,
) -> Result<(), GatewayError> {
    let waiting = Instant::now();
    loop {
        if waiting.elapsed() > timeout {
            return Err(GatewayError::QueueTimedOut);
        }
        watch.before_wait(permit)?;
        if let Some(target) = permit.claim_wake()? {
            let owner = host.upgrade().ok_or(GatewayError::HostStopped)?;
            let epoch = permit.epoch();
            tokio::task::spawn_blocking(move || owner.wake_hibernated(target, epoch))
                .await
                .map_err(|e| GatewayError::Unavailable(Cause::new(e)))??;
        }
        let owner = host.upgrade().ok_or(GatewayError::HostStopped)?;
        owner.refresh_readiness();
        if permit.try_start()?.is_some() {
            return Ok(());
        }
        tokio::time::sleep(poll).await;
    }
}
