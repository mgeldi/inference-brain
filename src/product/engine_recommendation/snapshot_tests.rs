//! `rank_snapshot` over a real directory of recipes: the evidence is what the files say, a missing
//! directory is simply no evidence, and a directory or a file that cannot be read is said, not hidden.

use super::evidence::{self, Evidence};
use super::types::{RankingBasis, Reason};
use super::{Library, rank_snapshot};
use crate::backend_kind::BackendKind;
use crate::product::ProductSnapshot;
use crate::product::recipes::tuning;
use crate::testkit::TempDir;
use serde_json::Value;

const EMPTY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/desktop/ui/src/api/scenarios/empty.json"
);

/// The product snapshot of the `empty` scenario: a Linux PC with one 32 GiB NVIDIA card and 92 GiB
/// of system memory, no engine registered, and the support rows the product reports for it.
fn snapshot() -> ProductSnapshot {
    let text = std::fs::read_to_string(EMPTY).expect("the ready scenario");
    let scenario: Value = serde_json::from_str(&text).expect("the scenario is JSON");
    serde_json::from_value(scenario["product"].clone()).expect("the product snapshot")
}

/// A recipe file: `backend` at `build` answered at `tokens` (when it states a rate) on a 32 GiB card.
fn recipe(id: &str, backend: &str, build: &str, status: &str, tokens: Option<f64>) -> String {
    let throughput = tokens.map_or_else(String::new, |rate| {
        format!("[throughput]\ndecode_tokens_per_second = {rate}\n")
    });
    format!(
        r#"id = "{id}"
status = "{status}"

[model]
repo = "example-org/Example-MoE-GGUF"
file = "Example-Q4_K_M.gguf"
quant = "Q4_K_M"

[engine]
backend = "{backend}"
build = "{build}"

{throughput}
[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB card"
vram_mib = 32768
gpu_count = 1
ram_mib = 94208
backend_revision = "{backend} {build}"
method = "synthetic: the numbers are invented for the test"
"#
    )
}

fn write(directory: &TempDir, name: &str, text: &str) {
    directory.write(name, text);
}

fn ranked(snapshot: &ProductSnapshot, directory: &std::path::Path) -> super::EngineRanking {
    rank_snapshot(snapshot, &Library::default(), directory)
}

#[test]
fn only_a_measured_recipe_with_a_throughput_is_evidence() {
    let parse = |text: &str| tuning::parse(text).expect("the recipe parses");
    let measured = parse(&recipe("a", "llama-cpp", "b11574", "measured", Some(61.5)));
    let bare = parse(&recipe("b", "llama-cpp", "b11574", "measured", None));
    let figure = Evidence::of(&measured).expect("a measured figure");
    assert_eq!(figure.backend, BackendKind::LlamaCpp);
    assert_eq!(figure.build, "b11574");
    assert_eq!(
        figure.model,
        "example-org/Example-MoE-GGUF/Example-Q4_K_M.gguf"
    );
    assert_eq!(figure.card_mib, Some(32_768));
    assert!((figure.tokens_per_second - 61.5).abs() < f64::EPSILON);
    assert_eq!(Evidence::of(&bare), None);
    assert_eq!(evidence::from_recipes(&[measured, bare]).len(), 1);
}

#[test]
fn a_directory_without_recipes_leaves_the_order_to_the_declarations() {
    let temp = TempDir::new("ranking-none");
    let ranking = ranked(&snapshot(), &temp.join("recipes"));
    assert_eq!(ranking.basis, RankingBasis::Declared);
    assert_eq!(ranking.engines[0].backend, BackendKind::Strata);
    assert!(ranking.skipped.is_empty());
}

#[test]
fn the_recipes_of_the_directory_are_the_evidence() {
    let temp = TempDir::new("ranking-measured");
    write(
        &temp,
        "a.toml",
        &recipe("a", "strata", "0.1.43", "measured", Some(40.0)),
    );
    write(
        &temp,
        "b.toml",
        &recipe("b", "llama-cpp", "b11574", "measured", Some(60.0)),
    );
    // An example never counts, whatever it says.
    write(
        &temp,
        "c.toml",
        &recipe("c", "ninfer", "0.7.0", "example", None),
    );
    let ranking = ranked(&snapshot(), temp.path());
    assert_eq!(ranking.basis, RankingBasis::Measured);
    assert_eq!(ranking.engines[0].backend, BackendKind::LlamaCpp);
    assert!(ranking.engines[0].recommended);
    assert!(matches!(
        ranking.engines[0].reasons[0],
        Reason::MeasuredFastest { .. }
    ));
}

#[test]
fn a_registered_engine_is_judged_by_the_build_that_is_registered() {
    let temp = TempDir::new("ranking-registered");
    write(
        &temp,
        "a.toml",
        &recipe("a", "strata", "0.1.43", "measured", Some(100.0)),
    );
    write(
        &temp,
        "b.toml",
        &recipe("b", "llama-cpp", "b11960", "measured", Some(60.0)),
    );
    write(
        &temp,
        "c.toml",
        &recipe("c", "llama-cpp", "b12000", "measured", Some(130.0)),
    );
    let mut snapshot = snapshot();
    // The product installs b11960: Strata leads.
    assert_eq!(
        ranked(&snapshot, temp.path()).engines[0].backend,
        BackendKind::Strata
    );
    // The person registered b12000: the faster build is the one they have.
    let mut runtime = snapshot
        .runtimes
        .first()
        .cloned()
        .unwrap_or_else(registration);
    "llama-cpp".clone_into(&mut runtime.backend);
    "b12000".clone_into(&mut runtime.version);
    snapshot.runtimes = vec![runtime];
    assert_eq!(
        ranked(&snapshot, temp.path()).engines[0].backend,
        BackendKind::LlamaCpp
    );
}

fn registration() -> crate::product::RuntimeRegistration {
    crate::product::RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: "llama-cpp".to_owned(),
        label: "llama.cpp".to_owned(),
        version: "b11574".to_owned(),
        program: "/opt/llama/llama-server".into(),
        runtime_dir: None,
        ownership: crate::product::RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

#[test]
fn the_directory_is_read_again_when_a_file_changes_and_not_before() {
    let temp = TempDir::new("ranking-library");
    let library = Library::default();
    write(
        &temp,
        "a.toml",
        &recipe("a", "strata", "0.1.43", "measured", Some(100.0)),
    );
    write(
        &temp,
        "b.toml",
        &recipe("b", "llama-cpp", "b11574", "measured", Some(60.0)),
    );
    let snapshot = snapshot();
    let first = rank_snapshot(&snapshot, &library, temp.path());
    assert_eq!(first.engines[0].backend, BackendKind::Strata);
    assert_eq!(rank_snapshot(&snapshot, &library, temp.path()), first);
    // A rewrite with another rate has another size: the next look reads it.
    write(
        &temp,
        "b.toml",
        &recipe("b", "llama-cpp", "b11574", "measured", Some(160.25)),
    );
    let second = rank_snapshot(&snapshot, &library, temp.path());
    assert_eq!(second.engines[0].backend, BackendKind::LlamaCpp);
    // A file removed is evidence gone.
    std::fs::remove_file(temp.join("b.toml")).expect("remove the recipe");
    assert_eq!(
        rank_snapshot(&snapshot, &library, temp.path()).basis,
        RankingBasis::Declared
    );
}

#[test]
fn a_file_that_cannot_be_read_is_named_and_left_out_and_the_others_still_count() {
    let temp = TempDir::new("ranking-broken-file");
    write(
        &temp,
        "a.toml",
        &recipe("a", "strata", "0.1.43", "measured", Some(40.0)),
    );
    write(
        &temp,
        "b.toml",
        &recipe("b", "llama-cpp", "b11574", "measured", Some(60.0)),
    );
    write(&temp, "broken.toml", "this is not a recipe");
    let ranking = ranked(&snapshot(), temp.path());
    assert_eq!(ranking.basis, RankingBasis::Measured);
    assert_eq!(ranking.skipped, ["broken.toml"]);
    assert_eq!(ranking.engines[0].backend, BackendKind::LlamaCpp);
}

#[test]
fn a_directory_that_cannot_be_read_is_said_and_the_declared_order_stays() {
    let unreadable = TempDir::new("ranking-file");
    write(&unreadable, "recipes", "a file where a directory should be");
    let ranking = ranked(&snapshot(), &unreadable.join("recipes"));
    assert_eq!(ranking.basis, RankingBasis::Unreadable);
    assert_eq!(ranking.engines[0].backend, BackendKind::Strata);
}

#[test]
fn the_service_gives_the_ranking_only_to_the_snapshot_the_window_reads() {
    let temp = TempDir::new("ranking-service");
    let paths = crate::product::ProductPaths::from_root(temp.join("root"));
    let service = crate::product::ProductService::open(paths, "unused-control-binary".into())
        .expect("a service");
    assert!(service.snapshot().engine_ranking.engines.is_empty());
    let ranked = service.ranked_snapshot().engine_ranking;
    assert_eq!(ranked.engines.len(), BackendKind::ALL.len());
    assert_eq!(ranked.basis, RankingBasis::Declared);
}
