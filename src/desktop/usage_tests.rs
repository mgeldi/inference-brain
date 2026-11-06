//! The day of the public port, as the shell reads it (T-09L): the core's read of
//! `GET /gateway/usage`, the figures it hands the window, and the words of a daemon that does not
//! speak the route. The subject is a Unix socket, so this module is gated to Unix.

use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, Harness};
use super::usage::RoleUsage;
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Duration;

/// A daemon's day: two names the port routed, one landed switch that a role caused, and one switch
/// a rule refused.
const GATEWAY_DAY: &str = r#"{"requests":{"worker":1284,"orchestrator":412},
  "requests_total":{"worker":5000,"orchestrator":900},
  "switches":{"today":7,"since_start":41,
    "last":{"at_ms":1700000000000,"from":"aster-7b","from_mode":null,"to":"borealis-35b","to_mode":"thinking","role":"orchestrator"},
    "refused":2,"refused_since_start":9}}"#;

/// The 404 of a daemon of a build without the route.
const NO_ROUTE: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 21\r\n\r\n{\"error\":\"not found\"}";

/// The fake daemon of a usage read: it answers the route, and it goes when the core asks it to
/// shut down (the `quit` at the end of a test is what stops it).
fn answers(body: &str) -> Answers {
    Answers {
        role_usage: body.to_owned(),
        shutdown_closes: true,
        ..Answers::up()
    }
}

#[test]
fn the_core_reads_the_day_of_the_port_from_its_own_route() {
    let harness = Harness::new("usage-read");
    let (core, fake, _sink) = attach(&harness, answers(GATEWAY_DAY));

    let day = core.role_usage().expect("the route answers");

    assert_eq!(day.requests.get("worker").copied(), Some(1284));
    assert_eq!(day.requests.get("orchestrator").copied(), Some(412));
    assert_eq!(
        day.requests_total.get("worker").copied(),
        Some(5000),
        "the totals ride through untouched"
    );
    let switches = day.switches;
    assert_eq!(switches.today, 7);
    assert_eq!(switches.since_start, 41);
    assert_eq!(switches.refused, 2);
    assert_eq!(switches.refused_since_start, 9);
    let last = switches.last.expect("the day has a last switch");
    assert_eq!(last.at_ms, 1_700_000_000_000);
    assert_eq!(last.from.as_deref(), Some("aster-7b"));
    assert_eq!(last.from_mode, None);
    assert_eq!(last.to, "borealis-35b");
    assert_eq!(last.to_mode.as_deref(), Some("thinking"));
    assert_eq!(last.role.as_deref(), Some("orchestrator"));
    assert!(
        fake.saw("GET /gateway/usage"),
        "the read goes to its own route: {:?}",
        fake.requests()
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

/// The read is tagged like every other read of the shell's core, so a page that asks it every ten
/// seconds never crowds the daemon's request history with it.
#[test]
fn the_usage_read_is_tagged_like_the_polls() {
    let harness = Harness::new("usage-tag");
    let (core, fake, _sink) = attach(&harness, answers(GATEWAY_DAY));

    core.role_usage().expect("the route answers");

    let request = fake
        .requests()
        .into_iter()
        .find(|request| request.starts_with("GET /gateway/usage"))
        .expect("the fake saw the usage read");
    assert!(
        request.contains("X-Inference-Brain-Client: gui-poll"),
        "the usage read would crowd the request history: {request}"
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

/// A document that names only some of the keys reads as the rest at their defaults: the day's
/// figures are what the daemon stated, and nothing is invented for a key it left out.
#[test]
fn a_day_that_states_only_its_requests_reads_the_rest_as_empty() {
    let harness = Harness::new("usage-partial");
    let (core, _fake, _sink) = attach(&harness, answers(r#"{"requests":{"worker":3}}"#));

    let day = core.role_usage().expect("the partial document reads");

    let expected: BTreeMap<String, u64> = [("worker".to_owned(), 3)].into_iter().collect();
    assert_eq!(day.requests, expected);
    assert!(
        day.requests_total.is_empty(),
        "a key the daemon left out is no figure: {:?}",
        day.requests_total
    );
    assert_eq!(day.switches.today, 0);
    assert_eq!(day.switches.last, None);
    assert_eq!(day.switches.refused, 0);
    core.quit(Duration::from_secs(5)).expect("quit");
}

/// A daemon of a build without the route is answered in the core's own words, which name the route
/// and nothing of the socket behind it.
#[test]
fn a_daemon_without_the_route_is_refused_with_the_route_in_the_words() {
    let harness = Harness::new("usage-404");
    let answers = Answers {
        role_usage_raw: Some(NO_ROUTE.to_vec()),
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, answers);

    let error = core.role_usage().expect_err("a 404 is an error");
    let words = error.to_string();

    assert!(
        words.contains("/gateway/usage"),
        "the words name the route the daemon does not speak: {words}"
    );
    assert!(
        !words.contains(&harness.socket.display().to_string()),
        "the words of a failed read name no socket of this machine: {words}"
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

/// The answer is the window's document: the keys the core read are the keys it writes back, in the
/// shape `desktop/ui/src/api/roleUsage.ts` reads.
#[test]
fn the_day_the_core_answers_is_the_day_the_window_reads() {
    let harness = Harness::new("usage-wire");
    let (core, _fake, _sink) = attach(&harness, answers(GATEWAY_DAY));

    let day = core.role_usage().expect("the route answers");
    let written = serde_json::to_value(&day).expect("the answer serializes");

    assert_eq!(written["requests"]["worker"], json!(1284));
    assert_eq!(written["requests_total"]["worker"], json!(5000));
    assert_eq!(written["switches"]["today"], json!(7));
    assert_eq!(written["switches"]["refused"], json!(2));
    assert_eq!(written["switches"]["last"]["role"], json!("orchestrator"));
    assert_eq!(
        written["switches"]["last"]["from_mode"],
        serde_json::Value::Null,
        "a launch that runs no mode of its own answers `null`, never a key that is missing"
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

/// The core's answer of one daemon's day is read again by the core's own type: the window's schema
/// and this type are one shape, and the round trip says so.
#[test]
fn the_day_reads_back_from_its_own_bytes() {
    let harness = Harness::new("usage-round-trip");
    let (core, _fake, _sink) = attach(&harness, answers(GATEWAY_DAY));

    let day = core.role_usage().expect("the route answers");
    let text = serde_json::to_string(&day).expect("the answer serializes");
    let read: RoleUsage = serde_json::from_str(&text).expect("the bytes read back");

    assert_eq!(read, day);
    core.quit(Duration::from_secs(5)).expect("quit");
}
