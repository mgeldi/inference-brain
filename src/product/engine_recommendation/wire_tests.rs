//! What the recommendation puts on the wire, written once by the Rust types and read by the
//! window's own schema (R2-1).
//!
//! The window reads `engine_ranking` of the product snapshot with a tolerant schema
//! (`api/schemas.ts`), and a tolerant reader would hide a key the Rust side renamed. So the
//! document is written here from the real types, for the machines the window is shown on (the
//! fixture's NVIDIA card on Linux and on Windows, an AMD card, no card, a Mac) and for the cases
//! the measurements change, into `desktop/ui/src/api/wire/ranking.json`, compared with that file,
//! and parsed by `rankingWire.test.ts`. A Rust type that changes fails here until the file is
//! regenerated (`cargo test --locked regenerate_ranking_wire -- --ignored`), and the file then
//! fails the schema until they agree.
//!
//! The fixture's scenarios carry the ranking of the Linux machine, written by
//! `scripts/generate-desktop-scenarios.py`; `the_scenarios_state_the_ranking_the_library_computes`
//! is what keeps that table from drifting from the library, and `fixtureEngines.ts` reads the
//! Windows case of this file for its Windows system.

use super::evidence::Evidence;
use super::machine::{Card, Machine};
use super::rank::recommend;
use super::synthetic::{figure, machine};
use super::types::{EngineRanking, RankingBasis};
use crate::backend_kind::{BackendKind, GpuVendor};
use crate::product::recipes::{support_matrix_for, tested_version};
use crate::product::{ProductPlatform, ProductSnapshot};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const SCENARIOS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/desktop/ui/src/api/scenarios");

/// The llama.cpp build the person gets: the pin of its recipe, read from the recipe. The figures of
/// that build are the ones that speak for the engine, so the pin is never written here.
fn installed() -> &'static str {
    tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux).expect("llama.cpp has a pin")
}

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/ranking.json")
}

/// The machine of the front end's fixture: one NVIDIA card with 32 GiB and 92 GiB of system memory,
/// named `Example Card` (a name no bandwidth table carries).
fn fixture_machine() -> Machine {
    Machine {
        cards: vec![Card {
            vendor: GpuVendor::Nvidia,
            name: "Example Card".to_owned(),
            memory_mib: Some(32_768),
        }],
        ram_mib: Some(92 * 1024),
        processor_graphics: false,
    }
}

/// A measured figure on a rig of the fixture's size.
fn measured(backend: BackendKind, build: &str, tokens_per_second: f64) -> Evidence {
    Evidence {
        card_mib: Some(32_768),
        ram_mib: Some(92 * 1024),
        ..figure(backend, build, tokens_per_second)
    }
}

fn ranking(machine: &Machine, platform: &ProductPlatform, evidence: &[Evidence]) -> Value {
    as_json(&recommend(
        machine,
        &support_matrix_for(platform),
        &[],
        evidence,
    ))
}

fn as_json(ranking: &EngineRanking) -> Value {
    serde_json::to_value(ranking).expect("the ranking serialises")
}

fn wire() -> Value {
    let linux = ProductPlatform::Linux;
    let before = [
        measured(BackendKind::Strata, "0.1.57", 100.0),
        measured(BackendKind::LlamaCpp, installed(), 60.0),
    ];
    let mut after = before.to_vec();
    after.push(measured(BackendKind::LlamaCpp, "b12000", 130.0));
    // Only a newer build of llama.cpp than the one the product installs was measured.
    let unmatched = [
        measured(BackendKind::Strata, "0.1.57", 100.0),
        measured(BackendKind::LlamaCpp, "b12000", 130.0),
    ];
    let declared = recommend(&fixture_machine(), &support_matrix_for(&linux), &[], &[]);
    let unreadable = EngineRanking {
        basis: RankingBasis::Unreadable,
        ..declared.clone()
    };
    let skipped = EngineRanking {
        skipped: vec!["broken.toml".to_owned()],
        ..declared
    };
    let mut windows = fixture_machine();
    windows.cards[0].name = "NVIDIA GeForce RTX 5090".into();
    json!({
        "nvidia_linux": ranking(&fixture_machine(), &linux, &[]),
        "nvidia_linux_strata_measured_faster": ranking(&fixture_machine(), &linux, &before),
        "nvidia_linux_llama_newer_build_faster": ranking(&fixture_machine(), &linux, &unmatched),
        "nvidia_linux_llama_pinned_build_slower": ranking(&fixture_machine(), &linux, &after),
        "nvidia_linux_measurements_unreadable": as_json(&unreadable),
        "nvidia_linux_one_file_skipped": as_json(&skipped),
        "nvidia_windows": ranking(&windows, &ProductPlatform::Windows, &[]),
        "amd_linux": ranking(&machine(Some(GpuVendor::Amd), 24_576, 64), &linux, &[]),
        "cpu_only_linux": ranking(&machine(None, 0, 16), &linux, &[]),
        "mac": ranking(&machine(Some(GpuVendor::Apple), 16_384, 32), &ProductPlatform::Other, &[]),
    })
}

#[test]
fn the_ranking_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the ranking wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the ranking wire file is JSON");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/ranking.json is not what the Rust types write: run \
         `cargo test --locked regenerate_ranking_wire -- --ignored`, read the diff, and make the \
         front end's schema agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/ranking.json from the Rust types"]
fn regenerate_ranking_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_document_covers_what_the_window_must_read() {
    let wire = wire();
    let first = |key: &str| wire[key]["engines"][0].clone();
    assert_eq!(first("nvidia_linux")["backend"], "strata");
    assert_eq!(
        first("nvidia_linux")["route"],
        json!({ "kind": "automatic" })
    );
    assert_eq!(first("nvidia_linux")["recommended"], true);
    assert_eq!(wire["nvidia_linux"]["basis"], "declared");
    assert_eq!(
        first("nvidia_linux_strata_measured_faster")["backend"],
        "strata"
    );
    assert_eq!(
        first("nvidia_linux_strata_measured_faster")["reasons"][0],
        json!({ "code": "measured_fastest", "build": "0.1.57", "tokens_per_second": 100.0 })
    );
    // A measurement of a build the person does not get says so.
    assert_eq!(
        first("nvidia_linux_llama_newer_build_faster")["reasons"][0],
        json!({ "code": "measured_fastest", "build": "b12000", "tokens_per_second": 130.0, "build_differs": true })
    );
    // The pinned build was measured slower than Strata: Strata keeps the top.
    assert_eq!(
        first("nvidia_linux_llama_pinned_build_slower")["backend"],
        "strata"
    );
    assert_eq!(
        wire["nvidia_linux_one_file_skipped"]["skipped"],
        json!(["broken.toml"])
    );
    assert_eq!(
        first("nvidia_linux")["cautions"],
        json!([{ "code": "prepared_models" }])
    );
    assert_eq!(
        wire["nvidia_linux_measurements_unreadable"]["basis"],
        "unreadable"
    );
    assert_eq!(wire["mac"]["engines"][0]["recommended"], false);
    assert_eq!(
        wire["mac"]["engines"][0]["route"],
        json!({ "kind": "unavailable", "because": "platform" })
    );
    let vllm = wire["nvidia_windows"]["engines"]
        .as_array()
        .expect("engines")
        .iter()
        .find(|engine| engine["backend"] == "vllm")
        .expect("vllm")
        .clone();
    assert_eq!(vllm["route"], json!({ "kind": "automatic" }));
    let amd_vllm = wire["amd_linux"]["engines"]
        .as_array()
        .expect("engines")
        .iter()
        .find(|engine| engine["backend"] == "vllm")
        .expect("vllm")
        .clone();
    assert_eq!(
        amd_vllm["route"],
        json!({ "kind": "unavailable", "because": "needs_gpu", "vendors": ["nvidia"] })
    );
}

#[test]
fn the_scenarios_state_the_ranking_the_library_computes() {
    let mut read = 0;
    for entry in std::fs::read_dir(SCENARIOS).expect("the scenario directory") {
        let path = entry.expect("an entry").path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read a scenario");
        let scenario: Value = serde_json::from_str(&text).expect("a scenario is JSON");
        let product: ProductSnapshot =
            serde_json::from_value(scenario["product"].clone()).expect("the product snapshot");
        let computed = recommend(&Machine::of(&product.hardware), &product.support, &[], &[]);
        assert_eq!(
            product.engine_ranking,
            computed,
            "{}: the scenario's engine_ranking is not what the library says of its machine: run \
             scripts/generate-desktop-scenarios.py",
            path.display()
        );
        let formats = |rows: &[crate::product::BackendSupport]| {
            let mut found = rows
                .iter()
                .map(|row| (row.backend.clone(), row.model_formats.clone()))
                .collect::<Vec<_>>();
            found.sort();
            found
        };
        assert_eq!(
            formats(&product.support),
            formats(&support_matrix_for(&ProductPlatform::Linux)),
            "{}: the scenario's model_formats are not what the support matrix says",
            path.display()
        );
        read += 1;
    }
    assert!(read > 0, "no scenario was read");
}
