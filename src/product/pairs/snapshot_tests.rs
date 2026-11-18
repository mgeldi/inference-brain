//! `recommend_snapshot` over a snapshot and a real directory: the data directory adds candidates, a
//! missing one is no failure, a file that cannot be used is named, and a service gives the
//! recommendation only to the snapshot the window reads.

use super::synthetic::{Spec, file_of};
use super::world::{DISK_STEP_BYTES, free_disk_bytes, rounded_down};
use super::{Library, recommend_with};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{self, Library as RecipeLibrary};
use crate::product::recipes::tested_version;
use crate::product::{
    PairBasis, PairRecommendation, PairSpeed, ProductPaths, ProductPlatform, ProductService,
    ProductSnapshot, Purpose,
};
use crate::testkit::TempDir;
use serde_json::Value;

const EMPTY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/desktop/ui/src/api/scenarios/empty.json"
);

/// The product snapshot of the `empty` scenario (a Linux PC with one 32 GiB NVIDIA card and 92 GiB
/// of system memory, no engine registered), its data root moved into `temp`, and ranked.
fn snapshot(temp: &TempDir) -> ProductSnapshot {
    let text = std::fs::read_to_string(EMPTY).expect("the ready scenario");
    let scenario: Value = serde_json::from_str(&text).expect("the scenario is JSON");
    let mut snapshot: ProductSnapshot =
        serde_json::from_value(scenario["product"].clone()).expect("the product snapshot");
    snapshot.paths = ProductPaths::from_root(temp.join("root"));
    snapshot.engine_ranking = engine_recommendation::rank_snapshot(
        &snapshot,
        &RecipeLibrary::default(),
        &snapshot.paths.root.join("recipes"),
    );
    snapshot
}

/// 2 TiB: room for every download, whatever the disk of the test is.
const FREE: u64 = 2 << 40;

fn recommended(snapshot: &ProductSnapshot) -> PairRecommendation {
    recommend_with(
        snapshot,
        &Library::default(),
        &RecipeLibrary::default(),
        Some(FREE),
        None,
    )
}

#[test]
fn a_missing_data_directory_is_no_failure() {
    let temp = TempDir::new("pairs-snapshot-none");
    let recommendation = recommended(&snapshot(&temp));
    assert_eq!(recommendation.lists.len(), 2);
    assert!(recommendation.skipped.is_empty());
    let machine = recommendation.machine.expect("the machine");
    assert_eq!(machine.card_mib, Some(32_768));
    assert_eq!(machine.free_disk_bytes, Some(FREE));
    let general = &recommendation.lists[0];
    assert_eq!(general.purpose, Purpose::General);
    // The card of the scenario is a Blackwell one with 92 GiB of system memory: the class the
    // maintainer states the Flash-Next pack for (`pairs/candidates.toml`, 31000 MiB and 60000 MiB), where
    // the Swift pair led before the Basalt packs could be placed.
    assert_eq!(
        general.top.as_ref().map(|pair| pair.id.as_str()),
        Some("qwen38-flash-next-basalt")
    );
    // The shipped measurements (`pairs/measured/`) speak on this 32 GiB-card PC of the rig's class,
    // but the rig has 32607 MiB and this PC 32768: a comparison figure, no pair is measured here,
    // so the basis of the list stays an estimate.
    assert_eq!(recommendation.basis, PairBasis::Estimated);
}

#[test]
fn the_data_directory_adds_candidates_and_a_broken_file_is_named() {
    let temp = TempDir::new("pairs-snapshot-files");
    let snapshot = snapshot(&temp);
    let strong = Spec {
        quality: "very_strong",
        purposes: r#"["general"]"#,
        ..Spec::new("example-own", "example-org/Example-Own-GGUF")
    };
    temp.write("root/pairs/own.toml", file_of(&[strong]));
    temp.write("root/pairs/broken.toml", "this is not a candidates file");
    let recommendation = recommended(&snapshot);
    assert_eq!(recommendation.skipped, ["broken.toml"]);
    let top = |purpose: usize| {
        recommendation.lists[purpose]
            .top
            .as_ref()
            .map(|pair| pair.id.as_str())
    };
    // The shipped Flash-Next pack (Basalt) is curated for a PC of this class and leads both lists,
    // as the Swift candidate did before a pack could be placed. The machine's own candidate, a step
    // above the other shipped ones in answers, is what llama.cpp picks for the everyday list and is
    // not offered for coding, which it does not list.
    assert_eq!(top(0), Some("qwen38-flash-next-basalt"));
    assert_eq!(top(1), Some("qwen38-flash-next-basalt"));
    let llama_pick = |purpose: usize| {
        recommendation.lists[purpose]
            .by_engine
            .iter()
            .find(|group| group.backend == BackendKind::LlamaCpp)
            .map(|group| group.top.id.as_str())
    };
    assert_eq!(llama_pick(0), Some("example-own"));
    assert_ne!(llama_pick(1), Some("example-own"));
}

#[test]
fn the_recipes_of_the_build_are_measurements_for_the_pairs_too() {
    let temp = TempDir::new("pairs-snapshot-measured");
    let snapshot = snapshot(&temp);
    let tested = tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux).expect("tested");
    // The pick of llama.cpp on this PC, which the shipped list leaves to a measurement of its own.
    let plain = recommended(&snapshot);
    let pick = plain.lists[0]
        .by_engine
        .iter()
        .find(|group| group.backend == BackendKind::LlamaCpp)
        .map(|group| group.top.clone())
        .expect("llama.cpp picks a pair");
    let (repo, file, quant) = (&pick.repo, &pick.file, &pick.quant);
    let recipe = format!(
        r#"id = "pick-measured"
status = "measured"

[model]
repo = "{repo}"
file = "{file}"
quant = "{quant}"

[engine]
backend = "llama-cpp"
build = "{tested}"

[throughput]
decode_tokens_per_second = 35.5

[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB card"
vram_mib = 32768
gpu_count = 1
ram_mib = 94208
backend_revision = "llama-cpp {tested}"
method = "synthetic: the number is invented for the test"
"#
    );
    let recipes = RecipeLibrary::shipping(&[recipe.as_str()]);
    let recommendation = recommend_with(&snapshot, &Library::default(), &recipes, Some(FREE), None);
    assert_eq!(recommendation.basis, PairBasis::Measured);
    let measured = recommendation.lists[0]
        .by_engine
        .iter()
        .find(|group| group.backend == BackendKind::LlamaCpp)
        .map(|group| &group.top)
        .expect("llama.cpp picks a pair");
    assert_eq!(measured.id, pick.id);
    assert!(matches!(
        &measured.speed,
        Some(PairSpeed::Measured { build, tokens_per_second, build_differs: false, .. })
            if build == tested && (tokens_per_second - 35.5).abs() < f64::EPSILON
    ));
}

#[test]
fn the_service_gives_the_recommendation_only_to_the_snapshot_the_window_reads() {
    let temp = TempDir::new("pairs-service");
    let paths = ProductPaths::from_root(temp.join("root"));
    let service = ProductService::open(paths, "unused-control-binary".into()).expect("a service");
    assert!(service.snapshot().pairs.lists.is_empty());
    let ranked = service.ranked_snapshot().pairs;
    assert_eq!(ranked.lists.len(), 2);
    assert!(ranked.machine.is_some());
    assert!(ranked.skipped.is_empty());
    // The models folder is not there yet: the disk it will be on is asked.
    assert!(
        ranked
            .machine
            .expect("the machine")
            .free_disk_bytes
            .is_some()
    );
}

#[test]
fn the_free_disk_space_is_read_in_steps_so_the_snapshot_does_not_move_with_every_write() {
    assert_eq!(rounded_down(0), 0);
    assert_eq!(rounded_down(DISK_STEP_BYTES - 1), 0);
    assert_eq!(rounded_down(DISK_STEP_BYTES), DISK_STEP_BYTES);
    assert_eq!(
        rounded_down(5 * DISK_STEP_BYTES + 12_345),
        5 * DISK_STEP_BYTES
    );
    // The nearest ancestor that exists is asked: a models folder that is not made yet has the disk
    // of the folder above it.
    let temp = TempDir::new("pairs-disk");
    let free = free_disk_bytes(&temp.join("models/not/made/yet")).expect("a disk to ask");
    assert_eq!(free % DISK_STEP_BYTES, 0);
}
