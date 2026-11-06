//! `[settings].gateway_routing = "loaded"` in the routing table: the model this port answers for
//! serves whatever name the request carries.
//!
//! A client that learns its model name somewhere else than from the model that runs (a harness
//! that switches models through the control socket and names one from the catalog's list) is
//! answered like a single-model server answers: by the model that runs, or by the sleeping one
//! the launch gate would wake. The name is never a switch, a refusal or a 404 — a key, an alias, a
//! served id, a role, a name of another model of the catalog and a name the catalog has no row
//! for are all the same ask — and a role's mode is not applied: nothing restarts for a name.
//!
//! What stays is what is not about the name: a body that cannot be read, a body that names a
//! model twice, and a gateway nobody has published to are the rows of every routing word
//! ([`unreadable`]); the gate's own answers (the 503 of a stopped, leased or shutting-down daemon)
//! come from the admission and are not touched. With nothing running and nothing to wake there is
//! no model to serve: the request is forwarded as it came, which is the gate's 503. The body the
//! backend gets names the id the model that runs serves, and its answer is verified against it,
//! as for every routed request.
//!
//! A request whose name is none of the served model's is counted by the day's figures under the
//! name it sent, as every request is (`role_usage`), and said once in the event log for each
//! distinct name ([`say_other_name`]), never once per request.

use super::super::ConnectionContext;
use super::decide::{Decision, forwarding, unreadable};
use super::scan::Scan;
use crate::protocol::routing::{RoutingModel, RoutingView};
use crate::telemetry::{EventKind, EventSeverity};

/// The decision of a `loaded` port: the model it answers for, whatever the name. `wake` is the
/// key of the model the launch gate would wake while none is loaded.
pub(super) fn decide(view: &RoutingView, scan: &Scan, wake: Option<&str>) -> Decision {
    if let Some(decision) = unreadable(view, scan) {
        return decision;
    }
    let Some(model) = view.answering(wake) else {
        // Nothing runs and nothing would wake: the request goes to the gate as it came, and the
        // gate says why there is no model (a stop, a lease, a model that failed).
        return Decision::Unrouted;
    };
    let other_name = scan
        .model
        .as_deref()
        .is_some_and(|name| !is_a_name_of(view, model, name));
    forwarding(model, scan, other_name)
}

/// Whether `name` is one of the names `model` answers to: its key, an alias, its served id or one
/// of its roles — read the way the table of a `route` port reads them — and a **family name** (a
/// served id several rows share) when the model is one of the family.
fn is_a_name_of(view: &RoutingView, model: &RoutingModel, name: &str) -> bool {
    let family = view.served_family(name);
    if family.len() > 1 {
        return family.iter().any(|member| member.key == model.key);
    }
    view.resolve(name)
        .is_some_and(|resolved| resolved.model.key == model.key)
}

/// Says in the event log that this port serves a name that is none of its model's, once for each
/// distinct name a gateway sees (the cut of the name is the identity, and the names kept are
/// bounded: see `Notices::say_once`). A decision of any other kind says nothing.
pub(super) fn say_other_name(decision: &Decision, context: &ConnectionContext) {
    let Decision::Forward {
        key,
        id,
        name,
        other_name: true,
        ..
    } = decision
    else {
        return;
    };
    let public = context.public;
    context.notices.say_once(
        name,
        EventKind::GatewayRequestRouted,
        EventSeverity::Info,
        |cut| {
            format!(
                "public inference port {public} serves a request that names {cut} with {key} as {id}: this port answers for the model that runs under any name"
            )
        },
    );
}
