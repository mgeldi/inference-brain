//! `[settings].performance_hold`: a PC with no system bus or no power-profiles service still
//! loads models.
//!
//! The default, `best_effort`, starts the model without the hold, says so once in plain words (an
//! event with no D-Bus text in it; the cause is in the daemon log) and tries the hold again at
//! the next start. `required` is the old behaviour: the start is refused, in plain words too, and
//! the model that runs keeps running. The provider is a fake that fails the way a PC without the
//! service does.

use super::*;
use crate::config::HoldPolicy;
use crate::host_performance::{HostPerformance, ProfileProvider, ProviderError};
use serde_json::Value;

/// The system's own text for a bus that handshakes badly: what must stay out of the words.
const BUS_TEXT: &str = "D-Bus handshake failed: EXTERNAL rejected by the server";

/// A provider that cannot hold, or holds, as built.
#[derive(Debug)]
struct Profile {
    works: bool,
}

impl ProfileProvider for Profile {
    fn hold(&mut self) -> Result<u32, ProviderError> {
        if self.works {
            Ok(1)
        } else {
            Err(BUS_TEXT.into())
        }
    }
    fn release(&mut self, _cookie: u32) {}
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
        Ok(("performance".into(), vec![1]))
    }
}

fn supervisor_with(temp: &TempDir, policy: Option<HoldPolicy>, works: bool) -> Supervisor {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("fake.log")));
    if let Some(policy) = policy {
        config.settings.performance_hold = policy;
    }
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .performance
        .set_host_performance_for_test(HostPerformance::test_provider(Box::new(Profile { works })));
    supervisor
}

/// The events of the daemon of `kind`, oldest first, as `(severity, message)`.
fn events_of(supervisor: &Supervisor, kind: &str) -> Vec<(String, String)> {
    let events: Value = serde_json::from_str(&supervisor.events_json()).unwrap();
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .map(|event| {
            (
                event["severity"].as_str().unwrap_or_default().to_owned(),
                event["message"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_catalog_default_is_to_start_without_a_hold_the_pc_cannot_give() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with(&temp, None, false);

    supervisor.start_fallback().unwrap();

    assert!(
        supervisor.primary.child.is_some(),
        "the model runs although the hold failed"
    );
}

#[test]
fn a_start_without_the_hold_says_so_once_in_plain_words() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with(&temp, Some(HoldPolicy::BestEffort), false);

    supervisor.start_fallback().unwrap();
    supervisor.start_fallback().unwrap();

    let said = events_of(&supervisor, "host_performance_lost");
    assert_eq!(said.len(), 1, "once, however many starts: {said:?}");
    let (severity, message) = &said[0];
    assert_eq!(
        severity, "warn",
        "a degraded start is a warning, not an error"
    );
    assert!(message.contains("performance power profile"), "{message}");
    for raw in [
        "D-Bus",
        "EXTERNAL",
        "handshake",
        "HoldRequired",
        "required:",
    ] {
        assert!(!message.contains(raw), "`{raw}` in the words: {message}");
    }
}

#[test]
fn a_hold_that_works_says_nothing() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with(&temp, Some(HoldPolicy::BestEffort), true);

    supervisor.start_fallback().unwrap();

    assert!(events_of(&supervisor, "host_performance_lost").is_empty());
}

#[test]
fn a_required_hold_that_fails_refuses_the_start_in_plain_words_and_the_old_model_runs_on() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with(&temp, Some(HoldPolicy::Required), true);
    supervisor.start_fallback().unwrap();
    let old = supervisor.primary.child.as_ref().unwrap().id();
    // The PC stops giving the hold (the service went away): the next start is refused.
    supervisor
        .performance
        .set_host_performance_for_test(HostPerformance::test_provider(Box::new(Profile {
            works: false,
        })));

    let error = supervisor.start_fallback().unwrap_err();

    let words = error.to_string();
    assert!(words.contains("performance power profile"), "{words}");
    for raw in ["D-Bus", "EXTERNAL", "handshake", "HoldRequired"] {
        assert!(!words.contains(raw), "`{raw}` in the words: {words}");
    }
    assert_eq!(
        supervisor.primary.child.as_ref().unwrap().id(),
        old,
        "the model that runs keeps running"
    );
    assert!(
        events_of(&supervisor, "host_performance_lost").is_empty(),
        "a refusal is the reply's words, not a degraded start"
    );
}
