//! A started backend in a systemd scope of its own: what the supervisor asks of its host, and
//! the one event that says how it went. The host is the fake one, which answers for a systemd
//! user manager (`fake_host`); no real unit is ever created.

use super::preflight::{SERVING, start_serving, supervisor, unload};
use super::*;
use crate::platform::scope::{ScopeError, ScopeRole, Unavailable};
use crate::sync::LockExt;
use crate::units::Mib;
use serde_json::Value;
use std::sync::Mutex;

const MIB: u64 = 1_048_576;

/// The recorded events of `kind`, oldest first, as `(severity, model, message)`.
fn events_of(supervisor: &Mutex<Supervisor>, kind: &str) -> Vec<(String, String, String)> {
    let events: Value = serde_json::from_str(&supervisor.lock_recover().events_json()).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or("-").to_owned();
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .map(|event| {
            (
                text(&event["severity"]),
                text(&event["model"]),
                text(&event["message"]),
            )
        })
        .collect()
}

fn scope_events(supervisor: &Mutex<Supervisor>) -> usize {
    ["backend_scoped", "backend_scope_unavailable"]
        .iter()
        .map(|kind| events_of(supervisor, kind).len())
        .sum()
}

#[test]
fn a_started_backend_is_placed_in_its_own_scope_and_the_event_names_the_unit() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);

    let pid = start_serving(&supervisor, &log);

    assert!(supervisor.lock_recover().fake().calls().contains(
        &fake_host::HostCall::PlaceInScope {
            pid,
            role: ScopeRole::Backend,
            memory_high: None,
        }
    ));
    let events = events_of(&supervisor, "backend_scoped");
    assert_eq!(events.len(), 1, "{events:?}");
    let (severity, model, message) = &events[0];
    assert_eq!((severity.as_str(), model.as_str()), ("info", SERVING));
    assert!(
        message.contains(&format!("inference-brain-backend-{SERVING}-{pid}.scope")),
        "{message}"
    );
    assert_eq!(scope_events(&supervisor), 1, "one event for the placement");
    unload(&supervisor);
}

#[test]
fn the_memory_level_of_the_overlay_goes_to_the_host_with_the_request() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    supervisor
        .lock_recover()
        .config
        .host
        .backend_memory_high_mib = Some(1536);

    let pid = start_serving(&supervisor, &log);

    assert!(supervisor.lock_recover().fake().calls().contains(
        &fake_host::HostCall::PlaceInScope {
            pid,
            role: ScopeRole::Backend,
            memory_high: Some(Mib::from(1536)),
        }
    ));
    unload(&supervisor);
}

#[test]
fn a_host_without_a_user_manager_keeps_the_backend_where_it_is_and_says_so_once() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    supervisor
        .lock_recover()
        .fake()
        .on_place_in_scope(|_| Err(Unavailable::Disabled.into()));

    let pid = start_serving(&supervisor, &log);

    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(SERVING),
        "the start went on"
    );
    assert!(crate::platform::process::group_alive(pid));
    assert!(events_of(&supervisor, "backend_scoped").is_empty());
    let events = events_of(&supervisor, "backend_scope_unavailable");
    assert_eq!(events.len(), 1, "{events:?}");
    let (severity, model, message) = &events[0];
    assert_eq!((severity.as_str(), model.as_str()), ("info", SERVING));
    assert!(
        message.contains("stays in the daemon's control group")
            && message.contains(&pid.to_string()),
        "{message}"
    );
    assert_eq!(scope_events(&supervisor), 1);
    unload(&supervisor);
}

#[test]
fn a_user_manager_that_refuses_is_a_warning_and_not_a_failed_start() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    supervisor
        .lock_recover()
        .fake()
        .on_place_in_scope(|request| {
            Err(ScopeError::NotMoved {
                unit: "inference-brain-backend-x-1.scope".into(),
                pid: request.pid,
                found: "session-2.scope".into(),
            })
        });

    let pid = start_serving(&supervisor, &log);

    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(SERVING)
    );
    assert!(crate::platform::process::group_alive(pid));
    let events = events_of(&supervisor, "backend_scope_unavailable");
    assert_eq!(events.len(), 1, "{events:?}");
    let (severity, _, message) = &events[0];
    assert_eq!(severity, "warn");
    assert!(message.contains("session-2.scope"), "{message}");
    unload(&supervisor);
}

#[test]
fn a_manager_that_left_out_a_property_is_named_in_the_one_event() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = supervisor(&temp, &log, 0, 64 * MIB);
    supervisor
        .lock_recover()
        .fake()
        .on_place_in_scope(|request| {
            Ok(crate::platform::scope::Placement {
                unit: crate::platform::scope::TransientScope::of(request).unit,
                dropped: vec!["OOMPolicy"],
            })
        });

    start_serving(&supervisor, &log);

    let events = events_of(&supervisor, "backend_scoped");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "info");
    assert!(
        events[0].2.contains("does not know OOMPolicy"),
        "{}",
        events[0].2
    );
    assert_eq!(
        scope_events(&supervisor),
        1,
        "still one event for the placement"
    );
    unload(&supervisor);
}
