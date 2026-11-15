//! The role names of the list: every role a client may address is an entry of `GET /v1/models`
//! of its own, whether or not its row stands for its served id.
//!
//! The fixture is a catalog with a **collapsed family** — three rows that report under one served
//! id, the owner's shape in small — with two roles pointing into it (`planner` at the member that
//! aliases the id, `implementer` at another member), a role on a row that is not in a family
//! (`scribe`), and a row of the family and a row of its own that carry no role. Each test reads
//! the list in the states of the daemon that move the family's entry from one member to another:
//! nothing runs, a member runs, a stranger runs. The last test drives the same catalog through a
//! real listener, and ties the entry of a role to the model a request for the role is switched
//! to; it is Unix only like the other tests that run the gateway.

use super::rows;
use crate::backend_kind::BackendKind;
use crate::protocol::routing::{ModelRole, PublicModelRow, RoutingModel, RoutingView};
use std::collections::HashSet;

/// The served id the three family rows share.
const FAMILY: &str = "family";

/// The second the catalog of the fixture view was loaded.
const CREATED: u64 = 1_700_000_000;

/// One row of the fixture catalog: reports under `id`, carries the roles `roles`.
fn row(key: &str, id: &str, engine: BackendKind, context: u32, roles: &[&str]) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![],
        served_model_id: id.to_owned(),
        roles: roles.iter().map(|name| ModelRole::named(name)).collect(),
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
        loaded: false,
        vision: None,
        is_default: false,
    }
}

/// The catalog: `fam-big` aliases the family id, so it is the family's preferred member; `plain`
/// and `lone` are alone under their ids. `serving` is the key of the row that runs and `default`
/// the key of the catalog's default, either of them none.
fn view(serving: Option<&str>, default: Option<&str>) -> RoutingView {
    let mut models = vec![
        row("fam-small", FAMILY, BackendKind::LlamaCpp, 8_192, &[]),
        row("plain", "plain-id", BackendKind::Vllm, 4_096, &["scribe"]),
        row(
            "fam-big",
            FAMILY,
            BackendKind::Strata,
            262_144,
            &["planner"],
        ),
        row(
            "fam-mid",
            FAMILY,
            BackendKind::NInfer,
            32_768,
            &["implementer"],
        ),
        row("lone", "lone-id", BackendKind::LlamaCpp, 2_048, &[]),
    ];
    for model in &mut models {
        model.loaded = serving == Some(model.key.as_str());
        model.is_default = default == Some(model.key.as_str());
        if model.key == "fam-big" {
            model.aliases.push(FAMILY.to_owned());
        }
    }
    RoutingView {
        version: 1,
        epoch: Some(0),
        serving: serving.map(str::to_owned),
        default: default.map(str::to_owned),
        created: CREATED,
        models,
    }
}

/// The states of the daemon the tests read the list in: what runs, and what the gate would wake.
fn states() -> [(Option<&'static str>, Option<&'static str>); 5] {
    [
        (None, None),
        (Some("fam-big"), None),
        (Some("fam-mid"), None),
        (Some("fam-small"), Some("fam-mid")),
        (Some("plain"), Some("fam-mid")),
    ]
}

/// The role names of the fixture with the key, the context and the engine of the row that carries
/// each: what the entry of the role has to state.
const ROLES: [(&str, &str, u32, &str); 3] = [
    ("planner", "fam-big", 262_144, "strata"),
    ("implementer", "fam-mid", 32_768, "ninfer"),
    ("scribe", "plain", 4_096, "vllm"),
];

/// The entry the list has for `id`, if it has one.
fn entry<'a>(list: &'a [PublicModelRow], id: &str) -> Option<&'a PublicModelRow> {
    list.iter().find(|row| row.id == id)
}

/// Every role is an entry of its own: its name as the `id`, and the context, `loaded` and `engine`
/// of the row that carries it. That holds for a role of the member that stands for the family's
/// id, for a role of another member (the one the list used to drop), and for a role of a row that
/// is alone under its id, in every state of the daemon.
#[test]
fn every_role_is_an_entry_with_the_facts_of_the_row_it_routes_to() {
    for (serving, default) in states() {
        let view = view(serving, default);
        let list = rows(&view, None);

        for (role, key, context, engine) in ROLES {
            let found = entry(&list, role)
                .unwrap_or_else(|| panic!("{role} is listed (running {serving:?})"));

            assert_eq!(found.model_key, key, "{role} (running {serving:?})");
            assert_eq!(found.context_length, context, "{role}");
            assert_eq!(found.context_window, context, "{role}");
            assert_eq!(found.meta.n_ctx, context, "{role}");
            assert_eq!(found.engine, engine, "{role}");
            assert_eq!(
                found.loaded,
                serving == Some(key),
                "{role} (running {serving:?})"
            );
            assert_eq!(
                view.resolve(role)
                    .map(|resolved| resolved.model.key.as_str()),
                Some(key),
                "the row the list shows for {role} is the row a request for it is routed to"
            );
        }
    }
}

/// The bug in one case: `fam-big` stands for the family's id while a stranger runs, and the role
/// of `fam-mid` is listed all the same, with `fam-mid`'s own context and engine, beside an entry
/// of the family id that is `fam-big`'s. With `fam-mid` running it is the other way round.
#[test]
fn a_role_of_a_member_that_does_not_stand_for_the_id_is_listed() {
    let stranger = rows(&view(Some("plain"), Some("fam-mid")), None);
    let family = entry(&stranger, FAMILY).expect("the family id is listed");
    let role = entry(&stranger, "implementer").expect("the role of another member is listed");
    assert_eq!(
        (family.model_key.as_str(), family.context_length),
        ("fam-big", 262_144)
    );
    assert_eq!(
        (
            role.model_key.as_str(),
            role.context_length,
            role.engine.as_str()
        ),
        ("fam-mid", 32_768, "ninfer"),
        "the role states its own row, not the row that stands for the id"
    );

    let member = rows(&view(Some("fam-mid"), None), None);
    let family = entry(&member, FAMILY).expect("the family id is listed");
    let role = entry(&member, "planner").expect("the role of another member is listed");
    assert_eq!(
        (family.model_key.as_str(), family.loaded),
        ("fam-mid", true)
    );
    assert_eq!(
        (role.model_key.as_str(), role.context_length, role.loaded),
        ("fam-big", 262_144, false)
    );
}

/// Every distinct served id is listed once, nothing is listed twice, and the order is the served
/// ids in the catalog's order of their first row (the model that runs is the first entry), then
/// the role names in the catalog's order of the rows that carry them.
#[test]
fn every_served_id_and_role_is_listed_once_in_the_catalogs_order() {
    for (serving, default) in states() {
        let ids: Vec<String> = rows(&view(serving, default), None)
            .into_iter()
            .map(|row| row.id)
            .collect();

        // The model that runs is the first entry, and the others keep the catalog's order.
        let served = if serving == Some("plain") {
            ["plain-id", FAMILY, "lone-id"]
        } else {
            [FAMILY, "plain-id", "lone-id"]
        };
        assert_eq!(
            ids,
            [served, ["scribe", "planner", "implementer"]].concat(),
            "running {serving:?}"
        );
        assert_eq!(
            ids.iter().collect::<HashSet<_>>().len(),
            ids.len(),
            "no id twice"
        );
    }
}

/// A role is a name of one row, whatever the view says: when a view carries a role named like an
/// id the list has already (its own row's, another row's, the family's), like a key or an alias
/// another name resolves first, like a role of an earlier row, or a role the row carries twice,
/// the name is listed once and with the facts of the row a request for it is routed to. A catalog refuses all of these when it is read; the list does not rely on that.
#[test]
fn a_name_the_view_gives_twice_is_listed_once() {
    let mut catalog = view(None, None);
    for model in &mut catalog.models {
        match model.key.as_str() {
            // A role named like the family's served id, and like another row's served id.
            "fam-small" => model.roles.push(ModelRole::named(FAMILY)),
            "lone" => model.roles.push(ModelRole::named("plain-id")),
            // A role named like a role of an earlier row.
            "fam-mid" => model.roles.push(ModelRole::named("scribe")),
            // A role named like an alias of an earlier row.
            "fam-big" => model.roles.push(ModelRole::named("nickname")),
            _ => {}
        }
        if model.key == "plain" {
            model.aliases.push("nickname".to_owned());
            // A role named like its own row's served id, and a role the row carries twice.
            model.roles.push(ModelRole::named("plain-id"));
            model.roles.push(ModelRole::named("scribe"));
        }
    }

    let list = rows(&catalog, None);
    let ids: Vec<&str> = list.iter().map(|row| row.id.as_str()).collect();

    assert_eq!(
        ids.iter().collect::<HashSet<_>>().len(),
        ids.len(),
        "no id twice: {ids:?}"
    );
    assert_eq!(
        entry(&list, "scribe").map(|row| row.model_key.as_str()),
        Some("plain"),
        "the first row that carries a role is the row it routes to"
    );
    assert!(
        entry(&list, "nickname").is_none(),
        "an alias of an earlier row is resolved first, so it is not the role of another row"
    );
    assert_eq!(
        entry(&list, FAMILY).map(|row| row.model_key.as_str()),
        Some("fam-big"),
        "an id the list has is the entry of its family, not a role"
    );
}

/// The list of a catalog without a role is the list of served ids alone.
#[test]
fn a_catalog_without_roles_lists_only_its_served_ids() {
    let mut catalog = view(Some("fam-mid"), None);
    for model in &mut catalog.models {
        model.roles.clear();
    }

    let ids: Vec<String> = rows(&catalog, None).into_iter().map(|row| row.id).collect();

    assert_eq!(ids, [FAMILY, "plain-id", "lone-id"]);
}

#[cfg(unix)]
mod over_http {
    //! The same catalog through a real listener: the entry of a role is the model a request for
    //! the role is routed to, and the list beside a refused name carries the role entries too.

    use super::{FAMILY, ROLES, view};
    use crate::inference_gateway::core_tests::host_fixture_holding;
    use crate::inference_gateway::failure_tests::{body_of, get};
    use crate::inference_gateway::limits::Limits;
    use crate::inference_gateway::routing_tests::{answering, json_answer, post};
    use std::sync::Arc;

    /// A request for each role of the fixture, while a stranger runs, asks the host to switch to
    /// the model the list shows for the role: the row that carries the role, for a member of the
    /// family that stands for the id and for one that does not.
    #[test]
    fn the_entry_of_a_role_is_the_model_a_request_for_the_role_is_routed_to() {
        for (role, key, _context, _engine) in ROLES {
            if key == "plain" {
                continue;
            }
            let (host, admission, _clock, public, private, gateway) =
                host_fixture_holding(Limits::DEFAULT, "plain", None);
            let published = crate::protocol::routing::RoutingView {
                epoch: Some(admission.epoch()),
                ..view(Some("plain"), Some("fam-mid"))
            };
            gateway.publish_routing_view(Arc::new(published));
            host.switch_publishes(crate::protocol::routing::RoutingView {
                version: 2,
                epoch: None,
                ..view(Some(key), Some("fam-mid"))
            });
            let listed = body_of(&get(public, "/v1/models"))["data"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .find(|row| row["id"] == role)
                .unwrap_or_default();
            let answer = json_answer(&format!(
                r#"{{"id":"c1","object":"chat.completion","model":"{FAMILY}","choices":[]}}"#
            ));
            let (_arrived, backend) = answering(private, &answer);

            let response = post(
                public,
                "/v1/chat/completions",
                &format!(r#"{{"model":"{role}","messages":[{{"role":"user","content":"hi"}}]}}"#),
            );

            assert!(response.starts_with("HTTP/1.1 200"), "{role}: {response}");
            let asked = host.switches();
            assert_eq!(asked.len(), 1, "{role}: {asked:?}");
            assert_eq!(asked[0].model_key, key, "{role}");
            assert_eq!(
                listed["model_key"], key,
                "the list shows the row the request for {role} was routed to"
            );
            backend.join().unwrap();
        }
    }
}
