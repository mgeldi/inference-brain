//! The Memory slider's way back below a model's trained length: the memory set and the three rope
//! fields left out of the row, in one preview. Over a Strata row whose rope words are raw arguments
//! (the owner's shape, a million tokens and `--rope-scaling yarn --rope-scale 4 --yarn-orig-ctx
//! 262144`), over one that states them typed, and the round trip of a row that had none: extended
//! to the last stop and brought back, it is the row a memory-only edit makes, plus the cache window
//! the extension added.

use super::preview::{KnobEdit, ProfilePreview};
use super::preview_edits::StagedEdits;
use super::preview_strata_tests::Case;
use crate::profile_edit::{self, lift_all_with};
use crate::testkit::Gguf;

const FILE: &str = "models/strata-fixture/model-00001-of-00002.gguf";
const ROPE: [&str; 3] = ["rope.scale", "rope.original_context", "rope.scaling"];

const ROWS: &str = r#"
# the owner's shape: a million tokens, the three rope words raw in the arguments
[[models]]
key = "raw"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "raw"
purpose = "test"
context = 1048576
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-raw"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--rope-scaling", "yarn", "--rope-scale", "4", "--yarn-orig-ctx", "262144", "--kv-resident", "32768"]

# the same row with its rope fields typed
[[models]]
key = "typed"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "typed"
purpose = "test"
context = 524288
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-typed"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@]

[models.profile]
kv_resident = 32768

[models.profile.rope]
scaling = "yarn"
scale = "2"
original_context = 262144

# a row that was never stretched
[[models]]
key = "plain"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "plain"
purpose = "test"
context = 262144
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-plain"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@]
"#;

fn case() -> Case {
    let case = Case::with_rows(ROWS);
    let header = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("general.name", "Swift Flash Next")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/Qwen/Qwen3.8-Flash-Next",
        )
        .number("qwen4exp.context_length", 262_144);
    std::fs::write(case.dir().join(FILE), header.bytes()).expect("the model file");
    case
}

fn back(memory: &str) -> StagedEdits {
    StagedEdits {
        set: vec![KnobEdit::new("context_per_slot", memory)],
        unset: ROPE.iter().map(ToString::to_string).collect(),
    }
}

fn command(preview: &ProfilePreview) -> Vec<&str> {
    preview
        .effective_args
        .iter()
        .map(|s| s.text.as_str())
        .collect()
}

/// The options of the rope scaling the command carries (the adapter's own program text, which
/// mentions the words, is no option).
fn rope_options<'a>(command: &[&'a str]) -> Vec<&'a str> {
    command
        .iter()
        .copied()
        .filter(|text| text.starts_with("--rope") || text.starts_with("--yarn"))
        .collect()
}

#[test]
fn going_back_leaves_a_command_without_rope_words_and_names_what_left() {
    let case = case();
    let before = case.try_preview("raw", &[]).expect("previews");
    assert!(command(&before).contains(&"--rope-scaling yarn"));
    assert_eq!(before.max_context.map(|max| max.tokens), Some(1_048_576));

    let after = case
        .try_preview_edited("raw", &back("262144"))
        .expect("the way back previews");
    let carried = command(&after);
    assert!(rope_options(&carried).is_empty(), "{carried:?}");
    assert!(carried.contains(&"--max-context 262144"), "{carried:?}");
    assert!(
        carried.contains(&"--kv-resident 32768"),
        "the window stays: {carried:?}"
    );
    let lifted = after
        .lift_required
        .as_ref()
        .expect("the one-time diff of what left");
    for occurrence in [
        "--rope-scaling yarn",
        "--rope-scale 4",
        "--yarn-orig-ctx 262144",
    ] {
        assert!(
            lifted.lifted.iter().any(|text| text == occurrence),
            "{occurrence} in {lifted:?}"
        );
    }
    assert!(
        lifted
            .to
            .iter()
            .all(|arg| !arg.contains("rope") && arg != "yarn"),
        "{:?}",
        lifted.to
    );
    let ceiling = after.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (262_144, false)
    );
    assert!(
        after
            .identity_change
            .as_ref()
            .is_some_and(|change| change.cache_id.changed)
    );
    let reach = after.context_reach.expect("a length");
    assert_eq!(reach.row, super::preview_reach::ReachRow::None);
    assert!(
        reach.extension.is_some(),
        "and the way out again is offered"
    );
}

#[test]
fn typed_rope_fields_leave_the_profile_and_state_nothing_after() {
    let case = case();
    let after = case
        .try_preview_edited("typed", &back("262144"))
        .expect("the way back previews");
    let carried = command(&after);
    assert!(rope_options(&carried).is_empty(), "{carried:?}");
    for name in ["rope.scaling", "rope.scale", "rope.original_context"] {
        let knob = after
            .knobs
            .iter()
            .find(|knob| knob.name == name)
            .expect(name);
        assert_eq!(knob.value, None, "{name}");
    }
    let moved: Vec<&str> = after
        .lift_required
        .as_ref()
        .map(|diff| diff.lifted.iter().map(String::as_str).collect())
        .unwrap_or_default();
    assert!(
        moved
            .iter()
            .all(|text| !text.contains("rope") && !text.contains("yarn")),
        "no raw rope word left, the row's own `context` key is all that moves into the profile: {moved:?}"
    );
    assert_eq!(after.max_context.map(|max| max.tokens), Some(262_144));
}

#[test]
fn a_field_that_leaves_before_the_edit_may_come_back_in_it() {
    // `unset` first, `set` after: the same field in both is the set one.
    let case = case();
    let edits = StagedEdits {
        set: vec![
            KnobEdit::new("rope.scaling", "yarn"),
            KnobEdit::new("rope.scale", "2"),
            KnobEdit::new("rope.original_context", "262144"),
            KnobEdit::new("context_per_slot", "524288"),
        ],
        unset: ROPE.iter().map(ToString::to_string).collect(),
    };
    let preview = case.try_preview_edited("raw", &edits).expect("previews");
    let carried = command(&preview);
    assert!(carried.contains(&"--rope-scale 2"), "{carried:?}");
    assert_eq!(
        carried
            .iter()
            .filter(|text| text.starts_with("--rope-scale "))
            .count(),
        1,
        "one set of words is in effect: {carried:?}"
    );
    assert_eq!(
        preview.context_reach.expect("a length").row,
        super::preview_reach::ReachRow::Managed
    );
}

#[test]
fn extended_and_brought_back_a_row_is_the_row_a_memory_edit_makes_plus_the_window() {
    let case = case();
    let original = std::fs::read_to_string(&case.catalog).expect("the catalog");
    // Out: the memory, the three fields and the window, as the slider sends them.
    let out = [
        KnobEdit::new("context_per_slot", "1048576"),
        KnobEdit::new("rope.scaling", "yarn"),
        KnobEdit::new("rope.scale", "4"),
        KnobEdit::new("rope.original_context", "262144"),
        KnobEdit::new("kv_resident", "32768"),
    ];
    let extended = profile_edit::apply(&original, "plain", &out)
        .expect("extends")
        .text;
    assert!(extended.contains("[models.profile.rope]"), "{extended}");

    // Back: through the same lift the preview shows, then the text it would save.
    let config = crate::config::parse_config(&extended).expect("loads");
    let file = config
        .models
        .iter()
        .find(|row| row.key == "plain")
        .expect("row");
    let way_back = lift_all_with(
        file.backend_kind().spec(),
        file,
        &ROPE.iter().map(ToString::to_string).collect::<Vec<_>>(),
        &[KnobEdit::new("context_per_slot", "262144")],
    )
    .expect("the way back lifts");
    let brought_back =
        profile_edit::candidate_text(&extended, file, &way_back).expect("the text it makes");
    assert_eq!(
        brought_back.matches("[models.profile.rope]").count(),
        1,
        "the typed row's table is the one left: {brought_back}"
    );

    let memory_only = profile_edit::apply(
        &original,
        "plain",
        &[
            KnobEdit::new("context_per_slot", "262144"),
            KnobEdit::new("kv_resident", "32768"),
        ],
    )
    .expect("a memory edit")
    .text;
    assert_eq!(
        brought_back, memory_only,
        "the rope table and its three keys left; the window the extension added stays; \
         every other byte is what a memory edit alone makes"
    );
}

#[test]
fn an_unset_field_the_row_does_not_state_changes_no_byte_of_the_catalog() {
    let case = case();
    let original = std::fs::read_to_string(&case.catalog).expect("the catalog");
    let config = crate::config::parse_config(&original).expect("loads");
    let file = config
        .models
        .iter()
        .find(|row| row.key == "plain")
        .expect("row");
    let lifted = lift_all_with(
        file.backend_kind().spec(),
        file,
        &ROPE.iter().map(ToString::to_string).collect::<Vec<_>>(),
        &[],
    )
    .expect("a no-op lifts");
    assert_eq!(
        profile_edit::candidate_text(&original, file, &lifted).expect("text"),
        original
    );
}

#[test]
fn rope_fields_the_row_states_typed_read_as_managed_like_raw_ones() {
    let case = case();
    for key in ["raw", "typed"] {
        let preview = case.try_preview(key, &[]).expect("previews");
        let reach = preview.context_reach.expect("a length");
        assert_eq!(reach.row, super::preview_reach::ReachRow::Managed, "{key}");
        assert!(reach.extension.is_some(), "{key}");
    }
}
