//! The two reads of the tuning recipes of this machine: the list and the fit. The root is a
//! temporary directory and the machine a card of the test's own, so nothing reads a real data
//! directory. The loader's rules are `tuning_tests`; this file pins what the window is handed:
//! the order, the new keys of the wire, the fit against a smaller card, the id nobody has, and a
//! file the loader refuses reaching the window with its name.

use super::error::DesktopError;
use super::suggestions::{directory_of, fit, list};
use crate::product::{GpuDevice, HardwareInventory};
use crate::testkit::TempDir;

/// One recipe file, with the numbers the window now reads: a size, a German summary, the machine
/// as numbers. Invented public names throughout.
fn recipe_text(id: &str, context: u32) -> String {
    format!(
        r#"id = "{id}"
label = "A label"
summary = "An example of the format."
summary_de = "Ein Beispiel für das Format."
status = "example"

[model]
repo = "example-org/Example-8B-GGUF"
file = "Example-8B-Q4_K_M.gguf"
quant = "Q4_K_M"
size_bytes = 5027782752

[engine]
backend = "llama-cpp"
build = "b11574"
flavour = "vulkan"

[knobs]
context = {context}
parallel = 2

[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU and 64 GiB of system memory"
vram_mib = 32768
gpu_count = 1
ram_mib = 65536
backend_revision = "llama.cpp b11574"
method = "example: the numbers are invented"
"#
    )
}

fn hardware(vram_mib: u64) -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: "example GPU".into(),
            memory_mib: Some(vram_mib),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

#[test]
fn a_machine_with_no_recipe_directory_has_no_recipes() {
    let root = TempDir::new("suggestions-none");
    assert!(
        list(root.path())
            .expect("no directory is no recipes")
            .is_empty()
    );
    assert_eq!(directory_of(root.path()), root.join("recipes"));
}

#[test]
fn the_list_is_every_file_in_name_order_with_the_numbers_the_window_words() {
    let root = TempDir::new("suggestions-list");
    root.write(
        "recipes/b-second.toml",
        recipe_text("b-second", 8192).as_bytes(),
    );
    root.write(
        "recipes/a-first.toml",
        recipe_text("a-first", 4096).as_bytes(),
    );
    root.write("recipes/notes.txt", b"not a recipe");

    let views = list(root.path()).expect("both files read");
    let ids = views
        .iter()
        .map(|view| view.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        ["a-first", "b-second"],
        "file-name order, and only *.toml"
    );

    let wire = serde_json::to_value(&views[0]).expect("a view serialises");
    assert_eq!(wire["size_bytes"], 5_027_782_752_u64, "{wire}");
    assert_eq!(wire["summary_de"], "Ein Beispiel für das Format.", "{wire}");
    assert_eq!(wire["summary"], "An example of the format.", "{wire}");
    let provenance = &wire["provenance"];
    assert_eq!(provenance["gpu_count"], 1, "{provenance}");
    assert_eq!(provenance["vram_mib"], 32_768, "{provenance}");
    assert_eq!(provenance["ram_mib"], 65_536, "{provenance}");
    assert_eq!(
        provenance["hardware"], "one 32 GB GPU and 64 GiB of system memory",
        "the English text stays beside the numbers: {provenance}"
    );
}

#[test]
fn a_recipe_that_says_nothing_of_size_or_machine_is_unknown_not_estimated() {
    let root = TempDir::new("suggestions-bare");
    let bare = recipe_text("bare", 4096)
        .replace("size_bytes = 5027782752\n", "")
        .replace("summary_de = \"Ein Beispiel für das Format.\"\n", "")
        .replace("gpu_count = 1\nram_mib = 65536\n", "");
    root.write("recipes/bare.toml", bare.as_bytes());

    let wire = serde_json::to_value(&list(root.path()).expect("reads")[0]).expect("serialises");
    assert!(wire["size_bytes"].is_null(), "{wire}");
    assert_eq!(wire["summary_de"], "", "{wire}");
    assert!(wire["provenance"]["gpu_count"].is_null(), "{wire}");
    assert!(wire["provenance"]["ram_mib"].is_null(), "{wire}");
}

#[test]
fn a_file_the_loader_refuses_reaches_the_window_with_its_name() {
    let root = TempDir::new("suggestions-bad");
    root.write("recipes/good.toml", recipe_text("good", 4096).as_bytes());
    root.write(
        "recipes/broken.toml",
        recipe_text("broken", 4096)
            .replace("size_bytes = 5027782752", "size_bytes = 0")
            .as_bytes(),
    );
    let error = list(root.path()).expect_err("one bad file is the answer");
    assert!(matches!(error, DesktopError::Recipes { .. }), "{error}");
    let words = error.to_string();
    assert!(
        words.contains("broken") && words.contains("size_bytes"),
        "{words}"
    );
}

#[test]
fn the_fit_lowers_the_context_on_a_smaller_card_and_keeps_it_on_the_measured_one() {
    let root = TempDir::new("suggestions-fit");
    root.write("recipes/a.toml", recipe_text("a", 16384).as_bytes());
    root.write("recipes/b.toml", recipe_text("b", 16384).as_bytes());

    let same = fit(root.path(), "a", &hardware(32_768)).expect("fits as written");
    assert!(same.fitted && same.lowered.is_empty(), "{same:?}");
    assert_eq!(same.context, Some(16_384));

    let smaller = fit(root.path(), "b", &hardware(16_384)).expect("fits lowered");
    assert!(smaller.fitted, "{smaller:?}");
    assert_eq!(
        smaller.context,
        Some(8_192),
        "half the card, half the context"
    );
    assert!(
        smaller
            .lowered
            .iter()
            .any(|lowering| lowering.key == "context"),
        "{smaller:?}"
    );
    let wire = serde_json::to_value(&smaller).expect("serialises");
    for key in ["fitted", "context", "knobs", "lowered", "notes"] {
        assert!(wire.get(key).is_some(), "{key} is missing from {wire}");
    }
}

#[test]
fn a_machine_that_states_no_card_is_not_fitted_and_says_so() {
    let root = TempDir::new("suggestions-nocard");
    root.write("recipes/a.toml", recipe_text("a", 16384).as_bytes());
    let answer = fit(root.path(), "a", &HardwareInventory::default()).expect("answers");
    assert!(!answer.fitted, "{answer:?}");
    assert!(
        answer
            .notes
            .iter()
            .any(|note| note.contains("no device memory")),
        "{answer:?}"
    );
}

#[test]
fn an_id_no_recipe_has_is_a_typed_refusal_with_its_words() {
    let root = TempDir::new("suggestions-unknown");
    root.write("recipes/a.toml", recipe_text("a", 4096).as_bytes());
    let error = fit(root.path(), "nobody", &hardware(32_768)).expect_err("no such recipe");
    assert!(
        matches!(&error, DesktopError::UnknownRecipe { id } if id == "nobody"),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "this machine has no tuning recipe `nobody`"
    );
}
