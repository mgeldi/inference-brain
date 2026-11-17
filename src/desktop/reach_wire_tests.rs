//! The wire of `context_reach`, the member of the profile preview that tells the Memory slider how
//! far a row's memory may reach: five answers and one request, in
//! `desktop/ui/src/api/wire/reach.json`. Each answer is what the library says over a synthetic
//! row (a Swift 1.5 row with no rope words, one with the owner's `yarn` words, one with words
//! nobody manages, a model of no family, a model whose own length is a million tokens), so the
//! window's schema and tests are written against what the library really answers, and the request
//! is the object form the preview command takes (`preview_edits`). A changed answer fails here
//! until the file is regenerated (`cargo test --locked regenerate_reach_wire -- --ignored`).

use super::preview_edits::StagedEdits;
use super::preview_reach::{
    ContextReach, ReachBasis, ReachCompanion, ReachExtension, ReachFamily, ReachMethod, ReachRow,
    ReachStop,
};
use super::preview_reach_tests::{RAW_WINDOW, anonymous, case, glm, swift};
use super::preview_strata_tests::polystrata_preview;
use crate::profile_edit::KnobEdit;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/reach.json")
}

const MAKER_SOURCE: &str = "https://huggingface.co/Qwen/Qwen3.8-Flash-Next";

fn flash() -> Option<ReachFamily> {
    Some(ReachFamily {
        id: "qwen3.8-flash-next".to_owned(),
        label: "Qwen3.8 Flash Next".to_owned(),
        extends: true,
    })
}

fn extension(companions: Vec<ReachCompanion>) -> ReachExtension {
    ReachExtension {
        method: ReachMethod::Yarn,
        original_context: 262_144,
        max_tokens: 1_048_576,
        stops: vec![
            ReachStop {
                tokens: 524_288,
                scale: "2".to_owned(),
            },
            ReachStop {
                tokens: 1_048_576,
                scale: "4".to_owned(),
            },
        ],
        basis: ReachBasis::Maker,
        scale_stated: true,
        source: MAKER_SOURCE.to_owned(),
        companions,
    }
}

/// A Swift 1.5 row with no rope words: the offer, with the cache window the row lacks.
fn offered() -> ContextReach {
    ContextReach {
        trained_tokens: 262_144,
        row: ReachRow::None,
        family: flash(),
        extension: Some(extension(vec![ReachCompanion {
            field: "kv_resident".to_owned(),
            value: "32768".to_owned(),
        }])),
    }
}

/// The owner's row: `yarn`, scale 2, original 262144, and the window stated: exactly what the
/// slider writes.
fn managed() -> ContextReach {
    ContextReach {
        row: ReachRow::Managed,
        extension: Some(extension(Vec::new())),
        ..offered()
    }
}

/// Words nobody manages (an original length that is not the model's): no extension.
fn custom() -> ContextReach {
    ContextReach {
        row: ReachRow::Custom,
        extension: None,
        ..offered()
    }
}

/// A model of no family.
fn unlisted() -> ContextReach {
    ContextReach {
        family: None,
        extension: None,
        ..offered()
    }
}

/// A Qwen3 file on an engine the table does not list for it: the makers' reach is documented
/// (`extends`), this engine offers none of it.
fn engine_only() -> ContextReach {
    ContextReach {
        trained_tokens: 40_960,
        row: ReachRow::None,
        family: Some(ReachFamily {
            id: "qwen3-dense".to_owned(),
            label: "Qwen3 4B, 8B, 14B and 32B".to_owned(),
            extends: true,
        }),
        extension: None,
    }
}

/// A model whose own length is a million tokens (GLM 5.3 Flash).
fn native() -> ContextReach {
    ContextReach {
        trained_tokens: 1_048_576,
        row: ReachRow::None,
        family: Some(ReachFamily {
            id: "glm-5.3-flash".to_owned(),
            label: "GLM 5.3 Flash".to_owned(),
            extends: false,
        }),
        extension: None,
    }
}

fn edits() -> StagedEdits {
    StagedEdits {
        set: vec![KnobEdit::new("context_per_slot", "262144")],
        unset: ["rope.scale", "rope.original_context", "rope.scaling"]
            .map(str::to_owned)
            .to_vec(),
    }
}

fn wire() -> Value {
    json!({
        "offered": offered(),
        "managed": managed(),
        "custom": custom(),
        "unlisted": unlisted(),
        "engine_only": engine_only(),
        "native": native(),
        "edits": edits(),
    })
}

#[test]
fn the_reach_wire_file_is_what_the_library_writes() {
    let text = std::fs::read_to_string(wire_path()).expect("read the wire file");
    let written: Value = serde_json::from_str(&text).expect("parse the wire file");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/reach.json is not what the library writes: run \
         `cargo test --locked regenerate_reach_wire -- --ignored`, read the diff, and make the \
         window's schemas and tests agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/reach.json from the library"]
fn regenerate_reach_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_documents_are_what_the_preview_answers_over_the_rows_they_stand_for() {
    let answer = |header: &crate::testkit::Gguf, window: &str, key: &str| {
        case(header, window)
            .try_preview(key, &[])
            .expect("the row previews")
            .context_reach
            .expect("the file states a length")
    };
    assert_eq!(answer(&swift(), "", "plain"), offered());
    assert_eq!(answer(&swift(), RAW_WINDOW, "half"), managed());
    assert_eq!(answer(&swift(), RAW_WINDOW, "short-start"), custom());
    assert_eq!(answer(&anonymous(), "", "plain"), unlisted());
    let qwen3 = crate::testkit::Gguf::new()
        .string("general.architecture", "qwen3")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/Qwen/Qwen3-4B",
        )
        .number("qwen3.context_length", 40_960);
    assert_eq!(answer(&qwen3, "", "plain"), engine_only());
    assert_eq!(
        polystrata_preview(1_048_576, Some(glm().bytes()))
            .context_reach
            .expect("the file states a length"),
        native()
    );
}

#[test]
fn the_members_are_the_ones_the_design_names_and_no_other() {
    let wire = wire();
    let keys = |value: &Value| {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys(&wire),
        [
            "custom",
            "edits",
            "engine_only",
            "managed",
            "native",
            "offered",
            "unlisted"
        ]
    );
    assert_eq!(
        keys(&wire["offered"]),
        ["extension", "family", "row", "trained_tokens"]
    );
    assert_eq!(keys(&wire["offered"]["family"]), ["extends", "id", "label"]);
    assert_eq!(
        keys(&wire["offered"]["extension"]),
        [
            "basis",
            "companions",
            "max_tokens",
            "method",
            "original_context",
            "scale_stated",
            "source",
            "stops"
        ]
    );
    assert_eq!(wire["engine_only"]["family"]["extends"], true);
    assert_eq!(wire["engine_only"]["extension"], Value::Null);
    assert_eq!(
        wire["custom"]["extension"],
        Value::Null,
        "present and null, not left out"
    );
    assert_eq!(wire["unlisted"]["family"], Value::Null);
    assert_eq!(
        wire["offered"]["extension"]["stops"][1],
        json!({ "tokens": 1_048_576, "scale": "4" })
    );
    assert_eq!(wire["offered"]["extension"]["method"], "yarn");
    assert_eq!(wire["managed"]["extension"]["companions"], json!([]));
}

#[test]
fn the_request_is_the_object_form_the_preview_command_reads() {
    let wire = wire();
    let read: StagedEdits = serde_json::from_value(wire["edits"].clone()).expect("the object form");
    assert_eq!(read, edits());
    assert_eq!(
        wire["edits"],
        json!({
            "set": [{ "field": "context_per_slot", "value": "262144" }],
            "unset": ["rope.scale", "rope.original_context", "rope.scaling"]
        })
    );
}
