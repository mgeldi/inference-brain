//! What the library says of the model page of one row of every engine: the states of the knobs the
//! page reads (the memory, the thinking), the longest memory the model's own header states and the
//! way each knob is held. `desktop/ui/src/api/wire/engine-previews.json` is compared with what the
//! library answers now and parsed by `engineWire.test.ts`, which draws the page over it, so a knob
//! an engine declares and the page greys out (or the other way round) fails there. A changed
//! declaration fails here until the file is regenerated
//! (`cargo test --locked regenerate_engine_previews_wire -- --ignored`). Nothing in it names a path
//! of the machine that wrote it: the command, the ladder, the raw arguments and the warnings, which
//! do, are left out.

use super::preview::{MachineMemory, PreviewSource, ProfilePreview, profile_preview};
use crate::backend_kind::BackendKind;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/engine-previews.json")
}

const MIB: usize = 1_048_576;

/// One row of one engine, as the catalog states it: the files it names under `models/` and the
/// pieces of its catalog text. `@MODELS@`, `@PROGRAM@` and `@RUNTIME@` stand for paths of the
/// fixture, as TOML values.
struct Row {
    kind: BackendKind,
    /// The row's `file`.
    file: &'static str,
    context: u32,
    /// The row's own arguments, as TOML array items.
    args: &'static str,
    /// Further keys of the row.
    extra: &'static str,
    files: Vec<(&'static str, Vec<u8>)>,
}

fn skeleton(context: u64) -> Vec<u8> {
    Gguf::new()
        .number("qwen35.context_length", context)
        .number("qwen35.attention.key_length", 256)
        .number("qwen35.attention.value_length", 256)
        .tail(vec![7u8; MIB])
        .bytes()
}

const FOLDER_CONFIG: &str = r#"{"num_hidden_layers": 8, "num_attention_heads": 8,
  "num_key_value_heads": 2, "hidden_size": 512, "max_position_embeddings": 40960}"#;

/// The rows: one per engine, each the shape a catalog written by the setup has for that engine.
fn rows() -> Vec<Row> {
    vec![
        Row {
            kind: BackendKind::LlamaCpp,
            file: "plain.gguf",
            context: 8_192,
            args: r#""-ngl", "99""#,
            extra: "",
            files: vec![("plain.gguf", skeleton(32_768))],
        },
        Row {
            kind: BackendKind::Vllm,
            file: "vllm-folder",
            context: 8_192,
            args: "",
            extra: "",
            files: vec![("vllm-folder/config.json", FOLDER_CONFIG.as_bytes().to_vec())],
        },
        Row {
            kind: BackendKind::NInfer,
            file: "plain.ninfer",
            context: 8_192,
            args: "",
            extra: "",
            files: vec![("plain.ninfer", vec![7u8; MIB])],
        },
        Row {
            kind: BackendKind::FreeToken,
            file: "freetoken-folder",
            context: 8_192,
            args: "",
            extra: "",
            files: vec![(
                "freetoken-folder/config.json",
                FOLDER_CONFIG.as_bytes().to_vec(),
            )],
        },
        Row {
            // The one pack file of Basalt: nothing beside it, and no header this product reads.
            kind: BackendKind::Basalt,
            file: "Basalt-27B.basalt",
            context: 8_192,
            args: r#""--kv", "int8", "--parallel", "2""#,
            extra: "",
            files: vec![("Basalt-27B.basalt", vec![7u8; MIB])],
        },
        Row {
            kind: BackendKind::Edge0,
            file: "Edge0-145B-q3k",
            context: 131_072,
            args: r#""--model-option", "du=q8", "--model-option", "ple-io=direct", "--strata-arg", "--vram-reserve-mib", "--strata-arg", "4096""#,
            extra: "",
            files: vec![("Edge0-145B-q3k/model-skeleton.gguf", skeleton(262_144))],
        },
    ]
}

fn machine() -> MachineMemory {
    MachineMemory {
        gpu_total_mib: Some(32_000),
        gpu_free_mib: Some(30_000),
        gpu_held_by_model_mib: Some(0),
        ram_total_mib: Some(64_000),
        ram_free_mib: Some(50_000),
    }
}

/// The catalog text of `row`, and the files it names written under `dir`.
fn catalog_of(dir: &TempDir, row: &Row) -> PathBuf {
    let id = row.kind.as_str();
    for (file, bytes) in &row.files {
        dir.write(format!("models/{file}"), bytes);
    }
    let text = format!(
        "schema = 2\n\n[settings]\ndefault_model = \"row\"\ndefault_preset = \"balanced\"\n\
         default_port = 18081\nmodel_dir = {}\nprompt_cache = false\n\n\
         [backends.{id}]\nkind = \"{id}\"\nprogram = {}\n\n[presets.balanced]\nargs = []\n\n\
         [[models]]\nkey = \"row\"\nfile = \"{}\"\nalias = \"row\"\npurpose = \"test\"\n\
         context = {}\nquant = \"Q4\"\nkv = \"f16\"\nbackend = \"{id}\"\nbackend_kind = \"{id}\"\n\
         backend_runtime = \"{id}\"\nhint = \"test\"\n{}args = [{}]\n",
        toml_path(&dir.join("models")),
        toml_path(&dir.join("bin").join("program")),
        row.file,
        row.context,
        row.extra,
        row.args,
    );
    dir.write("catalog.toml", text.as_bytes())
}

/// The preview of `row`, reduced to what names no path of this machine.
fn scrubbed(preview: &ProfilePreview) -> Value {
    let mut value = serde_json::to_value(preview).expect("a preview serialises");
    let document = value.as_object_mut().expect("a preview is an object");
    for key in ["effective_args", "precedence", "untyped_args", "warnings"] {
        document.insert(key.to_owned(), json!([]));
    }
    // The revision is a hash of the catalog text, which holds the fixture's directory.
    document.insert("catalog_revision".to_owned(), json!("fixture"));
    // The options a row passes on to the engine as they are carry paths and have no control.
    let kept: Vec<Value> = preview
        .knobs
        .iter()
        .filter(|knob| knob.knob != "passthrough")
        .map(|knob| serde_json::to_value(knob).expect("a knob serialises"))
        .collect();
    document.insert("knobs".to_owned(), Value::Array(kept));
    value
}

fn engine_previews() -> Value {
    let mut engines = serde_json::Map::new();
    for row in rows() {
        let dir = TempDir::new("desktop-engine-previews");
        let catalog = catalog_of(&dir, &row);
        let source = PreviewSource::new(&catalog, machine());
        let preview = profile_preview(&source, "row", &[])
            .unwrap_or_else(|error| panic!("{}: {error}", row.kind.as_str()));
        engines.insert(row.kind.as_str().to_owned(), scrubbed(&preview));
    }
    for (kind, preview) in other_engines() {
        engines.insert(kind.as_str().to_owned(), preview);
    }
    Value::Object(engines)
}

/// The two engines whose launch needs a runtime of files: Strata and PolyStrata, on the fixtures
/// the adapters' own tests use.
fn other_engines() -> Vec<(BackendKind, Value)> {
    vec![
        (
            BackendKind::Strata,
            scrubbed(&super::preview_strata_tests::strata_row_preview()),
        ),
        (
            BackendKind::PolyStrata,
            scrubbed(&super::preview_strata_tests::polystrata_row_preview()),
        ),
    ]
}

fn wire() -> Value {
    json!({ "engines": engine_previews() })
}

#[test]
fn the_engine_previews_wire_file_is_what_the_library_writes() {
    let text = std::fs::read_to_string(wire_path()).expect("read the wire file");
    let written: Value = serde_json::from_str(&text).expect("parse the wire file");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/engine-previews.json is not what the library writes: run \
         `cargo test --locked regenerate_engine_previews_wire -- --ignored`, read the diff, and \
         make the window's schemas and tests agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/engine-previews.json from the library"]
fn regenerate_engine_previews_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_wire_names_no_path_of_this_machine() {
    let text = wire().to_string();
    let temp = std::env::temp_dir().to_string_lossy().into_owned();
    assert!(!text.contains(&temp), "{text}");
}

/// The knob `name` of the engine `kind` in the wire.
fn knob(kind: BackendKind, name: &str) -> Value {
    let wire = wire();
    wire["engines"][kind.as_str()]["knobs"]
        .as_array()
        .and_then(|knobs| knobs.iter().find(|knob| knob["name"] == name))
        .cloned()
        .unwrap_or_else(|| panic!("{} has no knob `{name}`", kind.as_str()))
}

#[test]
fn the_memory_is_an_editable_knob_on_every_engine() {
    for kind in BackendKind::ALL {
        let memory = knob(kind, "context_per_slot");
        assert_eq!(
            memory["gate"]["state"],
            "editable",
            "{}: {memory}",
            kind.as_str()
        );
    }
}

#[test]
fn a_model_that_states_its_length_in_its_header_bounds_the_memory() {
    let wire = wire();
    let ceiling =
        |kind: BackendKind| wire["engines"][kind.as_str()]["max_context"]["tokens"].clone();
    assert_eq!(ceiling(BackendKind::LlamaCpp), 32_768);
    // A Hugging Face folder states it in its `config.json`, an Edge0 folder in its skeleton.
    assert_eq!(ceiling(BackendKind::Vllm), 40_960);
    assert_eq!(ceiling(BackendKind::FreeToken), 40_960);
    assert_eq!(ceiling(BackendKind::Edge0), 262_144);
    // A `.basalt` pack holds its own metadata in a form no code of ours reads: the page has no
    // length the file states, only the row's, so the memory control is bounded by nothing.
    assert_eq!(ceiling(BackendKind::Basalt), Value::Null);
}

#[test]
fn the_thinking_is_a_knob_where_the_engine_has_a_start_setting_for_it() {
    for (kind, fields) in [
        (BackendKind::LlamaCpp, json!(["mode"])),
        (BackendKind::Vllm, json!(["mode"])),
        (BackendKind::NInfer, json!(["mode"])),
        (BackendKind::Strata, json!(["effort"])),
        (BackendKind::PolyStrata, json!(["effort"])),
        (BackendKind::Edge0, json!(["effort"])),
        (BackendKind::Basalt, json!(["effort"])),
    ] {
        let thinking = knob(kind, "reasoning.mode");
        assert_eq!(thinking["gate"]["state"], "editable", "{}", kind.as_str());
        assert_eq!(thinking["fields"], fields, "{}", kind.as_str());
    }
    let wire = wire();
    // FreeToken's `ft serve` has no option for the thinking: nothing is declared for the page.
    let knobs = wire["engines"]["freetoken"]["knobs"].as_array().unwrap();
    assert!(knobs.iter().all(|knob| knob["name"] != "reasoning.mode"));
}
