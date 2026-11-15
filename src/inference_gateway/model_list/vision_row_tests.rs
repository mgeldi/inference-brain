//! The `vision` key of the public row: the nineteenth key, derived from the routing model like the
//! others, `true`, `false` or `null`, and the same on a role's entry as on the row it routes to.

use super::contract_tests::{CREATED, member};
use super::rows;
use crate::backend_kind::BackendKind;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use serde_json::{Value, json};

/// A view of one model of `vision`, with one role.
fn view_of(vision: Option<bool>) -> RoutingView {
    RoutingView {
        version: 1,
        epoch: Some(0),
        serving: None,
        default: None,
        created: CREATED,
        models: vec![RoutingModel {
            vision,
            roles: vec![ModelRole::named("reader")],
            ..member("m", "served-m", BackendKind::LlamaCpp, 4096, false)
        }],
    }
}

/// The entries of the list the port serves for `view`, as a client reads them.
fn listed(view: &RoutingView) -> Vec<Value> {
    serde_json::to_value(rows(view, None))
        .expect("a row serialises")
        .as_array()
        .expect("the rows are a list")
        .clone()
}

#[test]
fn a_public_row_has_nineteen_keys_and_vision_is_one_of_them() {
    let entries = listed(&view_of(None));
    let keys: Vec<&str> = entries[0]
        .as_object()
        .expect("a row is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys.len(), 19, "{keys:?}");
    assert!(keys.contains(&"vision"), "{keys:?}");
}

#[test]
fn the_key_states_what_the_routing_model_states() {
    for (stated, word) in [
        (Some(true), json!(true)),
        (Some(false), json!(false)),
        (None, Value::Null),
    ] {
        let entries = listed(&view_of(stated));
        assert_eq!(entries[0]["vision"], word, "{stated:?}");
    }
}

#[test]
fn a_role_entry_says_what_the_row_it_routes_to_says() {
    let entries = listed(&view_of(Some(false)));
    assert_eq!(entries.len(), 2, "the served id, then the role");
    assert_eq!(entries[1]["id"], "reader");
    assert_eq!(entries[1]["vision"], json!(false));
}
