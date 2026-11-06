//! A history failure from the electricity checkpoint on its way to the clients: the model
//! history refuses the counters, the supervisor records the error once, and the served stats and
//! the event log carry it. The other tests set the recorded error by hand; this one lets the
//! history produce it. The last tests pin what the typed state in `supervisor/history.rs` must
//! keep: the JSON document each kind shows, the event text each kind announces, and the equality
//! that makes a failure one failure whoever reported it.

use super::*;
use crate::electricity::{CheckpointError, ElectricityTotals, EnergyLedger};
use crate::model_history::{Counter, HistoryError};
use crate::supervisor::history::HistoryErrorState;

const METRICS: &str = "llamacpp:prompt_tokens_total 1000\nllamacpp:prompt_seconds_total 2\n\
    llamacpp:tokens_predicted_total 240\nllamacpp:tokens_predicted_seconds_total 3\n";

/// The text of `ModelHistory`'s refusal of counters that are not finite.
const REFUSAL: &str = "history electricity must have finite non-negative joules and consistent request/token counters";

fn stats_row_of(supervisor: &Supervisor, key: &str) -> serde_json::Value {
    let stats: serde_json::Value = serde_json::from_str(&supervisor.stats_json()).unwrap();
    stats["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == key)
        .expect("the model has a stats row")
        .clone()
}

#[test]
fn a_refused_electricity_checkpoint_is_served_as_the_exact_error_document_and_logged_once() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let key = config
        .model(&config.settings.default_model)
        .unwrap()
        .key
        .clone();
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let PerformanceObservationStart::Observe(request) = supervisor.begin_performance_observation()
    else {
        panic!("running telemetry observation");
    };
    let snapshot = supervisor
        .complete_performance_observation(request.observe(|_, _| Ok(METRICS.to_string())));
    assert_ne!(
        stats_row_of(&supervisor, &key)["status"],
        "unavailable",
        "a clean history serves its rates"
    );

    // The same wiring as the control plane's checkpoint: the history's own refusal, converted
    // to the checkpoint error with `?`.
    let history = supervisor.performance.model_history();
    supervisor
        .performance
        .set_electricity_checkpoint(Arc::new(move |_, _, snapshot| {
            let generation = snapshot.lifecycle_generation.expect("a running launch");
            let not_finite = ElectricityTotals {
                gpu: EnergyLedger {
                    energy_j: f64::NAN,
                    ..EnergyLedger::default()
                },
                ..ElectricityTotals::default()
            };
            history.observe_electricity(generation, &not_finite, crate::clock::unix_ms())?;
            Ok(())
        }));
    supervisor.checkpoint_electricity_history(&snapshot);
    supervisor.checkpoint_electricity_history(&snapshot);

    let exact = format!(r#"{{"code":"invalid_history_value","message":"{REFUSAL}"}}"#);
    let row = stats_row_of(&supervisor, &key);
    assert_eq!(row["status"], "unavailable");
    assert_eq!(row["error"].to_string(), exact);
    assert!(
        row["history"].is_null(),
        "an unavailable row advertises no rates"
    );
    let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
    let logged: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "model_history_unavailable")
        .map(|event| event["message"].as_str().unwrap())
        .collect();
    assert_eq!(logged, [exact.as_str()], "one distinct failure, one event");
    supervisor.shutdown();
}

/// The document the served row shows for every kind of recorded history failure, written as the
/// bytes it has always had. The history error is kept as the typed failure it was recorded from,
/// so this is the test that the view of each kind is byte for byte the JSON document it was: the
/// code, then the message, in that order, with the message escaped the way it was.
#[test]
fn every_history_error_kind_shows_the_json_document_it_always_did() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let key = config
        .model(&config.settings.default_model)
        .unwrap()
        .key
        .clone();
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    for (error, document) in [
        (
            HistoryError::CounterOverflow(Counter::Sessions).into(),
            r#"{"code":"history_counter_overflow","message":"history session count overflow"}"#,
        ),
        (
            HistoryError::ReadOnly.into(),
            r#"{"code":"history_writer_locked","message":"model speed history is read-only because another daemon owns the writer lock"}"#,
        ),
        (
            HistoryError::Unavailable.into(),
            r#"{"code":"history_unavailable","message":"model speed history is unavailable"}"#,
        ),
        (
            HistoryError::ProfileLabelConflict {
                model: "m".to_string(),
                profile: "p1".to_string(),
                existing: "old".to_string(),
                requested: "new".to_string(),
            }
            .into(),
            r#"{"code":"profile_identity_conflict","message":"model m profile p1 has conflicting labels \"old\" and \"new\""}"#,
        ),
        (
            CheckpointError::from(HistoryError::ProfileLimit).into(),
            r#"{"code":"history_profile_limit","message":"model speed history profile limit reached"}"#,
        ),
        (
            CheckpointError::NotSaved {
                code: "invalid_history_value".to_string(),
                message: "history electricity must have finite non-negative joules and consistent request/token counters".to_string(),
            }
            .into(),
            r#"{"code":"invalid_history_value","message":"history electricity must have finite non-negative joules and consistent request/token counters"}"#,
        ),
    ] {
        supervisor.performance.set_history_error(error);
        let row = stats_row_of(&supervisor, &key);
        assert_eq!(row["status"], "unavailable", "{document}");
        assert_eq!(row["error"].to_string(), document);
    }
    supervisor.shutdown();
}

/// The messages of the history-failure events the log carries, in the order they came.
fn history_event_messages(supervisor: &Supervisor) -> Vec<String> {
    let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
    events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "model_history_unavailable")
        .map(|event| event["message"].as_str().unwrap().to_string())
        .collect()
}

/// Each kind announces the document the rows show, in the event text as in the row: the `History`
/// kind is the history's own failure, the `Checkpoint` kind the checkpoint's copy of a history
/// failure. A derived equality of the two kinds would make each of these an event of its own.
#[test]
fn each_recorded_kind_announces_the_document_the_rows_show() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let kinds: [(HistoryErrorState, &str); 2] = [
        (
            HistoryError::ReadOnly.into(),
            r#"{"code":"history_writer_locked","message":"model speed history is read-only because another daemon owns the writer lock"}"#,
        ),
        (
            CheckpointError::NotSaved {
                code: "invalid_history_value".to_string(),
                message: REFUSAL.to_string(),
            }
            .into(),
            r#"{"code":"invalid_history_value","message":"history electricity must have finite non-negative joules and consistent request/token counters"}"#,
        ),
    ];
    for (index, (error, document)) in kinds.iter().enumerate() {
        supervisor.record_history_error(error.clone());
        let messages = history_event_messages(&supervisor);
        assert_eq!(messages.len(), index + 1, "one event per distinct failure");
        assert_eq!(messages[index], *document, "the event text is the document");
    }
    supervisor.shutdown();
}

/// The equality the clients are served by: a `History` failure and a `Checkpoint` failure that
/// serialize to the same `{"code","message"}` document are the same failure, because the
/// checkpoint carries the history's own code and text. The stop path compares the old and the new
/// error with it, and `ListingKey` keys the model list and the statistics on it, so a failure that
/// reaches the clients through one source and then the other is one event and no rebuild.
#[test]
fn a_history_failure_and_a_checkpoint_of_the_same_document_are_one_failure() {
    let history: HistoryErrorState = HistoryError::Unavailable.into();
    let checkpoint = HistoryErrorState::from(CheckpointError::NotSaved {
        code: "history_unavailable".to_string(),
        message: "model speed history is unavailable".to_string(),
    });
    assert_eq!(history, checkpoint, "one document, one failure");
    assert_eq!(checkpoint, history, "and the same the other way round");

    let other_code = HistoryErrorState::from(CheckpointError::NotSaved {
        code: "history_writer_locked".to_string(),
        message: "model speed history is unavailable".to_string(),
    });
    assert_ne!(history, other_code, "another code is another failure");
    assert_ne!(other_code, history, "and the same the other way round");

    let other_message = HistoryErrorState::from(CheckpointError::NotSaved {
        code: "history_unavailable".to_string(),
        message: "the archive refused the write".to_string(),
    });
    assert_ne!(history, other_message, "another text is another failure");
}
