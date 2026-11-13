//! The routing of the gateway's ports: a view the host publishes lands in the cache and is never
//! replaced by an older one, the async path reads it with no lock kept across an `.await`, and a
//! cache of an earlier launch is refreshed on a blocking thread through the host trait. From a view
//! that has rows, the request's `model` is read (a top-level scan of the scalars the gateway owns,
//! never a body tree, and only for a body that is JSON), resolved to a row — a key, an alias, the
//! id a server reports, and a **role name**, in that order (BC-08) — spliced into the body the
//! backend gets, and answered: 404 with the public list for a name of none of those four, the
//! switch for a routable name this port does not answer for (BC-03) with the role's mode riding it,
//! 409 `mode_not_applied` for a role mode the model cannot apply (R-7), 400 for a body that names two
//! models or a JSON body that cannot be read, and the `code` word beside the `message` and the
//! `type` of every refusal. An empty body, and a body of a content type that is not JSON — one of
//! another tree, a `+json` that names nothing in front of the `+` — names no model: it is forwarded
//! as the client sent it. The scan, the table and the splice run off the
//! async thread; the copy the splice makes is one copy, charged to the body budget for the body it
//! copies and the value it writes before a byte of it is allocated, as a guard the request owns:
//! the budget is empty again when a spliced request ends, and when one is dropped mid-route with
//! the peer's share of that charge included; and the one-refresh flag of a
//! stale cache goes back with the request that took it, whether that request was answered or
//! dropped on the way.
//!
//! A gateway whose view has no rows forwards what it received, which is what it did before routing
//! existed. A gateway whose view has rows and names no loaded model still answers by the table.

use super::accept_tests::recorded;
use super::budget::parse_cost;
use super::core_tests::{
    FakeHost, HostFixture, host_fixture, host_fixture_holding, host_fixture_with, read_request,
};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, exchange, get, scripted_backend,
    unserved_backend, wait_for_release,
};
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing;
use super::routing::Route;
use super::slots::SlotPin;
use super::*;
use crate::hibernation::{BlockReason, Phase};
use crate::hibernation_policy::HibernationPolicy;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use crate::test_ports;
use crate::testkit::PATIENCE;
use crate::testkit::TempDir;
use std::io::Write;
use std::sync::mpsc::Receiver;

/// The second the fixture catalog was loaded, as a view's `created` (R-M3-27): a fixed synthetic
/// number, so a test reads the row's value against the view it was published from. The daemon's
/// own wall clock is checked where the view is built (`supervisor::gateway_host`).
pub(super) const CREATED: u64 = 1_700_000_000;

/// The catalog the gateway routes: `alpha`, the model the launch runs and the catalog's default,
/// and `beta`, routable and not loaded. Every name each of them has, and the slot facts of each
/// launch — the public row the port publishes is derived from them, never written here.
pub(super) fn routable_view(epoch: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_row(true), beta_row(false)],
    })
}

/// The same catalog as the port answers it after a switch to `key`: that row is the loaded one, and
/// the publish is the next version of the view. The epoch is filled in by the host when the switch
/// lands, because it is the epoch of the launch the switch installs.
pub(super) fn switched_view(key: &str) -> RoutingView {
    let (alpha, beta) = (alpha_row(key == "alpha"), beta_row(key == "beta"));
    RoutingView {
        version: 2,
        epoch: None,
        serving: Some(key.to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha, beta],
    }
}

/// The rows of the catalog the gateway routes, with a view that names no loaded model: the state
/// of a port whose daemon runs nothing, of which `beta` is the catalog's default.
pub(super) fn idle_view(epoch: u64, version: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version,
        epoch: Some(epoch),
        serving: None,
        default: Some("beta".to_owned()),
        created: CREATED,
        models: vec![alpha_row(false), beta_row(false)],
    })
}

/// One row of the family catalog (R-M3-59): `alpha` and `beta` report under the shared served
/// id `fam`, and `gamma` under its own. Plain rows: one slot, no roles, no modes — the family
/// rule is a rule about **names**, and the fixture states only what the rule reads.
pub(super) fn family_row(key: &str, id: &str, serving: &str, default: &str) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![format!("alias-{key}")],
        served_model_id: id.to_owned(),
        roles: vec![],
        modes: vec![],
        mode: None,
        context_window: 4096,
        parallel_slots: Some(1),
        slot_context: Some(4096),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded: serving == key,
        is_default: default == key,
    }
}

/// The family catalog: the rows `alpha` and `beta` share the served id `fam`, `gamma` is served
/// under `solo-gamma`. `serving` is the loaded row and `default` the catalog's default.
pub(super) fn family_view(
    epoch: u64,
    version: u64,
    serving: &str,
    default: &str,
) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        epoch: Some(epoch),
        ..family_view_value(version, serving, default)
    })
}

/// The rows of the family catalog, the row named by `preferred` (if any) aliasing the shared
/// id `fam` beside its own alias: the alias names the family's preferred member (R-M3-59b).
fn family_rows(serving: &str, default: &str, preferred: Option<&str>) -> Vec<RoutingModel> {
    let row = |key: &str, id: &str| {
        let mut model = family_row(key, id, serving, default);
        if Some(key) == preferred {
            model.aliases.push("fam".to_owned());
        }
        model
    };
    vec![
        row("alpha", "fam"),
        row("beta", "fam"),
        row("gamma", "solo-gamma"),
    ]
}

/// The same catalog as a plain value: the view a switch publishes, whose epoch the host stamps
/// with the launch it installs.
pub(super) fn family_view_value(version: u64, serving: &str, default: &str) -> RoutingView {
    RoutingView {
        version,
        epoch: None,
        serving: Some(serving.to_owned()),
        default: Some(default.to_owned()),
        created: CREATED,
        models: family_rows(serving, default, None),
    }
}

/// The family catalog with a **preferred member** (R-M3-59b): the row `preferred` aliases the
/// shared id `fam`, so the family name resolves to that member. The same view a switch
/// publishes, whose epoch the host stamps with the launch it installs.
pub(super) fn preferred_family_view_value(
    version: u64,
    serving: &str,
    default: &str,
    preferred: &str,
) -> RoutingView {
    RoutingView {
        version,
        epoch: None,
        serving: Some(serving.to_owned()),
        default: Some(default.to_owned()),
        created: CREATED,
        models: family_rows(serving, default, Some(preferred)),
    }
}

/// The same catalog as the port answers it, with a preferred member.
pub(super) fn preferred_family_view(
    epoch: u64,
    version: u64,
    serving: &str,
    default: &str,
    preferred: &str,
) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        epoch: Some(epoch),
        ..preferred_family_view_value(version, serving, default, preferred)
    })
}

/// The routable row of `alpha`, the loaded one of the fixture catalog: one slot, and nothing to
/// derive a pool ability from. Its role names the model and asks no mode: the plain shape of a
/// role, which is routed to this row's key (BC-08).
pub(super) fn alpha_row(loaded: bool) -> RoutingModel {
    RoutingModel {
        key: "alpha".to_owned(),
        aliases: vec!["alias-alpha".to_owned(), "quick".to_owned()],
        served_model_id: "served-alpha".to_owned(),
        roles: vec![ModelRole::named("role-alpha")],
        modes: vec![],
        mode: None,
        context_window: 4096,
        parallel_slots: Some(1),
        slot_context: Some(4096),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded,
        is_default: true,
    }
}

/// The routable row of `beta`, which no launch of the fixture runs: the two-slot pool, pinned,
/// with the split context its launch states, and the catalog's pool token on its entry — the tag
/// and the stated slots, which is the whole of what the ability is (R-10). Its role names no
/// mode, and its backend applies none.
pub(super) fn beta_row(loaded: bool) -> RoutingModel {
    RoutingModel {
        key: "beta".to_owned(),
        aliases: vec![],
        served_model_id: "served-beta".to_owned(),
        roles: vec![ModelRole::named("role-beta")],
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
        loaded,
        is_default: false,
    }
}

/// The four mode names of a row whose backend applies modes by restarting, as the row of a
/// catalog with a runtime-mode profile states them.
const APPLIED_MODES: [&str; 4] = ["fast", "coding", "thinking", "deep"];

/// `alpha` as the role-mode tests state it: the role `role-alpha` asks the mode `thinking`, the
/// launch applies the profile's four modes, and `running` is the mode the launch that runs is in
/// (`None`: no mode of its own). The row that runs in the mode the role asks is the row a request
/// of that role is forwarded to; the row that runs in another is the switch (R-7).
pub(super) fn alpha_mode_row(loaded: bool, running: Option<&str>) -> RoutingModel {
    RoutingModel {
        loaded,
        mode: running.map(str::to_owned),
        roles: vec![ModelRole::asking("role-alpha", "thinking")],
        modes: APPLIED_MODES
            .iter()
            .map(|mode| (*mode).to_owned())
            .collect(),
        ..alpha_row(loaded)
    }
}

/// `beta` as the role-mode tests state it: the role `role-beta` asks the mode `thinking`, and this
/// backend applies **no** mode — the row of a vLLM, NInfer or FreeToken entry, whose role mode is
/// refused at the port (R-7).
pub(super) fn beta_mode_row(loaded: bool) -> RoutingModel {
    RoutingModel {
        loaded,
        roles: vec![ModelRole::asking("role-beta", "thinking")],
        ..beta_row(loaded)
    }
}

/// The catalog of the role-mode tests: `alpha` loaded and running no mode, its role asking
/// `thinking`, and `beta` routable with a role whose mode its backend cannot apply.
pub(super) fn role_mode_view(epoch: u64) -> Arc<RoutingView> {
    role_mode_view_running(epoch, None)
}

/// The same catalog with the launch of `alpha` in the mode `running`: the pair the fixture's gate
/// remembers, the pair the host knows its launch by, and the row the view names loaded. The peek
/// of `switching` and the dwell of the gate read this pair, so a fixture whose gate runs the model
/// its view resolves is a fixture where a mode change of that model is a switch the test can see
/// (R-M3-34).
pub(super) fn role_mode_view_running(epoch: u64, running: Option<&str>) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_mode_row(true, running), beta_mode_row(false)],
    })
}

/// The fixture of the role-mode tests: the gate runs the model the published view names loaded —
/// `alpha` — in the mode `running`, the host knows its launch by that pair, and a switch publishes
/// the view of a launch in the role's mode. This is the pairing the daemon has; a gate that names
/// a model no view resolves answers the pre-switch peek nothing and lets a mode change through it
/// (R-M3-34, review C1).
pub(super) fn role_mode_fixture(running: Option<&str>) -> HostFixture {
    let (host, admission, clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", running);
    gateway.publish_routing_view(role_mode_view_running(admission.epoch(), running));
    host.switch_publishes(role_mode_switched_view());
    (host, admission, clock, public, private, gateway)
}

/// The role-mode catalog with **`beta`** the loaded model the port answers for and `alpha` a
/// routable row nothing runs: the state whose plain-key request the routing table sends to the
/// switch, where the peek of `switching` is the rule being read (C2 m2, m5). The gate's own launch
/// is the caller's — the fixture's — not this view's, which is the window the peek exists for.
pub(super) fn beta_serving_view(epoch: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 2,
        epoch: Some(epoch),
        serving: Some("beta".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_mode_row(false, None), beta_mode_row(true)],
    })
}

/// The request of `role-alpha`, whose model is `Loading` in the mode the role asks: sent from a
/// thread of the test, because the request waits for the readiness of the launch it joins.
const ROLE_ALPHA_REQUEST: &str =
    r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#;

/// The same catalog as the publish that lands after a switch of `alpha` into its role's mode: the
/// row is loaded, and the launch runs the mode the role asked for. The epoch is the host's to
/// stamp when the launch it installed becomes current, so the view carries none of its own.
pub(super) fn role_mode_switched_view() -> RoutingView {
    RoutingView {
        version: 2,
        epoch: None,
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_mode_row(true, Some("thinking")), beta_mode_row(false)],
    }
}

/// A gateway that knows its catalog: the routable view, published for the launch that runs.
pub(super) fn routing_fixture() -> (Arc<FakeHost>, Hibernation, Port, Port, Arc<GatewayPorts>) {
    let (host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(routable_view(admission.epoch()));
    (host, admission, public, private, gateway)
}

/// The answer a backend gives of the model the gateway routed to: the served id, in a body whose
/// `Content-Length` is declared, so the gateway can read it whole and verify it.
pub(super) const SERVED_ANSWER: &str =
    r#"{"id":"chatcmpl-1","object":"chat.completion","model":"served-alpha","choices":[]}"#;

/// The same answer as one HTTP/1.1 message, with the `Content-Length` it declares.
pub(super) fn json_answer(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The body budget holds nothing any more. A request pays for the body it reads and, when the route
/// splices, for the copy of it the backend gets; both are the request's own guards, so when the
/// request is over — answered, refused, walked away from — the budget is empty. A charge that
/// outlives the request that paid for it is a leak no answer shows, and the only way to catch it is
/// to ask the budget when the request is done. The wait is bounded by `PATIENCE`, and the
/// description names the bytes that stayed.
pub(super) fn budget_is_empty_again(gateway: &Arc<GatewayPorts>, what: &str) {
    crate::testkit::wait_for_describing(what, PATIENCE, || {
        let held = gateway.body_bytes_held();
        (held == 0)
            .then_some(())
            .ok_or(format!("{held} bytes of the body budget are still held"))
    });
}

/// A backend on the gateway's private port that answers `answer` to the one request it takes and
/// reports that request's body. The answer is sent as written, so a test that compares bytes
/// compares what the backend sent with what the client got.
pub(super) fn answering(
    private: Port,
    answer: &str,
) -> (Receiver<Vec<u8>>, std::thread::JoinHandle<()>) {
    let answer = answer.to_owned();
    let (sent, arrived) = std::sync::mpsc::channel();
    let backend = scripted_backend(private, move |mut stream| {
        let (_head, body) = read_request(&mut stream);
        // best effort: a test that has its answer and stopped looking needs no report
        let _ = sent.send(body);
        stream.write_all(answer.as_bytes()).unwrap();
        stream.flush().unwrap();
    });
    (arrived, backend)
}

/// POSTs `body` to `path` on the public port and returns the whole answer.
pub(super) fn post(public: Port, path: &str, body: &str) -> String {
    exchange(
        public,
        format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
}

/// POSTs `body` to `path` on the public port, with a `Content-Type` of `content_type` and none at
/// all when it is `None`: the head a client of a route the gateway does not speak writes.
pub(super) fn post_body(
    public: Port,
    path: &str,
    content_type: Option<&str>,
    body: &str,
) -> String {
    let head = match content_type {
        Some(kind) => format!("Content-Type: {kind}\r\nContent-Length"),
        None => "Content-Length".to_owned(),
    };
    exchange(
        public,
        format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\n{head}: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
}

/// The body of a routed request that named a model by one of `alpha`'s names: the splice is
/// surgical, the id the backend serves, and every other byte of the body as the client sent it.
#[test]
fn a_request_naming_an_alias_routes_to_the_key() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request =
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}],"temperature":0.5}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "served-alpha", "{response}");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}],"temperature":0.5}"#,
        "the alias is the key, and the wire names the id the backend serves"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
    assert!(
        !recorded(&gateway, "gateway_request_routed").is_empty(),
        "a routed request is in the event log"
    );
}

/// A request that names no model keeps the one the launch runs: the key is the loaded row, and the
/// body the backend gets is the body the client sent, because the gateway rewrites a `model` that
/// is named and invents none.
#[test]
fn a_request_without_a_model_keeps_the_loaded_model() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(public, "/completion", r#"{"prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"prompt":"hi"}"#,
        "a request that named no model keeps the body it sent: the gateway rewrites a model that \
         is named, and invents none"
    );
    let routed = recorded(&gateway, "gateway_request_routed");
    assert!(
        routed
            .iter()
            .any(|message| message.ends_with(" to alpha as served-alpha")),
        "the route is the loaded model: {routed:?}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
}

/// A request that names no model means the catalog's default, and the table answers it the same
/// way it answers a name the client sent: a default this port does not answer for switches the
/// endpoint to it, and the request is served by that model.
#[test]
fn a_nameless_request_means_the_default_of_the_catalog() {
    let (host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(idle_view(admission.epoch(), 1));
    host.switch_publishes(switched_view("beta"));
    let (arrived, backend) = answering(
        private,
        &json_answer(
            r#"{"id":"c1","object":"text_completion","model":"served-beta","choices":[]}"#,
        ),
    );

    let response = post(public, "/completion", r#"{"prompt":"hi"}"#);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the catalog's default is the model the port switches to: {response}"
    );
    assert_eq!(body_of(&response)["model"], "served-beta", "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"prompt":"hi"}"#,
        "the body the backend reads is the body the client sent: the port invents no `model`"
    );
    backend.join().unwrap();
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(
        asked[0].model_key, "beta",
        "the switch is the catalog's default, not the model the port happens to have"
    );
    assert_eq!(
        admitted(&admission),
        0,
        "the served request released its place"
    );
}

/// R-M3-59: a shared served id is a **family name**. While a row of the family runs, a request
/// naming it is served by the model that runs: no switch, no mode change. The name is already
/// the routed id, so the body reaches the backend byte for byte, and the answer's identity is
/// verified against the family id as against any other served id.
#[test]
fn a_shared_served_id_is_served_by_the_model_that_runs() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "beta", None);
    gateway.publish_routing_view(family_view(admission.epoch(), 1, "beta", "alpha"));
    let answer =
        json_answer(r#"{"id":"c1","object":"chat.completion","model":"fam","choices":[]}"#);
    let (arrived, backend) = answering(private, &answer);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "fam", "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
        "the family name is the routed id: the body needs no splice"
    );
    assert!(
        host.switches().is_empty(),
        "a family name is served by the model that runs: no switch, no mode change"
    );
    let routed = recorded(&gateway, "gateway_request_routed");
    assert!(
        routed
            .iter()
            .any(|message| message.ends_with(" to beta as fam")),
        "the route is the row that runs, not the family's first row: {routed:?}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the family request to release admission");
}

/// R-M3-59: while a row **outside** the family runs, a request naming the shared id resolves to
/// the catalog's default when that row shares the id: the switch of BC-03 to it, carrying no
/// mode (a served id asks for none).
#[test]
fn a_shared_served_id_switches_to_the_default_when_a_stranger_runs() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "gamma", None);
    gateway.publish_routing_view(family_view(admission.epoch(), 1, "gamma", "beta"));
    host.switch_publishes(family_view_value(2, "beta", "beta"));
    let answer =
        json_answer(r#"{"id":"c1","object":"chat.completion","model":"fam","choices":[]}"#);
    let (arrived, backend) = answering(private, &answer);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the family name resolves to the default of the family: {response}"
    );
    assert_eq!(body_of(&response)["model"], "fam", "{response}");
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(
        asked[0].model_key, "beta",
        "the switch is to the default row of the family"
    );
    assert_eq!(
        asked[0].mode, None,
        "a served id names no mode: the switch carries none"
    );
    backend.join().unwrap();
    let _ = arrived.recv_timeout(PATIENCE);
    let admitted_after = admitted(&admission);
    assert_eq!(admitted_after, 0, "the served request released its place");
}

/// R-M3-59: when the model that runs is outside the family **and** the catalog's default is
/// outside it, the family name answers nothing: 404 `model_not_found` with the public list
/// beside it. The list carries the shared id once, as the entry of its first row (nothing of the
/// family runs and nothing answers it), which is how a client learns the names it may send.
#[test]
fn a_shared_served_id_is_404_when_the_default_does_not_share_it() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "gamma", None);
    gateway.publish_routing_view(family_view(admission.epoch(), 1, "gamma", "gamma"));
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(&response, 404, "fam");
    let body = body_of(&response);
    assert_eq!(body["error"]["code"], "model_not_found", "{response}");
    let ids: Vec<&str> = body["data"]
        .as_array()
        .expect("the 404 carries the list")
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        ids,
        ["solo-gamma", "fam"],
        "the list carries the shared id once, after the model that runs"
    );
    assert!(
        host.switches().is_empty(),
        "a family name with no family row to answer starts no switch"
    );
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

/// R-M3-59b: the shared id is aliased by the family's preferred member, and another member
/// of the family runs: a request naming the id is served by the member that runs, with **no
/// switch** and no splice — the alias only says which member the switch takes while a
/// stranger runs.
#[test]
fn a_family_name_with_a_preferred_member_is_served_by_the_model_that_runs() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "beta", None);
    gateway.publish_routing_view(preferred_family_view(
        admission.epoch(),
        1,
        "beta",
        "alpha",
        "alpha",
    ));
    let answer =
        json_answer(r#"{"id":"c1","object":"chat.completion","model":"fam","choices":[]}"#);
    let (arrived, backend) = answering(private, &answer);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "fam", "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
        "the family name is the routed id: the body needs no splice"
    );
    assert!(
        host.switches().is_empty(),
        "a family name is served by the member that runs, preferred or not: no switch"
    );
    let routed = recorded(&gateway, "gateway_request_routed");
    assert!(
        routed
            .iter()
            .any(|message| message.ends_with(" to beta as fam")),
        "the route is the row that runs, not the preferred member: {routed:?}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the family request to release admission");
}

/// R-M3-59b: while a row **outside** the family runs, the name of the family switches to its
/// **preferred member** — the row that aliases the shared id — in place of the catalog's
/// default. The default of the family here is `beta`, which the switch does not take:
/// `alpha` is the member the alias names.
#[test]
fn a_family_name_with_a_preferred_member_switches_to_the_preferred_when_a_stranger_runs() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "gamma", None);
    gateway.publish_routing_view(preferred_family_view(
        admission.epoch(),
        1,
        "gamma",
        "beta",
        "alpha",
    ));
    host.switch_publishes(preferred_family_view_value(2, "alpha", "beta", "alpha"));
    let answer =
        json_answer(r#"{"id":"c1","object":"chat.completion","model":"fam","choices":[]}"#);
    let (arrived, backend) = answering(private, &answer);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the family name resolves to its preferred member: {response}"
    );
    assert_eq!(body_of(&response)["model"], "fam", "{response}");
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(
        asked[0].model_key, "alpha",
        "the switch is to the member the alias names, not to the default of the family"
    );
    assert_eq!(
        asked[0].mode, None,
        "a served id names no mode: the switch carries none"
    );
    backend.join().unwrap();
    let _ = arrived.recv_timeout(PATIENCE);
    let admitted_after = admitted(&admission);
    assert_eq!(admitted_after, 0, "the served request released its place");
}

/// A request that already names the id the backend serves is forwarded as it came: the splice is
/// a surgical edit, and an id that is already the routed one needs no edit at all.
#[test]
fn a_request_naming_the_served_model_is_forwarded_unchanged() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"model"  :  "served-alpha", "messages": [ {"content": "hi"} ] }"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        request,
        "the body reaches the backend byte for byte"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
}

/// R-13: the thinking budget is a field of the request. The scan reads its three scalars and owns
/// no others, and the splice writes exactly one of them: a client's `thinking_token_budget` — the
/// word vLLM reads on the request — and its `reasoning_effort` reach the backend as the client
/// wrote them, in their own spelling and blank space, beside the routed id. The port injects
/// nothing: a mode's budget arrives through the mode's launch (R-7) and the client's own field, and
/// the launch refuses a start argument that would fix one for every request.
#[test]
fn the_request_field_passes_through_to_the_backend() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"model":"alpha","thinking_token_budget"  :  512,"reasoning_effort":"high","messages":[{"role":"user","content":"hi"}],"chat_template_kwargs":{"preserve_thinking":true}}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-alpha","thinking_token_budget"  :  512,"reasoning_effort":"high","messages":[{"role":"user","content":"hi"}],"chat_template_kwargs":{"preserve_thinking":true}}"#,
        "the id is spliced, and every other member — the budget, the effort, the nested object — \
         is the bytes the client sent: the port writes no field of a request it did not get"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
    assert!(
        !recorded(&gateway, "gateway_request_routed").is_empty(),
        "the request with the field is a routed request"
    );
    // The port's own read of the same bytes: the budget and the effort are none of the scalars it
    // owns. It names one model, says nothing of a stream, chooses no slot, and counted the top
    // level's members and no nested key, which is the visit that writes nothing back.
    let scan = routing::scan(request.as_bytes());
    assert_eq!(scan.model.as_deref(), Some("alpha"));
    assert_eq!(scan.models, 1);
    assert_eq!(
        scan.stream, None,
        "a budget is not the client's word for a stream"
    );
    assert_eq!(scan.slot, SlotPin::Unnamed, "a budget names no slot");
    assert_eq!(
        scan.keys, 5,
        "the visit counted five members, and nothing nested"
    );
    assert!(!scan.malformed, "a body with the field is read to its end");
}

/// The pass-through is not keyed to a declaration, and the port could not key it: the routing view
/// names no backend, so it has no request-field table to consult. A model whose engine reads no
/// such field is answered the same way — the body the client sent, byte for byte, with nothing
/// stripped, nothing added and no refusal for a name the engine has none for. What an engine does
/// with a field it was not declared to read is the engine's own answer, and the port does not
/// pre-empt it (R-13).
#[test]
fn a_model_without_the_field_is_forwarded_unchanged() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"model":"served-alpha","thinking_token_budget":2048,"reasoning_effort":"low","max_tokens":100}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        request,
        "a field the engine of this row declares nothing about is left exactly where the client \
         wrote it: the port strips nothing and refuses nothing for it"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
}

/// A name the port does not have is refused with a 404, the machine-readable code, and the public
/// rows of the models a client can name. Nothing of the request reaches the backend, and it never
/// asks for a place in the queue. The refused name is one of **none** of the four tiers: a key, an
/// alias, a served id and a role name all route (BC-08), and the list the refusal is answered with
/// names the role names among the names a client may send.
#[test]
fn a_request_naming_an_unknown_key_is_refused_with_the_list() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"gamma","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(&response, 404, "gamma");
    let body = body_of(&response);
    assert_eq!(body["error"]["code"], "model_not_found", "{response}");
    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap_or_else(|| panic!("no list in {response}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        ids,
        ["served-alpha", "served-beta", "role-alpha", "role-beta"],
        "the list is the public rows: the served ids, then the role names"
    );
    for key in [
        "id",
        "object",
        "created",
        "owned_by",
        "model_key",
        "context_window",
        "context_length",
        "meta",
        "engine",
        "loaded",
        "aliases",
        "roles",
        "parallel_slots",
        "slot_context",
        "effective_slots",
        "slot_policy",
        "worker_pool",
        "slot_admission",
    ] {
        assert!(
            body["data"][0].as_object().unwrap().contains_key(key),
            "the row names {key}"
        );
    }

    // A role name is not one of these any more (BC-08): the port routes it to the model the role
    // names, which is the request of `a_role_name_in_the_request_routes_to_its_model`. The name
    // this leg pins is one of none of the four kinds — no key, no alias, no served id, no role.
    let role = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"role-gamma","messages":[{"role":"user","content":"hi"}]}"#,
    );
    assert_gateway_error(&role, 404, "role-gamma");
    assert_eq!(body_of(&role)["error"]["code"], "model_not_found");
    let listed = body_of(&role);
    let rows = listed["data"].as_array().expect("the 404 carries the list");
    assert_eq!(
        rows[0]["roles"].as_array().expect("a row's roles")[0],
        "role-alpha",
        "the list names the role the port routes, so a client can read the name it may send"
    );

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

/// A name of the client's own that the port refuses is echoed cut to the length a refusal repeats,
/// with an ellipsis: the answer says which name it refused, and does not send the client's whole
/// body back at it. The name is still not routable, and the request never reaches the backend.
#[test]
fn a_very_long_model_name_is_refused_without_being_echoed() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);
    let name = "n".repeat(4000);

    let response = post(
        public,
        "/completion",
        &format!(r#"{{"model":"{name}","prompt":"hi"}}"#),
    );

    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_not_found",
        "the answer is a 404 for a name this port has no row for"
    );
    let message = body_of(&response)["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(message.contains('\u{2026}'), "{message}");
    assert!(
        message.len() < name.len(),
        "the echoed name is cut: {} characters of a {}-byte name",
        message.len(),
        name.len()
    );
    assert!(
        !message.contains(&"n".repeat(ECHOED + 1)),
        "no run of the client's name is longer than the echo allows: {message}"
    );
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

/// How many characters of the client's own name a refusal repeats. The gateway's own limit, read
/// here so that this test fails when the echo grows.
const ECHOED: usize = 128;

/// A body that names a model twice at its top level is refused: the port will not choose which of
/// the two the client meant, and its own splice and the backend's reader of the body would land on
/// different ones. The answer is the gateway's, and the backend is never dialled.
#[test]
fn a_body_that_names_two_models_is_refused() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);

    for body in [
        r#"{"model":"beta","model":"alpha","prompt":"hi"}"#,
        r#"{"model":"alpha","model":null,"prompt":"hi"}"#,
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}],"model":"served-beta"}"#,
    ] {
        let response = post(public, "/completion", body);
        assert_eq!(
            body_of(&response)["error"]["code"],
            "duplicate_model_key",
            "{response}"
        );
        assert!(
            response.starts_with("HTTP/1.1 400 "),
            "the body is the client's fault: {response}"
        );
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

/// A JSON body the gateway cannot read is refused with a 400 of its own: the port has no name to
/// route and no `stream` to answer by, and forwarding it to the model the port happens to have
/// answers a request nobody sent. A body declared JSON that is not an object at all is one of them,
/// and so is one that breaks part-way through. A body that is not JSON is not one of them: it names
/// no model, and goes to the model this port answers for.
#[test]
fn a_body_the_gateway_cannot_read_is_refused() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);

    for body in [
        r#"{"model":"gamma",}"#,
        r#"[{"model":"gamma"}]"#,
        "not json",
    ] {
        let response = post(public, "/completion", body);
        assert_eq!(
            body_of(&response)["error"]["code"],
            "malformed_json",
            "{response} names no model the gateway can read, and the port does not fall back"
        );
        assert!(response.starts_with("HTTP/1.1 400 "), "{response}");
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

/// The scan of a request is for a body that is JSON. A body of another content type — a multipart
/// upload, plain text — and an empty body, the shape of `POST /slots/{n}?action=erase` and of every
/// other route that never carried a JSON object, name no model: the port forwards them as the
/// client sent them and answers for the model it answers for. Only a body that is JSON and cannot
/// be read is the 400.
#[test]
fn a_body_that_is_not_json_routes_as_a_nameless_request() {
    let (_host, admission, public, private, _gateway) = routing_fixture();

    // A multipart upload: no scan, no splice, and the loaded model answers for it.
    let upload =
        "--b\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nnot json at all\r\n--b--\r\n";
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(
        public,
        "/v1/audio/transcriptions",
        Some("multipart/form-data; boundary=b"),
        upload,
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        upload,
        "a body of another content type is forwarded byte for byte: the port reads no name out of \
         it and rewrites nothing"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the upload to release admission");

    // An empty body, of the head a slot mutation has: no name, and no 400.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(public, "/slots/0?action=erase", None, "");
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "an empty body names no model, it is not a body the port cannot read: {response}"
    );
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        "",
        "the empty body the backend gets"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the slot mutation to release admission");

    // No content type and no object in front: the same. A form-encoded body that spells a `model`
    // is not a JSON body, and the port reads no name out of it.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(public, "/completion", None, "model=quick&prompt=hi");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        "model=quick&prompt=hi",
        "a body with no content type that does not open as an object is not scanned"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the form body to release admission");

    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(
        public,
        "/completion",
        Some("text/plain"),
        r#"{"model":"quick","prompt":"hi"}"#,
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"quick","prompt":"hi"}"#,
        "a body declared plain text keeps its name for the backend to read"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the plain-text body to release admission");

    // An empty body the head declares JSON: nameless, not the 400.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(public, "/completion", Some("application/json"), "");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        "",
        "the empty body, forwarded"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the empty JSON body to release admission");

    // A body that opens as an object after blank space, with no content type to say so: scanned,
    // named, and spliced.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(public, "/completion", None, "  \n{\"model\":\"quick\"}");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        "  \n{\"model\":\"served-alpha\"}",
        "an object is an object whatever the head says about its type"
    );
    backend.join().unwrap();
    wait_for_release(
        &admission,
        "the object with no content type to release admission",
    );

    // A body declared JSON that the port cannot read stays the 400, whatever its route.
    let backend = unserved_backend(private);
    let response = post_body(
        public,
        "/slots/0?action=erase",
        Some("application/json"),
        r#"{"action":"erase",}"#,
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "malformed_json",
        "a JSON body the port cannot read is refused on a slot route too: {response}"
    );
    assert_untouched(&backend);
}

/// A body that carries non-blank text behind its JSON value is one document and nothing behind
/// it: the scan reads no name out of it, as a body that is not JSON, and the port answers for
/// the model it answers for with the body the backend gets as the client sent it. The 400 stays
/// the body the port reads names out of that cannot be read: nameless is not it. Blank space
/// behind the value is not text: a document with it keeps its name.
#[test]
fn a_body_with_trailing_text_is_nameless_to_the_scan() {
    let body = r#"{"model":"quick","prompt":"hi"}x"#;
    let scanned = routing::scan(body.as_bytes());
    assert!(
        scanned.model.is_none(),
        "text behind the value: no name is read out of the body"
    );
    assert_eq!(scanned.models, 0);
    assert!(scanned.model_at.is_none(), "no name, no splice span");
    assert!(
        !scanned.malformed,
        "nameless is not the 400: the port does not read a name out of the body"
    );
    // Blank space behind the value is nothing: the document stands, and its name is read.
    let trailing_blank = b"{\"model\":\"quick\",\"prompt\":\"hi\"} \n";
    assert_eq!(
        routing::scan(trailing_blank).model.as_deref(),
        Some("quick"),
        "trailing blank space is not text"
    );

    let (_host, admission, public, private, _gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post(public, "/completion", body);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        body,
        "the port answers for the model it answers for, and rewrites nothing: the backend gets \
         the body as the client sent it"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the nameless request to release admission");
}

/// Which `Content-Type` values name a model, stated as one table. JSON is `application/json` and
/// every structured type of the `application` tree whose subtype ends in `+json` **with a name in
/// front of the `+`** — the API formats a client of this port really writes, and a `+json` that
/// names nothing is nobody's type — with the parameters cut at the first `;` and the type read
/// without regard to case. A body of one of these is scanned, its `model` resolved, the served id
/// spliced into it, and its answer verified. A body of any other type — one of another tree, one
/// whose `+json` names nothing, an empty type — and a body that names no type and does not open as
/// an object, names no model: it reaches the backend as the client sent it, and the port answers it
/// as one that names none.
#[test]
fn a_structured_json_content_type_names_the_model() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let named = r#"{"model":"quick","prompt":"hi"}"#;
    let spliced = r#"{"model":"served-alpha","prompt":"hi"}"#;
    for kind in [
        "application/vnd.api+json",
        "application/geo+json",
        "APPLICATION/JSON; charset=utf-8",
        "application/problem+json",
        "application/json",
        "application/ld+json",
        "application/vnd.github.v3+json; charset=UTF-8",
        "APPLICATION/PROBLEM+JSON",
        "application/json;charset=x",
    ] {
        let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
        let response = post_body(public, "/v1/chat/completions", Some(kind), named);

        assert!(response.starts_with("HTTP/1.1 200"), "{kind}: {response}");
        assert_eq!(
            String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
            spliced,
            "{kind}: the name is read out of the body and the served id spliced into it"
        );
        backend.join().unwrap();
        drop(arrived);
        wait_for_release(&admission, "the body of a JSON type to release admission");
    }

    // The answer of a routed request is read by the same rule: a `+json` answer naming a model that
    // is not the one the port routed to is the 502, not a relay. A gateway that knew only
    // `application/json` handed the client an answer naming a model it never asked for.
    let (_host, admission, public, private, gateway) = routing_fixture();
    let mismatch = r#"{"id":"chatcmpl-1","model":"served-somewhere-else","choices":[]}"#;
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/problem+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{mismatch}",
        mismatch.len()
    );
    let (arrived, backend) = answering(private, &answer);

    let response = post_body(
        public,
        "/v1/chat/completions",
        Some("application/vnd.api+json"),
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(
        &response,
        502,
        "the backend answered as served-somewhere-else",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "identity_mismatch",
        "a structured JSON answer is read whole and verified: {response}"
    );
    assert!(
        !recorded(&gateway, "gateway_request_routed").is_empty(),
        "the mismatch is an event"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(
        &admission,
        "the port to release admission after a mismatched answer",
    );

    // Every other type names no model: no scan, no splice, and the bytes the client wrote. A
    // `+json` of another tree is not one of the port's types, and a `+json` with nothing in front
    // of the `+` is a type that names nothing.
    for kind in [
        "application/octet-stream",
        "text/plain",
        "multipart/form-data; boundary=b",
        "text/csv+json",
        "application/+json",
        "application/jsonx",
        "",
    ] {
        let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
        let response = post_body(public, "/v1/chat/completions", Some(kind), named);

        assert!(response.starts_with("HTTP/1.1 200"), "{kind}: {response}");
        assert_eq!(
            String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
            named,
            "{kind}: a body of this type names no model, so the port rewrites nothing"
        );
        backend.join().unwrap();
        drop(arrived);
        wait_for_release(
            &admission,
            "the body of a non-JSON type to release admission",
        );
    }

    // No type at all, and a body that is not an object: the same.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let response = post_body(public, "/completion", None, "model=quick&prompt=hi");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        "model=quick&prompt=hi",
        "a body with no content type that does not open as an object is not scanned"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the form body to release admission");
}

/// A body nested far past the depth a JSON reader commonly allows is read, and its name is
/// answered by the table: the gateway skips a value it has no field for without building it, so
/// nesting costs no stack and no tree, and loses none of the request's fields. A 404 for the name
/// the client sent, not a fall back to the model the port has.
#[test]
fn a_deeply_nested_body_is_still_routed_by_its_name() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);
    let deep = format!(
        r#"{{"model":"gamma","a":{},"stream":true}}"#,
        "[".repeat(20_000) + &"]".repeat(20_000)
    );

    let response = post(public, "/completion", &deep);

    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_not_found",
        "the name of a body of any nesting is the name the port answers for: {response}"
    );
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

/// A key written inside a string value is not a key of the body, and the splice edits the member
/// the scan read: the two agree on the one `model` of the body, and every other byte — the escaped
/// text, the order of the keys, the blank space — reaches the backend as the client sent it.
#[test]
fn a_key_written_inside_a_string_value_is_not_the_models_name() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"prompt":"{\"model\":\"gamma\"}","messages":[{"text":"\"model\":\"beta\""}],"model":"quick"}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"prompt":"{\"model\":\"gamma\"}","messages":[{"text":"\"model\":\"beta\""}],"model":"served-alpha"}"#,
        "the name inside the values is a value, and the top-level `model` is the one that moved"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
}

/// A request that came chunked names no length, and the spliced body the gateway sends on does:
/// hyper frames the body the route made with the length it has, and the backend reads the whole of
/// it — the routed id in place, and every other byte as the client sent it.
#[test]
fn a_chunked_request_with_a_spliced_body_reaches_the_backend_whole() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let body = r#"{"model":"quick","prompt":"a body that came chunked"}"#;
    let spliced = r#"{"model":"served-alpha","prompt":"a body that came chunked"}"#;
    let (sent, arrived) = std::sync::mpsc::channel();
    let answer = json_answer(SERVED_ANSWER);
    let backend = scripted_backend(private, move |mut stream| {
        let (head, received) = read_request(&mut stream);
        // best effort: a test that has its answer and stopped looking needs no report
        let _ = sent.send((head, received));
        stream.write_all(answer.as_bytes()).unwrap();
        stream.flush().unwrap();
    });

    let response = exchange(
        public,
        format!(
            "POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{size:x}\r\n{body}\r\n0\r\n\r\n",
            size = body.len()
        )
        .as_bytes(),
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "served-alpha", "{response}");
    let (head, received) = arrived.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&received),
        spliced,
        "the body the backend reads is the spliced one, whole"
    );
    assert!(
        head.to_ascii_lowercase()
            .contains(&format!("content-length: {}", spliced.len())),
        "the head the backend reads declares the length of the body it gets: {head}"
    );
    assert!(
        !head.to_ascii_lowercase().contains("transfer-encoding"),
        "the gateway does not send a chunk framing it did not read: {head}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
}

/// A splice makes a second body out of the first, and the copy pays for its bytes in the budget
/// that holds the body: a gateway whose budget holds exactly one body has no room for the two, and
/// turns the named request away with the 503 of a full buffer, `Retry-After` and all. The same
/// bytes with room for the two go through, with the routed id in the body the backend reads.
#[test]
fn a_spliced_body_pays_for_its_copy_in_the_budget() {
    let body = r#"{"model":"quick","prompt":"hi"}"#;
    // Room for the body and for less than a copy of it: the served id is longer than the alias, so
    // the copy is longer than the body, and a reservation that grew to the larger of the two would
    // charge the copy nothing.
    // The whole request's standing number: the body read, the copy the splice makes of it with
    // the served id written in (`Plan::cost`: the body's bytes and the id's text), the guard of
    // the host's step — which holds **the spliced bytes**, the body it parses — and the counted
    // peak of the parse of those bytes (R-M3-52). The bound below is that number minus one byte:
    // the step that crosses it is the copy, and it is refused with the copy never made.
    let value = r#""served-alpha""#.len();
    let spliced = r#"{"model":"served-alpha","prompt":"hi"}"#;
    let peak = parse_cost::count(spliced.as_bytes(), "/completion")
        .expect("the spliced body is one JSON document")
        .peak();
    let standing = body.len() + (body.len() + value) + spliced.len() + peak;
    // The host of these two tests prepares a conversation, so the counted peak of the tree it
    // parses is part of the standing number — and it is asked for that room only **because** the
    // host will build the tree (R-M3-54).
    let tree = TempDir::new("spliced-tree");
    let (host, admission, _clock, public, _private, gateway) = host_fixture_with(Limits {
        body_budget: standing - 1,
        ..Limits::DEFAULT
    });
    host.prepares_a_conversation(tree.path());
    gateway.publish_routing_view(routable_view(admission.epoch()));

    let response = post(public, "/completion", body);

    assert_eq!(
        body_of(&response)["error"]["code"],
        "body_buffer_full",
        "the copy of the body is charged on top of the body: {response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("1"),
        "a full buffer is soon free: {response}"
    );
    assert_eq!(
        admitted(&admission),
        0,
        "a request the budget turns away never entered the queue"
    );
    budget_is_empty_again(
        &gateway,
        "the refused splice to give back the body it read and the copy it never made",
    );

    // The same request, one byte of room more, is forwarded with the routed id.
    let (host, admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: standing,
        ..Limits::DEFAULT
    });
    host.prepares_a_conversation(tree.path());
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(public, "/completion", body);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-alpha","prompt":"hi"}"#
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the routed request to release admission");
    // The request is over, and both of its bodies are gone: the body it read and the copy the
    // splice made of it leave with it, adopted into its own reservation.
    budget_is_empty_again(&gateway, "the served splice to leave the budget empty");
}

/// The copy a splice makes is one copy of the body with the value in place, and the budget charge
/// for it is the body and the new value — the bytes the copy allocates, and nothing else. A body of
/// many tiny members is the case that tells the two apart: a splice that built a table of the
/// members, one string per member, allocated many times the body while charging one copy of it. The
/// bound of this test is the copy: the byte below it is the 503, and at it the request is served
/// with the id spliced in.
#[test]
fn a_splice_of_a_body_of_many_members_is_charged_what_it_allocates() {
    // A body of 40 000 members of six bytes each, and the `model` member first.
    let body = format!(
        r#"{{"model":"quick",{}"prompt":"hi"}}"#,
        r#""a":1,"#.repeat(40_000)
    );
    // The JSON text of the id the routed backend serves: what the splice writes over the value the
    // scan read, so the copy costs the body plus this.
    let value = r#""served-alpha""#.len();
    // The body, the copy of it with the id written in, the guard of the host's step over the
    // spliced bytes, and the counted peak of the parse of those bytes: a splice that built a
    // table of these 40 000 members, one string per member, would cost many times the copy's own
    // bytes, and the bound below is the sum of the copies the port really makes.
    let spliced = format!(
        r#"{{"model":"served-alpha",{}"prompt":"hi"}}"#,
        r#""a":1,"#.repeat(40_000)
    );
    let peak = parse_cost::count(spliced.as_bytes(), "/completion")
        .expect("the spliced body is one JSON document")
        .peak();
    let two = body.len() + (body.len() + value) + spliced.len() + peak;

    // One byte less than the copy's size: the port refuses, asks for no queue place, and the
    // backend is never dialled.
    // The host of these two tests prepares a conversation, so the counted peak of the tree it
    // parses is part of the standing number — and it is asked for that room only **because** the
    // host will build the tree (R-M3-54).
    let tree = TempDir::new("spliced-tree");
    let (host, admission, _clock, public, _private, gateway) = host_fixture_with(Limits {
        body_budget: two - 1,
        ..Limits::DEFAULT
    });
    host.prepares_a_conversation(tree.path());
    gateway.publish_routing_view(routable_view(admission.epoch()));

    let response = post(public, "/completion", &body);

    assert_eq!(
        body_of(&response)["error"]["code"],
        "body_buffer_full",
        "the copy pays for the body it copies and the value it writes: {response}"
    );
    assert_eq!(
        header_of(&response, "retry-after").as_deref(),
        Some("1"),
        "a full buffer is soon free: {response}"
    );
    assert_eq!(
        admitted(&admission),
        0,
        "a request the budget turns away never entered the queue"
    );
    budget_is_empty_again(
        &gateway,
        "the refused copy to give back the body it read and the charge it never spent",
    );

    // At the bound, the same body goes: the backend reads one copy of it with the id in place of
    // the name, and every member of it where the client wrote it.
    let (host, admission, _clock, public, private, gateway) = host_fixture_with(Limits {
        body_budget: two,
        ..Limits::DEFAULT
    });
    host.prepares_a_conversation(tree.path());
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(public, "/completion", &body);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        format!(
            r#"{{"model":"served-alpha",{}"prompt":"hi"}}"#,
            r#""a":1,"#.repeat(40_000)
        ),
        "the splice is the concatenation the charge pays for"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the spliced body to release admission");
    budget_is_empty_again(&gateway, "the served copy to leave the budget empty");
}

/// The answer of a routed, non-streaming request is checked against the model the gateway routed
/// to. An answer that names another model is a 502 with its own code, and the event log says so;
/// the bytes the backend sent reach nobody.
#[test]
fn the_answer_is_verified_against_the_routed_model() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(
        private,
        &json_answer(r#"{"id":"chatcmpl-1","model":"served-somewhere-else","choices":[]}"#),
    );

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(
        &response,
        502,
        "the backend answered as served-somewhere-else",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "identity_mismatch",
        "{response}"
    );
    assert!(
        !recorded(&gateway, "gateway_request_routed").is_empty(),
        "the mismatch is an event"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the mismatched answer to release admission");
}

/// Every refusal of the gateway carries the machine-readable `code` beside the `message` and the
/// `type` it always had. The words are the ones `docs/control-api.md` states.
#[test]
fn a_refusal_json_carries_a_machine_readable_code() {
    let (_host, _admission, public, _private, _gateway) = routing_fixture();
    let cases = [
        (409, "lifecycle_owned", post(public, "/load", "{}")),
        (
            404,
            "model_not_found",
            post(public, "/v1/chat/completions", r#"{"model":"gamma"}"#),
        ),
        (
            400,
            "duplicate_model_key",
            post(public, "/completion", r#"{"model":"alpha","model":"beta"}"#),
        ),
        (
            400,
            "malformed_json",
            post(public, "/completion", r#"{"prompt":"hi",}"#),
        ),
    ];
    for (status, code, response) in cases {
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        let body = body_of(&response);
        assert_eq!(body["error"]["code"], code, "{response}");
        assert_eq!(body["error"]["type"], "inference_gateway", "{response}");
        assert!(body["error"]["message"].is_string(), "{response}");
    }

    // A routable name the port does not answer for is no longer a refusal of its own: it is the
    // switch, and the 503 of a port that will not drain in its bound carries that word.
    let switching = {
        let (_host, admission, _clock, public, _private, gateway) = host_fixture_with(Limits {
            switch_wait: Duration::from_millis(100),
            poll_interval: Duration::from_millis(5),
            ..Limits::DEFAULT
        });
        gateway.publish_routing_view(routable_view(admission.epoch()));
        // A request **running** on the model holds the fence in `Draining`, so the quiet-endpoint
        // rule never lets the switch start and the routed request is answered by the bound running
        // out. A ticket that is only queued is no work to drain (R-M3-24): it waits for the
        // switch's outcome, and the drain does not stop for it.
        let mut holding = admission
            .admit(public)
            .expect("the running request's ticket");
        holding
            .try_start()
            .expect("the endpoint is up")
            .expect("it runs");
        let answer = post(public, "/completion", r#"{"model":"beta","prompt":"hi"}"#);
        drop(holding);
        answer
    };
    assert!(switching.starts_with("HTTP/1.1 503 "), "{switching}");
    assert_eq!(
        body_of(&switching)["error"]["code"],
        "model_switching",
        "{switching}"
    );
    assert_eq!(
        header_of(&switching, "retry-after").as_deref(),
        Some("30"),
        "{switching}"
    );

    // A gateway that cannot reach its backend, and a body it will not read, say which they are.
    let (_host, _admission, _clock, public, _private, _gateway) = host_fixture();
    let missing = get(public, "/props");
    assert_gateway_error(&missing, 502, "backend connection: ");
    assert_eq!(body_of(&missing)["error"]["code"], "backend_connect");

    let (_host, _admission, _clock, public, _private, _gateway) = host_fixture_with(Limits {
        body_bytes: 16,
        ..Limits::DEFAULT
    });
    let large = post(
        public,
        "/completion",
        r#"{"prompt":"a body over the size limit"}"#,
    );
    assert_gateway_error(&large, 413, "request body exceeds");
    assert_eq!(body_of(&large)["error"]["code"], "body_too_large");
}

/// A view of one model, published for the launch `epoch` under the publish number `version`, as a
/// host hands it out.
fn view(key: &str, epoch: u64, version: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version,
        epoch: Some(epoch),
        serving: Some(key.to_owned()),
        default: Some(key.to_owned()),
        created: CREATED,
        models: vec![RoutingModel {
            key: key.to_owned(),
            aliases: vec![key.to_owned()],
            served_model_id: key.to_owned(),
            roles: vec![],
            modes: vec![],
            mode: None,
            context_window: 4096,
            parallel_slots: Some(2),
            slot_context: Some(2048),
            effective_slots: Some(2),
            slot_policy: Some("split_evenly".to_owned()),
            pin: true,
            engine: crate::backend_kind::BackendKind::LlamaCpp,
            worker_pool_tag: false,
            loaded: true,
            is_default: true,
        }],
    })
}

/// The reader of the cache parks at an `.await` inside the host's answer, and a publish from
/// another thread lands in the cache while it is parked: no guard of the leaf is carried into the
/// await, and the publisher never waits for a reader that is waiting for the lifecycle lock.
#[test]
fn a_published_view_lands_in_the_cache_while_no_lock_is_held_across_an_await() {
    let (host, admission, _clock, _public, _private, gateway) = host_fixture();
    assert!(
        gateway.routing_view().is_empty(),
        "a gateway starts from the empty view"
    );
    let first = view("first", admission.epoch(), 1);
    gateway.publish_routing_view(Arc::clone(&first));
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &first),
        "a published view is the one the cache holds"
    );

    // The launch ends: the cache is of a launch gone, and the next read asks the host, which parks.
    admission.block(Phase::Stopped, BlockReason::ShuttingDown, true);
    assert!(!gateway.routing_view_is_current(), "the cache is stale");
    let release = host.park_routing();
    host.will_route(view("from the host", admission.epoch(), 2));
    let second = view("second", admission.epoch(), 3);

    let (sent, arrived) = tokio::sync::oneshot::channel();
    let publisher = {
        let (gateway, host, published) =
            (Arc::clone(&gateway), Arc::clone(&host), Arc::clone(&second));
        std::thread::spawn(move || {
            // The reader is parked inside the host's call. This publish takes the leaf for one
            // statement and lands: a guard carried into the await would keep it waiting.
            crate::testkit::wait_until("the refresh to reach the host", PATIENCE, || {
                host.route_calls() == 1
            });
            let took = gateway.publish_routing_view(published);
            let _ = release.send(());
            let _ = sent.send(took);
        })
    };
    let (read, published) = gateway.runtime.block_on(async {
        // The reader is parked inside the host's call while the publisher runs: the publish
        // lands, and only then is the parked call let answer.
        let read = gateway.current_routing_view().await;
        let published = arrived.await.unwrap_or(false);
        (read, published)
    });
    publisher.join().unwrap();

    assert!(
        published,
        "the publisher published, and answered, while the reader was parked at the await"
    );
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &second),
        "the publish landed in the cache while the reader was parked"
    );
    assert!(
        Arc::ptr_eq(&read, &second),
        "the reader that parked is handed the newer view"
    );
}

/// A refresh that finishes after a publish is a view of a state the daemon has left: the cache
/// keeps the publish, and the request is answered from the newer view, not from the late answer.
#[test]
fn a_late_refresh_never_replaces_a_newer_publish() {
    let (host, admission, _clock, _public, _private, gateway) = host_fixture();
    gateway.publish_routing_view(view("first", admission.epoch(), 1));
    admission.block(Phase::Stopped, BlockReason::ShuttingDown, true);
    // The host's answer is of the state as it was when the refresh started: an older version than
    // the publish that lands while the host is parked.
    let release = host.park_routing();
    let from_the_host = view("from the host", admission.epoch(), 2);
    host.will_route(Arc::clone(&from_the_host));
    let published = view("published", admission.epoch(), 3);

    let publisher = {
        let (gateway, host, published) = (
            Arc::clone(&gateway),
            Arc::clone(&host),
            Arc::clone(&published),
        );
        std::thread::spawn(move || {
            crate::testkit::wait_until("the refresh to be parked at the host", PATIENCE, || {
                host.route_calls() == 1
            });
            gateway.publish_routing_view(published);
            let _ = release.send(());
        })
    };
    let read = gateway.runtime.block_on(gateway.current_routing_view());
    publisher.join().unwrap();

    assert!(
        Arc::ptr_eq(&read, &published),
        "the reader is answered from the publish, not from the refresh that finished late"
    );
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &published),
        "the late refresh landed nothing: a publish of a newer version is never replaced"
    );
    assert_eq!(
        host.route_calls(),
        1,
        "one refresh ran, and it is the one that was late"
    );
}

/// A publish of a view that is not newer than the cache lands nothing: the version of a view is
/// the daemon's order of its states, and the cache keeps the greater one.
#[test]
fn a_publish_of_an_older_view_lands_nothing() {
    let (_host, admission, _clock, _public, _private, gateway) = host_fixture();
    let newer = view("newer", admission.epoch(), 5);
    assert!(
        gateway.publish_routing_view(Arc::clone(&newer)),
        "the first publish is newer than the empty view"
    );

    let older = view("older", admission.epoch(), 4);
    assert!(
        !gateway.publish_routing_view(older),
        "an older version is not a state the daemon is in"
    );
    assert!(
        !gateway.publish_routing_view(Arc::clone(&newer)),
        "the same version is not newer than the cache that holds it"
    );
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &newer),
        "the cache kept the view it had"
    );
    let next = view("next", admission.epoch(), 6);
    assert!(
        gateway.publish_routing_view(next),
        "the next state of the daemon is published"
    );
}

/// A cache of an earlier launch is stale: the fresh view comes from the host, on a blocking
/// thread, and lands in the cache. A cache of this launch is read without asking the host.
#[test]
fn a_view_of_an_earlier_launch_is_read_again_through_the_host() {
    let (host, admission, _clock, _public, _private, gateway) = host_fixture();
    let of_this_launch = view("first", admission.epoch(), 1);
    gateway.publish_routing_view(Arc::clone(&of_this_launch));
    assert!(
        gateway.routing_view_is_current(),
        "a view published for the launch that runs is current"
    );

    // The launch ends and its epoch moves: what the cache holds is knowledge of a launch gone.
    admission.block(Phase::Stopped, BlockReason::ShuttingDown, true);
    assert!(
        !gateway.routing_view_is_current(),
        "the cache is older than the current launch"
    );
    let from_the_host = view("second", admission.epoch(), 2);
    host.will_route(Arc::clone(&from_the_host));

    let reader = std::thread::current().id();
    let read = gateway.runtime.block_on(gateway.current_routing_view());

    assert!(
        Arc::ptr_eq(&read, &from_the_host),
        "the fresh view is the host's, not the stale cache"
    );
    assert_eq!(host.route_calls(), 1, "one refresh for a stale cache");
    assert_ne!(
        host.route_thread(),
        Some(reader),
        "the host is asked on a blocking thread, never on the async path"
    );
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &from_the_host),
        "the refresh is published into the cache"
    );
    assert!(
        gateway.routing_view_is_current(),
        "the cache is of this launch again"
    );

    let again = gateway.runtime.block_on(gateway.current_routing_view());
    assert!(
        Arc::ptr_eq(&again, &from_the_host),
        "the current cache is read"
    );
    assert_eq!(
        host.route_calls(),
        1,
        "a current cache asks the host nothing"
    );
}

/// The one-refresh flag is cleared by the request that took it, and a request that is dropped while
/// it waits on the host clears it with it: a client's reset drops the in-flight service future at
/// its `.await`, and a flag left standing by that drop answers every later reader from the cache
/// and asks the host nothing for the life of the gateway. The request after the drop refreshes.
#[test]
fn a_refresh_whose_request_is_dropped_still_clears_the_flag() {
    let (host, admission, _clock, _public, _private, gateway) = host_fixture();
    let first = view("first", admission.epoch(), 1);
    gateway.publish_routing_view(first);
    // The launch ends: the cache is of a launch gone, and the next read asks the host.
    admission.block(Phase::Stopped, BlockReason::ShuttingDown, true);
    assert!(!gateway.routing_view_is_current(), "the cache is stale");

    // A long start holds the lifecycle lock: the refresh reaches the host and parks there, which
    // is the case the single-flight rule was added for.
    let release = host.park_routing();
    let reader = Arc::clone(&gateway);
    let dropped = gateway
        .runtime
        .spawn(async move { reader.current_routing_view().await });
    crate::testkit::wait_until("the refresh to reach the host", PATIENCE, || {
        host.route_calls() == 1
    });

    // The client is gone: the connection ends, and hyper drops the service future at its `.await`,
    // the refresh it started with it.
    dropped.abort();
    // The host call answers with a view of a launch that is gone, so it lands nothing and leaves
    // the cache stale: the cache moving is this test's proof that a later read asked the host.
    host.will_route(view("parked", admission.epoch().saturating_sub(1), 2));
    let _ = release.send(()); // best effort: the parked call answers, and the future is gone
    let next = view("next", admission.epoch(), 3);
    host.will_route(Arc::clone(&next));

    crate::testkit::wait_until("the dropped refresh to clear its flag", PATIENCE, || {
        Arc::ptr_eq(
            &gateway.runtime.block_on(gateway.current_routing_view()),
            &next,
        )
    });
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &next),
        "the request after the drop got the host's fresh view: the dropped refresh left no flag"
    );
    assert_eq!(
        host.route_calls(),
        2,
        "one refresh for the dropped request, one for the one that followed it"
    );
}

/// The scan, the table and the splice run on a blocking thread, and not on the thread that polled
/// the request: the copy of a body of a whole request body is the work that must not sit on a
/// worker that shares it with every other connection on the port.
#[test]
fn the_scan_the_table_and_the_splice_run_off_the_async_thread() {
    let (host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let body = Bytes::from_static(br#"{"model":"quick","prompt":"hi"}"#);
    let budget = BodyBudget::with_share(body.len() * 4, body.len() * 4);
    let mut reservation = budget.reserve(body.len()).unwrap();
    let request = Request::post("http://127.0.0.1/completion")
        .body(Held::new(body.clone(), None))
        .unwrap();
    let (parts, _) = request.into_parts();
    let context = ConnectionContext {
        public,
        private,
        host: {
            let downgraded: Weak<FakeHost> = Arc::downgrade(&host);
            let host: Weak<dyn GatewayHost> = downgraded;
            host
        },
        admission,
        limits: Limits::DEFAULT,
        notices: Arc::clone(&gateway.notices),
        budget: Arc::clone(&budget),
        slots: Slots::new(),
        counters: Arc::clone(&gateway.counters),
        role_usage: Arc::clone(&gateway.role_usage),
        body_peer: None,
        routing: Arc::clone(&gateway.routing),
        routing_refresh: Arc::clone(&gateway.routing_refresh),
        switches: Arc::clone(&gateway.switches),
        switch_backoffs: Arc::clone(&gateway.switch_backoffs),
        switch_fences: Arc::clone(&gateway.switch_fences),
        switch_limit: Arc::clone(&gateway.switch_limit),
        bound_host: Arc::from("127.0.0.1"),
        peer: std::net::IpAddr::from([127, 0, 0, 1]),
        auth: Arc::clone(&gateway.auth),
        switch_starts: Arc::clone(&gateway.switch_starts),
    };

    let (route, ran_on) = runtime
        .block_on(routing::route_and_thread(
            &context,
            &parts,
            &body,
            &mut reservation,
        ))
        .expect("a request the port routes");

    assert!(
        matches!(route, Route::Forward { .. }),
        "the request is routed to the loaded model"
    );
    assert_ne!(
        ran_on,
        std::thread::current().id(),
        "the scan, the table and the splice ran on a blocking thread, not on the thread that \
         polled the request"
    );
    drop(reservation);
}

/// The scalars the gateway owns are read by a top-level visit: every other member of the object is
/// skipped, not built, and a nested `model` is not a request's model. Two members of one key are
/// counted, a body that is not an object and one nested past the reader's depth are marked, and
/// the count of the top level is the bound that says no tree of the body was built.
#[test]
fn the_request_model_is_read_without_a_full_parse() {
    let scan = routing::scan(
        br#"{"model":"alpha","messages":[{"role":"user","model":"decoy","stream":true}],"tools":[{"stream":true}],"stream":false,"temperature":0.5}"#,
    );
    assert_eq!(scan.model.as_deref(), Some("alpha"));
    assert_eq!(scan.stream, Some(false));
    assert_eq!(
        scan.models, 1,
        "one member of the top level named the model"
    );
    assert!(!scan.malformed, "the body was read to its end");
    assert_eq!(
        scan.keys, 5,
        "the visit counted the top level's members, and no nested key"
    );
    assert_eq!(
        routing::scan(br#"{"id_slot":3,"model":"quick"}"#).slot,
        SlotPin::Named(3),
        "the slot the gateway owns is read the same way"
    );
    // R-M3-44: the shapes of an `id_slot` the port must tell apart, read at the edge. Only `-1` is
    // the client's word for "you choose": every other negative is a value the launch has no slot
    // for, and the port writes nothing into the body that carries it.
    for (body, named) in [
        (&br#"{"id_slot":-1,"model":"quick"}"#[..], SlotPin::Unnamed),
        (&br#"{"id_slot":-2,"model":"quick"}"#[..], SlotPin::Foreign),
        (
            &br#"{"id_slot":-9223372036854775808,"model":"quick"}"#[..],
            SlotPin::Foreign,
        ),
        (&br#"{"id_slot":0,"model":"quick"}"#[..], SlotPin::Named(0)),
        (
            &br#"{"id_slot":null,"model":"quick"}"#[..],
            SlotPin::Unnamed,
        ),
        (&br#"{"model":"quick"}"#[..], SlotPin::Unnamed),
        (&br#"{"id_slot":9,"model":"quick"}"#[..], SlotPin::Named(9)),
        (
            &br#"{"id_slot":18446744073709551616,"model":"quick"}"#[..],
            SlotPin::Foreign,
        ),
        (&br#"{"id_slot":1.5,"model":"quick"}"#[..], SlotPin::Foreign),
        (
            &br#"{"id_slot":true,"model":"quick"}"#[..],
            SlotPin::Foreign,
        ),
        (&br#"{"id_slot":[1],"model":"quick"}"#[..], SlotPin::Foreign),
        (
            &br#"{"id_slot":{"a":1},"model":"quick"}"#[..],
            SlotPin::Foreign,
        ),
    ] {
        assert_eq!(
            routing::scan(body).slot,
            named,
            "{}",
            String::from_utf8_lossy(body)
        );
    }

    // The place of the `model` value, which the splice writes its id over: the value's own bytes,
    // blank space excluded, found without a table of the members. A key written in escapes is the
    // key it decodes to; two members of one key leave no place to write, because the port refuses
    // the body; a body that is not UTF-8 text has none either, and the splice says so.
    let at = routing::scan(br#"{"model"  :  "quick" }"#).model_at;
    assert_eq!(at, Some(13..20), "the value's own bytes, quoted");
    assert_eq!(
        routing::scan(br#"{ "\u006d\u006fdel": "quick", "n": [1, {"model": 2}] }"#).model_at,
        Some(21..28),
        "an escaped key is the key it spells, and a `model` inside a value is not a key"
    );
    assert_eq!(
        routing::scan(br#"{"a":1,"model":5,"b":2}"#).model_at,
        Some(15..16),
        "a number has its place too; the scan names no model in it, and the splice writes nothing"
    );
    assert_eq!(
        routing::scan(br#"{"prompt":"hi"}"#).model_at,
        None,
        "a body that names no model has no place to write"
    );
    assert_eq!(
        routing::scan(br#"{"model":"a","model":"b"}"#).model_at,
        None,
        "a body with two of them is refused, and is spliced nowhere"
    );
    assert_eq!(
        routing::scan(br#"{"model":"quick","p":"x"}"#).model_at,
        Some(9..16),
        "the value's bytes, and not the member's"
    );
    // A byte that is not UTF-8, inside a value the scan reads past: the name is read, and the body
    // has no place the port can write text into.
    let not_text = [
        0x7b_u8, b'"', b'm', b'o', b'd', b'e', b'l', b'"', b':', b'"', b'q', b'u', b'i', b'c',
        b'k', b'"', b',', b'"', b'p', b'"', b':', b'"', 0xff, b'"', b'}',
    ];
    let scan = routing::scan(&not_text);
    assert!(!scan.malformed, "the scan reads the body it is given");
    assert_eq!(scan.model.as_deref(), Some("quick"));
    assert_eq!(
        scan.model_at, None,
        "bytes that are not UTF-8 text have no place the port can write"
    );

    // A truth and a whole number are not spelled as text: a value of another kind is read past and
    // copies nothing of itself.
    let not_its_kind = routing::scan(
        br#"{"stream":"a string where a truth belongs","id_slot":"12","model":"quick"}"#,
    );
    assert_eq!(not_its_kind.stream, None);
    assert_eq!(
        not_its_kind.slot,
        SlotPin::Foreign,
        "a string where a number belongs is a value the port has no slot for"
    );
    assert_eq!(not_its_kind.model.as_deref(), Some("quick"));
    assert!(!not_its_kind.malformed);

    // A value at a depth is never one of the gateway's fields, and a body that is not a JSON
    // object is marked: the gateway has no name to route out of it.
    for (body, object) in [
        (r#"{"nested":{"model":"decoy"}}"#, true),
        (r#"[{"model":"decoy"}]"#, false),
        (r#"{"model":null,"stream":"yes"}"#, true),
        (r#"{"model":5}"#, true),
        ("not json", false),
        ("[]", false),
        ("", false),
    ] {
        let scan = routing::scan(body.as_bytes());
        assert_eq!(scan.model, None, "{body}");
        assert_eq!(scan.stream, None, "{body}");
        assert_eq!(scan.malformed, !object, "{body} is an object: {object}");
    }
    assert_eq!(
        routing::scan(r#"{"model":null,"stream":"yes"}"#.as_bytes()).models,
        1,
        "a `model` whose value is not text is still a member that named the model"
    );

    // Two members of one key are two names, and a nesting past the depth the reader goes is an
    // end it did not reach: both are marked, and neither is answered from the model the port has.
    let two = routing::scan(br#"{"model":"alpha","model":"quick"}"#);
    assert_eq!(
        two.models, 2,
        "the count is the refusal, not a reading of one of them"
    );
    assert!(!two.malformed, "the body was readable");
    // A nesting past the depth a JSON reader commonly allows is skipped, not recursed and not
    // lost: the fields of the top level are read on both sides of it, and no tree stands behind.
    let deep = routing::scan(
        format!(
            r#"{{"model":"gamma","a":{},"stream":true}}"#,
            "[".repeat(20_000) + &"]".repeat(20_000)
        )
        .as_bytes(),
    );
    assert!(!deep.malformed, "the deep value was read past to its end");
    assert_eq!(deep.model.as_deref(), Some("gamma"));
    assert_eq!(
        deep.stream,
        Some(true),
        "the field after the deep value is read"
    );
    assert_eq!(
        deep.keys, 3,
        "three members of the top level, and no nested key"
    );
}

/// A gateway in the state a stop leaves: no model, and no reason beside the stop.
pub(super) fn stopped_fixture() -> (Arc<FakeHost>, Hibernation, Port, Port, Arc<GatewayPorts>) {
    // The claimed pair, kept on the pool: the tests of this fixture dial and bind the backend
    // port the gateway derives from the public one, so that number is settled at the draw.
    let public = Port::from(test_ports::reserve_gateway_port_claimed(true));
    let admission = Hibernation::with_clock(
        HibernationPolicy {
            enabled: true,
            ..Default::default()
        },
        Arc::new(|| Duration::ZERO),
    );
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway =
        GatewayPorts::with_limits(&host, events, admission.clone(), Limits::DEFAULT).unwrap();
    gateway.ensure(public).expect("the fixture gateway listens");
    (
        host,
        admission,
        public,
        private_port(public).unwrap(),
        gateway,
    )
}

/// The role names of the catalog route: a request whose `model` is a role name resolves to the row
/// that owns the role, in the catalog's order — a key, then an alias, then the served id, then a
/// role name — and is spliced to the id that row's backend serves (BC-08). The role is the
/// client's name for a job, not a name of a model: the wire never carries it.
#[test]
fn a_role_name_in_the_request_routes_to_its_model() {
    let (host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "served-alpha", "{response}");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the role is resolved to the key, and the wire names the id the backend serves"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "the role names the model this port answers for, so nothing switches"
    );
    backend.join().unwrap();
    wait_for_release(
        &admission,
        "the request of a role name to release admission",
    );
    assert!(
        !recorded(&gateway, "gateway_request_routed").is_empty(),
        "a request routed by its role is in the event log"
    );
}

/// A role's mode is a mode of the model the role names. A model whose backend applies no mode —
/// the row of an engine that takes its mode per request, not per launch — cannot be launched in
/// one: the port refuses the request with 409 `mode_not_applied` and asks the lifecycle host for
/// nothing (R-7). The model that serves keeps serving; the refusal is written before any fence.
#[test]
fn a_role_mode_the_backend_cannot_apply_is_refused() {
    let (host, admission, _clock, public, _private, gateway) = host_fixture_with(Limits::DEFAULT);
    gateway.publish_routing_view(role_mode_view(admission.epoch()));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"role-beta","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 409 "), "{response}");
    let body = body_of(&response);
    assert_eq!(body["error"]["code"], "mode_not_applied", "{response}");
    assert_eq!(body["error"]["type"], "inference_gateway", "{response}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .starts_with("this port cannot run beta in the mode thinking"),
        "{response}"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "a mode this model cannot apply asks the host to launch nothing"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the serving model is untouched"
    );
    assert_eq!(
        admitted(&admission),
        0,
        "and the refused request took no ticket"
    );
    budget_is_empty_again(&gateway, "the refused role-mode request");
}

/// The role's mode rides the switch (R-7, BC-08, R-M3-34): a role that names the model this port
/// answers for, in a mode the running launch is not in, is the switch of that model **into that
/// mode** — the same fence, the same drain, one host call carrying the mode, and the launch that
/// lands runs it. The fixture's gate runs `alpha`, the model the view resolves, in no mode: this is
/// the case the peek of `switching` used to pass through, and the test fails for it. The next
/// request of the same role is forwarded: the pair is the port's now, and a mode the launch
/// already runs is asked for no second relaunch and no second fence.
#[test]
fn a_role_mode_change_switches_the_model_with_its_mode() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(None);
    let request = r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#;

    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let first = post(public, "/v1/chat/completions", request);
    backend.join().unwrap();
    drop(arrived);

    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{first}");
    assert_eq!(asked[0].model_key, "alpha", "the role names its model");
    assert_eq!(
        asked[0].mode.as_deref(),
        Some("thinking"),
        "and the switch carries the role's mode"
    );
    assert_eq!(
        admission
            .target()
            .expect("the switch installed a launch")
            .mode
            .as_deref(),
        Some("thinking"),
        "the gate remembers the pair the switch installed, not the model alone"
    );

    // The publish the switch brought says the launch runs the mode: the same request is now the
    // pair this port answers for, and switches nothing.
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let second = post(public, "/v1/chat/completions", request);
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();

    assert!(second.starts_with("HTTP/1.1 200"), "{second}");
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the request of the role is served by the model in its mode"
    );
    assert_eq!(
        host.switches().len(),
        1,
        "a mode the launch already runs asks for no second switch"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the pair the port answers for fences nothing"
    );
    wait_for_release(&admission, "the role-mode requests to release admission");
    budget_is_empty_again(&gateway, "the role-mode requests");
}

/// R-M3-34, the first case: a request naming the **plain model key** asks for no mode of its own,
/// and the mode the launch runs in is the mode that serves it. The model that runs is not switched
/// for its key: no fence, no drain, no host call, and the launch keeps the mode the role of that
/// model asked for earlier.
#[test]
fn a_plain_key_request_keeps_the_mode_the_launch_runs() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(Some("thinking"));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"alpha","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the plain key is spliced to the id of its row, and the mode of the launch is untouched"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "the model that runs is no switch for a request that asks no mode"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the endpoint is never fenced for it"
    );
    assert_eq!(
        admission.target().expect("alpha runs").mode.as_deref(),
        Some("thinking"),
        "and the launch stays in the mode it runs"
    );
    assert_eq!(
        gateway.switch_windows(),
        Vec::<String>::new(),
        "no switch, so no backoff window"
    );
    wait_for_release(&admission, "the plain-key request to release admission");
    budget_is_empty_again(&gateway, "the plain-key request");
}

/// The peek's **wildcard**, reached on the switch path (C2 m2, m5): the gate runs `alpha` in the mode
/// `thinking` and the published view names **beta** loaded, so the routing table sends a plain
/// `alpha` request to the switch — the only way a request that asks **no** mode reaches the peek at
/// all (the plain-key tests above are decided by the table and never call `switch_to`, so they pin
/// the rule at the table and not here). The peek reads a request that asks no mode as the mode that
/// runs answers it: no fence, no drain, no host call, and the launch that runs serves the request in
/// its own mode. A peek that required the modes to be equal switched this request into a restart of
/// the model that already runs it.
#[test]
fn a_plain_key_on_the_switch_path_is_answered_by_the_mode_that_runs() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(Some("thinking"));
    gateway.publish_routing_view(beta_serving_view(admission.epoch()));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"alpha","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the whole name is spliced to the id of the row it resolved to"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "the peek of the switch answers a request that asks no mode: the host is asked nothing"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the endpoint was never fenced for it"
    );
    assert_eq!(
        admission.blocked_reason(),
        None,
        "no fence of a switch nobody needed stands on the port"
    );
    assert_eq!(
        admission.target().expect("alpha runs").mode.as_deref(),
        Some("thinking"),
        "the launch keeps the mode it runs"
    );
    assert_eq!(
        gateway.switch_windows(),
        Vec::<String>::new(),
        "no switch, so no backoff window"
    );
    wait_for_release(&admission, "the plain-key switch ask to release admission");
    budget_is_empty_again(&gateway, "the plain-key switch ask");
}

/// The pair the launch runs is what the port answers for: a request naming the **role** whose mode
/// is the launch's is forwarded by the same peek, and asks for no fence, no drain and no host
/// call. This is the rule that keeps one client of a role from paying a restart per request.
#[test]
fn a_role_asking_the_mode_the_launch_runs_switches_nothing() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(Some("thinking"));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"role-alpha","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "the role asks the pair this port already answers for: the peek answers, the host is \
         asked nothing"
    );
    assert_eq!(admission.phase(), Phase::Loaded, "and nothing fences");
    wait_for_release(
        &admission,
        "the request of the running pair to release admission",
    );
    budget_is_empty_again(&gateway, "the request of the running pair");
}

/// The peek reads the pair in every phase a launch is coming up in (R-M3-34, review C1: one test
/// per phase): `alpha` is `Loading` **in the mode the role asks** — the launch of the pair is
/// on its way — so the request of that role takes no fence, asks the host nothing, and is served
/// by the launch when it becomes ready.
#[test]
fn a_role_mode_the_launch_is_coming_up_in_asks_for_no_second_switch() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(Some("thinking"));
    let target = admission
        .target()
        .expect("the fixture gate runs alpha in its mode");
    admission.loading(target);
    // The view the port reads is the one before the launch: `alpha` loaded in no mode, which is
    // what sends the request to the switch. The gate says the pair is coming up. The publish is a
    // newer version of the fixture's, stamped with the epoch `loading` opened, which is the epoch
    // the request's own ticket will carry.
    let before_the_launch = role_mode_view(admission.epoch());
    gateway.publish_routing_view(Arc::new(RoutingView {
        version: 2,
        ..RoutingView::clone(&before_the_launch)
    }));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request =
        std::thread::spawn(move || post(public, "/v1/chat/completions", ROLE_ALPHA_REQUEST));
    // The barrier the pin needs (C2 m5): the request's ticket stands at the gate only **after** the
    // peek ran, so this is the proof that the pair it read was the `Loading` one. Without it the
    // test thread wins the race, the request meets `Loaded`, and the `Loading` leg of the peek is
    // pinned by nothing.
    crate::testkit::wait_until("the request to stand at the gate", PATIENCE, || {
        admitted(&admission) >= 1
    });
    assert_eq!(
        admission.phase(),
        Phase::Loading,
        "the launch of the pair is still coming up while the request waits"
    );
    // The launch of the pair becomes ready behind the request that is waiting for its ticket.
    admission.mark_ready();
    let response = request
        .join()
        .expect("the request of a launch that is coming up is answered");
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the request is served by the launch that came up in the mode its role asks"
    );
    assert_eq!(
        host.switch_calls(),
        0,
        "a launch coming up in the pair the role asks is asked for no second switch"
    );
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the endpoint was never fenced for it"
    );
    wait_for_release(
        &admission,
        "the request of a coming-up pair to release admission",
    );
    budget_is_empty_again(&gateway, "the request of a coming-up pair");
}

/// R-M3-34, the second case: a request naming the plain key of a model this port does **not**
/// answer for is the switch of the model's default — the ask carries no mode, the launch that lands
/// runs no mode, and the gate remembers it so. The mode a role asks is the only thing that puts a
/// mode on a switch.
#[test]
fn a_plain_key_request_for_an_unloaded_model_uses_its_default_mode() {
    let (host, admission, _clock, public, private, gateway) = role_mode_fixture(None);
    let (arrived, backend) = answering(
        private,
        &json_answer(
            r#"{"id":"c1","object":"chat.completion","model":"served-beta","choices":[]}"#,
        ),
    );

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
    );
    let wire = arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&wire),
        r#"{"model":"served-beta","messages":[{"role":"user","content":"hi"}]}"#,
        "the switch is to the row the key names"
    );
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{response}");
    assert_eq!(asked[0].model_key, "beta");
    assert_eq!(
        asked[0].mode, None,
        "a plain key asks for no mode: the model's own default is the launch"
    );
    assert_eq!(
        admission.target().expect("the switch installed beta").mode,
        None,
        "and the gate remembers the launch as the modeless pair it is"
    );
    wait_for_release(&admission, "the switched request to release admission");
    budget_is_empty_again(&gateway, "the switched plain-key request");
}

/// `preferred_roles` is the catalog's suggestion of what a model is good for, and a word of the
/// private pool token: it is no name the port routes. The row that carries the token is named by
/// its key, its aliases, its served id and the role names of `[roles]`, and by nothing else; a
/// request naming the token's word is the name this catalog does not have.
#[test]
fn preferred_roles_stay_a_suggestion() {
    let (_host, _admission, public, _private, _gateway) = routing_fixture();

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"swarm","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 404 "), "{response}");
    let body = body_of(&response);
    assert_eq!(body["error"]["code"], "model_not_found", "{response}");
    let rows = body["data"].as_array().expect("the 404 carries the list");
    for row in rows {
        assert!(
            row["roles"]
                .as_array()
                .expect("every row names its roles")
                .iter()
                .all(|role| role.as_str() != Some("swarm")),
            "the pool token is no role of {row}"
        );
    }
}
