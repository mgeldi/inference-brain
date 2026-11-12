//! The tuning recipe format: what a `recipes/*.toml` file must state, what the loader refuses, how
//! a recipe auto-fits onto other hardware, and what the window is shown. The fixtures are
//! synthetic: invented public model names, invented hardware, no file of this machine.
use super::*;
use crate::product::types::{GpuDevice, HardwareInventory};
use crate::testkit::TempDir;

/// Everything of a recipe but its provenance, so a test can parse a file with no provenance table.
const HEAD: &str = r#"id = "example-coding-fast"
label = "Fast coding replies"
summary = "An example of the format: the values are invented, not measured."
status = "example"

[model]
repo = "example-org/Example-8B-Instruct-GGUF"
file = "Example-8B-Instruct-Q4_K_M.gguf"
quant = "Q4_K_M"

[engine]
backend = "llama-cpp"
build = "b11574"
flavour = "vulkan"

[knobs]
context = 8192
gpu_layers = "all"
parallel = 2
batch = 512
threads = 8
kv_cache = "q8_0"
reasoning_budget = 0
temperature = "0.6"
"#;

const PROVENANCE: &str = r#"
[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU"
vram_mib = 32768
backend_revision = "llama.cpp b11574"
method = "one 512-token prompt, 128 tokens out, three runs, the median taken"
"#;

/// A whole recipe file: the head and the provenance table.
fn recipe_text() -> String {
    format!("{HEAD}{PROVENANCE}")
}

fn recipe() -> Recipe {
    parse(&recipe_text()).expect("the fixture parses")
}

fn hardware_with(vram_mib: u64) -> HardwareInventory {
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
fn a_recipe_without_provenance_is_rejected() {
    let error = parse(HEAD).expect_err("a recipe with no [provenance] table is refused");
    assert!(
        matches!(error, TuningError::ProvenanceMissing { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("provenance"), "{error}");
    // The table alone is not enough: every one of the four parts must say something.
    for field in ["measured_on", "hardware", "backend_revision", "method"] {
        let empty = PROVENANCE
            .lines()
            .map(|line| {
                if line.split(" = ").next() == Some(field) {
                    format!("{field} = \"\"")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let text = format!("{HEAD}{empty}");
        let error = parse(&text).expect_err("{field} may not be empty");
        assert!(
            matches!(error, TuningError::ProvenanceEmpty { .. }),
            "{field}: {error}"
        );
    }
    // A date that is not a date is refused too, naming the value it found.
    let text = format!("{HEAD}{}", PROVENANCE.replace("2026-10-12", "last Tuesday"));
    let error = parse(&text).expect_err("a provenance date must be a date");
    assert!(
        matches!(error, TuningError::ProvenanceDate { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("last Tuesday"), "{error}");
}

#[test]
fn a_recipe_with_a_local_path_is_rejected() {
    let cases = [
        (
            "file = \"Example-8B-Instruct-Q4_K_M.gguf\"",
            "file = \"~/models/Example.gguf\"",
            "~/models/Example.gguf",
        ),
        (
            "hardware = \"one 32 GB GPU\"",
            "hardware = \"C:\\\\Users\\\\me\\\\pc\"",
            "C:",
        ),
        (
            "repo = \"example-org/Example-8B-Instruct-GGUF\"",
            "repo = \"../Example-8B\"",
            "..",
        ),
        (
            "build = \"b11574\"",
            "build = \"../builds/turboquant\"",
            "..",
        ),
        (
            "kv_cache = \"q8_0\"",
            "kv_cache = \"/tmp/cache.bin\"",
            "/tmp/cache.bin",
        ),
    ];
    for (from, to, shown) in cases {
        let text = recipe_text().replace(from, to);
        assert_ne!(text, recipe_text(), "{to} is not in the fixture");
        let error = parse(&text).expect_err("a recipe naming a file of this machine is refused");
        assert!(
            matches!(error, TuningError::LocalPath { .. }),
            "{to}: {error}"
        );
        assert!(error.to_string().contains(shown), "{to}: {error}");
    }
}

#[test]
fn a_recipe_names_a_file_in_a_folder_of_its_repository_and_no_empty_part() {
    let file = "file = \"Example-8B-Instruct-Q4_K_M.gguf\"";
    let with = |to: &str| recipe_text().replace(file, &format!("file = \"{to}\""));
    let folder = parse(&with("UD-Q4/Example-00001-of-00002.gguf")).expect("a folder is fine");
    assert_eq!(folder.model.file, "UD-Q4/Example-00001-of-00002.gguf");
    for bad in ["a//Example.gguf", "a/../Example.gguf", "a/Example .gguf"] {
        let error = parse(&with(bad)).expect_err("{bad} is refused");
        assert!(error.to_string().contains("model.file"), "{bad}: {error}");
    }
}

#[test]
fn a_recipe_with_a_private_name_is_rejected() {
    let cases = [
        (
            "repo = \"example-org/Example-8B-Instruct-GGUF\"",
            "repo = \"https://hub.example.internal/private-weights\"",
        ),
        (
            "hardware = \"one 32 GB GPU\"",
            "hardware = \"the box of someone@example.com\"",
        ),
        (
            "summary = \"An example of the format: the values are invented, not measured.\"",
            "summary = \"see www.intranet.example for the notes\"",
        ),
    ];
    for (from, to) in cases {
        let text = recipe_text().replace(from, to);
        assert_ne!(text, recipe_text(), "{to} is not in the fixture");
        let error = parse(&text).expect_err("a recipe naming a private place is refused");
        assert!(
            matches!(error, TuningError::PrivateName { .. }),
            "{to}: {error}"
        );
    }
}

#[test]
fn a_fork_feature_recipe_offers_the_upstream_fallback() {
    let mut recipe = recipe();
    recipe.requires.push(Requirement {
        build: "turboquant".into(),
        reason: "the tquant KV cache is only in the turboquant build".into(),
        upstream_fallback: Knobs {
            kv_cache: Some("q8_0".into()),
            ..Knobs::default()
        },
    });
    let view = recipe.view();
    let need = view.requires.first().expect("one requirement");
    assert_eq!(need.build, "turboquant");
    assert!(need.fallback_available, "{need:?}");
    assert_eq!(
        need.fallback,
        vec![KnobView {
            key: "kv_cache".into(),
            value: "q8_0".into()
        }]
    );
    assert!(need.words.contains("upstream fallback"), "{}", need.words);
    let json = serde_json::to_string(&view).expect("the view serialises");
    assert!(json.contains("\"fallback_available\":true"), "{json}");
}

#[test]
fn a_requirement_without_a_fallback_says_what_is_missing() {
    let mut recipe = recipe();
    recipe.requires.push(Requirement {
        build: "turboquant".into(),
        reason: "the tquant KV cache is only in the turboquant build".into(),
        upstream_fallback: Knobs::default(),
    });
    let need = recipe.view().requires.remove(0);
    assert!(!need.fallback_available, "{need:?}");
    assert!(
        need.words.contains("no upstream fallback"),
        "{}",
        need.words
    );
    assert!(need.words.contains("turboquant"), "{}", need.words);
}

#[test]
fn auto_fit_lowers_the_context_for_a_smaller_card_and_says_so() {
    let fitted = recipe().auto_fit(&hardware_with(16_384));
    assert!(fitted.fitted, "notes: {:?}", fitted.notes);
    assert_eq!(fitted.context, Some(4096));
    assert_eq!(fitted.knobs.context, Some(4096));
    let lowered = &fitted.lowered[0];
    assert_eq!(lowered.key, "context");
    assert_eq!(lowered.from, "8192");
    assert_eq!(lowered.to, "4096");
    let notes = fitted.notes.join("\n");
    for part in ["8192", "4096", "16384", "32768"] {
        assert!(notes.contains(part), "{part} missing from: {notes}");
    }
}

#[test]
fn auto_fit_keeps_what_fits_and_says_nothing_was_lowered() {
    let fitted = recipe().auto_fit(&hardware_with(65_536));
    assert!(fitted.fitted);
    assert_eq!(fitted.context, Some(8192));
    assert!(fitted.lowered.is_empty(), "{fitted:?}");
    assert!(
        fitted.notes.join("\n").contains("nothing is lowered"),
        "{fitted:?}"
    );
}

#[test]
fn auto_fit_says_so_when_nothing_is_measured() {
    // A recipe whose provenance states no card cannot be auto-fitted: the answer says which side
    // is silent, and it never invents a number.
    let text = recipe_text().replace("vram_mib = 32768\n", "");
    let no_card = parse(&text).expect("a provenance without a card size still parses");
    let fitted = no_card.auto_fit(&hardware_with(16_384));
    assert!(!fitted.fitted);
    assert_eq!(fitted.context, None);
    assert!(
        fitted.notes.join("\n").contains("no measured card"),
        "{fitted:?}"
    );
    // The same words when the machine has no GPU to measure against.
    let fitted = recipe().auto_fit(&HardwareInventory::default());
    assert!(!fitted.fitted);
    assert!(
        fitted.notes.join("\n").contains("no device memory"),
        "{fitted:?}"
    );
}

#[test]
fn provenance_is_carried_into_the_view() {
    let view = recipe().view();
    assert_eq!(view.provenance.measured_on, "2026-10-12");
    assert_eq!(view.provenance.hardware, "one 32 GB GPU");
    assert_eq!(view.provenance.backend_revision, "llama.cpp b11574");
    assert_eq!(
        view.provenance.method,
        "one 512-token prompt, 128 tokens out, three runs, the median taken"
    );
    assert_eq!(view.provenance.vram_mib, Some(32768));
    for part in ["2026-10-12", "one 32 GB GPU", "llama.cpp b11574", "median"] {
        assert!(
            view.provenance.line.contains(part),
            "{part} missing from {}",
            view.provenance.line
        );
    }
    let json = serde_json::to_value(&view).expect("the view serialises");
    assert_eq!(json["provenance"]["hardware"], "one 32 GB GPU", "{json}");
}

#[test]
fn a_measurement_is_labelled_as_a_measurement() {
    let measured = Recipe {
        status: RecipeStatus::Measured,
        ..recipe()
    };
    let view = measured.view();
    assert_eq!(view.measurement.kind, "measured");
    assert!(
        !view.measurement.guaranteed,
        "a measurement is never a guarantee"
    );
    assert!(
        view.measurement.label.contains("measured") && view.measurement.label.contains("not"),
        "{}",
        view.measurement.label
    );
    let example = recipe().view();
    assert_eq!(example.measurement.kind, "example");
    assert!(
        example.measurement.label.contains("not a measurement"),
        "{}",
        example.measurement.label
    );
    // A status a file does not state reads as an example, never as a measurement.
    let unstated = parse(&recipe_text().replace("status = \"example\"\n", "")).expect("parses");
    assert_eq!(unstated.status, RecipeStatus::Example);
}

#[test]
fn a_recipe_that_states_a_measurement_without_a_method_is_refused() {
    let text = recipe_text()
        .replace("status = \"example\"", "status = \"measured\"")
        .replace(
            "method = \"one 512-token prompt, 128 tokens out, three runs, the median taken\"",
            "method = \"\"",
        );
    let error = parse(&text).expect_err("a measurement needs the method behind it");
    assert!(
        matches!(error, TuningError::ProvenanceEmpty { .. }),
        "{error}"
    );
    // An unknown status word is the file's error, not a silent example.
    let text = recipe_text().replace("status = \"example\"", "status = \"promising\"");
    assert!(parse(&text).is_err(), "an unknown status is refused");
}

#[test]
fn the_recipe_files_of_the_repository_load_and_are_marked_as_examples() {
    // The shipped `recipes/` directory is the portable examples: two files, each an example, each
    // with provenance and at least one knob. It is read here, never written.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    let recipes = load_dir(&dir).expect("every shipped recipe file parses");
    assert_eq!(recipes.len(), 2, "recipes/ holds the two example files");
    for recipe in &recipes {
        assert_eq!(recipe.status, RecipeStatus::Example, "{}", recipe.id);
        assert!(
            recipe.summary.contains("example"),
            "{} says what it is",
            recipe.id
        );
        assert!(
            !recipe.knobs.entries().is_empty(),
            "{} states at least one knob",
            recipe.id
        );
        assert!(
            !recipe.view().provenance.line.is_empty(),
            "{} carries provenance into the view",
            recipe.id
        );
    }
}

#[test]
fn a_directory_is_read_file_by_file_in_name_order() {
    let temp = TempDir::new("recipes");
    let dir = temp.join("recipes");
    temp.write("recipes/b-second.toml", recipe_text().as_str());
    temp.write("recipes/a-first.toml", recipe_text().as_str());
    temp.write("recipes/README.md", b"not a recipe file");
    temp.write("recipes/notes.txt", b"not a recipe file");
    let recipes = load_dir(&dir).expect("the directory loads");
    assert_eq!(recipes.len(), 2, "only *.toml is a recipe");
    let broken = recipe_text().replace("context = 8192", "context = \"wide\"");
    temp.write("recipes/c-broken.toml", broken.as_str());
    let error = load_dir(&dir).expect_err("a file that does not parse is an error");
    assert!(
        error.to_string().contains("c-broken.toml"),
        "the error names the file: {error}"
    );
}

#[test]
fn a_directory_that_is_not_there_is_no_recipes() {
    let temp = TempDir::new("recipes");
    assert!(
        load_dir(&temp.join("absent"))
            .expect("an absent directory is no recipes")
            .is_empty()
    );
}

#[test]
fn a_recipe_with_an_unknown_key_is_refused() {
    for (section, key) in [
        ("[knobs]", "speculative"),
        ("[model]", "license"),
        ("[provenance]", "notes"),
    ] {
        let text = recipe_text().replace(
            &format!("{section}\n"),
            &format!("{section}\n{key} = \"mtp\"\n"),
        );
        assert_ne!(text, recipe_text(), "{section} is not in the fixture");
        let error = parse(&text).expect_err("a key the format does not have is refused");
        assert!(
            matches!(error, TuningError::Parse { .. }),
            "{section} {key}: {error}"
        );
    }
}

#[test]
fn a_recipe_must_name_a_public_model_reference() {
    let cases = [
        (
            "repo = \"example-org/Example-8B-Instruct-GGUF\"",
            "repo = \"Example-8B\"",
        ),
        (
            "repo = \"example-org/Example-8B-Instruct-GGUF\"",
            "repo = \"a/b/c\"",
        ),
        ("file = \"Example-8B-Instruct-Q4_K_M.gguf\"", "file = \"\""),
        ("backend = \"llama-cpp\"", "backend = \"not-a-backend\""),
        ("id = \"example-coding-fast\"", "id = \"my coding fast\""),
    ];
    for (from, to) in cases {
        let text = recipe_text().replace(from, to);
        assert_ne!(text, recipe_text(), "{to} is not in the fixture");
        assert!(parse(&text).is_err(), "{to} is refused");
    }
}

#[test]
fn the_view_lists_every_knob_the_recipe_states() {
    let view = recipe().view();
    let listed = view
        .knobs
        .iter()
        .map(|knob| (knob.key.as_str(), knob.value.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        vec![
            ("context", "8192"),
            ("gpu_layers", "all"),
            ("parallel", "2"),
            ("batch", "512"),
            ("threads", "8"),
            ("kv_cache", "q8_0"),
            ("reasoning_budget", "0"),
            ("temperature", "0.6"),
        ]
    );
    assert_eq!(view.model, "example-org/Example-8B-Instruct-GGUF");
    assert_eq!(view.file, "Example-8B-Instruct-Q4_K_M.gguf");
    assert_eq!(view.quant, "Q4_K_M");
    assert_eq!(view.backend, "llama-cpp");
    assert_eq!(view.build, "b11574");
    assert_eq!(view.flavour, "vulkan");
    assert_eq!(view.id, "example-coding-fast");
}
