//! What the setup wizard's three commands put on the wire, written once by the Rust types and read
//! by the window's own schemas (T-09Q).
//!
//! `scan_installs` answers a list of [`FoundInstall`], `recipes_list` a list of `RecipeView` and
//! `recipes_fit` an `AutoFit`. The window reads each with a tolerant schema (`api/setup.ts`,
//! `api/recipes.ts`), and a tolerant reader would hide a key the Rust side renamed. So the three
//! are written here from the real types — every kind of install, the recipes the repository ships
//! and one that states nothing optional, each fitted on a card it lowers for, on one it keeps
//! everything for, and on a machine that states no card — into `desktop/ui/src/api/wire/setup.json`,
//! compared with that file, and parsed by `setupWire.test.ts`
//! (`desktop/ui/src/api/__tests__`): a Rust type that changes fails here until
//! the file is regenerated (`cargo test --locked regenerate_setup_wire -- --ignored`), and the file
//! then fails the schemas until they agree. The shapes the window reads are the Rust types'.

use super::scan::{FoundInstall, InstallKind};
use crate::backend_kind::BackendKind;
use crate::product::recipes::tuning::{self, Recipe};
use crate::product::{GpuDevice, HardwareInventory};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/setup.json")
}

/// A recipe that states nothing optional: no size, no German, no cards or system memory, no card.
const BARE: &str = r#"id = "bare-example"
summary = "An example of the format."

[model]
repo = "example-org/Example-8B-GGUF"
file = "Example-8B-Q4_K_M.gguf"

[engine]
backend = "llama-cpp"
build = "b11574"

[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU"
backend_revision = "llama.cpp b11574"
method = "example: the numbers are invented"
"#;

fn recipes() -> Vec<Recipe> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    let mut recipes = tuning::load_dir(&dir).expect("the shipped examples load");
    recipes.push(tuning::parse(BARE).expect("the bare example parses"));
    recipes
}

fn machine(vram_mib: Option<u64>) -> HardwareInventory {
    HardwareInventory {
        gpu: vram_mib
            .map(|memory_mib| GpuDevice {
                name: "example GPU".into(),
                memory_mib: Some(memory_mib),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    }
}

/// One finding of every kind, and one that names no engine.
fn installs() -> Vec<FoundInstall> {
    let mut found = InstallKind::ALL
        .into_iter()
        .zip([
            (4_u64, 51_539_607_552_u64),
            (0, 0),
            (1, 4_402_341_478),
            (0, 0),
        ])
        .map(|(kind, (model_count, bytes))| FoundInstall {
            kind,
            path: PathBuf::from(format!("~/found/{}", kind.as_str())),
            engine_hint: Some(BackendKind::LlamaCpp),
            model_count: usize::try_from(model_count).expect("a small count"),
            bytes,
        })
        .collect::<Vec<_>>();
    found.push(FoundInstall {
        kind: InstallKind::HuggingFaceCache,
        path: PathBuf::from("~/found/no-engine"),
        engine_hint: None,
        model_count: 1,
        bytes: 1,
    });
    found
}

/// The three documents, from the real types.
fn setup_wire() -> Value {
    let fits = recipes()
        .iter()
        .flat_map(|recipe| {
            [Some(16_384_u64), Some(49_152), None].map(|card| {
                json!({
                    "id": recipe.id,
                    "card_mib": card,
                    "fit": recipe.auto_fit(&machine(card)),
                })
            })
        })
        .collect::<Vec<_>>();
    json!({
        "installs": installs(),
        "recipes": recipes().iter().map(Recipe::view).collect::<Vec<_>>(),
        "fits": fits,
    })
}

#[test]
fn the_setup_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the setup wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the setup wire file is JSON");
    assert_eq!(
        written,
        setup_wire(),
        "desktop/ui/src/api/wire/setup.json is not what the Rust types write: run \
         `cargo test --locked regenerate_setup_wire -- --ignored`, read the diff, and make the \
         front end's schemas agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/setup.json from the Rust types"]
fn regenerate_setup_wire() {
    let mut text = serde_json::to_string_pretty(&setup_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_documents_cover_what_the_window_must_read() {
    let wire = setup_wire();
    let kinds = wire["installs"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|found| found["kind"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        kinds.len(),
        InstallKind::ALL.len(),
        "every kind of install once: {kinds:?}"
    );
    assert!(
        wire["installs"]
            .as_array()
            .is_some_and(|list| list.iter().any(|found| found["engine_hint"].is_null())),
        "a finding with no engine hint is written as a null"
    );
    let fits = wire["fits"].as_array().expect("a list");
    assert!(
        fits.iter().any(|fit| fit["fit"]["fitted"] == false),
        "a machine with no card is not fitted"
    );
    assert!(
        fits.iter().any(|fit| fit["fit"]["lowered"]
            .as_array()
            .is_some_and(|lowered| !lowered.is_empty())),
        "a smaller card lowers a value"
    );
    assert!(
        wire["recipes"].as_array().is_some_and(|list| list
            .iter()
            .any(|recipe| recipe["size_bytes"].is_null() && recipe["summary_de"] == "")),
        "a recipe that states nothing optional is written with its nulls and its empty German"
    );
}
