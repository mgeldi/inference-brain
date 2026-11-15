//! The routing decision table: the view, the scan of the body, and the model the port would
//! wake, turned into what one request does next.
//!
//! Pure over values: [`decide`] takes no lock, reads nothing, and runs on a blocking thread;
//! [`Decision`] is the table's answer (the rows of `docs/control-api.md`) and [`Route`] what the
//! request gets from it — a body to forward, a switch to make, a refusal, or nothing to route.
//! A name of the client's own that a refusal repeats is cut by [`echoed`], where the decision is
//! made, so that no later step can echo more of it.

use super::super::ProxyBody;
use super::super::error::NoVision;
use super::super::notices::Notices;
use super::super::slots::{Demand, SlotPin};
use super::scan::Scan;
use super::vision::refuse_images;
use super::{is_json, loaded, within_cap};
use crate::config::GatewayRouting;
use crate::protocol::routing::{RoutingModel, RoutingView, SwitchTarget};
use hyper::Response;
use hyper::body::Bytes;
use hyper::header::CONTENT_LENGTH;
use hyper::http::response::Parts as ResponseParts;
use std::sync::Arc;

/// The most of the client's own text a refusal repeats back. The name a request sent is the
/// information a client needs to see; the rest of it is bytes the client already has.
const ECHO_MAX: usize = 128;

/// The client's text as the gateway echoes it: at most [`ECHO_MAX`] characters, and an ellipsis
/// when it was longer. Every name a request carries is client-controlled and unbounded, and a
/// refusal that quotes it must not double its size on the way out. The models document answers a
/// name read out of the path with the same cut (`model_list::document`).
pub(in crate::inference_gateway) fn echoed(text: &str) -> String {
    if text.chars().count() <= ECHO_MAX {
        return text.to_owned();
    }
    let head: String = text.chars().take(ECHO_MAX).collect();
    format!("{head}\u{2026}")
}

/// What the view, the request's own fields, and the model the port would wake say to do with one
/// request. This is the decision table of `docs/control-api.md`, applied once per inference
/// request. A name of the client's own that a refusal repeats is cut by [`echoed`] where the
/// decision is made, so that no later step can echo more of it. The client's preflight override
/// header is not read here: the public port ignores it.
pub(super) enum Decision {
    /// Send the request to this model: the key it resolved to, and the id its backend serves. A
    /// request that named no model is routed to the model this port answers for, and the name the
    /// client sent, if any, is in the scan the splice reads.
    Forward {
        key: String,
        id: String,
        stream: bool,
        /// What the body said of a slot, read at the edge and carried to the ledger.
        slot: SlotPin,
        /// The name the request carried, as the table routed by it: a role name when a role asked,
        /// the key, alias or served id when the client sent one of those, and the key of the model
        /// this port answers for when it sent none. The day's figures count under it (`role_usage`).
        name: String,
        /// Whether the name the client sent is no name of this model: only a port with
        /// `[settings].gateway_routing = "loaded"` forwards such a request, and says so.
        other_name: bool,
    },
    /// A name the catalog has, and not the model this port answers for: switch the endpoint to
    /// it. `key` is the catalog key it resolved to — never the client's text — and `id` the
    /// served id the answer has to name. The client's header is not read: the public port
    /// ignores the preflight override, and the switch carries the gateway's own drain
    /// bound as the host's lock budget. The ticket is taken after the switch lands, so the
    /// fence cancels nothing: the request that triggered the switch is admitted under the launch
    /// it made, and a ticket queued when the fence landed waits for the switch's outcome.
    Switch {
        key: String,
        id: String,
        stream: bool,
        /// What the body said of a slot, read at the edge and carried to the ledger.
        slot: SlotPin,
        /// The mode the request's **role** asked for, carried to the host so the launch it starts
        /// runs in it (R-7). A key, an alias and a served id ask for no mode.
        mode: Option<String>,
        /// The name the request carried, as `Forward`'s: the switch of the day names it as the
        /// role that caused it (`role_usage`). Never part of what the host is asked for.
        name: String,
    },
    /// A name the catalog has and `[settings].gateway_routing = "fixed"` keeps this port from
    /// switching to: 409 `model_not_served`, naming the catalog's key the name resolved to and the
    /// key of the model this port answers for (`None` while none is loaded and none would wake).
    /// Nothing is fenced, stopped or started for it, and the client's text is not echoed.
    NotServed {
        name: String,
        served: Option<String>,
    },
    /// A role whose mode this model's launch cannot apply: 409 `mode_not_applied`, naming the
    /// model and the mode — the catalog's words, never the client's. The name routes, the mode
    /// does not, and the port starts nothing on an ask it cannot keep (R-7).
    ModeNotApplied { model: String, mode: String },
    /// A name this port has no row for: 404, with the public list beside it.
    NotFound { name: String },
    /// The body names a model more than once at its top level: 400. Which of them the client meant
    /// is not the gateway's to guess, and the splice and the backend would read different ones.
    DuplicateName,
    /// The top level of a body the port reads names out of could not be read: 400. The gateway has
    /// no name to route, and forwarding to the model it happens to have answers a request nobody
    /// sent. A body the port does not read a name out of is never this: it names no model.
    Malformed,
    /// A chat completion whose `messages` an engine would answer with invented text: 400
    /// `invalid_request` with the sentence that says why.
    InvalidMessages(&'static str),
    /// The request carries a picture, and the model it would be forwarded or switched to states
    /// that it reads none: 400 `vision_unavailable`, naming the catalog's key. Nothing is
    /// forwarded and no switch is started for it (`routing::vision`).
    VisionUnavailable { model: String, why: NoVision },
    /// The view has no rows: a gateway nobody has published to. The body goes to the launch as the
    /// client sent it.
    Unrouted,
}

/// The decision for one request under the catalog's routing word. `route` is the table as it is;
/// `fixed` turns the table's one answer that moves the endpoint, the switch, into a refusal and
/// leaves every other row alone: a name the model that runs answers is forwarded, an unknown name
/// is a 404, a body that cannot be read is a 400 (`[settings].gateway_routing`). `loaded` leaves
/// the table aside: the model this port answers for serves whatever name the request carries
/// ([`loaded`]).
pub(super) fn decide(
    view: &RoutingView,
    scan: &Scan,
    wake: Option<&str>,
    routing: GatewayRouting,
) -> Decision {
    let decision = if routing == GatewayRouting::Loaded {
        loaded::decide(view, scan, wake)
    } else {
        match (routing, table(view, scan, wake)) {
            (GatewayRouting::Fixed, Decision::Switch { key, .. }) => Decision::NotServed {
                name: key,
                served: view.answering(wake).map(|answers| answers.key.clone()),
            },
            (_, decision) => decision,
        }
    };
    // Whichever table decided, a picture is not sent to a model that reads none.
    refuse_images(view, scan, decision)
}

/// The rows of the table that read no name: a body that cannot be read, a body that names a model
/// twice, and a gateway nobody has published to. They are the same under every routing word.
pub(super) fn unreadable(view: &RoutingView, scan: &Scan) -> Option<Decision> {
    if scan.malformed {
        return Some(Decision::Malformed);
    }
    if scan.models > 1 {
        return Some(Decision::DuplicateName);
    }
    // A gateway nobody has published to knows no models, and has no list to answer a name
    // with: it forwards what it received, which is what it did before routing.
    view.is_empty().then_some(Decision::Unrouted)
}

fn table(view: &RoutingView, scan: &Scan, wake: Option<&str>) -> Decision {
    if let Some(decision) = unreadable(view, scan) {
        return decision;
    }
    let target = view.answering(wake);
    // A request that names no model is the model this port answers for: the one that is loaded,
    // and while none is, the catalog's default, which the table then answers the same way it
    // answers a name the client sent.
    let Some(named) = scan.model.as_deref().or_else(|| {
        target
            .map(|answers| answers.key.as_str())
            .or(view.default.as_deref())
    }) else {
        return Decision::Unrouted;
    };
    // A served id several rows share is a **family name**: it names no row on its own,
    // and the table answers it by the model that runs.
    let family = view.served_family(named);
    if family.len() > 1 {
        return family_route(view, target, &family, scan);
    }
    let Some(resolved) = view.resolve(named) else {
        return Decision::NotFound {
            name: echoed(named),
        };
    };
    let model = resolved.model;
    // A role's mode is a mode of the model the role names, and the row states the names that
    // model applies (R-7). The catalog checked the pair when it was read, and the view is what
    // the port can answer from on its own: a mode the row cannot apply is refused here, before a
    // fence, a drain and a lifecycle step find out the same thing.
    if let Some(mode) = resolved.mode.filter(|mode| !model.applies_mode(mode)) {
        return Decision::ModeNotApplied {
            model: model.key.clone(),
            mode: mode.to_owned(),
        };
    }
    // A role asking a mode the launch does not run means a model this port does not answer for
    // yet: the switch that carries the mode is what makes the pair the request asked for true.
    let asks_another_mode = resolved.mode.is_some_and(|mode| !model.runs_mode(mode));
    if target.is_some_and(|answers| answers.key == model.key) && !asks_another_mode {
        return forward(model, scan);
    }
    // A routable name the port does not answer for is the switch: the endpoint moves to
    // that model, and this request is served by it.
    Decision::Switch {
        key: model.key.clone(),
        id: model.served_model_id.clone(),
        stream: scan.stream == Some(true),
        slot: scan.slot,
        mode: resolved.mode.map(str::to_owned),
        name: routed_name(scan, model),
    }
}

/// The name the day's figures count a request under: what the client sent as `model`, and the key
/// of the model this port answers for when it sent none. A name that resolved is a name the
/// catalog has (a key, an alias, a served id, a role), so this is no free text of a client.
fn routed_name(scan: &Scan, model: &RoutingModel) -> String {
    scan.model.clone().unwrap_or_else(|| model.key.clone())
}

/// The route of a **family name**: served by the model this port answers
/// for — the one that runs, or the sleeping one it would wake — when that model is one of the
/// rows sharing the id, with **no switch and no mode change**: every row of the family answers
/// under the shared id, so the name the client sent is already the id the launch verifies its
/// answer against. When the model that runs is outside the family, the name resolves to the
/// family's **preferred member** — the row that aliases the id — in place of the
/// catalog's default, and to the default itself when no member aliases the id and it shares
/// the id: the switch of BC-03, carrying no mode, which is what a served id always asks. When
/// neither answers, the family names no request this port can take: the 404, with the public
/// list beside it.
fn family_route(
    view: &RoutingView,
    target: Option<&RoutingModel>,
    family: &[&RoutingModel],
    scan: &Scan,
) -> Decision {
    // The member is chosen by the rule the list shows the id with (`RoutingView::family_answer`):
    // the model that runs, else the preferred member, else the default if it shares.
    let Some(answers) = view.family_answer(family, target) else {
        // The family's own id is the catalog's word for the refused name; the client sent it.
        let id = family
            .first()
            .map_or("", |member| member.served_model_id.as_str());
        return Decision::NotFound { name: echoed(id) };
    };
    if target.is_some_and(|runs| runs.key == answers.key) {
        forward(answers, scan)
    } else {
        switch_to(answers, scan)
    }
}

/// The switch a family name takes, carrying no mode: a key, an alias and
/// a served id ask for none, and the launch that lands serves the request in the mode its
/// own launch states.
fn switch_to(model: &RoutingModel, scan: &Scan) -> Decision {
    Decision::Switch {
        key: model.key.clone(),
        id: model.served_model_id.clone(),
        stream: scan.stream == Some(true),
        slot: scan.slot,
        mode: None,
        name: routed_name(scan, model),
    }
}

fn forward(model: &RoutingModel, scan: &Scan) -> Decision {
    forwarding(model, scan, false)
}

/// The forward of a request to `model`; `other_name` says that the name the client sent is none
/// of the model's, which only a `loaded` port forwards.
pub(super) fn forwarding(model: &RoutingModel, scan: &Scan, other_name: bool) -> Decision {
    Decision::Forward {
        key: model.key.clone(),
        id: model.served_model_id.clone(),
        // The request's silence is one answer, not a stream of them.
        stream: scan.stream == Some(true),
        slot: scan.slot,
        name: routed_name(scan, model),
        other_name,
    }
}

/// What the gateway does with a request once its body is in: the body to forward, a refusal to
/// answer, and the id the answer of a forwarded request has to name.
pub(in crate::inference_gateway) enum Route {
    /// The body the backend gets, the id its answer has to name (`None` for a request that
    /// asked for a stream, whose answer the gateway never reads), the launch epoch the
    /// decision was read from (`None` for a view with no rows): the admission refuses the
    /// request when the gate has moved on under it — and what the routed row says of the
    /// slots this request asks the ledger for (R-9).
    Forward {
        body: Bytes,
        expectation: Option<Expectation>,
        epoch: Option<u64>,
        demand: Demand,
        /// The name the request carried, as the table routed by it (`Decision::Forward`).
        name: String,
    },
    /// The body the backend gets *after* the endpoint has switched to this model, the switch to
    /// make, the id the answer has to name, and the slot demand of the row it switched to. The
    /// splice is the `Forward` splice of the routed id: the switch changes which launch listens,
    /// not what the request asks for.
    Switch {
        body: Bytes,
        target: SwitchTarget,
        expectation: Option<Expectation>,
        demand: Demand,
        /// The name the request carried: the role the day's switch is attributed to
        /// (`Decision::Switch`). The host is asked for the catalog's pair and nothing of it.
        name: String,
    },
    /// The answer the gateway gives itself for this request; its body is never sent to the backend.
    Refused(Response<ProxyBody>),
    /// Nothing to route: the body goes to the launch as the client sent it.
    Unrouted,
}

/// What the request path makes of one route: the parts to serve a forwarded request with, or the
/// answer the port gives itself (a refusal, whose body never reaches the backend).
pub(in crate::inference_gateway) enum Served {
    /// The parts of the request to forward, in the order the path uses them.
    Forwarded(RouteParts),
    /// The answer the port built for this request.
    Answered(hyper::Response<ProxyBody>),
}

/// The parts of one forwarded request. The `name` is what the day's figures count it under
/// (`role_usage`): the name the request carried as `model`, `None` when the port routed nothing and
/// the model the gate admits for stands in (`counters::admit_metered`).
pub(in crate::inference_gateway) struct RouteParts {
    /// The body the backend gets: the copy the route made, or the client's own bytes for a port
    /// that routes nothing.
    pub body: Bytes,
    /// The id the answer has to name, `None` for a stream the port never reads.
    pub expectation: Option<Expectation>,
    /// The switch to make first, for a name this port does not answer for.
    pub switch: Option<SwitchTarget>,
    /// The epoch the decision rode, `None` for a view with no rows.
    pub epoch: Option<u64>,
    /// What the routed row says of the slots this request asks the ledger for.
    pub demand: Demand,
    /// The name the day's figures count this request under; `None` for a request routed by nothing.
    pub name: Option<String>,
}

impl Route {
    /// Takes the route apart for the request path, with the client's own `fallback` bytes standing
    /// in for a route that made none. `Refused` needs nothing of the body: it is the answer.
    pub(in crate::inference_gateway) fn take(self, fallback: Bytes) -> Served {
        match self {
            Route::Forward {
                body,
                expectation,
                epoch,
                demand,
                name,
            } => Served::Forwarded(RouteParts {
                body,
                expectation,
                switch: None,
                epoch,
                demand,
                name: Some(name),
            }),
            Route::Switch {
                body,
                target,
                expectation,
                demand,
                name,
            } => Served::Forwarded(RouteParts {
                body,
                expectation,
                switch: Some(target),
                epoch: None,
                demand,
                name: Some(name),
            }),
            Route::Unrouted => Served::Forwarded(RouteParts {
                body: fallback,
                expectation: None,
                switch: None,
                epoch: None,
                demand: Demand::unbounded(),
                name: None,
            }),
            Route::Refused(response) => Served::Answered(response),
        }
    }
}

/// The model a routed request's answer has to name, and the log that says when it does not.
pub(in crate::inference_gateway) struct Expectation {
    /// The id the gateway routed to: what the backend was told to answer as.
    pub(super) routed: String,
    pub(super) notices: Arc<Notices>,
}

impl Expectation {
    /// The expectation of a request routed to a model served under `routed`, for a test that sends
    /// a real answer through the machinery of the verified path.
    #[cfg(all(test, unix))]
    pub(in crate::inference_gateway) fn routed_as(routed: &str, notices: &Arc<Notices>) -> Self {
        Self {
            routed: routed.to_owned(),
            notices: Arc::clone(notices),
        }
    }

    /// Whether this answer is one the gateway can hold whole and read: a success whose body is
    /// JSON of a declared length that fits the bytes the gateway reads. A stream, a chunked body
    /// and a refusal of the backend's own are relayed as they come, and are never called a
    /// mismatch: the gateway has no answer to check.
    pub(in crate::inference_gateway) fn applies(&self, parts: &ResponseParts) -> bool {
        let declared = parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        (200..300).contains(&parts.status.as_u16()) && is_json(parts) && within_cap(declared)
    }
}
