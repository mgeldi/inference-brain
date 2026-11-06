//! What the shell writes for the Expert view, written once by the library and read by the window's
//! own schemas (T-09U): the facts behind the options of a model and the parts of a preview over raw
//! arguments that are being typed. `desktop/ui/src/api/wire/expert.json` is compared with what the
//! library answers now and parsed by `expertWire.test.ts`, which holds the fixture's words to the
//! same shapes. A renamed word or a changed lock fails here until the file is regenerated
//! (`cargo test --locked regenerate_expert_wire -- --ignored`), and the file then fails the window's
//! tests until its schemas agree. Nothing in it names a path of the machine that wrote it.

use super::facts::{ProfileFacts, profile_facts};
use super::facts_tests::{ANSWERS_AT_ONCE, Case, MIB, WANTS_THINKING, gguf, row};
use super::preview::{
    KnobEdit, MachineMemory, PreviewSource, profile_preview, profile_preview_over,
};
use crate::testkit::gguf::{Gguf, UINT8};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/expert.json")
}

/// A catalog of three rows on two llama.cpp builds: one with the TurboQuant types and one without.
fn case() -> Case {
    let headed = Gguf::new()
        .number("llama.context_length", 32_768)
        .number("llama.block_count", 48)
        .number("llama.attention.key_length", 80)
        .number("llama.attention.value_length", 80)
        .string("tokenizer.chat_template", WANTS_THINKING)
        .tensor("blk.47.nextn.eh_proj.weight", &[8], UINT8, 0)
        .tail(vec![7u8; 4 * MIB])
        .bytes();
    // The smaller file states a template that speaks of no thinking, so the window sees the
    // difference between "does not think" (a template was read) and "cannot tell" (none was).
    let plain = Gguf::new()
        .number("llama.context_length", 8_192)
        .number("llama.block_count", 12)
        .string("tokenizer.chat_template", ANSWERS_AT_ONCE)
        .tail(vec![7u8; MIB])
        .bytes();
    let rows = format!(
        "{}{}",
        row(
            "alpha",
            "plain",
            "mmproj = \"mmproj.gguf\"\nruntime_mode_profile = \"qwen\"\n"
        ),
        row("small", "plain", "")
    );
    Case::new(
        "desktop-expert-wire",
        &rows,
        &[
            ("alpha.gguf", headed),
            ("small.gguf", plain),
            ("mmproj.gguf", gguf(4, 2 * MIB)),
        ],
    )
}

/// A catalog whose only row (`alpha`, the catalog's default) runs on a build whose program is gone:
/// nothing the files say can be read.
fn lost_build_case() -> Case {
    let case = Case::new(
        "desktop-expert-wire-lost",
        &row("alpha", "plain", ""),
        &[("alpha.gguf", gguf(12, MIB))],
    );
    std::fs::remove_file(case.dir.join("plain/llama-server")).expect("the program goes");
    case
}

fn facts_of(case: &Case, key: &str) -> Value {
    let facts: ProfileFacts = profile_facts(&case.catalog, key).expect("the row has facts");
    serde_json::to_value(facts).expect("facts serialise")
}

/// The preview of `alpha` over the raw arguments being typed, reduced to the parts that name no path.
fn typed_preview(case: &Case) -> Value {
    let machine = MachineMemory {
        gpu_total_mib: Some(24_000),
        gpu_free_mib: Some(24_000),
        gpu_held_by_model_mib: Some(0),
        ram_total_mib: Some(60_000),
        ram_free_mib: Some(50_000),
    };
    let source = PreviewSource::new(&case.catalog, machine);
    let saved = profile_preview(&source, "alpha", &[]).expect("the saved row");
    let typed: Vec<String> = [
        "-ngl",
        "99",
        "-ctk",
        "q8_0",
        "--jinja",
        "--chat-template-file",
        "qwen.jinja",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    let edits = [KnobEdit::new("kv.k", "q4_0")];
    let over = profile_preview_over(&source, "alpha", &edits, Some(&typed)).expect("the typed row");
    json!({
        "saved_untyped_args": saved.untyped_args,
        "typed_args": typed,
        "edits": [{"field": "kv.k", "value": "q4_0"}],
        "untyped_args": over.untyped_args,
        "lift_required": over.lift_required,
        "warnings": over.warnings,
    })
}

fn expert_wire() -> Value {
    let case = case();
    json!({
        "facts": {
            "alpha": facts_of(&case, "alpha"),
            "small": facts_of(&case, "small"),
            "lost": facts_of(&lost_build_case(), "alpha"),
        },
        "preview": typed_preview(&case),
    })
}

#[test]
fn the_expert_wire_file_is_what_the_library_writes() {
    let text = std::fs::read_to_string(wire_path()).expect("read the wire file");
    let written: Value = serde_json::from_str(&text).expect("parse the wire file");
    assert_eq!(
        written,
        expert_wire(),
        "desktop/ui/src/api/wire/expert.json is not what the library writes: run \
         `cargo test --locked regenerate_expert_wire -- --ignored`, read the diff, and make the \
         window's schemas and the fixture agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/expert.json from the library"]
fn regenerate_expert_wire() {
    let mut text = serde_json::to_string_pretty(&expert_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_wire_names_no_path_of_this_machine() {
    let text = expert_wire().to_string();
    let temp = std::env::temp_dir().to_string_lossy().into_owned();
    assert!(!text.contains(&temp), "{text}");
}

#[test]
fn the_facts_say_what_the_files_and_the_builds_say() {
    let facts = expert_wire()["facts"]["alpha"].clone();
    assert_eq!(facts["layers"], 48);
    assert_eq!(facts["mtp_head"], true);
    // The file's own chat template asks the model to reason before it answers.
    assert_eq!(facts["thinks"], true);
    assert_eq!(
        expert_wire()["facts"]["small"]["thinks"],
        false,
        "a template that was read and speaks of neither word says the model does not think"
    );
    assert_eq!(
        expert_wire()["facts"]["lost"]["thinks"],
        Value::Null,
        "a file that states no template is unknown, never \"does not think\""
    );
    assert_eq!(facts["projector"]["file"], "mmproj.gguf");
    let turbo = facts["options"]
        .as_array()
        .expect("options")
        .iter()
        .find(|option| option["field"] == "kv.k" && option["value"] == "turbo3")
        .expect("turbo3 is listed")
        .clone();
    assert_eq!(
        turbo["lock"],
        json!({"code": "needs_build", "build": "turbo"})
    );
    assert_eq!(facts["draft_model"], json!({"code": "unknown"}));
    assert!(
        facts["sampling_sets"]
            .as_array()
            .is_some_and(|sets| !sets.is_empty()),
        "{facts}"
    );
}

#[test]
fn a_build_that_cannot_be_read_writes_cannot_tell_for_what_needs_it() {
    let facts = expert_wire()["facts"]["lost"].clone();
    let lock_of = |value: &str| {
        facts["options"]
            .as_array()
            .expect("options")
            .iter()
            .find(|option| option["field"] == "kv.k" && option["value"] == value)
            .unwrap_or_else(|| panic!("{value} is listed: {facts}"))["lock"]
            .clone()
    };
    assert_eq!(lock_of("turbo3"), json!({"code": "unknown"}));
    assert_eq!(lock_of("q8_0"), Value::Null);
}
