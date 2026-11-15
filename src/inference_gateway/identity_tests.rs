//! The identity of a routed request, on the way back: the answer of a request that did not ask
//! for a stream is read whole and its `model` is verified against the model the gateway routed
//! to, and an answer that names another model is a 502 `identity_mismatch` with an event beside
//! it. A request that asked for a stream is never verified and never rewritten: its frames reach
//! the client as the backend sent them, which is the pinned rule (a client learns what it is
//! talking to from `/v1/models`, where the gateway answers with its own rows).
//!
//! The table holds in every state of the launch: a view with rows and no loaded model answers an
//! unknown name with the 404, and a routable name that is not the model the port would wake with
//! the 409. It refuses without waking, so nothing is loaded by a request the port turned away.
//! Only a view with no rows — a gateway nobody has published to — routes nothing.
//!
//! The other half of the gate's Identity set is the way a client learns what it is talking to:
//! `GET /v1/models` is answered by the gateway's own rows, in every phase of the launch, and the
//! backend's list is never proxied. The read is of the port's cache and never of the host:
//! a cache of a launch that is gone answers at once, and the refresh it asks for runs behind the
//! answer. The rows are the allowlisted ones: the keys a
//! client names a model by — key, aliases, the served id, the role names — the slot facts of
//! each model's launch, the second the catalog was loaded (`created`) and the derived
//! `worker_pool` ability, which is the catalog's pool token **and** a stated count of two slots.
//! Six keys of
//! the catalog (`local_path`, `file`, `backend_program`, `hint`, `performance_history`,
//! `model_ref`) are not keys of a public row, and the answer carries no path at all.
//!
//! The subtree under the list is the port's own read as well: `GET /v1/models/{id}` is
//! **that row** — the object the list carries, for the key, an alias, the served id or the role
//! name the name resolves to — a name the view has no row for is the 404 with the list beside it,
//! and no path below `/v1/models/` reaches a backend, whatever its method.

use super::accept_tests::recorded;
use super::core_tests::{host_fixture, read_request};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, connect, get, read_until_closed,
    scripted_backend, unserved_backend, wait_for_release,
};
use super::routing_tests::{
    CREATED, SERVED_ANSWER, alpha_row, answering, beta_row, json_answer, post, routing_fixture,
};
use super::*;
use crate::hibernation::{BlockReason, Phase};
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use crate::testkit::PATIENCE;
use std::io::Write;

/// A catalog the port has published, with no model loaded, and the model the launch gate remembers
/// — `fixture`, the one a request would wake — among its rows. `alpha` is routable and is not the
/// one that wakes.
fn wake_target_view(epoch: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: None,
        default: Some("fixture".to_owned()),
        created: CREATED,
        models: vec![
            RoutingModel {
                key: "fixture".to_owned(),
                aliases: vec!["fixture".to_owned()],
                served_model_id: "served-fixture".to_owned(),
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
                loaded: false,
                vision: None,
                is_default: true,
            },
            RoutingModel {
                key: "alpha".to_owned(),
                aliases: vec!["alias-alpha".to_owned()],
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
                loaded: false,
                vision: None,
                is_default: false,
            },
        ],
    })
}

/// A client that POSTs `body` and reads the answer until the connection ends.
fn post_and_read(public: Port, path: &str, body: &str) -> String {
    let mut client = connect(public);
    client
        .write_all(
            format!(
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .unwrap();
    let mut received = Vec::new();
    read_until_closed(&mut client, &mut received);
    String::from_utf8_lossy(&received).into_owned()
}

/// The SSE answer of the fixture backend: two chunks, each naming a model the gateway did not
/// route to, and the closing chunk.
const SSE_HEAD: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";

/// A streamed request is not verified and not rewritten: every frame the backend sent reaches the
/// client, whatever model its payload names, and the answer is the backend's own 200.
#[test]
fn a_streamed_request_passes_its_frames_through_unchanged() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let first = r#"{"id":"chatcmpl-1","model":"served-somewhere-else","choices":[]}"#;
    let one = format!("data: {first}\n\n");
    let two = "data: [DONE]\n\n";
    let backend = scripted_backend(private, move |mut stream| {
        let (_head, _body) = read_request(&mut stream);
        stream
            .write_all(
                format!(
                    "{SSE_HEAD}{:x}\r\n{one}\r\n{:x}\r\n{two}\r\n0\r\n\r\n",
                    one.len(),
                    two.len()
                )
                .as_bytes(),
            )
            .unwrap();
        stream.flush().unwrap();
    });

    let response = post_and_read(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        response.contains(&format!("data: {first}")),
        "the streamed frame is the backend's own: {response}"
    );
    assert!(response.contains("data: [DONE]"), "{response}");
    assert!(
        !response.contains("identity_mismatch"),
        "a stream is never verified: {response}"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the streamed request to release admission");
    assert!(
        recorded(&gateway, "gateway_request_routed")
            .iter()
            .all(|message| !message.contains("served-somewhere-else")),
        "no mismatch is claimed for a stream"
    );
}

/// The answer of a routed, non-streaming request that names the routed model reaches the client
/// as the backend sent it, byte for byte, with the status and the headers the backend chose.
#[test]
fn an_answer_that_names_the_routed_model_reaches_the_client_byte_for_byte() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    let (_, body) = response.split_once("\r\n\r\n").unwrap();
    assert_eq!(
        body, SERVED_ANSWER,
        "the verified answer is forwarded as it came"
    );
    assert!(
        response.contains("content-length"),
        "the answer keeps the head the backend wrote: {response}"
    );
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the routed request to release admission");
    assert!(recorded(&gateway, "gateway_request_routed").len() <= 1);
}

/// An answer that names no model is not contradicted: the gateway verified what it could, and the
/// backend's own body is what the client reads.
#[test]
fn an_answer_that_names_no_model_is_forwarded() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let answer = r#"{"id":"cmpl-1","object":"text_completion","choices":[]}"#;
    let (arrived, backend) = answering(private, &json_answer(answer));

    let response = post(public, "/completion", r#"{"model":"quick","prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(response.split_once("\r\n\r\n").unwrap().1, answer);
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the request to release admission");
}

/// A content type written in another case is still JSON: the answer of the routed request is read
/// whole and verified, and a model it names that is not the routed one is a mismatch.
#[test]
fn an_answer_of_a_content_type_written_in_upper_case_is_verified() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let answer = r#"{"id":"chatcmpl-1","model":"served-somewhere-else","choices":[]}"#;
    let backend = scripted_backend(private, move |mut stream| {
        let (_head, _body) = read_request(&mut stream);
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: Application/JSON\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .as_bytes(),
            )
            .unwrap();
        stream.flush().unwrap();
    });

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_eq!(
        body_of(&response)["error"]["code"],
        "identity_mismatch",
        "a JSON answer is JSON whatever case its type is written in: {response}"
    );
    backend.join().unwrap();
    drop(response);
    wait_for_release(&admission, "the mismatched answer to release admission");
}

/// An answer whose length is not declared is not buffered, and so is not verified: a chunked body
/// is relayed frame by frame, and a `model` the gateway did not route to stays the backend's.
#[test]
fn a_chunked_answer_is_not_buffered() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    let answer = r#"{"id":"chatcmpl-1","model":"served-somewhere-else","choices":[]}"#;
    let backend = scripted_backend(private, move |mut stream| {
        let (_head, _body) = read_request(&mut stream);
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{answer}\r\n0\r\n\r\n",
                    answer.len()
                )
                .as_bytes(),
            )
            .unwrap();
        stream.flush().unwrap();
    });

    let response = post_and_read(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("served-somewhere-else"), "{response}");
    backend.join().unwrap();
    wait_for_release(&admission, "the request to release admission");
    assert!(
        recorded(&gateway, "gateway_request_routed")
            .iter()
            .all(|message| !message.contains("served-somewhere-else")),
        "an answer the gateway does not hold is not called a mismatch"
    );
}

/// A gateway whose view has no rows is a gateway nobody published to: it forwards the body as it
/// came, to the port of its launch, and answers no refusal of its own for a name the view does not
/// have. This is the state before the daemon's first publish, and the only state that routes
/// nothing.
#[test]
fn a_gateway_that_has_never_been_published_to_routes_nothing() {
    let (_host, admission, _clock, public, private, _gateway) = host_fixture();
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));
    let request = r#"{"model":"gamma","messages":[{"role":"user","content":"hi"}]}"#;

    let response = post(public, "/v1/chat/completions", request);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        request,
        "the body is forwarded as the client sent it"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the forwarded request to release admission");
}

/// The model a sleeping launch wakes is the one a request has to name: it is routed to, and the
/// nameless request that means the catalog's default is routed to it too, because that is the
/// model the port remembers.
#[test]
fn a_sleeping_launch_wakes_for_the_name_it_remembers() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(wake_target_view(admission.epoch()));
    let (arrived, backend) = answering(
        private,
        &json_answer(
            r#"{"id":"c1","object":"chat.completion","model":"served-fixture","choices":[]}"#,
        ),
    );

    let response = post(
        public,
        "/completion",
        r#"{"model":"fixture","prompt":"hi"}"#,
    );

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the model the port would wake answers: {response}"
    );
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-fixture","prompt":"hi"}"#,
        "the name of the sleeping model is spliced to the id its server serves"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the woken request to release admission");

    // The same launch, asked by a request that names nothing: it means the catalog's default,
    // which is the model the port remembers, and it is forwarded.
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(wake_target_view(admission.epoch()));
    let (arrived, backend) = answering(
        private,
        &json_answer(
            r#"{"id":"c2","object":"text_completion","model":"served-fixture","choices":[]}"#,
        ),
    );

    let response = post(public, "/completion", r#"{"prompt":"hi"}"#);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"prompt":"hi"}"#,
        "the request that named no model keeps its bytes, and goes to the model that wakes"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the second request to release admission");
}

/// The same catalog, as the port answers it after it switched to `alpha`.
fn alpha_switched_view() -> RoutingView {
    let mut view = (*wake_target_view(0)).clone();
    view.version = 2;
    view.serving = Some("alpha".to_owned());
    for model in &mut view.models {
        model.loaded = model.key == "alpha";
    }
    view
}

/// A sleeping launch switches for a routable name it does not wake, and refuses an unknown name
/// with the list: the table of the loaded state holds here too, and the switch — not a refusal —
/// is what answers a name the port does not remember.
#[test]
fn a_sleeping_launch_switches_for_a_name_it_does_not_wake() {
    let (host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(wake_target_view(admission.epoch()));
    host.switch_publishes(alpha_switched_view());
    let (arrived, backend) = answering(
        private,
        &json_answer(
            r#"{"id":"c1","object":"text_completion","model":"served-alpha","choices":[]}"#,
        ),
    );

    let other = post(public, "/completion", r#"{"model":"alpha","prompt":"hi"}"#);

    assert!(
        other.starts_with("HTTP/1.1 200"),
        "the routable name the port does not wake is switched for, not refused: {other}"
    );
    assert_eq!(body_of(&other)["model"], "served-alpha", "{other}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-alpha","prompt":"hi"}"#,
        "the name is spliced to the id the switched launch serves"
    );
    backend.join().unwrap();
    let asked = host.switches();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].model_key, "alpha");

    let unknown = post(public, "/completion", r#"{"model":"gamma","prompt":"hi"}"#);
    assert_gateway_error(&unknown, 404, "gamma");
    assert_eq!(
        body_of(&unknown)["error"]["code"],
        "model_not_found",
        "an unknown name is a 404 with the list in every state that has rows: {unknown}"
    );
    let list = body_of(&unknown);
    let ids: Vec<&str> = list["data"]
        .as_array()
        .unwrap_or_else(|| panic!("no list in {unknown}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        ids,
        ["served-alpha", "served-fixture", "role-alpha"],
        "the model the switch landed on first, the other served id, then the role names"
    );

    assert_eq!(
        admitted(&admission),
        0,
        "the switched request gave its place back, and the 404 never asked for one"
    );
}

/// A refusal of the routing path never reaches the backend, whatever the route: the port that
/// would answer is the one that stays untouched. Each body is named with the code it has to get,
/// so a swapped arm of the table fails this test and not a disjunction.
#[test]
fn a_routing_refusal_never_dials_the_backend() {
    let (_host, admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);

    for (body, code) in [
        (
            r#"{"model":"gamma","messages":[{"role":"user","content":"hi"}]}"#,
            "model_not_found",
        ),
        // A role name routes now; a name of none of the four kinds is the 404.
        (
            r#"{"model":"role-gamma","messages":[{"role":"user","content":"hi"}]}"#,
            "model_not_found",
        ),
        (
            r#"{"model":"beta","model":"alpha","messages":[{"role":"user","content":"hi"}]}"#,
            "duplicate_model_key",
        ),
    ] {
        let response = post(public, "/v1/chat/completions", body);
        assert_eq!(
            body_of(&response)["error"]["code"],
            code,
            "the table answers this body with its own word: {response}"
        );
    }

    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "no refusal asked for a place in the queue"
    );
}

/// The catalog the list answers with, as the port publishes it while `alpha` serves: the loaded
/// single-slot model with two aliases and a role, `beta` the worker pool (a launch of two slots,
/// pinned), and `gamma`, a row with no alias, no role and no slot facts to derive an ability from.
/// The list tests answer it, and `failure_tests` reads it for the answers of the phases.
pub(super) fn list_view(epoch: u64) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha_row(true), beta_row(false), gamma_row(false)],
    })
}

/// The routable row of `gamma`: nothing to derive from, so its row says so in every slot key.
fn gamma_row(loaded: bool) -> RoutingModel {
    RoutingModel {
        key: "gamma".to_owned(),
        aliases: vec![],
        served_model_id: "served-gamma".to_owned(),
        roles: vec![],
        modes: vec![],
        mode: None,
        context_window: 1024,
        parallel_slots: None,
        slot_context: None,
        effective_slots: None,
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded,
        vision: None,
        is_default: false,
    }
}

/// The row of `delta`, which only the switch's publish brings in: its presence in the list is how
/// a test sees that the answer moved to the newer publish and is not the cache of the launch that
/// is gone.
fn delta_row() -> RoutingModel {
    RoutingModel {
        key: "delta".to_owned(),
        aliases: vec!["alias-delta".to_owned()],
        served_model_id: "served-delta".to_owned(),
        roles: vec![ModelRole::named("role-delta")],
        modes: vec![],
        mode: None,
        context_window: 8192,
        parallel_slots: Some(1),
        slot_context: Some(8192),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded: true,
        vision: None,
        is_default: false,
    }
}

/// The same catalog as the port answers it after it switched to `beta`: `beta` serves, `alpha`
/// waits, and the catalog gained `delta`. The epoch is the host's to stamp when the switch lands.
fn switched_list_view() -> RoutingView {
    RoutingView {
        version: 2,
        epoch: None,
        serving: Some("beta".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED + 60,
        models: vec![
            alpha_row(false),
            beta_row(true),
            gamma_row(false),
            delta_row(),
        ],
    }
}

/// The ids of the list of `list_view`: its three served ids in the catalog's order, then the two
/// role names, in the order of the rows that carry them.
const LIST_IDS: [&str; 5] = [
    "served-alpha",
    "served-beta",
    "served-gamma",
    "role-alpha",
    "role-beta",
];

/// The ids of the list of `switched_list_view`: `delta` and its role come with the switch, and
/// `beta`, the model that serves after it, is the first entry.
const SWITCHED_LIST_IDS: [&str; 7] = [
    "served-beta",
    "served-alpha",
    "served-gamma",
    "served-delta",
    "role-alpha",
    "role-beta",
    "role-delta",
];

/// The ids of a list answer, in the order the port answered them.
fn ids(body: &serde_json::Value) -> Vec<String> {
    body["data"]
        .as_array()
        .unwrap_or_else(|| panic!("no list in {body}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The row of the list whose `model_key` is `key`.
fn row_of(body: &serde_json::Value, key: &str) -> serde_json::Value {
    body["data"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|row| row["model_key"] == key)
        .cloned()
        .unwrap_or_else(|| panic!("no row of {key} in {body}"))
}

/// The keys a public row has, and nothing else: the allowlist of T-042 and R-2, sorted as a test
/// reads them. A key added to `PublicModelRow` is a failure here, so that the row a client reads
/// is written down where the answer is checked.
const PUBLIC_KEYS: [&str; 19] = [
    "aliases",
    "context_length",
    "context_window",
    "created",
    "effective_slots",
    "engine",
    "id",
    "loaded",
    "meta",
    "model_key",
    "object",
    "owned_by",
    "parallel_slots",
    "roles",
    "slot_admission",
    "slot_context",
    "slot_policy",
    "vision",
    "worker_pool",
];

/// The keys of the catalog that may never be keys of a public row, and the words of the catalog's
/// own lists: they are the daemon's spelling, not a public contract. The three catalog paths the
/// control socket publishes are on the list: the public port names no file. The `fit`
/// verdict of a row is on it too: a model list the port serves names no card of this
/// machine, and the allow-list of the public row did not change with it.
const PRIVATE_KEYS: [&str; 12] = [
    "fit",
    "local_path",
    "file",
    "backend_program",
    "hint",
    "performance_history",
    "catalog_path",
    "local_config_path",
    "user_catalog_path",
    "model_ref",
    "traits",
    "capabilities",
];

/// `GET /v1/models` is the gateway's own rows, and the port answers it in the `Loaded`
/// phase too. The backend's list is not proxied — nothing dials the backend — the answer is the
/// rows of the published view, key for key, and the read asks for no place in the queue.
#[test]
fn the_model_list_is_the_gateways_rows_while_the_model_is_loaded() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fixture launch is loaded: the phase that used to proxy the backend's list"
    );

    let listing = get(public, "/v1/models");

    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    let body = body_of(&listing);
    assert_eq!(body["object"], "list", "{listing}");
    let rows = body["data"].as_array().expect("a list");
    assert_eq!(
        serde_json::Value::Array(rows[..3].to_vec()),
        serde_json::json!([
            {
                "id": "served-alpha",
                "object": "model",
                "created": 1_700_000_000_u64,
                "owned_by": "inference-brain",
                "model_key": "alpha",
                "context_window": 4096,
                "context_length": 4096,
                "meta": { "n_ctx": 4096 },
                "engine": "llama-cpp",
                "loaded": true,
                "aliases": ["alias-alpha", "quick"],
                "roles": ["role-alpha"],
                "parallel_slots": 1,
                "slot_context": 4096,
                "effective_slots": 1,
                "slot_policy": null,
                "worker_pool": false,
                "slot_admission": "count",
                "vision": null
            },
            {
                "id": "served-beta",
                "object": "model",
                "created": 1_700_000_000_u64,
                "owned_by": "inference-brain",
                "model_key": "beta",
                "context_window": 2048,
                "context_length": 2048,
                "meta": { "n_ctx": 2048 },
                "engine": "llama-cpp",
                "loaded": false,
                "aliases": [],
                "roles": ["role-beta"],
                "parallel_slots": 2,
                "slot_context": 1024,
                "effective_slots": 2,
                "slot_policy": "split_evenly",
                "worker_pool": true,
                "slot_admission": "emulated",
                "vision": null
            },
            {
                "id": "served-gamma",
                "object": "model",
                "created": 1_700_000_000_u64,
                "owned_by": "inference-brain",
                "model_key": "gamma",
                "context_window": 1024,
                "context_length": 1024,
                "meta": { "n_ctx": 1024 },
                "engine": "llama-cpp",
                "loaded": false,
                "aliases": [],
                "roles": [],
                "parallel_slots": null,
                "slot_context": null,
                "effective_slots": null,
                "slot_policy": null,
                "worker_pool": false,
                "slot_admission": "unbounded",
                "vision": null
            }
        ]),
        "the list is the gateway's rows, in the catalog's order"
    );
    // The roles come after the served ids, each under its own name with the row's facts.
    let roles: Vec<(&str, &str)> = rows[3..]
        .iter()
        .map(|row| {
            (
                row["id"].as_str().unwrap_or_default(),
                row["model_key"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(roles, [("role-alpha", "alpha"), ("role-beta", "beta")]);
    assert_eq!(
        rows[3]["loaded"], true,
        "the role of the model that runs is loaded"
    );
    assert_eq!(rows[4]["context_length"], 2048);
    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "the port's own list asks for no place in the queue"
    );
}

/// The six private keys are never built for this surface. Every row of the
/// port's list, and of the list a refused name is answered with, names exactly the allowlist, and
/// the body of the answer carries no key of the catalog and no path.
#[test]
fn no_private_field_ever_reaches_the_public_list() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);

    let listing = get(public, "/v1/models");
    let refused = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"epsilon","messages":[{"role":"user","content":"hi"}]}"#,
    );
    assert_gateway_error(&refused, 404, "epsilon");

    for (what, body) in [("the list", &listing), ("the 404's list", &refused)] {
        let rows = body_of(body)["data"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("no rows in the {what}: {body}"));
        assert!(!rows.is_empty(), "{what} has rows to check");
        for row in &rows {
            let object = row.as_object().expect("a row is an object");
            let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(
                keys, PUBLIC_KEYS,
                "a row of {what} names the allowlist and nothing else"
            );
            for key in PRIVATE_KEYS {
                assert!(
                    !object.contains_key(key),
                    "{key} is no key of {what}: {row}"
                );
            }
        }
        // A path names a file, a directory or a program: none of them belongs in an answer of this
        // port, and the row values are ids, words and numbers.
        let text = body_of(body).to_string();
        assert!(!text.contains('/'), "{what} carries no path: {text}");
        assert!(
            !text.contains("swarm"),
            "the catalog's token is no public word: {text}"
        );
    }

    assert_untouched(&backend);
}

/// `GET /v1/models/{id}` is the port's own document — **the row** `/v1/models` answers
/// for that model, object for object, and not wrapped in a list: the key, every alias, the served
/// id and every role name of the row resolve to it as the routing resolves a request's `model`.
/// The answer carries exactly the allowlist (the document is derived, like the list, and
/// has no field a private key could be written into), asks for no place in the queue, dials no
/// backend, and stands in every phase the list stands in: a stopped port answers it 200.
#[test]
fn a_model_document_is_the_rows_own() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fixture launch is loaded: the phase whose backend's answer used to be proxied"
    );

    let listing = body_of(&get(public, "/v1/models"));
    for (key, names) in [
        (
            "alpha",
            &[
                "alpha",
                "alias-alpha",
                "quick",
                "served-alpha",
                "role-alpha",
            ][..],
        ),
        ("beta", &["beta", "served-beta", "role-beta"][..]),
        ("gamma", &["gamma", "served-gamma"][..]),
    ] {
        let row = row_of(&listing, key);
        for name in names {
            let document = get(public, &format!("/v1/models/{name}"));
            assert!(
                document.starts_with("HTTP/1.1 200 "),
                "the port reads its own row for {name}: {document}"
            );
            let body = body_of(&document);
            assert_eq!(
                body, row,
                "the document of {name} is that row of the list: {document}"
            );
            let object = body.as_object().expect("a document is an object");
            let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(
                keys, PUBLIC_KEYS,
                "the document of {name} is a row, and a row is the allowlist: {document}"
            );
            for field in PRIVATE_KEYS {
                assert!(
                    !object.contains_key(field),
                    "{field} is no key of the document of {name}: {document}"
                );
            }
        }
    }

    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "the port's own document asks for no place in the queue"
    );

    // A closed phase: the stop. The list answers 200 there, and so does the document of a
    // name it has, with the same row: the phase decides nothing about this read either.
    admission.block(
        Phase::Stopped,
        BlockReason::Other("manual unload".into()),
        true,
    );
    let stopped = get(public, "/v1/models/alpha");
    assert!(
        stopped.starts_with("HTTP/1.1 200 "),
        "a stopped port answers its own document: {stopped}"
    );
    assert_eq!(
        body_of(&stopped),
        row_of(&listing, "alpha"),
        "the same row in the phase the list answers in"
    );
    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "no phase's document asked for a place in the queue"
    );
}

/// R-M3-30 read to the end (C2, c1-review M-3): the document route resolves the name the
/// client sent, **whole**, and cuts it only where it echoes the name back in a 404. A key, an alias,
/// a served id and a role name have no length the catalog bounds, so the version that cut first
/// answered a long alias of its own catalog with `model_not_found`. And the subtree's prefix is read
/// without regard to case, as the lifecycle prefixes are: a backend that folds case would serve a
/// path below the list from the model's own list.
#[test]
fn a_long_name_of_the_catalog_is_resolved_whole() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    let long = "q".repeat(400);
    let head = &long[..128];
    let alpha = RoutingModel {
        aliases: vec!["alias-alpha".to_owned(), long.clone()],
        ..alpha_row(true)
    };
    gateway.publish_routing_view(Arc::new(RoutingView {
        version: 1,
        epoch: Some(admission.epoch()),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![alpha, beta_row(false), gamma_row(false)],
    }));
    let backend = unserved_backend(private);
    let listing = body_of(&get(public, "/v1/models"));

    for spelling in [
        format!("/v1/models/{long}"),
        format!("/V1/Models/{long}"),
        format!("/v1/MODELS/{long}"),
    ] {
        let document = get(public, &spelling);
        assert!(
            document.starts_with("HTTP/1.1 200 "),
            "the port's own subtree, whatever the case of its prefix, resolves the whole name: \
             {spelling} => {document}"
        );
        assert_eq!(
            body_of(&document),
            row_of(&listing, "alpha"),
            "the row of the long alias is the row of the list: {spelling}"
        );
    }

    // A long name the port has no row for is the 404, and the name it echoes is the bounded one.
    let missing = get(public, &format!("/v1/models/{long}x"));
    let refused = body_of(&missing);
    assert_eq!(refused["error"]["code"], "model_not_found", "{missing}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(head),
        "the 404 names what the client sent: {message}"
    );
    assert!(
        !message.contains(&long),
        "and echoes it cut, not whole: {message}"
    );

    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "the long name asked for no place in the queue"
    );
}

/// A name the port does not have is the 404 of the routing table's own shape:
/// `model_not_found`, the message naming the name the client sent, and `data` carrying **the
/// list's pointer** — the rows `GET /v1/models` answers with, key for key. A name is resolved
/// case-sensitively, as the routing resolves it, and in every phase that has rows.
#[test]
fn an_unknown_model_document_is_404() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);
    let listing = body_of(&get(public, "/v1/models"));

    for name in [
        "epsilon",
        "served-epsilon",
        "role-epsilon",
        // Case is not a tier of a name: the routing resolves exactly, and so does this read.
        "Alpha",
        "QUICK",
    ] {
        let document = get(public, &format!("/v1/models/{name}"));
        assert_gateway_error(&document, 404, name);
        assert_eq!(
            body_of(&document)["error"]["code"],
            "model_not_found",
            "the refusal of a name is the refusal of the table: {document}"
        );
        assert_eq!(
            body_of(&document)["data"],
            listing["data"],
            "the 404 of {name} carries the list's pointer: {document}"
        );
    }

    admission.block(
        Phase::Stopped,
        BlockReason::Other("manual unload".into()),
        true,
    );
    let stopped = get(public, "/v1/models/epsilon");
    assert_gateway_error(&stopped, 404, "epsilon");
    assert_eq!(
        body_of(&stopped)["data"],
        listing["data"],
        "a stopped port answers the 404 with the rows it has: {stopped}"
    );

    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "no 404 of the models subtree asked for a place in the queue"
    );
}

/// Nothing below `/v1/models/` is proxied. The document of a name the port has, asked
/// for by a method that is not a read, and any longer path under the list, are the 404 with the
/// list — on `GET` and on `POST` — and the port dials no backend and admits nothing for them. The
/// path is read as a backend resolves it, so every spelling of the document route answers the
/// route, and every spelling below it is the 404.
#[test]
fn a_path_below_a_model_is_not_proxied() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);
    let listing = body_of(&get(public, "/v1/models"));

    // `/v1/models/unload` is a path of this subtree, not a lifecycle route: it is 404 here, and it
    // is the entry that left `a_near_miss_of_a_lifecycle_route_is_proxied`.
    for path in [
        "/v1/models/beta/chat/completions",
        "/v1/models/unload",
        "/v1/models/alpha/completions",
    ] {
        let name = path.strip_prefix("/v1/models/").unwrap_or(path);
        for (what, response) in [
            ("a read", get(public, path)),
            (
                "a write",
                post(
                    public,
                    path,
                    r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
                ),
            ),
        ] {
            assert_gateway_error(&response, 404, name);
            assert_eq!(
                body_of(&response)["error"]["code"],
                "model_not_found",
                "{what} below the list is the port's own 404: {response}"
            );
            assert_eq!(
                body_of(&response)["data"],
                listing["data"],
                "the 404 of {what} below the list carries the list's pointer: {response}"
            );
        }
    }

    // Every spelling a backend resolves to the document route is that route, and answers the row;
    // the same spellings of a path below it are the 404, never a proxy.
    for spelling in [
        "/v1/models/./beta",
        "/v1/models//beta",
        "/x/../v1/models/beta",
        "/v1/models/beta/",
    ] {
        let document = get(public, spelling);
        assert!(
            document.starts_with("HTTP/1.1 200 "),
            "{spelling}: {document}"
        );
        assert_eq!(
            body_of(&document),
            row_of(&listing, "beta"),
            "{spelling} is the document route, answered with `beta`'s row"
        );
        let write = post(
            public,
            spelling,
            r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
        );
        assert_gateway_error(&write, 404, "beta");
    }
    for spelling in [
        "/v1/models/./beta/chat",
        "/v1/models//beta/chat",
        "/x/../v1/models/beta/chat",
    ] {
        let response = get(public, spelling);
        assert_gateway_error(&response, 404, "beta/chat");
        assert_eq!(
            body_of(&response)["error"]["code"],
            "model_not_found",
            "{spelling} is below the list and is not proxied: {response}"
        );
    }

    assert_untouched(&backend);
    assert_eq!(
        admitted(&admission),
        0,
        "nothing below `/v1/models/` asked for a place in the queue"
    );
}

/// The Identity rule after a switch: the list names the model that serves. The port switched to
/// `beta` answers with the rows of the publish the switch brought — `delta`, which the switch's
/// catalog has and the old view has not, is in the list, and the model the switched request was
/// served under, `served-beta`, is named by it.
#[test]
fn the_list_names_the_model_that_serves_after_a_switch() {
    let (host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    host.switch_publishes(switched_list_view());

    assert_eq!(
        ids(&body_of(&get(public, "/v1/models"))),
        LIST_IDS,
        "the list of the launch that serves is the published one"
    );

    let answer = r#"{"id":"cmpl-2","object":"text_completion","model":"served-beta","choices":[]}"#;
    let (arrived, backend) = answering(private, &json_answer(answer));
    let served = post(public, "/completion", r#"{"model":"beta","prompt":"hi"}"#);
    assert!(
        served.starts_with("HTTP/1.1 200"),
        "the routable name the port did not answer for switches and is served: {served}"
    );
    assert_eq!(body_of(&served)["model"], "served-beta", "{served}");
    backend.join().unwrap();
    drop(arrived);
    wait_for_release(&admission, "the switched request to release admission");
    assert_eq!(host.switches()[0].model_key, "beta");

    crate::testkit::wait_until("the switch's publish to reach the list", PATIENCE, || {
        ids(&body_of(&get(public, "/v1/models"))) == SWITCHED_LIST_IDS
    });
    let listing = body_of(&get(public, "/v1/models"));
    assert_eq!(
        ids(&listing),
        SWITCHED_LIST_IDS,
        "the list moved with the switch: the refresh the stale cache asked for landed the newer \
         publish, behind the answer"
    );
    assert_eq!(
        row_of(&listing, "beta")["id"],
        "served-beta",
        "the list names the model that serves, under the id it serves"
    );
}

/// The list names every id a client can send: the key, every alias, the id the server reports the
/// model under, and the role names that resolve to it. A client that reads the list has the whole
/// of what the port routes by, and needs no other source for a name.
#[test]
fn the_list_names_every_key_alias_and_role() {
    let (_host, admission, _clock, public, _private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));

    let listing = get(public, "/v1/models");
    let body = body_of(&listing);

    for (key, id, aliases, roles) in [
        (
            "alpha",
            "served-alpha",
            vec!["alias-alpha", "quick"],
            vec!["role-alpha"],
        ),
        ("beta", "served-beta", vec![], vec!["role-beta"]),
        ("gamma", "served-gamma", vec![], vec![]),
    ] {
        let row = row_of(&body, key);
        assert_eq!(row["id"], id, "the id a client sends for {key}: {listing}");
        assert_eq!(
            row["aliases"],
            serde_json::json!(aliases),
            "every alias of {key} is in its row: {listing}"
        );
        assert_eq!(
            row["roles"],
            serde_json::json!(roles),
            "every role name that resolves to {key} is in its row: {listing}"
        );
    }
    for name in [
        "alpha",
        "alias-alpha",
        "quick",
        "served-alpha",
        "role-alpha",
        "beta",
        "served-beta",
        "role-beta",
        "gamma",
        "served-gamma",
    ] {
        assert!(
            body.to_string().contains(&format!("\"{name}\"")),
            "the answer names {name}, a name the port routes: {listing}"
        );
    }
}

/// The list read never waits on the lifecycle lock. A cache of a launch that is
/// gone is answered from, at once, and the refresh the stale cache asks for runs behind the
/// answer: a host whose lock is held by a long start costs the list nothing. The refresh lands
/// when the host answers, so the next read is the newer view.
#[test]
fn a_list_read_answers_from_the_cache_while_the_lifecycle_lock_is_held() {
    let (host, admission, _clock, public, _private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    // The launch ends: what the cache holds is knowledge of a launch gone, so a read that asked
    // the host would park at the lifecycle lock.
    admission.block(
        Phase::Stopped,
        BlockReason::Other("manual unload".into()),
        true,
    );
    assert!(
        !gateway.routing_view_is_current(),
        "the cache is of the launch that is gone"
    );
    // A long start holds the lifecycle lock: the host's answer does not come.
    let release = host.park_routing();

    let listing = get(public, "/v1/models");

    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    assert_eq!(
        ids(&body_of(&listing)),
        LIST_IDS,
        "the answer is the cache's rows, and it does not wait for the host"
    );
    assert_eq!(
        host.route_returns(),
        0,
        "the answer came while the host's call had not returned from the lifecycle lock"
    );
    assert_eq!(
        admitted(&admission),
        0,
        "the list asks for no place in the queue"
    );
    crate::testkit::wait_until("the background refresh to reach the host", PATIENCE, || {
        host.route_calls() == 1
    });

    // The refresh outlives the answer: the host's view lands when it can, and a later read is it.
    let mut newer = (*list_view(admission.epoch())).clone();
    newer.version = 2;
    newer.serving = Some("beta".to_owned());
    newer.models.push(delta_row());
    host.will_route(Arc::new(newer));
    let _ = release.send(()); // best effort: the parked host call answers, and the refresh lands
    crate::testkit::wait_until("the refresh to land in the cache", PATIENCE, || {
        ids(&body_of(&get(public, "/v1/models"))).contains(&"served-delta".to_owned())
    });
}

/// Only a gateway nobody has **ever** published to waits for the host, and that
/// wait is bounded: the answer is the empty list — what the port has — and it comes while the
/// host's answer is still parked. The refresh keeps running: the first publish lands, and the
/// next read is the published rows.
#[test]
fn a_list_read_of_an_unpublished_view_waits_bounded_and_answers_what_it_has() {
    let (host, admission, _clock, public, _private, gateway) = host_fixture();
    assert!(
        gateway.routing_view().is_empty(),
        "nobody has published to this gateway"
    );
    let release = host.park_routing();

    let listing = get(public, "/v1/models");

    assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
    assert_eq!(
        body_of(&listing)["data"],
        serde_json::json!([]),
        "a port nobody published to answers its empty list, and does not wait on the host for one"
    );
    assert_eq!(
        host.route_returns(),
        0,
        "the answer came at the bound, with the host's call still parked"
    );
    crate::testkit::wait_until(
        "the bounded first refresh to reach the host",
        PATIENCE,
        || host.route_calls() == 1,
    );

    host.will_route(list_view(admission.epoch()));
    let _ = release.send(()); // best effort: the parked host call answers, and the refresh ends
    crate::testkit::wait_until("the parked host call to return", PATIENCE, || {
        host.route_returns() == 1
    });
    // The bounded read abandoned its own refresh, so the answer of that call lands nowhere; the
    // flag went back with the guard, and the next reader asks again and takes the publish.
    host.will_route(list_view(admission.epoch()));
    crate::testkit::wait_until("a later read to take the first publish", PATIENCE, || {
        ids(&body_of(&get(public, "/v1/models"))) == LIST_IDS
    });
}

/// Every row carries `created`, the second the catalog the rows come from was
/// loaded. It is an integer, the same in every row of one answer, the same across requests, and
/// moved only by a publish; the list beside a refused name carries the same key, because it is the
/// same derivation. A typed client that requires the OpenAI model object's `created` finds it.
#[test]
fn every_row_carries_the_catalogs_load_second() {
    let (_host, admission, _clock, public, private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));
    let backend = unserved_backend(private);

    let listing = body_of(&get(public, "/v1/models"));
    let rows = listing["data"].as_array().expect("a list");
    assert_eq!(
        rows.len(),
        5,
        "the rows of the published view: three served ids and two role names"
    );
    for row in rows {
        assert!(
            row["created"].is_i64(),
            "`created` is an integer of seconds, not a string: {listing}"
        );
        assert_eq!(
            row["created"],
            serde_json::json!(CREATED),
            "every row carries the second the catalog was loaded: {listing}"
        );
    }
    let again = body_of(&get(public, "/v1/models"));
    assert_eq!(
        again, listing,
        "the same value across requests: the port does not restamp the list"
    );

    let refused = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"epsilon","messages":[{"role":"user","content":"hi"}]}"#,
    );
    assert_gateway_error(&refused, 404, "epsilon");
    assert_eq!(
        body_of(&refused)["data"][0]["created"],
        serde_json::json!(CREATED),
        "the list beside a refused name is the same derivation, key for key"
    );
    assert_untouched(&backend);

    // The one thing that moves it: a newer view. The port stamps nothing of its own.
    let mut newer = (*list_view(admission.epoch())).clone();
    newer.version = 2;
    newer.created = CREATED + 60;
    assert!(
        gateway.publish_routing_view(Arc::new(newer)),
        "a newer version is published"
    );
    assert_eq!(
        body_of(&get(public, "/v1/models"))["data"][0]["created"],
        serde_json::json!(CREATED + 60),
        "a newer catalog is a newer `created`, and no request restamps it"
    );
}

/// `worker_pool` on a public row is the **derived** ability — the catalog's
/// pool token **and** a launch of two slots or more — and the token keeps its spelling in the
/// catalog, so it is never a key, a value or a word of the answer. A row with the token and two
/// slots says so; a row of one slot, a row whose launch states no count, and a row whose launch
/// states several slots **without** the token do not: the last is the llama.cpp row that names no
/// `-np` and gets the engine's default, which is an ordinary model of one server.
#[test]
fn the_pool_row_is_marked_worker_pool_capable() {
    let (_host, admission, _clock, public, _private, gateway) = host_fixture();
    gateway.publish_routing_view(list_view(admission.epoch()));

    let listing = get(public, "/v1/models");
    let body = body_of(&listing);

    assert_eq!(
        row_of(&body, "beta")["worker_pool"],
        serde_json::json!(true),
        "the pool token and a launch of two slots is worker-pool capable: {listing}"
    );
    assert_eq!(
        row_of(&body, "alpha")["worker_pool"],
        serde_json::json!(false),
        "a launch of one slot is not: {listing}"
    );
    assert_eq!(
        row_of(&body, "gamma")["worker_pool"],
        serde_json::json!(false),
        "a launch that states no count claims no ability: {listing}"
    );
    let text = body.to_string();
    assert!(
        !text.contains("swarm"),
        "the catalog's token is not a public word, and the row carries no list of the catalog's \
         own words: {text}"
    );
    assert!(
        !text.contains("abilities"),
        "the ability is the derived key, not a list of words: {text}"
    );

    // The slots alone are not the ability (R-10): a row whose launch states two slots and which
    // carries no pool token is not a pool, whatever the engine's count is.
    let mut untagged = (*list_view(admission.epoch())).clone();
    untagged.version = 2;
    untagged.models.push(untagged_pool_row());
    assert!(
        gateway.publish_routing_view(Arc::new(untagged)),
        "a newer version of the same catalog is a publish"
    );
    let listing = body_of(&get(public, "/v1/models"));
    assert_eq!(
        row_of(&listing, "epsilon")["worker_pool"],
        serde_json::json!(false),
        "two stated slots and no pool token claim nothing: {listing}"
    );
}

/// The row of `epsilon`: a launch that states two slots and carries no pool token, which is the
/// shape of an ordinary llama.cpp model the engine runs at several slots by default (R-10).
fn untagged_pool_row() -> RoutingModel {
    RoutingModel {
        key: "epsilon".to_owned(),
        aliases: vec![],
        served_model_id: "served-epsilon".to_owned(),
        roles: vec![],
        modes: vec![],
        mode: None,
        context_window: 4096,
        parallel_slots: Some(2),
        slot_context: Some(2048),
        effective_slots: Some(2),
        slot_policy: Some("split_evenly".to_owned()),
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded: false,
        vision: None,
        is_default: false,
    }
}
