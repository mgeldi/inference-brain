//! The `preflight_warning` event carries the figures of the check, not only its sentence: the
//! events document writes them under `preflight_facts`, the same object the switch reply carries
//! (`protocol::preflight`), so that a window that draws the situation reads numbers and words the
//! sentence in its own language. Only that kind has the key: every other event of the log stays
//! byte for byte what it was.
//!
//! The switch runs as the route runs it (`ask_for_switch`, then the checked switch), against the
//! fake host of the preflight tests: a 32000 MiB card with 100 MiB free, the running model holding
//! 50 of them, and a 64 MiB-weights model whose estimate exceeds what the launch would get.

use super::preflight::{TARGET, host_says, start_serving, supervisor, unload};
use super::*;
use crate::platform::host::CardMemory;
use crate::protocol::preflight::PreflightFacts;
use crate::supervisor::ask_for_switch;
use crate::units::Mib;
use serde_json::Value;
use std::sync::Mutex;

const MIB: u64 = 1_048_576;

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

/// A card with 32000 MiB and 100 MiB free: the launch's estimate exceeds the 150 MiB it would get.
fn tight() -> Result<CardMemory, GpuError> {
    Ok(CardMemory {
        total: Mib::from(32_000),
        free: Mib::from(100),
    })
}

/// The switch of the route: it asks the preflight first, then switches.
fn switch_to(supervisor: &Mutex<Supervisor>, model: &str) -> SwitchOutcome {
    let ask = ask_for_switch(supervisor, &request(model), false);
    supervisor
        .lock_recover()
        .switch_selected_model_outcome_checked(
            request(model),
            Credentials::BeforeStop,
            ask,
            EventKind::Switched,
        )
        .expect("the switch goes ahead with a warning")
}

/// The daemon's events document, as `/events` answers it.
fn document(supervisor: &Mutex<Supervisor>) -> Value {
    serde_json::from_str(&supervisor.lock_recover().events_json()).unwrap()
}

/// The newest event of `kind`, and the key the check is about.
fn event_of(document: &Value, kind: &str) -> Value {
    let events = document["events"]
        .as_array()
        .expect("the document lists events");
    events
        .iter()
        .rfind(|event| event["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} event in {document}"))
        .clone()
}

#[test]
fn the_preflight_warning_event_carries_the_facts_of_the_check() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tight, |_| Some((Mib::from(0), Mib::from(50))));

    let outcome = switch_to(&supervisor, TARGET);
    let facts = outcome
        .preflight_facts
        .clone()
        .expect("the finding rides the reply with its figures");
    let line = outcome.preflight.expect("the warning rides the reply");

    let event = event_of(&document(&supervisor), "preflight_warning");
    assert_eq!(
        event["message"], line,
        "the sentence is the one the reply carries"
    );
    assert_eq!(
        event["preflight_facts"],
        serde_json::to_value(&facts).expect("the facts serialise"),
        "the event carries the same figures as the reply"
    );
    assert_eq!(
        PreflightFacts::from_object(&event["preflight_facts"]).as_ref(),
        Some(&facts),
        "the event's object reads back as the finding's facts"
    );
    unload(&supervisor);
}

#[test]
fn no_other_event_of_the_log_gains_the_key() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    start_serving(&supervisor, &log);
    host_says(&supervisor, tight, |_| Some((Mib::from(0), Mib::from(50))));
    switch_to(&supervisor, TARGET);

    let events = document(&supervisor);
    let events = events["events"].as_array().expect("the list");
    let ordinary = events
        .iter()
        .filter(|event| event["kind"] != "preflight_warning")
        .collect::<Vec<_>>();
    assert!(
        ordinary
            .iter()
            .any(|event| event["kind"] == "model_started"),
        "the log of a start and a switch has ordinary events: {ordinary:?}"
    );
    for event in &ordinary {
        assert!(
            event.get("preflight_facts").is_none(),
            "an event that is not a preflight warning has no such key: {event}"
        );
    }
    assert!(
        event_of(&document(&supervisor), "preflight_warning")
            .get("preflight_facts")
            .is_some(),
        "the warning does have it, so the rule above is not vacuous"
    );
    unload(&supervisor);
}
