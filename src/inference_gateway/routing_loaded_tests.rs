//! `[settings].gateway_routing = "loaded"` through a real gateway over a fake host: whatever the
//! `model` of a request says, the model that runs (or the sleeping one the launch gate would
//! wake) serves it, and the host is never asked for a switch, the fence is never taken. The body
//! the backend gets names the id that model serves, the answer is verified against it, the day's
//! figures count the name the client sent, and the event log says each distinct name once.
//!
//! What is not about the name stays: the gate's own 503 for a stopped daemon and for a lease. And
//! `GET /v1/models` lists the model the port answers for first under every routing word.
//!
//! The decision table itself is pinned in `routing::loaded_tests`; these tests pin what the
//! gateway does with it.

use super::accept_tests::recorded;
use super::core_tests::{FakeHost, host_fixture_holding, make_sleeping};
use super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, get, unserved_backend,
    wait_for_release,
};
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing_tests::{
    SERVED_ANSWER, alpha_row, answering, beta_row, idle_view, json_answer, post, routable_view,
    switched_view,
};
use super::*;
use crate::config::GatewayRouting;
use crate::hibernation::{BlockReason, Phase};
use crate::hibernation_policy::HibernationPolicy;
use crate::protocol::routing::RoutingView;
use crate::testkit::PATIENCE;

/// The limits of a port that serves the model that runs under any name.
fn loaded() -> Limits {
    Limits::DEFAULT.with_routing(GatewayRouting::Loaded)
}

/// The phrase the event log says a name with, once for each distinct name.
const SAID: &str = "answers for the model that runs under any name";

/// The messages of the log that say a name is served by another model.
fn said(gateway: &GatewayPorts) -> Vec<String> {
    recorded(gateway, "gateway_request_routed")
        .into_iter()
        .filter(|message| message.contains(SAID))
        .collect()
}

/// One request to `alpha`'s port, answered by a backend that serves `alpha`.
fn served_once(
    public: Port,
    private: Port,
    admission: &Hibernation,
    body: &str,
) -> (String, String) {
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(public, "/v1/chat/completions", body);

    let wire = String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()).into_owned();
    backend.join().unwrap();
    wait_for_release(admission, "the served request to release admission");
    (response, wire)
}

#[test]
fn every_kind_of_name_is_served_by_the_model_that_runs_and_nothing_switches() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));

    // A catalog key of another model, an alias of another model, a served id of another model,
    // a role of another model, a name the catalog does not have, and no name at all.
    for name in [
        Some("beta"),
        Some("served-beta"),
        Some("role-beta"),
        Some("claude-opus"),
        Some(""),
        None,
    ] {
        let body = match name {
            Some(name) => {
                format!(r#"{{"model":"{name}","messages":[{{"role":"user","content":"hi"}}]}}"#)
            }
            None => r#"{"messages":[{"role":"user","content":"hi"}]}"#.to_owned(),
        };

        let (response, wire) = served_once(public, private, &admission, &body);

        assert!(response.starts_with("HTTP/1.1 200"), "{name:?}: {response}");
        assert_eq!(
            body_of(&response)["model"],
            "served-alpha",
            "the answer is what the backend says: {response}"
        );
        let expected = match name {
            Some(_) => r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
            None => r#"{"messages":[{"role":"user","content":"hi"}]}"#,
        };
        assert_eq!(
            wire, expected,
            "{name:?}: the backend is told the id it serves, and a nameless body is left alone"
        );
    }

    assert_eq!(host.switch_calls(), 0, "the host was never asked to switch");
    assert!(host.switches().is_empty());
    assert!(gateway.switch_fences().is_empty(), "nothing was fenced");
    assert!(gateway.switch_starts().is_empty());
    assert_eq!(admission.phase(), Phase::Loaded, "alpha still runs");
}

#[test]
fn the_names_that_are_the_models_own_say_nothing_and_a_foreign_one_is_said_once_each() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));

    for name in [
        "alpha", "quick", "alpha", "beta", "beta", "beta", "gpt-4", "gpt-4", "beta",
    ] {
        let body = format!(r#"{{"model":"{name}","messages":[{{"role":"user","content":"hi"}}]}}"#);
        let (response, _) = served_once(public, private, &admission, &body);
        assert!(response.starts_with("HTTP/1.1 200"), "{name}: {response}");
    }

    let said = said(&gateway);
    assert_eq!(
        said.len(),
        2,
        "nine requests, two foreign names, two lines: {said:?}"
    );
    assert!(
        said[0].contains("names beta with alpha as served-alpha"),
        "{said:?}"
    );
    assert!(
        said[1].contains("names gpt-4 with alpha as served-alpha"),
        "{said:?}"
    );
    assert_eq!(host.switch_calls(), 0);

    // The day's figures count the name each request sent, which is how the owner finds out what
    // a client calls the model.
    let counted = gateway.role_usage().requests;
    assert_eq!(counted.get("alpha"), Some(&2));
    assert_eq!(counted.get("quick"), Some(&1));
    assert_eq!(counted.get("beta"), Some(&4));
    assert_eq!(counted.get("gpt-4"), Some(&2));
}

#[test]
fn a_long_name_is_said_cut_and_the_names_said_are_bounded() {
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let long = "q".repeat(400);

    let body = format!(r#"{{"model":"{long}","messages":[{{"role":"user","content":"hi"}}]}}"#);
    let (response, _) = served_once(public, private, &admission, &body);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let said = said(&gateway);
    assert_eq!(said.len(), 1);
    assert!(
        !said[0].contains(&long) && said[0].contains(&"q".repeat(128)),
        "the log repeats the cut of the name and not the name: {said:?}"
    );
}

#[test]
fn the_sleeping_model_the_gate_would_wake_serves_a_name_of_another_model() {
    let (host, admission, clock, public, private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    // The catalog's rows with none loaded; the gate remembers `alpha`, which is what a request
    // wakes.
    make_sleeping(&admission, &clock);
    gateway.publish_routing_view(idle_view(admission.epoch(), 1));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#,
        "the sleeping model woke for beta's name and is told its own id"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the woken request to release admission");
    assert_eq!(admission.phase(), Phase::Loaded, "the sleeper woke");
    assert_eq!(host.switch_calls(), 0, "a wake is not a switch");
    assert_eq!(
        admission.target().map(|target| target.command.model_key),
        Some("alpha".to_owned())
    );
}

/// A gateway in the state a stop leaves: no model, no remembered launch, and the routing view
/// the daemon published for a catalog that runs nothing.
fn stopped_fixture(limits: Limits) -> (Arc<FakeHost>, Hibernation, Port, Port, Arc<GatewayPorts>) {
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let admission = Hibernation::with_clock(
        HibernationPolicy {
            enabled: true,
            ..Default::default()
        },
        Arc::new(|| Duration::ZERO),
    );
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway = GatewayPorts::with_limits(&host, events, admission.clone(), limits).unwrap();
    gateway.ensure(public).expect("the fixture gateway listens");
    gateway.publish_routing_view(idle_view(admission.epoch(), 1));
    (
        host,
        admission,
        public,
        private_port(public).unwrap(),
        gateway,
    )
}

#[test]
fn with_nothing_running_and_nothing_to_wake_the_gate_answers_as_it_does_under_fixed() {
    let mut answers = Vec::new();
    for routing in [GatewayRouting::Fixed, GatewayRouting::Loaded] {
        let (host, admission, public, private, _gateway) =
            stopped_fixture(Limits::DEFAULT.with_routing(routing));
        let backend = unserved_backend(private);

        let named = post(public, "/completion", r#"{"model":"beta","prompt":"hi"}"#);
        let nameless = post(public, "/completion", r#"{"prompt":"hi"}"#);

        for response in [&named, &nameless] {
            assert_gateway_error(response, 503, "model is explicitly stopped");
            assert_eq!(body_of(response)["error"]["code"], "stopped_by_user");
            assert_eq!(header_of(response, "retry-after"), None, "{response}");
        }
        assert_eq!(admitted(&admission), 0);
        assert_eq!(host.switch_calls(), 0, "{routing}");
        assert_untouched(&backend);
        answers.push(body_of(&named)["error"].clone());
    }
    assert_eq!(answers[0], answers[1], "the same words under both");
}

#[test]
fn a_lease_is_the_gates_answer_whatever_the_name() {
    let (host, admission, _clock, public, private, _gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    admission.block(Phase::Leased, BlockReason::GpuLeaseActive, false);
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":"hi"}]}"#,
    );

    assert_gateway_error(&response, 503, "GPU lease is active");
    assert_eq!(body_of(&response)["error"]["code"], "gpu_lease_active");
    assert_eq!(header_of(&response, "retry-after").as_deref(), Some("30"));
    assert_eq!(host.switch_calls(), 0);
    assert_untouched(&backend);
}

#[test]
fn a_body_that_cannot_be_read_or_names_a_model_twice_is_still_refused() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));
    let backend = unserved_backend(private);

    let twice = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"alpha","model":"beta"}"#,
    );
    let broken = post(public, "/v1/chat/completions", r#"{"model":"beta""#);

    assert_gateway_error(&twice, 400, "");
    assert_eq!(body_of(&twice)["error"]["code"], "duplicate_model_key");
    assert_gateway_error(&broken, 400, "");
    assert_eq!(body_of(&broken)["error"]["code"], "malformed_json");
    assert_eq!(host.switch_calls(), 0);
    assert_untouched(&backend);
}

/// The ids of the list, in the order the port answers them, and the first row whole.
fn listed(public: Port) -> (Vec<String>, serde_json::Value) {
    let response = get(public, "/v1/models");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let data = body_of(&response)["data"].as_array().unwrap().clone();
    let ids = data
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    (ids, data[0].clone())
}

#[test]
fn the_list_puts_the_model_that_runs_first_under_every_routing_word() {
    for routing in [
        GatewayRouting::Route,
        GatewayRouting::Fixed,
        GatewayRouting::Loaded,
    ] {
        let (_host, admission, _clock, public, _private, gateway) =
            host_fixture_holding(Limits::DEFAULT.with_routing(routing), "beta", None);
        gateway.publish_routing_view(Arc::new(RoutingView {
            epoch: Some(admission.epoch()),
            ..switched_view("beta")
        }));

        let (ids, first) = listed(public);

        assert_eq!(
            ids,
            ["served-beta", "served-alpha", "role-alpha", "role-beta"],
            "beta runs and is the first, the rest in the catalog's order, under {routing}"
        );
        assert_eq!(first["model_key"], "beta");
        assert_eq!(first["loaded"], true, "the row that runs says so");
    }
}

#[test]
fn the_list_puts_the_sleeping_model_first_and_a_stopped_port_keeps_the_catalogs_order() {
    for routing in [
        GatewayRouting::Route,
        GatewayRouting::Fixed,
        GatewayRouting::Loaded,
    ] {
        let (_host, admission, clock, public, _private, gateway) =
            host_fixture_holding(Limits::DEFAULT.with_routing(routing), "beta", None);
        gateway.publish_routing_view(Arc::new(RoutingView {
            epoch: Some(admission.epoch()),
            serving: None,
            models: vec![alpha_row(false), beta_row(false)],
            ..switched_view("beta")
        }));
        make_sleeping(&admission, &clock);

        let (ids, first) = listed(public);

        assert_eq!(
            ids,
            ["served-beta", "served-alpha", "role-alpha", "role-beta"],
            "beta is what a request wakes, under {routing}"
        );
        assert_eq!(first["loaded"], false, "asleep, and the row says so");

        // Stopped: the remembered launch is gone, nothing answers, and the catalog is in its own
        // order.
        admission.block(
            Phase::Stopped,
            BlockReason::Other("manual unload".into()),
            true,
        );
        let (ids, _) = listed(public);
        assert_eq!(
            ids,
            ["served-alpha", "served-beta", "role-alpha", "role-beta"],
            "nothing answers, under {routing}"
        );
    }
}

#[test]
fn the_running_row_of_the_catalogs_first_model_stays_first() {
    let (_host, admission, _clock, public, _private, gateway) =
        host_fixture_holding(loaded(), "alpha", None);
    gateway.publish_routing_view(routable_view(admission.epoch()));

    let (ids, _) = listed(public);

    assert_eq!(
        ids,
        ["served-alpha", "served-beta", "role-alpha", "role-beta"]
    );
}
