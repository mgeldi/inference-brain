//! The warnings of the profile preview that read the model file (R-02, R-10), written once by the
//! library and read by the window's own schemas and its fixture (T-093, Task 26).
//!
//! `profile_preview` judges the launch against the GGUF it names and answers `PlanWarning`s. The
//! fixture API cannot read a model file, so it states warnings of its own for the invented models;
//! those must be the words the library writes, not a paraphrase of them. This module builds two
//! real previews — a cache type whose block does not divide the head of the file, and MTP asked of
//! a file with no MTP head — and writes their warnings to `desktop/ui/src/api/wire/warnings.json`,
//! compared with that file and parsed by `warningsWire.test.ts` (`desktop/ui/src/api/__tests__`),
//! which holds the fixture's warnings to the same words. A rule whose words change fails here until
//! the file is regenerated (`cargo test --locked regenerate_warnings_wire -- --ignored`), and the
//! file then fails the fixture until it agrees. R-09 is not evaluated by the library
//! (`docs/architecture.md`), so no document states it.
use super::preview::{KnobEdit, MachineMemory, PreviewSource, profile_preview};
use crate::testkit::gguf::{Gguf, UINT8};
use crate::testkit::{TempDir, toml_path};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/warnings.json")
}

const CATALOG: &str = r#"schema = 2

[settings]
default_model = "narrow"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = @PROGRAM@

[presets.balanced]
args = []

[[models]]
key = "narrow"
file = "narrow.gguf"
alias = "narrow"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]
"#;

/// The catalog and two small files in a temporary directory: `narrow.gguf` states an attention
/// head of 80 values, and `plain.gguf` states one tensor and no MTP head.
struct Case {
    _dir: TempDir,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("desktop-warning-wire");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace(
                "@PROGRAM@",
                &toml_path(&dir.join("bin").join("llama-server")),
            );
        dir.write(
            "models/narrow.gguf",
            Gguf::new()
                .number("llama.context_length", 32_768)
                .number("llama.attention.key_length", 80)
                .number("llama.attention.value_length", 80)
                .tail(vec![7u8; 1_048_576])
                .bytes(),
        );
        dir.write(
            "models/plain.gguf",
            Gguf::new()
                .number("llama.context_length", 32_768)
                .tensor("blk.0.attn_q.weight", &[80], UINT8, 0)
                .tail(vec![7u8; 1_048_576])
                .bytes(),
        );
        let catalog = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(24_000),
            gpu_free_mib: Some(24_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(60_000),
            ram_free_mib: Some(50_000),
        };
        Self {
            _dir: dir,
            source: PreviewSource::new(&catalog, machine),
        }
    }

    /// The warnings of the preview of `model` with `edits` staged, as the window reads them.
    fn warnings(&self, model: &str, edits: &[(&str, &str)]) -> Value {
        let staged: Vec<KnobEdit> = edits
            .iter()
            .map(|(field, value)| KnobEdit::new(*field, *value))
            .collect();
        let preview = profile_preview(&self.source, model, &staged).expect("the row previews");
        serde_json::to_value(preview.warnings).expect("warnings serialise")
    }
}

/// What the window must read: each case names the row, the edits staged and the warnings the real
/// preview answers.
fn warnings_wire() -> Value {
    let case = Case::new();
    let cache = [("kv.k", "q8_0"), ("kv.v", "q8_0")];
    let mtp = [("speculative.mode", "mtp")];
    let cases = [
        ("r02_cache_block_over_a_narrow_head", "narrow", &cache[..]),
        ("r10_mtp_from_a_file_with_no_head", "plain", &mtp[..]),
        ("no_edit_no_warning", "narrow", &[][..]),
    ];
    let written: Vec<Value> = cases
        .iter()
        .map(|(id, model, edits)| {
            json!({
                "id": id,
                "model": model,
                "edits": edits.iter().map(|(field, value)| json!({"field": field, "value": value})).collect::<Vec<_>>(),
                "warnings": case.warnings(model, edits),
            })
        })
        .collect();
    json!({ "cases": written })
}

#[test]
fn the_warnings_wire_file_is_what_the_library_writes() {
    let text = std::fs::read_to_string(wire_path()).expect("read the wire file");
    let written: Value = serde_json::from_str(&text).expect("parse the wire file");
    assert_eq!(
        written,
        warnings_wire(),
        "desktop/ui/src/api/wire/warnings.json is not what the library writes: run \
         `cargo test --locked regenerate_warnings_wire -- --ignored`, read the diff, and make the \
         fixture's warnings agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/warnings.json from the library"]
fn regenerate_warnings_wire() {
    let mut text = serde_json::to_string_pretty(&warnings_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn each_rule_that_reads_the_file_states_itself_once_and_a_plain_launch_states_none() {
    let wire = warnings_wire();
    let rules = |id: &str| -> Vec<String> {
        wire["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .find(|case| case["id"] == id)
            .and_then(|case| case["warnings"].as_array())
            .expect("a case")
            .iter()
            .map(|warning| warning["rule"].as_str().expect("a rule").to_owned())
            .collect()
    };
    assert_eq!(rules("r02_cache_block_over_a_narrow_head"), ["R-02"]);
    assert_eq!(rules("r10_mtp_from_a_file_with_no_head"), ["R-10"]);
    assert!(rules("no_edit_no_warning").is_empty());
}
