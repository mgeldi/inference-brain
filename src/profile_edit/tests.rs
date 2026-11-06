//! The shared typed edit path of `apply`, on small catalog texts: a schema-2 catalog takes the
//! edits through the lift and keeps the file's comments and framing; a schema-1 catalog is
//! refused naming the migration; the refusals (unknown model, unknown field, a lift that cannot
//! move the arguments) write nothing. The text is what the service and the preview consume; the
//! file doors are tested in `product::service` and `desktop::preview`.

use super::{
    KnobEdit, ProfileEditError, apply, catalog_revision, require_effect, require_schema_2,
};
use crate::config::parse_config;
use crate::config::schema_v2::{ReasoningMode, SpeculativeMode, VisionProjector};
use crate::config_edit::ConfigEditError;

/// A schema-2 catalog with one llama.cpp row that states its KV type raw, with comments and the
/// row's own formatting to keep.
fn schema_two() -> String {
    r#"# the catalog
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = "models"
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/server"

[presets.balanced]
args = []

# the model row
[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-t", "4", "-ctk", "q8_0"] # keep this comment
"#
    .to_owned()
}

/// The same file as the v1 form: no `schema` key.
fn schema_one() -> String {
    schema_two().replace("schema = 2\n\n", "")
}

fn edits(fields: &[(&str, &str)]) -> Vec<KnobEdit> {
    fields
        .iter()
        .map(|(field, value)| KnobEdit::new(*field, *value))
        .collect()
}

/// The preset bundle (task 11's words): the KV types and speculation; vision and thinking are the
/// two typed knobs the Simple view offers next to it.
fn preset_vision_thinking() -> Vec<KnobEdit> {
    edits(&[
        ("kv.k", "q8_0"),
        ("kv.v", "q8_0"),
        ("speculative.mode", "mtp"),
        ("speculative.depth", "4"),
        ("reasoning.mode", "on"),
        ("vision.projector", "off"),
    ])
}

#[test]
fn a_schema_two_catalog_takes_preset_vision_and_thinking_through_the_lift() {
    let applied =
        apply(&schema_two(), "alpha", &preset_vision_thinking()).expect("the edit applies");

    let config = parse_config(&applied.text).expect("the edited catalog loads");
    let row = config
        .models
        .iter()
        .find(|row| row.key == "alpha")
        .expect("the row is there");
    let profile = row
        .profile
        .clone()
        .expect("the row now has a typed profile");
    assert_eq!(
        profile
            .speculative
            .map(|speculative| (speculative.mode, speculative.depth)),
        Some((Some(SpeculativeMode::Mtp), Some(4)))
    );
    assert_eq!(
        profile.reasoning.and_then(|reasoning| reasoning.mode),
        Some(ReasoningMode::On)
    );
    assert_eq!(
        profile.vision.and_then(|vision| vision.projector),
        Some(VisionProjector::Off)
    );
    let kv = profile.kv.expect("the preset states the KV types");
    match kv {
        crate::config::schema_v2::KvPrecision::Pair(pair) => {
            assert_eq!(
                (pair.k.as_deref(), pair.v.as_deref()),
                (Some("q8_0"), Some("q8_0"))
            );
        }
        other => panic!("the preset writes a pair of KV types, got {other:?}"),
    }
    assert!(
        applied.text != schema_two(),
        "the text is not the file as it was"
    );
    assert!(
        row.args.iter().all(|arg| arg != "-ctk"),
        "the raw KV type the lift took over leaves `args`: {:?}",
        row.args
    );
    assert!(
        applied.lifted.iter().any(|moved| moved.starts_with("-ctk")),
        "the account names what left `args`: {:?}",
        applied.lifted
    );
}

#[test]
fn the_edit_keeps_the_comments_the_spacing_and_every_line_outside_the_row() {
    let original = schema_two();
    let applied = apply(&original, "alpha", &preset_vision_thinking()).expect("the edit applies");

    assert!(
        applied.text.contains("# the catalog"),
        "the top comment stays: {}",
        applied.text
    );
    assert!(
        applied.text.contains("# the model row"),
        "the row's own comment stays: {}",
        applied.text
    );
    assert!(
        applied.text.contains("# keep this comment"),
        "the comment beside `args` stays: {}",
        applied.text
    );
    let head = "[[models]]";
    assert_eq!(
        applied.text.split_once(head).map(|before| before.0),
        original.split_once(head).map(|before| before.0),
        "every byte above the edited row is the file's own"
    );
    assert!(
        applied.text.contains("model_dir = \"models\"")
            && applied.text.contains("prompt_cache = false"),
        "the settings table is untouched: {}",
        applied.text
    );
}

#[test]
fn a_schema_one_catalog_is_refused_naming_the_migration() {
    let error = apply(&schema_one(), "alpha", &preset_vision_thinking())
        .err()
        .expect("a typed profile edit of a v1 file is refused");

    assert!(
        matches!(error, ProfileEditError::NeedsMigration),
        "the refusal is the migration's: {error}"
    );
    let words = error.to_string();
    assert!(words.contains("ib migrate"), "{words}");
    assert!(words.contains("v1"), "{words}");
}

#[test]
fn an_explicit_schema_one_number_is_refused_by_the_loader_and_writes_nothing() {
    let text = schema_two().replace("schema = 2", "schema = 1");

    let error = apply(&text, "alpha", &edits(&[("reasoning.mode", "on")]))
        .err()
        .expect("the loader refuses a version it does not read");

    assert!(
        matches!(error, ProfileEditError::Config(_)),
        "the loader's own refusal: {error}"
    );
    assert!(error.to_string().contains("schema"), "{error}");
}

#[test]
fn an_edit_of_an_unregistered_key_names_the_key() {
    let error = apply(&schema_two(), "beta", &edits(&[("reasoning.mode", "on")]))
        .err()
        .expect("the key names no row");

    assert!(
        matches!(&error, ProfileEditError::ModelNotRegistered { model } if model == "beta"),
        "{error}"
    );
}

#[test]
fn an_unknown_field_names_the_fields_of_the_engine() {
    let error = apply(&schema_two(), "alpha", &edits(&[("no.such_field", "1")]))
        .err()
        .expect("the engine declares no such field");

    match error {
        ProfileEditError::UnknownField {
            model,
            field,
            engine,
            known,
        } => {
            assert_eq!(
                (model.as_str(), field.as_str(), engine),
                ("alpha", "no.such_field", "llama-cpp")
            );
            assert!(
                known.contains("speculative.mode")
                    && known.contains("reasoning.mode")
                    && known.contains("vision.projector"),
                "the refusal lists what the engine has: {known}"
            );
        }
        other => panic!("the field refusal, got: {other}"),
    }
}

#[test]
fn a_field_the_lift_cannot_move_without_changing_the_command_is_refused() {
    // The `ordered` shape of the preview fixtures: offload rules in an order the typed profile
    // cannot write, so a typed edit of them is not a spelling change.
    let text = schema_two().replace(
        r#"args = ["-t", "4", "-ctk", "q8_0"] # keep this comment"#,
        r#"args = ["--n-cpu-moe", "34", "-ot", "layer.0.ffn.*=CPU"] # keep this comment"#,
    );

    let error = apply(
        &text,
        "alpha",
        &edits(&[("placement.offload_rules", "layer.1.ffn.*=CPU")]),
    )
    .err()
    .expect("the lift refuses what it cannot move");

    assert!(
        matches!(&error, ProfileEditError::Lift { model, .. } if model == "alpha"),
        "the lift's own refusal: {error}"
    );
}

#[test]
fn an_empty_edit_list_leaves_the_text_as_it_is() {
    let original = schema_two();
    let applied = apply(&original, "alpha", &edits(&[])).expect("nothing to apply");

    assert_eq!(applied.text, original, "nothing is restated");
    assert!(applied.lifted.is_empty());
}

#[test]
fn the_result_text_is_byte_stable_under_a_second_application() {
    let once = apply(&schema_two(), "alpha", &preset_vision_thinking()).expect("the first apply");
    let again = apply(&once.text, "alpha", &preset_vision_thinking()).expect("the second apply");

    assert_eq!(once.text, again.text, "the edit lands and stays put");
    assert!(
        again.lifted.is_empty(),
        "a second application lifts nothing more: {:?}",
        again.lifted
    );
}

#[test]
fn an_empty_edit_list_is_the_text_as_it_is_even_for_a_file_a_render_would_not_reproduce() {
    // one CRLF among LF lines: any edit that must render the file is refused for it
    let mixed = schema_two().replacen('\n', "\r\n", 1);
    assert!(
        apply(&mixed, "alpha", &edits(&[("reasoning.mode", "on")])).is_err(),
        "an edit of such a file is refused"
    );

    let applied = apply(&mixed, "alpha", &edits(&[])).expect("nothing to apply");

    assert_eq!(applied.text, mixed);
    assert!(
        matches!(
            apply(&mixed, "beta", &edits(&[])),
            Err(ProfileEditError::ModelNotRegistered { .. })
        ),
        "a key that names no row is refused with or without edits"
    );
}

#[test]
fn a_row_applied_twice_over_reports_the_text_unchanged_and_the_notes_of_the_lift_ride_along() {
    let first = apply(
        &schema_two(),
        "alpha",
        &edits(&[("sampling.temperature", "0.6")]),
    )
    .expect("the first apply");
    let again = apply(
        &first.text,
        "alpha",
        &edits(&[("sampling.temperature", "0.6")]),
    )
    .expect("the second apply");

    assert_eq!(again.text, first.text, "the caller compares text with text");
    assert!(again.notes.is_empty());
}

#[test]
fn the_v1_form_is_refused_by_the_shared_check_the_cli_and_the_action_both_use() {
    assert!(matches!(
        require_schema_2(&schema_one()),
        Err(ProfileEditError::NeedsMigration)
    ));
    assert!(require_schema_2(&schema_two()).is_ok());
    assert!(matches!(
        require_schema_2("[settings"),
        Err(ProfileEditError::Parse(_))
    ));
}

#[test]
fn an_edit_must_launch_the_row_differently_or_it_is_shadowed() {
    let file = parse_config(&schema_two()).expect("the file");
    let edited = parse_config(
        &apply(
            &schema_two(),
            "alpha",
            &edits(&[("sampling.temperature", "0.6")]),
        )
        .expect("applies")
        .text,
    )
    .expect("the edited file");

    assert!(require_effect(&file, &edited, "alpha").is_ok());
    // the daemon's view did not move: another layer's row of that key won both times
    assert!(matches!(
        require_effect(&file, &file, "alpha"),
        Err(ConfigEditError::RowShadowed { model }) if model == "alpha"
    ));
}

#[test]
fn a_catalog_revision_is_the_sha256_of_the_text() {
    assert_eq!(
        catalog_revision(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        catalog_revision("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_ne!(
        catalog_revision(&schema_two()),
        catalog_revision(&schema_one()),
        "one key apart is another revision"
    );
}
