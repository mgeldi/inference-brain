//! `GET /stats`, the `history_persistence` of `GET /models` and the `performance_history` of its
//! rows have types: the text they serialize to equals, byte for byte, what the domain types and
//! the `json!` of the supervisor's views write today. The oracle below is that `json!`, kept as it
//! is (`build_stats`, `model_history_view`, `stats_value`), and the DTOs are built the way the
//! supervisor will build them once it switches.
use super::*;
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::protocol::history::{
    HistoryErrorDto, HistoryStatus, NoProfileHistoryDto, PerformanceHistoryDto, ProfileRefDto,
    ProfileSource, ProfiledHistoryDto,
};
use crate::protocol::stats::StatsDto;
use crate::protocol::to_json;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

fn ledger(energy_j: f64) -> EnergyLedger {
    EnergyLedger {
        energy_j,
        output_tokens: 120,
        requests: 3,
        approximate_requests: 1,
    }
}

fn electricity() -> ElectricityTotals {
    ElectricityTotals {
        gpu: ledger(3_000.5),
        system: ledger(3_600.25),
        reported_output_tokens: 130,
        observed_requests: 4,
    }
}

fn history(prompt_tps: Option<f64>) -> HistoryView {
    HistoryView {
        prompt_tps,
        decode_tps: Some(87.6),
        prompt_tokens: 12_000,
        decode_tokens: 800,
        prompt_seconds: 9.72,
        decode_seconds: 9.13,
        sessions: 4,
        last_used_ms: Some(1_750_000_000_000),
        electricity: electricity(),
    }
}

fn profile_history(model: &str, history: HistoryView, peak: Option<u64>) -> ModelProfileHistory {
    ModelProfileHistory {
        model: model.to_owned(),
        profile_id: "0123456789abcdef0123456789abcdef".to_owned(),
        label: format!("NVFP4 \"{model}\" + MTP"),
        history,
        peak_vram_mib: peak,
    }
}

fn persistence(status: PersistenceStatus, error: Option<HistoryError>) -> PersistenceView {
    PersistenceView {
        status,
        path: Some(PathBuf::from("/state/telemetry/model-speeds.json")),
        last_saved_ms: Some(1_750_000_000_123),
        dirty: true,
        error,
    }
}

fn errors() -> Vec<HistoryError> {
    vec![
        HistoryError::ReadOnly,
        HistoryError::FileTooLarge,
        HistoryError::InvalidText { field: "label" },
        HistoryError::UnsupportedVersion { version: 7 },
        HistoryError::NotRegularFile {
            path: PathBuf::from("/state/\"odd\"\n"),
        },
        HistoryError::Io {
            action: "write",
            path: PathBuf::from("/state/model-speeds.json"),
            source: Arc::new(std::io::Error::other("disk \"full\"")),
        },
    ]
}

#[test]
fn an_error_matches_the_old_text() {
    for error in errors() {
        let new = to_json(&HistoryErrorDto::from(&error));
        assert_eq!(new, serde_json::to_string(&error).unwrap(), "{error}");
    }
}

#[test]
fn every_persistence_state_matches_the_old_text() {
    let statuses = [
        PersistenceStatus::Writable,
        PersistenceStatus::ReadOnly,
        PersistenceStatus::MemoryOnly,
        PersistenceStatus::Error,
    ];
    for status in statuses {
        let view = persistence(status, None);
        assert_eq!(to_json(&PersistenceDto::from(&view)), to_json(&view));
    }
    for error in errors() {
        let view = persistence(PersistenceStatus::Error, Some(error));
        assert_eq!(to_json(&PersistenceDto::from(&view)), to_json(&view));
    }
    let bare = PersistenceView {
        status: PersistenceStatus::MemoryOnly,
        path: None,
        last_saved_ms: None,
        dirty: false,
        error: None,
    };
    assert_eq!(to_json(&PersistenceDto::from(&bare)), to_json(&bare));
    assert!(
        to_json(&PersistenceDto::from(&bare)).starts_with(r#"{"status":"memory-only","path":null"#)
    );
}

#[test]
fn a_history_and_a_profile_match_the_old_text() {
    let empty = HistoryView {
        prompt_tps: None,
        decode_tps: None,
        prompt_tokens: 0,
        decode_tokens: 0,
        prompt_seconds: 0.0,
        decode_seconds: 0.0,
        sessions: 0,
        last_used_ms: None,
        electricity: ElectricityTotals::default(),
    };
    for view in [history(Some(1234.5)), history(None), empty] {
        assert_eq!(to_json(&HistoryDto::from(&view)), to_json(&view));
        for peak in [None, Some(0), Some(27_372)] {
            let profile = profile_history("qwen", view.clone(), peak);
            assert_eq!(
                to_json(&ModelProfileHistoryDto::from(&profile)),
                to_json(&profile)
            );
        }
    }
}

/// What `model_history_view` knows when its profile could not be read.
fn old_no_profile(model: &str, message: &str) -> Value {
    json!({
        "model": model, "status": "unavailable", "profile": null,
        "history": null, "peak_vram_mib": null, "other_profiles": 0,
        "error": {"code": "history_profile_unavailable", "message": message},
    })
}

/// What `model_history_view` knows once it has the profile, before it writes the document.
struct Known<'a> {
    model: &'a str,
    status: &'static str,
    active: bool,
    history: Option<HistoryView>,
    peak_vram_mib: Option<u64>,
    electricity: Option<ElectricityTotals>,
    other_profiles: usize,
    error: Option<Value>,
}

/// The last `json!` of `model_history_view`.
fn old_profiled(known: &Known<'_>) -> Value {
    json!({
        "model": known.model, "status": known.status,
        "profile": {"id": "abc123", "label": "NVFP4 + MTP",
            "source": if known.active { "active" } else { "configured-default" }},
        "history": known.history, "peak_vram_mib": known.peak_vram_mib,
        "electricity": known.electricity,
        "other_profiles": known.other_profiles, "error": known.error,
    })
}

fn status_word(word: &str) -> HistoryStatus {
    match word {
        "measured" => HistoryStatus::Measured,
        "profile-changed" => HistoryStatus::ProfileChanged,
        "unmeasured" => HistoryStatus::Unmeasured,
        "unavailable" => HistoryStatus::Unavailable,
        other => panic!("not a status: {other}"),
    }
}

fn new_profiled(known: &Known<'_>) -> PerformanceHistoryDto {
    let error = known.error.as_ref().map(|error| HistoryErrorDto {
        code: error["code"].as_str().map(str::to_owned),
        message: error["message"].as_str().unwrap_or_default().to_owned(),
    });
    PerformanceHistoryDto::Profiled(Box::new(ProfiledHistoryDto {
        model: known.model.to_owned(),
        status: status_word(known.status),
        profile: ProfileRefDto {
            id: "abc123".to_owned(),
            label: "NVFP4 + MTP".to_owned(),
            source: if known.active {
                ProfileSource::Active
            } else {
                ProfileSource::ConfiguredDefault
            },
        },
        history: known.history.as_ref().map(HistoryDto::from),
        peak_vram_mib: known.peak_vram_mib,
        electricity: known.electricity.clone(),
        electricity_rate: None,
        other_profiles: u64::try_from(known.other_profiles).unwrap(),
        error,
    }))
}

fn unsupported() -> Value {
    json!({"code": "telemetry_unsupported_backend", "message": "This backend does not expose supported speed measurements."})
}

fn knowns() -> Vec<Known<'static>> {
    let measured = |active| Known {
        model: "qwen",
        status: "measured",
        active,
        history: Some(history(Some(1234.5))),
        peak_vram_mib: Some(27_372),
        electricity: Some(electricity()),
        other_profiles: 2,
        error: None,
    };
    let bare = Known {
        model: "bare \"model\"",
        status: "unmeasured",
        active: false,
        history: None,
        peak_vram_mib: None,
        electricity: None,
        other_profiles: 0,
        error: None,
    };
    vec![
        measured(true),
        measured(false),
        Known {
            status: "profile-changed",
            history: None,
            other_profiles: 1,
            ..measured(false)
        },
        bare,
        Known {
            status: "unavailable",
            history: None,
            error: Some(unsupported()),
            ..measured(true)
        },
        Known {
            status: "unavailable",
            history: None,
            electricity: None,
            error: Some(
                json!({"code": "history_unavailable", "message": "model speed history is unavailable"}),
            ),
            ..measured(true)
        },
        Known {
            status: "unavailable",
            history: None,
            error: Some(json!({"message": "history error did not serialize: x"})),
            ..measured(false)
        },
    ]
}

#[test]
fn a_model_row_history_matches_the_old_text_in_every_branch() {
    for known in knowns() {
        let new = to_json(&new_profiled(&known));
        assert_eq!(new, old_profiled(&known).to_string(), "{}", known.status);
    }
}

#[test]
fn a_model_whose_profile_cannot_be_read_matches_the_old_text() {
    for message in [
        "no default plan",
        "the model profile cannot be derived",
        "cr\u{e8}me \"x\"\n",
    ] {
        let new =
            PerformanceHistoryDto::NoProfile(Box::new(NoProfileHistoryDto::new("qwen", message)));
        assert_eq!(to_json(&new), old_no_profile("qwen", message).to_string());
    }
}

/// `build_stats` and the stamp `stats_value` adds on every read.
fn old_stats(
    persistence: &PersistenceView,
    models: &[Value],
    profiles: &[ModelProfileHistory],
    generated_at_ms: u64,
) -> String {
    let mut stats = json!({
        "schema_version": 1,
        "persistence": persistence,
        "models": models,
        "profiles": profiles,
    });
    stats["generated_at_ms"] = generated_at_ms.into();
    stats.to_string()
}

#[test]
fn the_stats_document_matches_the_old_text() {
    let persistence = persistence(PersistenceStatus::Writable, None);
    let profiles = vec![
        profile_history("qwen", history(Some(1234.5)), Some(27_372)),
        profile_history("small", history(None), None),
    ];
    let knowns = knowns();
    let mut old_models: Vec<Value> = knowns.iter().map(old_profiled).collect();
    old_models.push(old_no_profile("gone", "no plan"));
    let mut new_models: Vec<PerformanceHistoryDto> = knowns.iter().map(new_profiled).collect();
    new_models.push(PerformanceHistoryDto::NoProfile(Box::new(
        NoProfileHistoryDto::new("gone", "no plan"),
    )));
    for generated_at_ms in [0, 1_750_000_000_123, u64::MAX] {
        let new = StatsDto::new(
            PersistenceDto::from(&persistence),
            new_models.clone(),
            profiles.iter().map(ModelProfileHistoryDto::from).collect(),
            generated_at_ms,
        );
        assert_eq!(
            to_json(&new),
            old_stats(&persistence, &old_models, &profiles, generated_at_ms)
        );
    }
}

#[test]
fn an_empty_stats_document_matches_the_old_text() {
    let persistence = persistence(PersistenceStatus::MemoryOnly, None);
    let new = StatsDto::new(
        PersistenceDto::from(&persistence),
        Vec::new(),
        Vec::new(),
        5,
    );
    assert_eq!(to_json(&new), old_stats(&persistence, &[], &[], 5));
    assert!(to_json(&new).starts_with(r#"{"schema_version":1,"persistence":{"#));
}
