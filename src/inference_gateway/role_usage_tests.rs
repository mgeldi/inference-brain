//! The day figures over a real listener: what a proxied request leaves under the **name
//! the client sent**, what a routed switch leaves in the day's switches, and what a rule that turns
//! a switch away leaves in the refusals. The subject is a socket and a process, so this module is
//! gated to Unix; the counters as plain logic, the injected clock and the local midnight are in
//! `role_usage_unit_tests`.
//!
//! The fixture is the switch fixture: the gate runs `alpha`, the view routes `alpha` (loaded, its
//! role `role-alpha`, its aliases `alias-alpha` and `quick`) and `beta` (routable, its role
//! `role-beta`), and the host's switch installs the model a request named and publishes the view of
//! the port after it. What the port counted per **model key** is `counters_tests`; this file is
//! about the names.

use super::core_tests::{HostFixture, host_fixture_holding};
use super::failure_tests::{assert_untouched, body_of, unserved_backend};
use super::limits::Limits;
use super::routing_tests::{
    CREATED, SERVED_ANSWER, alpha_row, answering, beta_row, json_answer, post, routable_view,
    routing_fixture, switched_view,
};
use super::switch_tests::answer_many;
use super::*;
use crate::hibernation::Phase;
use crate::protocol::role_usage::RoleUsageDto;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use crate::testkit::{PATIENCE, wait_until};
use std::time::Duration;

/// The day's figures, as the port reports them now.
fn usage(gateway: &Arc<GatewayPorts>) -> RoleUsageDto {
    gateway.role_usage()
}

/// The requests of the day, as `name -> count` pairs, in the map's own name order.
fn day(gateway: &Arc<GatewayPorts>) -> Vec<(String, u64)> {
    usage(gateway)
        .requests
        .iter()
        .map(|(name, count)| (name.clone(), *count))
        .collect()
}

/// The answer of a backend serving the id `id`, with the `Content-Length` it declares.
fn answer_as(id: &str) -> String {
    json_answer(&format!(
        r#"{{"id":"chatcmpl-1","object":"text_completion","model":"{id}","choices":[]}}"#
    ))
}

/// The routed request that names `model`.
fn named(model: &str) -> String {
    format!(r#"{{"model":"{model}","prompt":"hi"}}"#)
}

/// The plain routable row of a third model: the cap's test needs a target that a switch which
/// landed at another model does not answer for.
fn gamma_row(loaded: bool) -> RoutingModel {
    RoutingModel {
        key: "gamma".to_owned(),
        aliases: vec![],
        served_model_id: "served-gamma".to_owned(),
        roles: vec![ModelRole::named("role-gamma")],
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
        vision: None,
        is_default: false,
    }
}

/// The catalog of the cap's test: `alpha`, `beta` and `gamma`, with `loaded` the row the port
/// answers for.
fn three_row_view(loaded: &str, epoch: u64, version: u64) -> RoutingView {
    RoutingView {
        version,
        epoch: Some(epoch),
        serving: Some(loaded.to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![
            alpha_row(loaded == "alpha"),
            beta_row(loaded == "beta"),
            gamma_row(loaded == "gamma"),
        ],
    }
}

/// A gateway whose gate runs `alpha` and whose view routes `alpha` and `beta`, with the routed
/// switches capped at `max_per_minute` (`0` is no limit); the host's switch installs `beta` and
/// publishes the view of the port after it.
fn day_fixture(max_per_minute: u64) -> HostFixture {
    day_fixture_with(Limits {
        switch_max_per_minute: max_per_minute,
        ..Limits::DEFAULT
    })
}

/// The same over the `limits` a test needs.
fn day_fixture_with(limits: Limits) -> HostFixture {
    let fixture = host_fixture_holding(limits, "alpha", None);
    fixture
        .5
        .publish_routing_view(routable_view(fixture.1.epoch()));
    fixture.0.switch_publishes(switched_view("beta"));
    fixture
}

/// The doors of a day the tests drive **without a client** live on the port itself;
/// the file is compiled in a Unix test build only, so no attribute guards them.
impl GatewayPorts {
    /// The doors of a day the tests drive **without a client**: the control plane's golden
    /// needs a port that counted something, and the way in is the same three notes the request
    /// path makes (`counters::admit_metered` and `switching`).
    pub(crate) fn note_request_for_test(&self, name: &str) {
        self.role_usage.note_request(name);
    }

    /// The same for one routed switch that landed from `from` to `to`, asked for by `role`.
    pub(crate) fn note_switch_for_test(&self, from: &str, to: &str, role: &str) {
        self.role_usage.note_switch(&super::role_usage::Switched {
            from: Some(from.to_owned()),
            from_mode: None,
            to: to.to_owned(),
            to_mode: None,
            role: Some(role.to_owned()),
        });
    }

    /// The same for one switch a rule turned away.
    pub(crate) fn note_refusal_for_test(&self) {
        self.role_usage.note_refused();
    }
}

#[test]
fn each_role_name_and_the_bare_model_name_are_counted_apart_in_the_day() {
    let (_host, admission, public, private, gateway) = routing_fixture();
    // Two roles of one model: the catalog's view with a second role on the model that runs.
    let mut view = (*routable_view(admission.epoch())).clone();
    view.version += 1;
    view.models[0].roles.push(ModelRole::named("role-reviewer"));
    gateway.publish_routing_view(Arc::new(view));
    let (_listening, backend) = answer_many(private, 5, &json_answer(SERVED_ANSWER));

    let first = post(public, "/completion", &named("role-alpha"));
    let second = post(public, "/completion", &named("role-alpha"));
    let reviewer = post(public, "/completion", &named("role-reviewer"));
    let third = post(public, "/completion", &named("alpha"));
    let alias = post(public, "/completion", &named("quick"));

    for response in [&first, &second, &reviewer, &third, &alias] {
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }
    backend.join().unwrap();
    wait_until("all five requests to be counted", PATIENCE, || {
        usage(&gateway).requests.values().sum::<u64>() == 5
    });
    assert_eq!(
        day(&gateway),
        vec![
            ("alpha".to_owned(), 1),
            ("quick".to_owned(), 1),
            ("role-alpha".to_owned(), 2),
            ("role-reviewer".to_owned(), 1),
        ],
        "the counts stand under the name the client sent, not under the model it resolved to"
    );
    assert_eq!(
        usage(&gateway).requests_total,
        usage(&gateway).requests,
        "in one day, the totals and the day agree"
    );
}

#[test]
fn a_request_the_port_refused_before_admission_is_in_no_count() {
    let (_host, _admission, public, private, gateway) = routing_fixture();
    let backend = unserved_backend(private);

    // A name the catalog has no row for: the 404 stands, and the day's count stays empty.
    let response = post(public, "/completion", &named("nowhere"));

    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    assert_untouched(&backend);
    assert!(
        day(&gateway).is_empty(),
        "a refused name is not a request of the day: {:?}",
        day(&gateway)
    );
    assert_eq!(usage(&gateway).switches.today, 0);
}

#[test]
fn a_switch_caused_by_a_role_lands_in_the_day_and_names_the_role() {
    let (host, admission, _clock, public, private, gateway) = day_fixture(0);
    let (_arrived, backend) = answering(private, &answer_as("served-beta"));

    let response = post(public, "/completion", &named("role-beta"));

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "the model the role names answers: {response}"
    );
    backend.join().unwrap();
    assert_eq!(
        host.switches().len(),
        1,
        "one attempt for the role's request"
    );
    let seen = usage(&gateway);
    assert_eq!(seen.switches.today, 1, "the day counted the switch");
    assert_eq!(seen.switches.since_start, 1);
    let last = seen.switches.last.expect("the day has a last switch");
    assert_eq!(
        last.from.as_deref(),
        Some("alpha"),
        "the launch the endpoint moved away from"
    );
    assert_eq!(last.from_mode, None, "and it ran no mode of its own");
    assert_eq!(last.to, "beta", "the model the role names");
    assert_eq!(last.to_mode, None, "the role asks no mode of its own");
    assert_eq!(
        last.role.as_deref(),
        Some("role-beta"),
        "the role that caused the switch is named"
    );
    assert!(
        last.at_ms > 0,
        "the switch has a moment of the wall clock: {last:?}"
    );
    assert_eq!(
        seen.requests.get("role-beta").copied(),
        Some(1),
        "the same request is counted under the name it sent"
    );
    assert_eq!(
        seen.switches.refused, 0,
        "a switch that landed is no refusal"
    );
    assert_eq!(admission.phase(), Phase::Loaded, "the switched launch runs");
}

#[test]
fn a_switch_the_dwell_refuses_is_counted_as_refused_and_not_as_a_switch() {
    let (host, admission, clock, public, private, gateway) = day_fixture(0);
    let target = admission
        .target()
        .expect("the fixture launch is remembered");
    // The model became ready 5 s of the fixture's clock ago, inside the 30 s dwell, and it is not
    // idle: the dwell holds the switch away and asks the host nothing.
    *clock.lock_recover() = Duration::from_secs(5);
    admission.loading(target);
    admission.mark_ready();
    let mut permit = admission.admit(public).expect("the endpoint is up");
    permit
        .try_start()
        .expect("the endpoint serves")
        .expect("a launch runs");
    let backend = unserved_backend(private);

    let response = post(public, "/completion", &named("role-beta"));

    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "switch_dwell",
        "the minimum run time answers in its own word: {response}"
    );
    assert_eq!(host.switch_calls(), 0, "the dwell asks the host nothing");
    let seen = usage(&gateway);
    assert_eq!(seen.switches.refused, 1, "the dwell refused one switch");
    assert_eq!(seen.switches.refused_since_start, 1);
    assert_eq!(seen.switches.today, 0, "and no switch landed");
    assert_eq!(seen.switches.since_start, 0);
    assert_eq!(seen.switches.last, None);
    assert!(
        day(&gateway).is_empty(),
        "a request the dwell turned away was never admitted: {:?}",
        day(&gateway)
    );
    drop(permit);
    drop(backend);
}

#[test]
fn a_switch_the_per_minute_cap_refuses_adds_to_the_refusals() {
    let fixture = host_fixture_holding(
        Limits {
            switch_max_per_minute: 1,
            ..Limits::DEFAULT
        },
        "alpha",
        None,
    );
    fixture
        .5
        .publish_routing_view(Arc::new(three_row_view("alpha", fixture.1.epoch(), 1)));
    fixture
        .0
        .switch_publishes(three_row_view("beta", fixture.1.epoch(), 2));
    let (_host, _admission, _clock, public, private, gateway) = fixture;
    let (_arrived, backend) = answering(private, &answer_as("served-beta"));

    let first = post(public, "/completion", &named("beta"));
    let second = post(public, "/completion", &named("gamma"));

    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    backend.join().unwrap();
    assert!(second.starts_with("HTTP/1.1 503"), "{second}");
    assert_eq!(
        body_of(&second)["error"]["code"],
        "switch_rate_limited",
        "the cap answers in its own word: {second}"
    );
    let seen = usage(&gateway);
    assert_eq!(seen.switches.today, 1, "one switch landed: {seen:?}");
    assert_eq!(
        seen.switches.refused, 1,
        "the second ask of the minute was refused by the cap"
    );
    assert_eq!(seen.switches.refused_since_start, 1);
    assert_eq!(
        seen.switches.last.expect("the switch that landed").to,
        "beta",
        "a refusal adds no last switch of its own"
    );
}

#[test]
fn a_switch_the_backoff_refuses_is_counted_as_refused_and_not_as_a_switch() {
    let (host, _admission, _clock, public, private, gateway) = day_fixture(0);
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "beta".to_owned(),
        cause: "the synthetic start failed".to_owned(),
    });
    let backend = unserved_backend(private);

    // The host's own failure arms the window for the target; it is no rule of the port turning
    // anything away, so it is no refusal of the day.
    let first = post(public, "/completion", &named("role-beta"));
    assert!(first.starts_with("HTTP/1.1 503"), "{first}");
    assert_eq!(
        body_of(&first)["error"]["code"],
        "model_unavailable",
        "the host's failure is told in its own word: {first}"
    );
    assert_eq!(
        usage(&gateway).switches.refused,
        0,
        "a failed start is no rule"
    );

    // The second ask for the same target, inside the window, is the backoff's refusal.
    let second = post(public, "/completion", &named("role-beta"));

    assert!(second.starts_with("HTTP/1.1 503"), "{second}");
    assert_eq!(
        body_of(&second)["error"]["code"],
        "switch_backoff",
        "the window answers in its own word: {second}"
    );
    assert_eq!(host.switch_calls(), 1, "the backoff asks the host nothing");
    let seen = usage(&gateway);
    assert_eq!(seen.switches.refused, 1, "the backoff refused one switch");
    assert_eq!(seen.switches.refused_since_start, 1);
    assert_eq!(seen.switches.today, 0, "and no switch landed");
    assert_eq!(seen.switches.last, None);
    assert!(
        day(&gateway).is_empty(),
        "a request the backoff turned away was never admitted: {:?}",
        day(&gateway)
    );
    assert_untouched(&backend);
}

#[test]
fn the_last_switch_names_the_pair_the_endpoint_ran_when_its_fence_was_taken() {
    // The first round of the attempt is answered `Waiting` by the host and hands its fence back; in
    // the pause before the second round the gate's launch changes (a policy retargets it). The
    // switch that lands moves the endpoint away from the launch of the **round that fenced it**,
    // and not from the one the request found when it arrived.
    let (host, admission, _clock, public, private, gateway) = day_fixture_with(Limits {
        switch_retry: Duration::from_millis(600),
        ..Limits::DEFAULT
    });
    host.switch_waits_for(1);
    let (_arrived, backend) = answering(private, &answer_as("served-beta"));
    let client = std::thread::spawn(move || post(public, "/completion", &named("role-beta")));

    wait_until("the first round to ask the host", PATIENCE, || {
        host.switch_calls() == 1 && admission.phase() == Phase::Loaded
    });
    let mut moved = admission
        .target()
        .expect("the fixture launch is remembered");
    moved.command.model_key = "elsewhere".to_owned();
    admission.retarget(moved);
    let response = client.join().unwrap();

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    assert_eq!(host.switch_calls(), 2, "two rounds asked the host");
    let seen = usage(&gateway);
    assert_eq!(seen.switches.today, 1, "one switch landed: {seen:?}");
    let last = seen.switches.last.expect("the switch that landed");
    assert_eq!(
        last.from.as_deref(),
        Some("elsewhere"),
        "the pair of the fence that stood at the move: {last:?}"
    );
    assert_eq!(last.to, "beta");
}
