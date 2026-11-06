//! The request telemetry of the front end's fixture scenarios is what the daemon would publish:
//! the declaration of a model's backend kind in its `request_telemetry`, the declaration of every
//! kind in the product snapshot, and the `notel` scenario's status the shape of the daemon's own
//! golden for an engine that reports no figures (`tests/fixtures/protocol/status-vllm-gap.json`).
//!
//! The scenarios are written by `scripts/generate-desktop-scenarios.py` from invented data. The
//! library cannot be asked what it would say of an invented model, so these tests ask it what each
//! backend kind declares and compare, which is what keeps a scenario from showing a reason or a
//! source no daemon states.
use crate::backend_kind::BackendKind;
use crate::product::RequestTelemetrySupport;
use serde_json::Value;
use std::path::Path;

const SCENARIOS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/desktop/ui/src/api/scenarios");
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/protocol/status-vllm-gap.json"
);

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

/// Every scenario file with its name.
fn scenarios() -> Vec<(String, Value)> {
    let mut found: Vec<(String, Value)> = std::fs::read_dir(SCENARIOS)
        .expect("the scenario directory")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            let name = path
                .file_stem()
                .expect("a file name")
                .to_string_lossy()
                .into_owned();
            (name, read(&path))
        })
        .collect();
    found.sort_by(|left, right| left.0.cmp(&right.0));
    found
}

/// The declaration of the backend kind written as `word`.
fn declared(word: &str) -> RequestTelemetrySupport {
    let kind: BackendKind = word
        .parse()
        .unwrap_or_else(|error| panic!("a backend kind: {word}: {error}"));
    kind.capabilities().telemetry.into()
}

#[test]
fn the_snapshot_of_every_scenario_states_the_declaration_of_every_kind() {
    for (name, scenario) in scenarios() {
        let support = scenario["product"]["support"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: no support list"));
        assert_eq!(support.len(), BackendKind::ALL.len(), "{name}");
        for entry in support {
            let backend = entry["backend"].as_str().expect("a backend");
            let stated: RequestTelemetrySupport =
                serde_json::from_value(entry["request_telemetry"].clone())
                    .unwrap_or_else(|error| panic!("{name}: {backend}: {error}"));
            assert_eq!(stated, declared(backend), "{name}: {backend}");
        }
    }
}

#[test]
fn the_status_of_every_scenario_states_the_declaration_of_the_model_that_runs() {
    let mut loaded = 0;
    for (name, scenario) in scenarios() {
        let Some(dashboard) = scenario["dashboard"].as_object() else {
            continue;
        };
        let telemetry = &dashboard["status"]["request_telemetry"];
        let Some(model) = telemetry["model"].as_str() else {
            assert!(
                telemetry["source"].is_null() && telemetry["gap"].is_null(),
                "{name}: no model, no declaration"
            );
            continue;
        };
        let row = dashboard["models"]["models"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["key"] == model))
            .unwrap_or_else(|| panic!("{name}: no row for {model}"));
        let stated: RequestTelemetrySupport = serde_json::from_value(serde_json::json!({
            "source": telemetry["source"],
            "gap": telemetry["gap"],
        }))
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            stated,
            declared(row["backend_kind"].as_str().expect("a kind")),
            "{name}: {model}"
        );
        loaded += 1;
    }
    assert!(loaded >= 4, "scenarios with a model loaded: {loaded}");
}

#[test]
fn the_notel_scenario_says_what_the_daemon_golden_of_a_silent_engine_says() {
    let golden = read(Path::new(GOLDEN));
    let notel = read(&Path::new(SCENARIOS).join("notel.json"));
    let status = &notel["dashboard"]["status"]["request_telemetry"];
    assert_eq!(status["source"], golden["request_telemetry"]["source"]);
    assert_eq!(status["gap"], golden["request_telemetry"]["gap"]);
    let keys = |value: &Value| -> Vec<String> {
        value["gateway"]
            .as_object()
            .expect("the gateway counts")
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(keys(status), keys(&golden["request_telemetry"]));
    // The invented counts are a busy port: the card shows what the gateway counted, not zeros.
    assert!(status["gateway"]["started"].as_u64().unwrap_or(0) > 0);
}
