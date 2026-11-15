//! The model the port answers for is the first entry of the list: the one that runs, or while none
//! runs the sleeping one the launch gate would wake. Every other entry keeps the catalog's order,
//! the served ids first and the role names after them, and a state with nothing to answer for
//! lists the catalog as it is.

use super::rows;
use crate::backend_kind::BackendKind;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};

/// One row: a key, the id it is served under, one role `role-<key>`.
fn row(key: &str, id: &str) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![],
        served_model_id: id.to_owned(),
        roles: vec![ModelRole::named(&format!("role-{key}"))],
        modes: vec![],
        mode: None,
        context_window: 4096,
        engine: BackendKind::LlamaCpp,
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

/// The catalog `one`, `two`, `three` (the family `fam` is `two` and `three`), `four`, with
/// `serving` running.
fn view(serving: Option<&str>) -> RoutingView {
    let mut models = vec![
        row("one", "id-one"),
        row("two", "fam"),
        row("three", "fam"),
        row("four", "id-four"),
    ];
    for model in &mut models {
        model.loaded = serving == Some(model.key.as_str());
    }
    RoutingView {
        version: 1,
        epoch: Some(0),
        serving: serving.map(str::to_owned),
        default: Some("one".to_owned()),
        created: 1_700_000_000,
        models,
    }
}

/// The ids of the list in its order.
fn ids(view: &RoutingView, wake: Option<&str>) -> Vec<String> {
    rows(view, wake).into_iter().map(|row| row.id).collect()
}

#[test]
fn the_model_that_runs_is_first_and_the_rest_keep_the_catalogs_order() {
    assert_eq!(
        ids(&view(Some("four")), None),
        [
            "id-four",
            "id-one",
            "fam",
            "role-one",
            "role-two",
            "role-three",
            "role-four"
        ],
    );
    assert_eq!(
        ids(&view(Some("one")), None),
        [
            "id-one",
            "fam",
            "id-four",
            "role-one",
            "role-two",
            "role-three",
            "role-four"
        ],
        "the first of the catalog that runs does not move"
    );
}

#[test]
fn the_row_that_runs_is_marked_and_stands_for_the_family_it_belongs_to() {
    let list = rows(&view(Some("three")), None);

    assert_eq!(
        list[0].id, "fam",
        "the family is first when one of its members runs"
    );
    assert_eq!(list[0].model_key, "three", "and it is the member that runs");
    assert!(list[0].loaded);
    assert_eq!(
        list.iter().filter(|row| row.loaded).count(),
        2,
        "the entry of the id and the role entry of the same row"
    );
    let ids: Vec<&str> = list.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "fam",
            "id-one",
            "id-four",
            "role-one",
            "role-two",
            "role-three",
            "role-four"
        ]
    );
}

#[test]
fn a_stranger_to_a_family_that_runs_is_first_and_the_family_keeps_its_place() {
    let list = rows(&view(Some("one")), None);

    assert_eq!(list[0].model_key, "one");
    assert_eq!(list[1].id, "fam");
}

#[test]
fn the_sleeping_model_the_gate_would_wake_is_first_while_none_runs() {
    let view = view(None);

    assert_eq!(
        ids(&view, Some("four"))[..3],
        ["id-four", "id-one", "fam"],
        "the model a request wakes"
    );
    let first = &rows(&view, Some("four"))[0];
    assert_eq!(first.model_key, "four");
    assert!(!first.loaded, "it does not run, and the row says so");
}

#[test]
fn a_port_with_nothing_to_answer_for_lists_the_catalog_as_it_is() {
    let view = view(None);
    let catalog = [
        "id-one",
        "fam",
        "id-four",
        "role-one",
        "role-two",
        "role-three",
        "role-four",
    ];

    assert_eq!(ids(&view, None), catalog);
    assert_eq!(
        ids(&view, Some("not-a-row")),
        catalog,
        "a key to wake that the catalog has no row for answers nothing"
    );
    assert!(ids(&RoutingView::default(), None).is_empty());
}

#[test]
fn the_model_that_runs_beats_the_one_the_gate_remembers() {
    assert_eq!(
        ids(&view(Some("two")), Some("four"))[0],
        "fam",
        "the loaded row answers, whatever the gate would wake"
    );
}
