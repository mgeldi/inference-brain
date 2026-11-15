//! The contract of the rows `GET /v1/models` publishes for the clients that read a model's
//! context, its engine and whether it runs: `context_length` (and `meta.n_ctx`, the name
//! llama.cpp-style clients read), `loaded` and `engine`, beside the keys a row always had; and of
//! the rule that lists **each served id once** when several catalog rows report under it, and
//! after the served ids **each role name once** (`role_entries_tests` holds the rule of the roles;
//! the fixtures here give every row one role, so each list below ends with those entries).
//!
//! The first half is portable: the list the port serves is the rows of a view in a JSON text,
//! compared with the document the reference states, for a loaded row and for unloaded rows of
//! other engines, and for a catalog whose rows share a served id in every state of the daemon
//! (something of the family runs, a stranger runs, nothing runs). The second half drives the same
//! list and the document of one model through a real listener, and ties the entry of a shared id
//! to the model the port routes the id to; it is Unix only like the other tests that run the
//! gateway.

use super::rows;
use crate::backend_kind::BackendKind;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use serde_json::{Value, json};

/// The second the catalog of the fixture view was loaded.
pub(super) const CREATED: u64 = 1_700_000_000;

/// One routable row of a fixture catalog: a model of `engine` that reports under `id`, with the
/// context its entry states.
pub(super) fn member(
    key: &str,
    id: &str,
    engine: BackendKind,
    context: u32,
    loaded: bool,
) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![format!("{key}-alias")],
        served_model_id: id.to_owned(),
        roles: vec![ModelRole::named(&format!("{key}-role"))],
        modes: vec![],
        mode: None,
        context_window: context,
        engine,
        parallel_slots: None,
        slot_context: None,
        effective_slots: None,
        slot_policy: None,
        pin: false,
        worker_pool_tag: false,
        loaded,
        vision: None,
        is_default: false,
    }
}

/// One routable row of the plain catalog, which reports under `served-<key>`.
fn model(key: &str, engine: BackendKind, context: u32, loaded: bool) -> RoutingModel {
    member(key, &format!("served-{key}"), engine, context, loaded)
}

/// A catalog of three engines whose `serving` row is loaded, or none when `serving` is `None`.
fn view_serving(serving: Option<&str>, version: u64) -> RoutingView {
    let loaded = |key: &str| serving == Some(key);
    RoutingView {
        version,
        epoch: Some(0),
        serving: serving.map(str::to_owned),
        default: None,
        created: CREATED,
        models: vec![
            model("big", BackendKind::Strata, 262_144, loaded("big")),
            model("mid", BackendKind::LlamaCpp, 32_768, loaded("mid")),
            model("small", BackendKind::NInfer, 4_096, loaded("small")),
        ],
    }
}

/// The entry the reference documents for the row `key` that reports under `id`: every key of the
/// public row, in the shape a client reads it, for a launch that states no slot facts.
fn entry(key: &str, id: &str, engine: &str, context: u32, loaded: bool) -> Value {
    json!({
        "id": id,
        "object": "model",
        "created": CREATED,
        "owned_by": "inference-brain",
        "engine": engine,
        "loaded": loaded,
        "model_key": key,
        "context_window": context,
        "context_length": context,
        "meta": { "n_ctx": context },
        "aliases": [format!("{key}-alias")],
        "roles": [format!("{key}-role")],
        "parallel_slots": null,
        "slot_context": null,
        "effective_slots": null,
        "slot_policy": null,
        "worker_pool": false,
        "slot_admission": "unbounded",
        "vision": null
    })
}

/// The entry of a row of the plain catalog.
fn document(key: &str, engine: &str, context: u32, loaded: bool) -> Value {
    entry(key, &format!("served-{key}"), engine, context, loaded)
}

/// The entry of the role `{key}-role` of a row of the plain catalog: the row's facts under the
/// role's name.
fn role_document(key: &str, engine: &str, context: u32, loaded: bool) -> Value {
    entry(key, &format!("{key}-role"), engine, context, loaded)
}

/// The golden: the list of a daemon that runs `big` is the three documented rows, the loaded one
/// marked and the two others not, each with the engine and the context of its own entry, and
/// then the three role names, each with the facts of the row it routes to.
#[test]
fn the_list_states_the_context_the_engine_and_the_loaded_row() {
    let listed = json!({
        "object": "list",
        "data": rows(&view_serving(Some("big"), 1), None),
    });

    assert_eq!(
        listed,
        json!({
            "object": "list",
            "data": [
                document("big", "strata", 262_144, true),
                document("mid", "llama-cpp", 32_768, false),
                document("small", "ninfer", 4_096, false),
                role_document("big", "strata", 262_144, true),
                role_document("mid", "llama-cpp", 32_768, false),
                role_document("small", "ninfer", 4_096, false),
            ],
        }),
        "a loaded row and unloaded rows of other engines, as the reference documents them"
    );
}

/// A daemon that runs nothing — stopped, asleep or unloaded — marks no row, and the engine and the
/// context of every row stay: they are facts of the catalog, not of the launch.
#[test]
fn a_list_of_a_daemon_that_runs_nothing_marks_no_row_loaded() {
    let listed = serde_json::to_value(rows(&view_serving(None, 1), None)).unwrap();

    assert_eq!(
        listed,
        json!([
            document("big", "strata", 262_144, false),
            document("mid", "llama-cpp", 32_768, false),
            document("small", "ninfer", 4_096, false),
            role_document("big", "strata", 262_144, false),
            role_document("mid", "llama-cpp", 32_768, false),
            role_document("small", "ninfer", 4_096, false),
        ])
    );
}

/// The engine of a row is the backend kind's own word, for every kind there is, and the word is
/// one the catalog's `backend_kind` parses back: a client that learned it from the list can
/// compare it with the word the catalog states. `owned_by` is the same word for every kind.
#[test]
fn the_engine_is_the_backend_kind_word_and_owned_by_is_the_product_for_every_kind() {
    for kind in BackendKind::ALL {
        let row = model("m", kind, 1_024, false).public(CREATED);

        assert_eq!(row.engine, kind.as_str(), "{kind:?}");
        assert_eq!(row.engine.parse::<BackendKind>(), Ok(kind), "{kind:?}");
        assert_eq!(
            row.owned_by, "inference-brain",
            "{kind:?}: the owner is the product, the kind is the engine"
        );
    }
}

/// The context is one number under three names: the catalog's `context_window`, the OpenAI-style
/// `context_length`, and the llama.cpp-style `meta.n_ctx`.
#[test]
fn the_context_has_one_value_under_three_names() {
    for context in [0, 1, 4_096, u32::MAX] {
        let row =
            serde_json::to_value(model("m", BackendKind::LlamaCpp, context, false).public(CREATED))
                .unwrap();

        assert_eq!(row["context_window"], json!(context));
        assert_eq!(row["context_length"], row["context_window"]);
        assert_eq!(row["meta"], json!({ "n_ctx": context }));
    }
}

/// At most one model is loaded, and it is the row the view says serves: the entries that are
/// loaded are the ones of that model, under its served id and under its role name.
#[test]
fn the_loaded_row_is_the_one_the_view_names() {
    for serving in ["big", "mid", "small"] {
        let view = view_serving(Some(serving), 1);
        let loaded: Vec<String> = rows(&view, None)
            .into_iter()
            .filter(|row| row.loaded)
            .map(|row| row.model_key)
            .collect();

        assert_eq!(loaded, [serving, serving]);
        assert_eq!(
            view.loaded().map(|model| model.key.as_str()),
            Some(serving),
            "the row the list marks is the model the routing treats as loaded"
        );
    }
}

/// The shared id of the family fixture, and the ids around it.
const SHARED: &str = "shared";
const OTHER: &str = "other";
const SOLO: &str = "solo-id";

/// What the daemon does in a state of the family fixture: which row runs, which the catalog names
/// its default, which aliases the shared id (the family's preferred member), and which the launch
/// gate would wake.
#[derive(Clone, Copy, Default)]
struct State {
    serving: Option<&'static str>,
    default: Option<&'static str>,
    preferred: Option<&'static str>,
    wake: Option<&'static str>,
}

/// A catalog of the owner's shape in small: `a1`, `a2` and `a3` report under one served id with
/// three contexts and three engines, `b1` and `b2` share a second one, and `solo` has its own.
fn family_view(state: State) -> RoutingView {
    let row = |key: &str, id: &str, engine, context| {
        let mut row = member(key, id, engine, context, state.serving == Some(key));
        row.is_default = state.default == Some(key);
        if state.preferred == Some(key) {
            row.aliases.push(id.to_owned());
        }
        row
    };
    RoutingView {
        version: 1,
        epoch: Some(0),
        serving: state.serving.map(str::to_owned),
        default: state.default.map(str::to_owned),
        created: CREATED,
        models: vec![
            row("a1", SHARED, BackendKind::LlamaCpp, 8_192),
            row("solo", SOLO, BackendKind::Vllm, 4_096),
            row("a2", SHARED, BackendKind::Strata, 32_768),
            row("b1", OTHER, BackendKind::LlamaCpp, 2_048),
            row("a3", SHARED, BackendKind::NInfer, 131_072),
            row("b2", OTHER, BackendKind::Strata, 16_384),
        ],
    }
}

/// The list of a state as `(served id, row key)` pairs, in the order the port lists them.
fn listed(state: State) -> Vec<(String, String)> {
    rows(&family_view(state), state.wake)
        .into_iter()
        .map(|row| (row.id, row.model_key))
        .collect()
}

/// The entry of the shared id in a state, as the key of the row that stands for it.
fn shared_entry(state: State) -> String {
    listed(state)
        .into_iter()
        .find(|(id, _)| id == SHARED)
        .map(|(_, key)| key)
        .expect("the shared id is listed")
}

/// A served id several rows report is listed once, in the catalog's order of its first row, and an
/// id with one row is that row: six rows of three ids make three entries, and the six roles come
/// after them.
#[test]
fn a_served_id_several_rows_share_is_listed_once() {
    for state in [
        State::default(),
        State {
            serving: Some("a2"),
            ..State::default()
        },
        State {
            serving: Some("solo"),
            default: Some("a3"),
            ..State::default()
        },
    ] {
        let ids: Vec<String> = listed(state).into_iter().map(|(id, _)| id).collect();

        // The model the port answers for is the first entry; the others keep the catalog's order.
        let served = if state.serving == Some("solo") {
            [SOLO, SHARED, OTHER]
        } else {
            [SHARED, SOLO, OTHER]
        };
        let roles = [
            "a1-role",
            "solo-role",
            "a2-role",
            "b1-role",
            "a3-role",
            "b2-role",
        ];
        assert_eq!(
            ids,
            [served.as_slice(), roles.as_slice()].concat(),
            "each served id once, in the order its first row has in the catalog but for the model              that runs, which is first, then the roles"
        );
    }
    assert_eq!(
        shared_entry(State::default()),
        "a1",
        "the entry of an id that nothing answers is the family's first row, as its document always was"
    );
}

/// The golden of the family catalog while `a2` runs: the shared id is the entry of `a2` with its
/// context, its engine and `loaded: true`; the second shared id (nothing of it runs and nothing
/// answers it) is its first row; the solo id is its own row. Rows that are not listed under an id
/// do not appear under it, and each of their role names is an entry of its own.
#[test]
fn the_entry_of_a_shared_id_is_the_row_that_runs() {
    let state = State {
        serving: Some("a2"),
        ..State::default()
    };

    assert_eq!(
        serde_json::to_value(rows(&family_view(state), None)).unwrap(),
        json!([
            entry("a2", SHARED, "strata", 32_768, true),
            entry("solo", SOLO, "vllm", 4_096, false),
            entry("b1", OTHER, "llama-cpp", 2_048, false),
            role_document("a1", "llama-cpp", 8_192, false),
            role_document("solo", "vllm", 4_096, false),
            role_document("a2", "strata", 32_768, true),
            role_document("b1", "llama-cpp", 2_048, false),
            role_document("a3", "ninfer", 131_072, false),
            role_document("b2", "strata", 16_384, false),
        ])
    );
}

/// While a row outside a family runs, the entry of the family is the row the port would route the
/// id to: the preferred member (the row that aliases the id) before the catalog's default, the
/// default when it is a member, and the model the gate would wake when nothing runs. The model
/// that runs is the entry whenever it is a member, whatever the alias and the default say.
#[test]
fn the_entry_of_a_shared_id_is_the_row_the_port_would_route_the_id_to() {
    let cases = [
        (
            "a stranger runs, the default is a member",
            State {
                serving: Some("solo"),
                default: Some("a2"),
                ..State::default()
            },
            "a2",
        ),
        (
            "a stranger runs, a member aliases the id",
            State {
                serving: Some("solo"),
                default: Some("a2"),
                preferred: Some("a3"),
                ..State::default()
            },
            "a3",
        ),
        (
            "a stranger runs, the default is outside the family",
            State {
                serving: Some("solo"),
                default: Some("b1"),
                ..State::default()
            },
            "a1",
        ),
        (
            "nothing runs, the gate would wake a member",
            State {
                default: Some("a2"),
                preferred: Some("a3"),
                wake: Some("a1"),
                ..State::default()
            },
            "a1",
        ),
        (
            "nothing runs, the gate would wake a stranger",
            State {
                default: Some("a2"),
                wake: Some("solo"),
                ..State::default()
            },
            "a2",
        ),
        (
            "a member runs, another is the default and a third aliases the id",
            State {
                serving: Some("a1"),
                default: Some("a2"),
                preferred: Some("a3"),
                ..State::default()
            },
            "a1",
        ),
    ];

    for (what, state, expected) in cases {
        assert_eq!(shared_entry(state), expected, "{what}");
    }
}

/// The entry says what the daemon runs: it is `loaded` only when its row runs, and a family whose
/// entry is a row the gate would wake is not loaded.
#[test]
fn the_entry_of_a_shared_id_is_loaded_only_when_its_row_runs() {
    let running = State {
        serving: Some("a3"),
        ..State::default()
    };
    let asleep = State {
        default: Some("a3"),
        wake: Some("a3"),
        ..State::default()
    };

    let loaded = |state: State| {
        rows(&family_view(state), state.wake)
            .into_iter()
            .find(|row| row.id == SHARED)
            .map(|row| (row.model_key, row.loaded, row.context_length, row.engine))
            .expect("the shared id is listed")
    };

    assert_eq!(
        loaded(running),
        ("a3".to_owned(), true, 131_072, "ninfer".to_owned())
    );
    assert_eq!(
        loaded(asleep),
        ("a3".to_owned(), false, 131_072, "ninfer".to_owned())
    );
}

/// The other rows of a family are not listed and stay reachable: the document of a key is that
/// row, with its own context and engine, and so is the document of an alias and a role name that
/// only that row has. The document of the shared id is the object the list carries for it.
#[test]
fn the_rows_of_a_family_stay_reachable_under_their_own_names() {
    let state = State {
        serving: Some("a2"),
        ..State::default()
    };
    let view = family_view(state);
    let document = |name: &str| {
        view.entry_named(name, None)
            .map(|model| serde_json::to_value(model.public(CREATED)).unwrap())
    };

    assert_eq!(
        document("a1"),
        Some(entry("a1", SHARED, "llama-cpp", 8_192, false)),
        "a key names its own row, listed or not"
    );
    assert_eq!(
        document("a3-alias"),
        Some(entry("a3", SHARED, "ninfer", 131_072, false)),
        "so does an alias that only that row has"
    );
    assert_eq!(
        document("a3-role"),
        Some(entry("a3", SHARED, "ninfer", 131_072, false)),
        "and a role name"
    );
    assert_eq!(
        document(SHARED),
        Some(entry("a2", SHARED, "strata", 32_768, true)),
        "the id several rows share is the entry the list shows"
    );
    assert_eq!(document("no-such-name"), None);
}

#[cfg(unix)]
mod over_http {
    //! The same rows through a real listener: the list, the document of one model, and the list
    //! beside a refused name, in the publish that is current when the read is answered; and the
    //! entry of a shared id against the model a request for the id is routed to.

    use super::{
        OTHER, SHARED, SOLO, State, document, entry, family_view, role_document, view_serving,
    };
    use crate::inference_gateway::core_tests::{host_fixture, host_fixture_holding};
    use crate::inference_gateway::failure_tests::{
        assert_untouched, body_of, get, unserved_backend,
    };
    use crate::inference_gateway::limits::Limits;
    use crate::inference_gateway::routing_tests::{answering, json_answer, post};
    use crate::protocol::routing::RoutingView;
    use serde_json::{Value, json};
    use std::sync::Arc;

    /// The fixture's view, published for the launch the gate is in.
    fn publish(gateway: &crate::inference_gateway::GatewayPorts, view: RoutingView, epoch: u64) {
        gateway.publish_routing_view(Arc::new(RoutingView {
            epoch: Some(epoch),
            ..view
        }));
    }

    /// `GET /v1/models` answers 200 with the rows of the published view, the loaded one marked,
    /// and a later publish moves the marker: a switch is seen by the next read of the list.
    #[test]
    fn the_listing_over_the_port_marks_the_loaded_row_and_follows_a_switch() {
        let (_host, admission, _clock, public, private, gateway) = host_fixture();
        let backend = unserved_backend(private);
        publish(&gateway, view_serving(Some("big"), 1), admission.epoch());

        let listing = get(public, "/v1/models");

        assert!(listing.starts_with("HTTP/1.1 200 "), "{listing}");
        assert_eq!(
            body_of(&listing)["data"],
            json!([
                document("big", "strata", 262_144, true),
                document("mid", "llama-cpp", 32_768, false),
                document("small", "ninfer", 4_096, false),
                role_document("big", "strata", 262_144, true),
                role_document("mid", "llama-cpp", 32_768, false),
                role_document("small", "ninfer", 4_096, false),
            ])
        );

        publish(&gateway, view_serving(Some("mid"), 2), admission.epoch());
        let switched = body_of(&get(public, "/v1/models"))["data"].clone();
        assert_eq!(
            switched,
            json!([
                document("mid", "llama-cpp", 32_768, true),
                document("big", "strata", 262_144, false),
                document("small", "ninfer", 4_096, false),
                role_document("big", "strata", 262_144, false),
                role_document("mid", "llama-cpp", 32_768, true),
                role_document("small", "ninfer", 4_096, false),
            ]),
            "the marker moved with the newer publish, and the row that runs is the first"
        );

        publish(&gateway, view_serving(None, 3), admission.epoch());
        let idle = body_of(&get(public, "/v1/models"))["data"].clone();
        assert!(
            idle.as_array()
                .unwrap()
                .iter()
                .all(|row| row["loaded"] == json!(false)),
            "a daemon that runs nothing marks no row: {idle}"
        );
        assert_untouched(&backend);
    }

    /// The document of one model is the very object the list carries for it, for a loaded row and
    /// for an unloaded one, resolved by key, alias, served id or role name.
    #[test]
    fn the_document_of_one_model_carries_the_same_fields_as_its_list_row() {
        let (_host, admission, _clock, public, _private, gateway) = host_fixture();
        publish(&gateway, view_serving(Some("big"), 1), admission.epoch());

        for (name, expected) in [
            ("big", document("big", "strata", 262_144, true)),
            ("mid-alias", document("mid", "llama-cpp", 32_768, false)),
            ("served-small", document("small", "ninfer", 4_096, false)),
            ("small-role", document("small", "ninfer", 4_096, false)),
        ] {
            let response = get(public, &format!("/v1/models/{name}"));

            assert!(response.starts_with("HTTP/1.1 200 "), "{name}: {response}");
            assert_eq!(body_of(&response), expected, "{name}");
        }
    }

    /// The list beside a refused name is the same rows, so a client that reads it learns the
    /// context, the engine and the loaded model from the answer that refused it too.
    #[test]
    fn the_list_beside_a_refused_name_carries_the_same_fields() {
        let (_host, admission, _clock, public, _private, gateway) = host_fixture();
        publish(&gateway, view_serving(Some("big"), 1), admission.epoch());

        let refused = get(public, "/v1/models/no-such-model");

        assert!(refused.starts_with("HTTP/1.1 404 "), "{refused}");
        let body: Value = body_of(&refused);
        assert_eq!(body["error"]["code"], "model_not_found", "{refused}");
        assert_eq!(
            body["data"][0],
            document("big", "strata", 262_144, true),
            "{refused}"
        );
        assert_eq!(
            body["data"].as_array().unwrap().len(),
            6,
            "three served ids and three role names"
        );
    }

    /// The owner's shape in small, through the port: six rows of three served ids are three
    /// entries and six role names, the shared id is the row that runs, and the list a refused name
    /// is answered with is the same nine. The rows that stand for no id answer under their keys.
    #[test]
    fn a_shared_served_id_is_one_entry_of_the_list_and_of_the_404() {
        let (_host, admission, _clock, public, _private, gateway) =
            host_fixture_holding(Limits::DEFAULT, "a2", None);
        let state = State {
            serving: Some("a2"),
            ..State::default()
        };
        publish(&gateway, family_view(state), admission.epoch());
        let expected = json!([
            entry("a2", SHARED, "strata", 32_768, true),
            entry("solo", SOLO, "vllm", 4_096, false),
            entry("b1", OTHER, "llama-cpp", 2_048, false),
            role_document("a1", "llama-cpp", 8_192, false),
            role_document("solo", "vllm", 4_096, false),
            role_document("a2", "strata", 32_768, true),
            role_document("b1", "llama-cpp", 2_048, false),
            role_document("a3", "ninfer", 131_072, false),
            role_document("b2", "strata", 16_384, false),
        ]);

        let listing = get(public, "/v1/models");
        let refused = get(public, "/v1/models/no-such-model");

        assert_eq!(body_of(&listing)["data"], expected, "{listing}");
        assert_eq!(body_of(&refused)["data"], expected, "{refused}");
        assert_eq!(
            body_of(&get(public, &format!("/v1/models/{SHARED}"))),
            entry("a2", SHARED, "strata", 32_768, true),
            "the document of the shared id is its entry"
        );
        assert_eq!(
            body_of(&get(public, "/v1/models/a1")),
            entry("a1", SHARED, "llama-cpp", 8_192, false),
            "a row the list leaves out answers under its key"
        );
    }

    /// The entry of a shared id is the model a request for the id goes to: with a stranger
    /// running, the port switches to the row the list shows for the id — the default when it is a
    /// member, the preferred member before it.
    #[test]
    fn the_entry_of_a_shared_id_is_the_model_a_request_for_it_is_routed_to() {
        for (preferred, expected) in [(None, "a2"), (Some("a3"), "a3")] {
            let (host, admission, _clock, public, private, gateway) =
                host_fixture_holding(Limits::DEFAULT, "solo", None);
            let state = State {
                serving: Some("solo"),
                default: Some("a2"),
                preferred,
                ..State::default()
            };
            publish(&gateway, family_view(state), admission.epoch());
            host.switch_publishes(RoutingView {
                version: 2,
                epoch: None,
                ..family_view(State {
                    serving: Some(expected),
                    ..state
                })
            });
            let listed = body_of(&get(public, "/v1/models"))["data"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["id"] == SHARED))
                .cloned()
                .expect("the shared id is listed");
            let answer = json_answer(&format!(
                r#"{{"id":"c1","object":"chat.completion","model":"{SHARED}","choices":[]}}"#
            ));
            let (_arrived, backend) = answering(private, &answer);

            let response = post(
                public,
                "/v1/chat/completions",
                &format!(r#"{{"model":"{SHARED}","messages":[{{"role":"user","content":"hi"}}]}}"#),
            );

            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            let asked = host.switches();
            assert_eq!(asked.len(), 1, "{asked:?}");
            assert_eq!(asked[0].model_key, expected, "{preferred:?}");
            assert_eq!(
                listed["model_key"], expected,
                "the list shows the row the request was routed to ({preferred:?})"
            );
            backend.join().unwrap();
        }
    }
}
