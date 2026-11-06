//! The two tolerant readers of `history`: the view of one model (`performance_history` of a
//! `/models` row, `models` of `/stats`) and the health of the history file (`history_persistence`
//! of `/models`). What this build's own types write is the typed form, in the key order of the
//! types; everything else — a key the type does not know, a key the type writes that the document
//! leaves out, a word it does not know, a value of the wrong type, `null` — reads as `Other`, and
//! an `Other` is written back byte for byte, the way a proxy hands a document on. Neither reader
//! ever fails, so a document of a newer daemon never makes a reply unreadable.
use super::{to_json, to_value};
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::protocol::history::{
    HistoryDto, HistoryErrorDto, HistoryPersistenceDto, HistoryStatus, NoProfileHistoryDto,
    PerformanceHistoryDto, PersistenceDto, PersistenceState, ProfileRefDto, ProfileSource,
    ProfiledHistoryDto,
};
use crate::protocol::models::{ModelRowDto, ModelsDto};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Reads `document` as `T`: these readers answer every document, so a failure is the bug.
fn read<T: DeserializeOwned>(document: &Value) -> T {
    serde_json::from_value(document.clone()).expect("a tolerant reader accepts every document")
}

/// The view of a measured model, with its profile, its figures, its electricity and two other
/// profiles of the model.
fn measured() -> PerformanceHistoryDto {
    PerformanceHistoryDto::Profiled(Box::new(ProfiledHistoryDto {
        model: "dense-test".into(),
        status: HistoryStatus::Measured,
        profile: profile(),
        history: Some(history(320.0)),
        peak_vram_mib: Some(20_000),
        electricity: Some(electricity(1_250.5)),
        electricity_rate: None,
        other_profiles: 2,
        error: None,
    }))
}

/// The view whose profile could not be derived, which the daemon writes with an `error`.
fn without_profile() -> PerformanceHistoryDto {
    PerformanceHistoryDto::NoProfile(Box::new(NoProfileHistoryDto::new(
        "dense-test",
        "the launch names no preset the profile can be read from",
    )))
}

/// The views of one model that this build writes: one per shape, and one per status word.
fn views_a_daemon_writes() -> Vec<PerformanceHistoryDto> {
    let failure = || {
        Some(HistoryErrorDto {
            code: Some("history_io".into()),
            message: "cannot write \"history.json\": read-only".into(),
        })
    };
    let profiled = |status, history, electricity, other_profiles, error| {
        PerformanceHistoryDto::Profiled(Box::new(ProfiledHistoryDto {
            model: "dense-test".into(),
            status,
            profile: profile(),
            history,
            peak_vram_mib: Some(20_000),
            electricity,
            electricity_rate: None,
            other_profiles,
            error,
        }))
    };
    vec![
        measured(),
        without_profile(),
        profiled(HistoryStatus::ProfileChanged, None, None, 1, None),
        profiled(HistoryStatus::Unmeasured, None, None, 0, failure()),
        profiled(HistoryStatus::Unavailable, None, None, 0, failure()),
    ]
}

/// A view as an older daemon, a newer daemon or a damaged reply could write it.
fn odd_views() -> Vec<(&'static str, Value)> {
    let written = || to_value(&measured());
    let mut no_electricity = written();
    no_electricity
        .as_object_mut()
        .expect("a view is an object")
        .remove("electricity");
    let mut unknown_key = written();
    unknown_key["carried_over"] = json!(true);
    let mut unknown_word = written();
    unknown_word["status"] = json!("rehearsed");
    let mut null_number = written();
    null_number["other_profiles"] = Value::Null;
    let mut string_number = written();
    string_number["other_profiles"] = json!("three");
    vec![
        (
            "an older daemon's view, without the electricity key",
            no_electricity,
        ),
        ("a newer daemon's key the type does not know", unknown_key),
        ("a status word the type does not know", unknown_word),
        ("a null where a number is", null_number),
        ("a string where a number is", string_number),
        ("the null a model row with no history carries", Value::Null),
        ("an empty object", json!({})),
        ("an array", json!([])),
        ("a number", json!(7)),
        ("a string", json!("no history")),
        (
            "a view with only its model and its status",
            json!({"model": "dense-test", "status": "measured"}),
        ),
    ]
}

/// The health of the history file that this build writes: every state, with and without its path,
/// its last save, its dirty word and its error.
fn persistences_a_daemon_writes() -> Vec<PersistenceDto> {
    let file = || Some("/var/lib/inference-brain/history.json".into());
    let failure = || {
        Some(HistoryErrorDto {
            code: Some("history_lock".into()),
            message: "another daemon holds the writer lock".into(),
        })
    };
    vec![
        PersistenceDto {
            status: PersistenceState::Writable,
            path: file(),
            last_saved_ms: Some(5),
            dirty: true,
            error: None,
        },
        PersistenceDto {
            status: PersistenceState::Writable,
            path: None,
            last_saved_ms: None,
            dirty: false,
            error: None,
        },
        PersistenceDto {
            status: PersistenceState::ReadOnly,
            path: file(),
            last_saved_ms: None,
            dirty: false,
            error: failure(),
        },
        PersistenceDto {
            status: PersistenceState::MemoryOnly,
            path: None,
            last_saved_ms: None,
            dirty: false,
            error: None,
        },
        PersistenceDto {
            status: PersistenceState::Error,
            path: file(),
            last_saved_ms: Some(9),
            dirty: true,
            error: failure(),
        },
    ]
}

/// A health as an older daemon, a newer daemon or a damaged reply could write it.
fn odd_persistences() -> Vec<(&'static str, Value)> {
    let written = || to_value(&persistences_a_daemon_writes()[0]);
    let mut no_dirty = written();
    no_dirty
        .as_object_mut()
        .expect("a health is an object")
        .remove("dirty");
    let mut unknown_key = written();
    unknown_key["writer"] = json!("daemon-2");
    let mut null_status = written();
    null_status["status"] = Value::Null;
    let mut unknown_word = written();
    unknown_word["status"] = json!("queued");
    let mut error_without_message = written();
    error_without_message["error"] = json!({"code": "history_lock"});
    vec![
        ("an older daemon's health without the dirty key", no_dirty),
        ("a newer daemon's key the type does not know", unknown_key),
        ("a null status", null_status),
        ("a status word the type does not know", unknown_word),
        ("an error without its message", error_without_message),
        ("the null a list with no history carries", Value::Null),
        ("an empty object", json!({})),
        ("an array", json!([])),
        ("a number", json!(7)),
        ("a string", json!("writable")),
        (
            "a health with only its status",
            json!({"status": "writable"}),
        ),
    ]
}

fn ledger(energy_j: f64) -> EnergyLedger {
    EnergyLedger {
        energy_j,
        output_tokens: 40,
        requests: 1,
        approximate_requests: 0,
    }
}

fn electricity(energy_j: f64) -> ElectricityTotals {
    ElectricityTotals {
        gpu: ledger(energy_j),
        system: ledger(energy_j / 2.0),
        reported_output_tokens: 40,
        observed_requests: 1,
    }
}

fn history(prompt_tps: f64) -> HistoryDto {
    HistoryDto {
        prompt_tps: Some(prompt_tps),
        decode_tps: Some(60.0),
        prompt_tokens: 800,
        decode_tokens: 200,
        prompt_seconds: 2.5,
        decode_seconds: 3.3,
        sessions: 2,
        last_used_ms: Some(1_700_000_000_000),
        electricity: electricity(1_250.5),
    }
}

fn profile() -> ProfileRefDto {
    ProfileRefDto {
        id: "a".repeat(40),
        label: "balanced / qwen".into(),
        source: ProfileSource::Active,
    }
}

#[test]
fn every_view_the_daemon_writes_is_known_and_written_back_exactly() {
    for view in views_a_daemon_writes() {
        let document = to_value(&view);
        let shape = match &view {
            PerformanceHistoryDto::Profiled(_) => "profiled",
            PerformanceHistoryDto::NoProfile(_) => "no profile",
            PerformanceHistoryDto::Other(_) => "not the daemon's own",
        };
        let read: PerformanceHistoryDto = read(&document);
        assert!(
            !matches!(read, PerformanceHistoryDto::Other(_)),
            "a {shape} document the daemon writes must not fall to the document: {document}"
        );
        assert_eq!(read, view, "the {shape} view reads as the typed form");
        assert_eq!(
            to_json(&read),
            document.to_string(),
            "the {shape} view writes back byte for byte"
        );
    }
}

#[test]
fn every_health_the_daemon_writes_is_known_and_written_back_exactly() {
    for health in persistences_a_daemon_writes() {
        let document = to_value(&health);
        let read: HistoryPersistenceDto = read(&document);
        assert_eq!(
            read,
            HistoryPersistenceDto::Known(health),
            "the health a daemon writes is the typed form"
        );
        assert_eq!(
            to_json(&read),
            document.to_string(),
            "it writes back byte for byte"
        );
    }
}

#[test]
fn a_view_this_build_cannot_write_back_stays_the_document_exactly() {
    for (what, document) in odd_views() {
        let read: PerformanceHistoryDto = read(&document);
        assert_eq!(
            read,
            PerformanceHistoryDto::Other(document.clone()),
            "{what} reads as the document"
        );
        assert_eq!(
            to_json(&read),
            document.to_string(),
            "{what} is written as it came"
        );
    }
}

#[test]
fn a_health_this_build_cannot_write_back_stays_the_document_exactly() {
    for (what, document) in odd_persistences() {
        let read: HistoryPersistenceDto = read(&document);
        assert_eq!(
            read,
            HistoryPersistenceDto::Other(document.clone()),
            "{what} reads as the document"
        );
        assert_eq!(
            to_json(&read),
            document.to_string(),
            "{what} is written as it came"
        );
    }
}

#[test]
fn neither_reader_fails_on_any_document() {
    let documents = odd_views()
        .into_iter()
        .map(|(_, document)| document)
        .chain(odd_persistences().into_iter().map(|(_, document)| document))
        .chain(views_a_daemon_writes().iter().map(to_value))
        .chain(persistences_a_daemon_writes().iter().map(to_value))
        .chain([Value::Null, json!({}), json!([]), json!(1.5), json!("x")])
        .collect::<Vec<_>>();
    for document in documents {
        assert!(
            serde_json::from_value::<PerformanceHistoryDto>(document.clone()).is_ok(),
            "the view reader refuses {document}"
        );
        assert!(
            serde_json::from_value::<HistoryPersistenceDto>(document.clone()).is_ok(),
            "the health reader refuses {document}"
        );
    }
}

/// What a client does with a `/models` reply: read the whole document with its own type and write
/// it back. A row whose history is the document, and a health that is the document, come back
/// exactly as they stood, keys in the order they came in.
#[test]
fn a_client_that_read_the_document_before_still_reads_it_and_hands_it_on() {
    let odd = json!({"model": "sparse-test", "status": "rehearsed", "new_key": 1});
    let list = ModelsDto {
        default_model: "dense-test".into(),
        history_persistence: HistoryPersistenceDto::Known(
            persistences_a_daemon_writes()[4].clone(),
        ),
        models: vec![
            ModelRowDto {
                key: "dense-test".into(),
                performance_history: measured(),
                ..ModelRowDto::default()
            },
            ModelRowDto {
                key: "sparse-test".into(),
                performance_history: PerformanceHistoryDto::Other(odd.clone()),
                ..ModelRowDto::default()
            },
            ModelRowDto {
                key: "quiet-test".into(),
                performance_history: without_profile(),
                ..ModelRowDto::default()
            },
        ],
        // The roles table this build writes beside the rows (BC-09): empty here, and the
        // round-trip below is the proof that the added key is written and read as it stands.
        roles: std::collections::BTreeMap::new(),
        fit_machine: None,
    };
    let document = to_value(&list);
    let served: ModelsDto = read(&document);
    assert_eq!(served, list, "the list reads as it was built");
    assert_eq!(
        to_json(&served),
        document.to_string(),
        "a proxy writes every row's history and the health as they came"
    );
    assert_eq!(
        to_value(&served.models[1].performance_history),
        odd,
        "the row that is the document keeps its own key order"
    );

    // A client that reads one row's history on its own reads the same text.
    let row = document["models"][0]["performance_history"].clone();
    assert_eq!(
        to_json(&read::<PerformanceHistoryDto>(&row)),
        row.to_string(),
        "a row a client read is handed on byte for byte"
    );
}
