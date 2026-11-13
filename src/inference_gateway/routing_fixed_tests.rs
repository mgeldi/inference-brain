//! `[settings].gateway_routing = "fixed"` through a real gateway over a fake host: a request that
//! names a model other than the one that runs is answered 409 `model_not_served`, and the host is
//! never asked for a switch, the fence is never taken and the backend is never dialled. The model
//! that runs still answers by every name it has, an unknown name is still the 404 with the list,
//! and the shared alias of a family evicts nothing while a stranger runs (runbook IB-4).
//!
//! The decision table itself is pinned in `routing::fixed_tests`; these tests pin what the
//! gateway does with it.

use super::core_tests::host_fixture_holding;
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, unserved_backend, wait_for_release,
};
use super::limits::Limits;
use super::routing_tests::{
    SERVED_ANSWER, answering, family_view, json_answer, post, routable_view,
};
use crate::config::GatewayRouting;
use crate::testkit::PATIENCE;

/// The limits of a port that serves the model that runs and nothing else.
fn fixed() -> Limits {
    Limits::DEFAULT.with_routing(GatewayRouting::Fixed)
}

#[test]
fn a_name_of_another_model_is_refused_and_nothing_switches() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(fixed(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(
        &response,
        409,
        "beta is a model of this catalog, and this port answers requests for alpha",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_not_served",
        "{response}"
    );
    assert_eq!(host.switch_calls(), 0, "the host was never asked to switch");
    assert!(host.switches().is_empty());
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

#[test]
fn the_name_of_the_model_that_runs_is_served_and_switches_nothing() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(fixed(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"quick","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(body_of(&response)["model"], "served-alpha", "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the alias is spliced to the id the backend serves, as under `route`"
    );
    assert_eq!(host.switch_calls(), 0);
    backend.join().unwrap();
    wait_for_release(&admission, "the served request to release admission");
}

#[test]
fn the_shared_alias_of_a_family_evicts_nothing_while_a_stranger_runs() {
    // `alpha` and `beta` share the served id `fam`; `gamma`, a stranger to the family, runs
    // without a lease, the way a voice model started by hand does.
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(fixed(), "gamma", None);
    gateway.publish_routing_view(family_view(admission.epoch(), 1, "gamma", "beta"));
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"fam","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(
        &response,
        409,
        "beta is a model of this catalog, and this port answers requests for gamma",
    );
    assert_eq!(
        body_of(&response)["error"]["code"],
        "model_not_served",
        "{response}"
    );
    assert_eq!(host.switch_calls(), 0, "the model that runs stays");
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn an_unknown_name_is_still_the_404_with_the_list() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(fixed(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"gamma","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(&response, 404, "gamma");
    let body = body_of(&response);
    assert_eq!(body["error"]["code"], "model_not_found", "{response}");
    assert_eq!(
        body["data"].as_array().map(Vec::len),
        Some(4),
        "the public list is beside the refusal: two served ids and two role names"
    );
    assert_eq!(host.switch_calls(), 0);
    assert_untouched(&backend);
}

#[test]
fn route_is_what_a_gateway_without_the_word_does() {
    // The same request as the first test, to the same fixture under the default limits: the host
    // is asked for the switch. This pins that the word is what makes the difference.
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    host.switch_publishes(super::routing_tests::switched_view("beta"));
    let answer =
        json_answer(r#"{"id":"c1","object":"chat.completion","model":"served-beta","choices":[]}"#);
    let (_arrived, backend) = answering(private, &answer);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        host.switches().len(),
        1,
        "the name is a switch under `route`"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the switched request to release admission");
}
