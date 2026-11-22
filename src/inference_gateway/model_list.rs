//! `GET /v1/models` is the gateway's own list, and it answers in every phase of the launch.
//!
//! The backend's list is never proxied. The port answers from the routing view
//! (`protocol::routing`), the one catalog knowledge that crosses the `GatewayHost` seam: one row
//! for each served id, then one for each role name, in the catalog's order, derived from the
//! view's facts by [`PublicModelRow::of`] and [`PublicModelRow::listed_as`]. Start at
//! [`own_route`], the port's two answers: [`answer`] and [`document`].
//!
//! The nineteen keys of a row are the public contract, and the row is **derived**, never written:
//! the six private keys of a catalog row (`local_path`, `file`, `backend_program`, `hint`,
//! `performance_history`, `model_ref`) have no field to be written into, so no answer of this port
//! carries a path, a program, a file, a hint, a history or a remote reference (R-2).
//! A row names every id a client can send — the key, its aliases, the id its server reports, the
//! role names that resolve to it — the context it offers (`context_window`, also as
//! `context_length` and `meta.n_ctx`; for Basalt, the per-request limit), its engine kind (`engine`), whether the daemon runs it
//! (`loaded`), the slot facts of its launch, and the second the catalog the view was built from
//! was loaded (`created`, the same number in every row of one publish), with
//! `worker_pool` derived from the catalog's pool token **and** those slot facts (R-10) and
//! `slot_admission` from the same facts, the backend's `pin` declaration and the count the launch
//! **states** (R-9), and `vision` from whether the launch loads a reader (`null` where the engine
//! decides by the model); the token's own word `swarm` is left in the catalog.
//! `owned_by` is the product's word on every row, for every engine.
//!
//! The list is the same rows a refused name is answered with ([`rows`], the `data` of the 404 in
//! `reply`), so a client reads one shape from both. The read is of the cache, not of the host:
//! a cache of this launch answers at once, and a cache of a launch that is gone answers
//! from what it has while the refresh runs behind the answer, so a lifecycle lock held by a long
//! start never holds up this route — which is the call a harness polls while a model loads. The
//! rows of a cache can be old; they can never be wider, because every view of the cache is a view
//! of the same type. `loaded` is as new as the publish the list is read from, so a read in the
//! instant of a switch can show the model that ran a moment ago: it says what the daemon ran when
//! the view was published, and a client that needs the model that **answered** reads it from the
//! request's own answer, which `routing` verifies against the routed id.
//!
//! The subtree below the list is the port's own, in the same reading ([`is_subtree`],
//! [`document`]): `GET /v1/models/{id}` answers **that row** — the same object one entry
//! of the list carries, from the same derivation, and not wrapped in a list — for a name the view
//! resolves as the routing resolves a request's `model`, and every other request of the subtree,
//! and every name the port does not have, is the 404 with the list's pointer under `data`. Nothing
//! under `/v1/models/` reaches a backend, in any phase, whatever its method: a `POST` to the exact
//! list path is the one inference request of this name, and a path below it is not a
//! backend's route.
//!
//! The answer asks for no place in the queue, takes no admission permit and dials no backend: it
//! is the port reading its own state. Locks: the routing cache's leaf, taken for one statement
//! inside `routing::read_list_view`, and nothing else; no guard is held across an `.await`, and
//! nothing is awaited on the host but the bounded wait for a **first** publish (`FIRST_VIEW_WAIT`).

use super::reply::model_not_found_reply;
use super::reply::reply;
use super::routes::canonical;
use super::routing::echoed;
use super::routing::read_list_view;
use super::{ConnectionContext, ProxyBody};
use crate::protocol::routing::{PublicModelRow, RoutingView};
use hyper::{Method, Response};

/// The route this port answers with its own list: a `GET` whose path, read as a backend resolves
/// it, is `/v1/models`, the case **not** the port's own exact word, for the same reason the
/// subtree's prefix is read without regard to case: a backend that folds case would serve
/// `/V1/Models` from the model's own list, and a `GET` of it is this route's. A `POST` to it is an
/// inference request like any other, and any other path is not this one: `/v1/models/x` is the
/// port's own document ([`document`]), and `/models` never was this port's.
pub(super) fn is_list(method: &Method, path: &str) -> bool {
    method == Method::GET && canonical(path).eq_ignore_ascii_case("/v1/models")
}

/// The name part of a subtree path, read the way [`is_subtree`] reads the prefix: the whole of what
/// follows it, `None` for a path that is not of this subtree. A canonical path has no trailing
/// slash, so the name is never empty.
fn subtree_name(path: &str) -> Option<String> {
    let path = canonical(path);
    let head = path.get(..SUBTREE.len())?;
    if head.eq_ignore_ascii_case(SUBTREE) {
        path.get(SUBTREE.len()..).map(str::to_owned)
    } else {
        None
    }
}

/// The whole of the port's own subtree: every path that begins, read as a backend resolves it,
/// under the list path with a name after it. The list path itself is not one of these — a `POST`
/// to it is an inference request — and a canonical path has no trailing slash, so what
/// follows the prefix is never empty. The case of the prefix is **not** the port's own exact word:
/// `routes` answers the lifecycle prefixes of a subtree case-insensitively for the same
/// reason, and a backend that folds case would serve `/V1/Models/x` from the model's own list. A
/// name whose bytes do not break at the prefix's length is no route of this port, as no path of a
/// canonical form can be.
pub(super) fn is_subtree(path: &str) -> bool {
    subtree_name(path).is_some()
}

/// The prefix of the port's own subtree, and the name of the document route beside it.
const SUBTREE: &str = "/v1/models/";

/// The name of the subtree route the client asked for: [`subtree_name`], **whole**. A key, an
/// alias, a served id and a role name of the catalog have no length the catalog bounds, and a name
/// cut before it is resolved is a long alias the port has and does not find. The cut belongs
/// to the 404's text, which echoes what the client sent, at a bounded length.
fn name_of(path: &str) -> String {
    subtree_name(path).unwrap_or_default()
}

/// The document of this port's own subtree, read as its list is read: a `GET` of
/// `/v1/models/{id}` answers **that row** — [`PublicModelRow::of`] of the model the name resolves
/// to, key, alias, served id and role name in that order, exactly as `routing` resolves the
/// `model` of a request — and no wrapper, so a client reads the very object the list carries.
/// Every other request of the subtree, and every name the port has no row for, is the 404 of the
/// routing table: `model_not_found`, and the list's own rows under `data`. The read asks for no
/// place in the queue, dials no backend, and answers in every phase, the closed ones included.
pub(super) async fn document(
    method: &Method,
    path: &str,
    context: &ConnectionContext,
) -> Response<ProxyBody> {
    let view = read_list_view(context).await;
    let name = name_of(path);
    let wake = wake_key(context);
    let row = (method == Method::GET)
        .then(|| view.entry_named(&name, wake.as_deref()))
        .flatten()
        .map(|model| model.public(view.created));
    match row {
        Some(row) => reply(200, &serde_json::json!(row)),
        // The name is resolved whole and echoed cut: a long alias of the catalog is found, and a
        // long name of the client's own is not repeated back at its full length.
        None => model_not_found_reply(&echoed(&name), &rows(&view, wake.as_deref())),
    }
}

/// The routes of this name the port answers **itself**, decided before a request is routed: the
/// list (`is_list`, BC-05 — its own rows in every phase, `Loaded` included, so the backend's list
/// with its paths and programs in it is never proxied here) and everything strictly below it
/// (`is_subtree`). `None` says the path is not this port's own to answer.
pub(super) async fn own_route(
    method: &Method,
    path: &str,
    context: &ConnectionContext,
) -> Option<Response<ProxyBody>> {
    if is_subtree(path) {
        return Some(document(method, path, context).await);
    }
    if is_list(method, path) {
        return Some(answer(context).await);
    }
    None
}

/// The key of the model the launch gate would wake, the one a request that names a sleeping
/// family's id is answered by: a read of the gate, no wait on the host.
pub(super) fn wake_key(context: &ConnectionContext) -> Option<String> {
    context
        .admission
        .target()
        .map(|target| target.command.model_key)
}

/// The public rows of a view: the list the port answers with, and the list a refused name is
/// answered with: **one row for each served id**, in the catalog's order of the first row that
/// reports it, then **one row for each role name**, in the catalog's order of the rows that carry
/// them ([`RoutingView::listed`]). An id that several rows share is listed once, with the facts of
/// the row that serves it now, else of the row the port would route the id to; a role name is
/// listed under its own name with the facts of the row the role routes to, which is the row that
/// carries it, listed under its served id or not. `wake` is [`wake_key`]. Every row is derived
/// from its model and the view's catalog second ([`PublicModelRow::listed_as`]), which is what
/// keeps a key the row has no field for out of every answer of this port.
pub(super) fn rows(view: &RoutingView, wake: Option<&str>) -> Vec<PublicModelRow> {
    view.listed(wake)
        .into_iter()
        .map(|entry| PublicModelRow::listed_as(entry.model, entry.id, view.created))
        .collect()
}

/// The list as the port answers it now: the rows of the newest view in its cache, with no wait on
/// the host. A cache of an older launch is the answer, and the refresh it asks for runs behind the
/// answer (`routing::read_list_view`). A gateway nobody has published to has no rows, and answers
/// the empty list once its bounded wait for a first publish is over.
pub(super) async fn answer(context: &ConnectionContext) -> Response<ProxyBody> {
    let view = read_list_view(context).await;
    reply(
        200,
        &serde_json::json!({"object": "list", "data": rows(&view, wake_key(context).as_deref())}),
    )
}

#[cfg(test)]
mod answering_first_tests;

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod role_entries_tests;

#[cfg(test)]
mod vision_row_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::routing::{ModelRole, RoutingModel};

    /// The route the port answers with its own list, read the way a backend resolves a path: every
    /// spelling of `/v1/models` is this route and a longer path is not. The case is **not** the
    /// port's own exact word, like the subtree's prefix: a backend that folds case
    /// would serve `/V1/Models` from the model's own list, and a `GET` of it is this route's.
    #[test]
    fn the_list_route_is_the_get_of_the_models_path() {
        for path in [
            "/v1/models",
            "/v1/models/",
            "//v1/models",
            "/./v1/models",
            "/v1/x/../models",
            "/%761/models",
            "/V1/models",
            "/V1/MODELS",
            "/v1/MODELS",
        ] {
            assert!(is_list(&Method::GET, path), "{path} is this port's list");
        }
        for path in [
            "/Models",
            "/models",
            "/v1/models/x",
            "/v1/modelsx",
            "/v1/completions",
            "/",
        ] {
            assert!(
                !is_list(&Method::GET, path),
                "{path} is not this port's list"
            );
        }
        // Only a read. A `POST` to this path is an inference request of the port, routed and
        // admitted like any other.
        assert!(!is_list(&Method::POST, "/v1/models"));
        assert!(!is_list(&Method::DELETE, "/v1/models"));
    }

    /// The subtree's prefix is read **without regard to case**, and the name below it is taken
    /// whole (C2, c1-review M-3 and M-4): `/V1/Models/x` is this port's subtree and never a
    /// backend's route, and a name longer than the 404's echo bound reaches the view as the name
    /// the client sent. The cut is the 404's echo, never the resolution.
    #[test]
    fn the_subtree_prefix_ignores_case_and_the_name_is_whole() {
        let long = "q".repeat(400);
        assert_eq!(
            name_of(&format!("/v1/models/{long}")),
            long,
            "the name the port resolves is the client's whole"
        );
        for spelling in ["/V1/Models/x", "/v1/MODELS/x", "/V1/models/x"] {
            assert!(is_subtree(spelling), "{spelling} is this port's subtree");
            assert_eq!(name_of(spelling), "x", "{spelling} names x");
        }
        for path in [
            "/v1/models",
            "/V1/MODELS",
            "/v1/modelsx",
            "/V1/completions/x",
            "/v1/",
        ] {
            assert!(!is_subtree(path), "{path} is not this port's subtree");
        }
        // The echo is the bounded text of the 404, and it is shorter than the name it echoes.
        assert!(echoed(&long).chars().count() < long.chars().count());
    }

    /// The rows are the view's, in the catalog's order, derived from each model's own facts: the
    /// names a client sends, the slot facts of its launch, and the one ability those facts derive.
    /// The empty view — a gateway nobody published to — answers no rows.
    #[test]
    fn the_rows_are_the_view_derived_in_the_catalogs_order() {
        assert!(rows(&RoutingView::default(), None).is_empty());
        let view = RoutingView {
            version: 1,
            epoch: Some(0),
            serving: Some("beta".to_owned()),
            default: None,
            created: 1_700_000_000,
            models: vec![
                RoutingModel {
                    key: "beta".to_owned(),
                    aliases: vec!["b".to_owned()],
                    served_model_id: "served-b".to_owned(),
                    roles: vec![ModelRole::named("fast")],
                    modes: vec![],
                    mode: None,
                    context_window: 2048,
                    parallel_slots: Some(2),
                    slot_context: Some(1024),
                    effective_slots: Some(2),
                    slot_policy: Some("split_evenly".to_owned()),
                    pin: true,
                    engine: crate::backend_kind::BackendKind::LlamaCpp,
                    worker_pool_tag: true,
                    loaded: true,
                    vision: None,
                    is_default: false,
                },
                RoutingModel {
                    key: "alpha".to_owned(),
                    aliases: vec![],
                    served_model_id: "served-a".to_owned(),
                    roles: vec![],
                    modes: vec![],
                    mode: None,
                    context_window: 4096,
                    parallel_slots: None,
                    slot_context: None,
                    effective_slots: None,
                    slot_policy: None,
                    pin: false,
                    engine: crate::backend_kind::BackendKind::LlamaCpp,
                    worker_pool_tag: false,
                    loaded: false,
                    vision: None,
                    is_default: true,
                },
            ],
        };
        let rows = rows(&view, None);
        assert_eq!(
            rows.len(),
            3,
            "the served ids in the catalog's order, then the one role name"
        );
        assert_eq!(
            (rows[2].id.as_str(), rows[2].model_key.as_str()),
            ("fast", "beta"),
            "the role is an entry of its own, with the facts of the row that carries it"
        );
        assert_eq!(rows[2].context_window, 2048);
        assert!(rows[2].loaded);
        assert_eq!(rows[0].model_key, "beta");
        assert_eq!(rows[0].id, "served-b");
        assert_eq!(rows[0].aliases, ["b"]);
        assert_eq!(rows[0].roles, ["fast"]);
        assert_eq!(rows[0].context_window, 2048);
        assert_eq!(rows[0].slot_context, Some(1024));
        assert_eq!(rows[0].slot_policy.as_deref(), Some("split_evenly"));
        assert_eq!(
            rows[0].created, view.created,
            "the row carries the second of the catalog the view was built from (R-M3-27)"
        );
        assert_eq!(
            rows[1].created, view.created,
            "one number for every row of one publish: the list does not stamp per row"
        );
        assert!(
            rows[0].worker_pool,
            "the pool token and a launch of two slots are the ability"
        );
        assert_eq!(rows[1].model_key, "alpha");
        assert_eq!(rows[1].parallel_slots, None);
        assert!(
            !rows[1].worker_pool,
            "a launch that states no count claims nothing"
        );
    }
}
