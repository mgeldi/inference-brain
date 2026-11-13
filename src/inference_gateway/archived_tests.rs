//! What the public inference port answers for a name that belongs to an archived card. The daemon
//! publishes no row of a card into the routing view (`supervisor::views::routing_view`, pinned in
//! `supervisor::tests::archived`), so every name of that row — its key, its alias, the id its server
//! reported and every role that named it — is a name the port does not have. These tests pin what
//! that means in the two routing modes the catalog can state, and what `GET /v1/models` shows.
//!
//! The view here is the one a daemon of two live rows and one card publishes: `alpha` and `beta`
//! carry rows, the card carries none. The port is the real one over the fake host of `core_tests`.

use super::core_tests::host_fixture_holding;
use super::failure_tests::{
    assert_gateway_error, assert_untouched, body_of, get, unserved_backend,
};
use super::limits::Limits;
use super::routing_tests::{
    SERVED_ANSWER, answering, json_answer, post, routable_view, routing_fixture,
};
use crate::config::GatewayRouting;
use crate::testkit::PATIENCE;

/// The name of the archived card, and the names of it the catalog wrote.
const CARD: &str = "card-test";
const CARD_ALIAS: &str = "alias-card-test";
const CARD_ROLE: &str = "role-card-test";

#[test]
fn a_route_mode_request_naming_a_card_is_the_unknown_name_answer_with_the_list() {
    let (_host, _admission, public, private, _gateway) = routing_fixture();
    let backend = unserved_backend(private);
    for name in [CARD, CARD_ALIAS, CARD_ROLE] {
        let response = post(
            public,
            "/v1/chat/completions",
            &format!(r#"{{"model":"{name}","messages":[{{"role":"user","content":"hi"}}]}}"#),
        );
        assert_gateway_error(&response, 404, name);
        let body = body_of(&response);
        assert_eq!(body["error"]["code"], "model_not_found", "{response}");
        let ids = body["data"]
            .as_array()
            .expect("the refusal carries the list")
            .iter()
            .map(|row| row["id"].as_str().unwrap_or_default())
            .collect::<Vec<_>>();
        assert!(
            !ids.iter().any(|id| id.contains("card")),
            "no name of the card is in the list a client is told to read: {ids:?}"
        );
    }
    assert_untouched(&backend);
}

#[test]
fn the_public_model_list_a_client_reads_names_no_card() {
    let (_host, _admission, public, private, _gateway) = routing_fixture();
    let response = get(public, "/v1/models");
    assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
    let body = body_of(&response);
    let ids = body["data"]
        .as_array()
        .expect("the list is an array")
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        ["served-alpha", "served-beta", "role-alpha", "role-beta"],
        "the list is the rows of the view, and the card has none"
    );
    let names = body["data"]
        .as_array()
        .expect("the list is an array")
        .iter()
        .flat_map(|row| {
            [
                row["id"].as_str().unwrap_or_default().to_owned(),
                row["aliases"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(serde_json::Value::as_str)
                            .collect::<String>()
                    })
                    .unwrap_or_default(),
            ]
            .into_iter()
            .collect::<Vec<String>>()
        })
        .collect::<Vec<_>>();
    assert!(
        !names.iter().any(|name| name.contains("card")),
        "no name of a card is a name the port offers: {names:?}"
    );
    let _ = private;
}

#[test]
fn a_loaded_mode_request_naming_a_card_is_served_by_the_model_that_runs() {
    // The mode's rule is unchanged and the exclusion is what feeds it: the name is no name of the
    // port, so the model that runs answers it, and the host is never asked for a switch.
    let (host, admission, _clock, public, private, gateway) = host_fixture_holding(
        Limits::DEFAULT.with_routing(GatewayRouting::Loaded),
        "alpha",
        None,
    );
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        &format!(r#"{{"model":"{CARD}","messages":[{{"role":"user","content":"hi"}}]}}"#),
    );

    assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
    let wire = String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()).into_owned();
    assert!(
        wire.contains(r#""model":"served-alpha""#),
        "the request the port serves names the model that runs: {wire}"
    );
    assert!(
        !wire.contains(CARD),
        "the card's name never reaches a backend: {wire}"
    );
    backend.join().unwrap();
    assert!(
        host.switches().is_empty(),
        "a name of a card asks no switch: {:?}",
        host.switches()
    );
}
