//! What a recipe now states for a window to word: the size of its file, its summary in German and
//! the machine as numbers (T-09Q). Every number is optional and every refusal names the recipe and
//! the field; the shipped examples carry all of them, so the format has a readable sample.
//! Invented public names, no file of this machine.
use super::*;

const TEXT: &str = r#"id = "example-wire"
summary = "An example of the format: the values are invented, not measured."
summary_de = "Ein Beispiel für das Format: Die Werte sind erfunden, nicht gemessen."

[model]
repo = "example-org/Example-8B-Instruct-GGUF"
file = "Example-8B-Instruct-Q4_K_M.gguf"
quant = "Q4_K_M"
size_bytes = 5027782752

[engine]
backend = "llama-cpp"
build = "b11574"

[provenance]
measured_on = "2026-10-12"
hardware = "two 24 GB GPUs and 128 GiB of system memory"
vram_mib = 24576
gpu_count = 2
ram_mib = 131072
backend_revision = "llama.cpp b11574"
method = "example: the numbers are invented"
"#;

fn refused(from: &str, to: &str) -> TuningError {
    let text = TEXT.replace(from, to);
    assert_ne!(text, TEXT, "{from} is not in the fixture");
    parse(&text).expect_err("the file is refused")
}

#[test]
fn the_view_carries_the_size_the_german_summary_and_the_machine_as_numbers() {
    let view = parse(TEXT).expect("parses").view();
    assert_eq!(view.size_bytes, Some(5_027_782_752));
    assert_eq!(
        view.summary_de,
        "Ein Beispiel für das Format: Die Werte sind erfunden, nicht gemessen."
    );
    assert_eq!(view.provenance.gpu_count, Some(2));
    assert_eq!(view.provenance.vram_mib, Some(24_576));
    assert_eq!(view.provenance.ram_mib, Some(131_072));
    assert_eq!(
        view.provenance.hardware, "two 24 GB GPUs and 128 GiB of system memory",
        "the English text is still there for a window that cannot word the numbers"
    );
    let wire = serde_json::to_value(&view).expect("serialises");
    for key in ["size_bytes", "summary_de"] {
        assert!(wire.get(key).is_some(), "{key} is missing from {wire}");
    }
    for key in ["gpu_count", "ram_mib", "vram_mib"] {
        assert!(
            wire["provenance"].get(key).is_some(),
            "{key} is missing from {wire}"
        );
    }
}

#[test]
fn a_recipe_without_them_has_an_unknown_size_and_no_german() {
    let bare = TEXT
        .lines()
        .filter(|line| {
            !["summary_de", "size_bytes", "gpu_count", "ram_mib"]
                .iter()
                .any(|key| line.starts_with(key))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let view = parse(&bare).expect("an older file still parses").view();
    assert_eq!(
        view.size_bytes, None,
        "unknown, never estimated from the quant"
    );
    assert_eq!(view.summary_de, "");
    assert_eq!(view.provenance.gpu_count, None);
    assert_eq!(view.provenance.ram_mib, None);
}

#[test]
fn a_size_a_card_count_or_a_memory_out_of_range_is_refused_with_the_field() {
    for (from, to, field) in [
        (
            "size_bytes = 5027782752",
            "size_bytes = 0",
            "model.size_bytes",
        ),
        (
            "size_bytes = 5027782752",
            "size_bytes = 2000000000000",
            "model.size_bytes",
        ),
        ("gpu_count = 2", "gpu_count = 0", "provenance.gpu_count"),
        ("gpu_count = 2", "gpu_count = 65", "provenance.gpu_count"),
        ("ram_mib = 131072", "ram_mib = 0", "provenance.ram_mib"),
    ] {
        let error = refused(from, to);
        assert!(
            matches!(&error, TuningError::OutOfRange { field: named, .. } if named == field),
            "{to}: {error}"
        );
        assert!(error.to_string().contains(field), "{error}");
    }
}

#[test]
fn the_german_summary_obeys_the_rules_of_every_free_text() {
    const GERMAN: &str =
        "summary_de = \"Ein Beispiel für das Format: Die Werte sind erfunden, nicht gemessen.\"";
    let path = refused(GERMAN, "summary_de = \"/home/user/models\"");
    assert!(matches!(path, TuningError::LocalPath { .. }), "{path}");
    for private in [
        "summary_de = \"see https://example.test\"",
        "summary_de = \"someone@example.test\"",
    ] {
        let error = refused(GERMAN, private);
        assert!(matches!(error, TuningError::PrivateName { .. }), "{error}");
    }
    let long = refused(GERMAN, &format!("summary_de = \"{}\"", "x".repeat(241)));
    assert!(
        matches!(&long, TuningError::TooLong { field, .. } if field == "summary_de"),
        "{long}"
    );
}

#[test]
fn a_key_the_format_does_not_have_is_still_refused() {
    let error = refused("gpu_count = 2", "gpu_count = 2\nvram_gib = 24");
    assert!(matches!(error, TuningError::Parse { .. }), "{error}");
}

#[test]
fn every_shipped_example_states_all_of_them() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    let recipes = load_dir(&dir).expect("the shipped examples load");
    assert!(recipes.len() >= 2, "the repository ships its examples");
    for recipe in recipes {
        let view = recipe.view();
        assert!(view.size_bytes.is_some(), "{}: a size", view.id);
        assert!(!view.summary_de.is_empty(), "{}: a German summary", view.id);
        assert!(
            view.provenance.gpu_count.is_some(),
            "{}: a card count",
            view.id
        );
        assert!(
            view.provenance.vram_mib.is_some(),
            "{}: a card memory",
            view.id
        );
        assert!(
            view.provenance.ram_mib.is_some(),
            "{}: a system memory",
            view.id
        );
    }
}
