//! `ib doctor` says, for every catalog row, where its request telemetry comes from: the engine
//! (and which source) or only the gateway's own counts (and why, as the backend kind declares it).
use super::*;
use crate::backend_kind::BackendKind;

const CATALOG: &str = include_str!("../../tests/fixtures/polystrata-catalog.toml");

/// The fixture catalog with its one model and runtime of kind `kind`.
fn catalog(kind: BackendKind) -> Config {
    let mut config = crate::config::parse_config(CATALOG).unwrap();
    config.backends.get_mut("polystrata").unwrap().kind = kind;
    config.models[0].backend_kind = kind;
    config
}

fn inventory(config: &Config) -> String {
    let mut text = String::new();
    check(
        &ReportContext {
            config_path: Path::new("catalog.toml"),
            config,
            places: &DaemonPlaces::of_testkit(),
        },
        &["--inventory".to_owned()],
        &mut text,
        Findings {
            notes: &mut Vec::new(),
            machine: None,
            reads_files: false,
        },
    )
    .unwrap();
    text
}

/// The `request_telemetry` line of the only model of `config`.
fn telemetry_line(config: &Config) -> String {
    let key = &config.models[0].key;
    let prefix = format!("  model {key} request_telemetry=");
    inventory(config)
        .lines()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no request_telemetry line for {key}"))
        .to_owned()
}

#[test]
fn a_kind_with_an_engine_source_names_the_source() {
    for (kind, source) in [
        (BackendKind::LlamaCpp, "llama-cpp-metrics"),
        (BackendKind::NInfer, "ninfer-request-log"),
        (BackendKind::FreeToken, "freetoken-stats"),
        (BackendKind::Strata, "strata-metrics"),
        (BackendKind::PolyStrata, "strata-metrics"),
        (BackendKind::Basalt, "basalt-metrics"),
    ] {
        let line = telemetry_line(&catalog(kind));
        assert!(
            line.ends_with(&format!(
                "request_telemetry=engine request_telemetry_source={source}"
            )),
            "{kind:?}: {line}"
        );
    }
}

#[test]
fn a_kind_with_a_gap_says_the_engine_gives_none_and_why() {
    let config = catalog(BackendKind::Vllm);
    let line = telemetry_line(&config);
    let gap = BackendKind::Vllm
        .capabilities()
        .telemetry
        .gap()
        .expect("vLLM declares a gap");
    assert!(
        line.ends_with(&format!(
            "request_telemetry=gateway_only request_telemetry_reason={} request_telemetry_detail=\"{}\"",
            gap.code(),
            gap.sentence()
        )),
        "{line}"
    );
    assert!(!line.contains("request_telemetry_source"), "{line}");
}

#[test]
fn every_kind_gets_exactly_one_telemetry_line() {
    for kind in BackendKind::ALL {
        let config = catalog(kind);
        let key = &config.models[0].key;
        let lines = inventory(&config)
            .lines()
            .filter(|line| line.starts_with(&format!("  model {key} request_telemetry=")))
            .count();
        assert_eq!(lines, 1, "{kind:?}");
    }
}
