//! `context_reach` of the profile preview: what the shipped table of `pairs/context.toml` says the
//! Memory slider may offer a row, over synthetic rows with a synthetic GGUF header. The rows are the
//! shapes of a hand-written catalog (Strata rows with `--rope-scaling yarn --rope-scale 2|4
//! --yarn-orig-ctx 262144` at 524288 and 1048576 tokens; llama.cpp rows with several slots and a
//! total past the trained length; a PolyStrata row at 1048576), none of them anyone's own: they read
//! back with the ceiling their own words give them, a row is not rewritten by a preview, and a
//! model of no family ends at the length its file states.

use super::preview::{PreviewError, ProfilePreview};
use super::preview_edits::StagedEdits;
use super::preview_reach::{ReachBasis, ReachRow};
use super::preview_strata_tests::{Case, polystrata_preview};
use crate::profile_edit::{self, KnobEdit};
use crate::testkit::Gguf;

const FILE: &str = "models/strata-fixture/model-00001-of-00002.gguf";

/// The header of a Swift 1.5 file, as the owner's has it: the Qwen3.8 architecture, 262144 tokens
/// and the base model it names.
pub(super) fn swift() -> Gguf {
    Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("general.name", "Swift Flash Next")
        .string("general.base_model.0.name", "Qwen3.8 Flash Next")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/Qwen/Qwen3.8-Flash-Next",
        )
        .number("qwen4exp.context_length", 262_144)
}

/// A file that names no base model and no repository, as the Edge0 skeleton does: the same
/// architecture string and the same length as Swift's.
pub(super) fn anonymous() -> Gguf {
    Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("general.name", "Nvfp4 Src")
        .number("qwen4exp.context_length", 262_144)
}

pub(super) const RAW_WINDOW: &str = r#", "--kv-resident", "32768""#;

fn rows(raw_window: &str) -> String {
    let row = |key: &str, context: u32, rope: &str, window: &str| {
        format!(
            r#"
[[models]]
key = "{key}"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "{key}"
purpose = "test"
context = {context}
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-{key}"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@{rope}{window}]
"#
        )
    };
    let yarn = |scale: &str, original: &str| {
        format!(
            r#", "--rope-scaling", "yarn", "--rope-scale", "{scale}", "--yarn-orig-ctx", "{original}""#
        )
    };
    [
        row("plain", 262_144, "", raw_window),
        row("half", 524_288, &yarn("2", "262144"), raw_window),
        row("million", 1_048_576, &yarn("4", "262144"), raw_window),
        row("short-start", 262_144, &yarn("4", "32768"), raw_window),
        row(
            "linear",
            524_288,
            r#", "--rope-scaling", "linear", "--rope-scale", "2""#,
            raw_window,
        ),
    ]
    .concat()
}

/// A case over the rows with the model file of `header`.
pub(super) fn case(header: &Gguf, raw_window: &str) -> Case {
    let case = Case::with_rows(&rows(raw_window));
    std::fs::write(case.dir().join(FILE), header.bytes()).expect("the model file");
    case
}

fn reach(case: &Case, key: &str) -> super::preview_reach::ContextReach {
    case.try_preview(key, &[])
        .expect("the row previews")
        .context_reach
        .unwrap_or_else(|| panic!("{key}: the file states a length"))
}

fn stops(reach: &super::preview_reach::ContextReach) -> Vec<(u64, &str)> {
    reach
        .extension
        .as_ref()
        .map(|extension| {
            extension
                .stops
                .iter()
                .map(|stop| (stop.tokens, stop.scale.as_str()))
                .collect()
        })
        .unwrap_or_default()
}

/// The header of the GLM 5.3 Flash file the owner runs on PolyStrata: its own length, 1,048,576.
pub(super) fn glm() -> Gguf {
    Gguf::new()
        .string("general.architecture", "glm5-next")
        .string("general.name", "GLM 5.3 Flash Uncensored FP8")
        .string("general.base_model.0.name", "GLM 5.3 Flash")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/zai-org/GLM-5.3-Flash",
        )
        .number("glm5-next.context_length", 1_048_576)
}

#[test]
fn a_swift_row_without_rope_words_is_offered_the_stops_with_the_window_the_row_lacks() {
    let case = case(&swift(), "");
    let reach = reach(&case, "plain");
    assert_eq!(reach.trained_tokens, 262_144);
    assert_eq!(reach.row, ReachRow::None);
    assert_eq!(
        reach.family.as_ref().map(|family| family.id.as_str()),
        Some("qwen3.8-flash-next"),
        "matched through the base model the file names, which is how the owner's Swift files name it"
    );
    let extension = reach.extension.as_ref().expect("Strata is listed");
    assert_eq!(extension.original_context, 262_144);
    assert_eq!(extension.max_tokens, 1_048_576);
    assert_eq!(stops(&reach), [(524_288, "2"), (1_048_576, "4")]);
    assert_eq!(
        extension.basis,
        ReachBasis::Maker,
        "the engine's own run reaches the same 1,048,576 as the makers' 1,000,000: the model card is cited"
    );
    assert_eq!(
        (extension.scale_stated, extension.source.as_str()),
        (true, "https://huggingface.co/Qwen/Qwen3.8-Flash-Next")
    );
    assert_eq!(
        extension
            .companions
            .iter()
            .map(|c| (c.field.as_str(), c.value.as_str()))
            .collect::<Vec<_>>(),
        [("kv_resident", "32768")]
    );
}

#[test]
fn the_owners_rows_read_as_managed_with_the_ceiling_their_own_words_give_them() {
    let case = case(&swift(), RAW_WINDOW);
    for (key, tokens) in [("half", 524_288), ("million", 1_048_576)] {
        let preview = case.try_preview(key, &[]).expect("the row previews");
        let reach = preview.context_reach.as_ref().expect("a length");
        assert_eq!(reach.row, ReachRow::Managed, "{key}");
        let ceiling = preview.max_context.expect("the file states a length");
        assert_eq!(
            (ceiling.tokens, ceiling.widened_by_rope_scaling),
            (tokens, true),
            "{key}: today's reading of the row's own words, unchanged"
        );
        assert_eq!(stops(reach).len(), 2, "{key}: the stops stay offered");
        let extension = reach.extension.as_ref().expect("offered");
        assert!(
            extension.companions.is_empty(),
            "{key}: the row states its window, which is not written again"
        );
        assert_eq!(
            preview.lift_required, None,
            "{key}: a preview of nothing lifts nothing"
        );
        assert_eq!(preview.identity_change, None, "{key}");
    }
}

#[test]
fn a_row_whose_words_are_not_the_slider_s_is_custom_and_is_offered_nothing() {
    let case = case(&swift(), RAW_WINDOW);
    for key in ["short-start", "linear"] {
        let reach = reach(&case, key);
        assert_eq!(reach.row, ReachRow::Custom, "{key}");
        assert_eq!(reach.extension, None, "{key}");
        assert!(reach.family.is_some(), "{key}: still named");
    }
    // The ceiling of a row of words nobody manages stays what its own words give it.
    let preview = case.try_preview("short-start", &[]).expect("previews");
    let ceiling = preview.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (262_144, false),
        "4 x 32768 is below the file's length: the ceiling the row's words give it, as before this member"
    );
}

#[test]
fn a_model_of_no_family_ends_at_the_length_its_file_states() {
    let case = case(&anonymous(), "");
    let reach = reach(&case, "plain");
    assert_eq!(reach.trained_tokens, 262_144);
    assert_eq!((reach.family, reach.extension), (None, None));
    assert_eq!(reach.row, ReachRow::None);
    let preview = case.try_preview("plain", &[]).expect("previews");
    assert_eq!(preview.max_context.map(|max| max.tokens), Some(262_144));
}

#[test]
fn the_architecture_string_alone_offers_a_file_nothing() {
    // Another file of the same architecture and length, whose base model is not in the table.
    let stranger = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("general.name", "Some Other Model")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/someone/Something-Else",
        )
        .number("qwen4exp.context_length", 262_144);
    let case = case(&stranger, "");
    let reach = reach(&case, "plain");
    assert_eq!((reach.family, reach.extension), (None, None));
}

#[test]
fn a_header_of_another_length_than_the_family_states_matches_nothing() {
    let longer = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string(
            "general.base_model.0.repo_url",
            "https://huggingface.co/Qwen/Qwen3.8-Flash-Next",
        )
        .number("qwen4exp.context_length", 524_288);
    let case = case(&longer, "");
    let reach = reach(&case, "plain");
    assert_eq!((reach.family, reach.extension), (None, None));
    assert_eq!(reach.trained_tokens, 524_288);
}

#[test]
fn a_file_that_states_no_length_has_no_reach_member() {
    let case = Case::with_rows(&rows(""));
    let preview = case.try_preview("plain", &[]).expect("previews");
    assert_eq!(preview.max_context, None);
    assert_eq!(preview.context_reach, None);
    let json = serde_json::to_value(&preview).expect("serialises");
    assert!(
        json.get("context_reach").is_none(),
        "left out, so a document written without it is the same document"
    );
}

#[test]
fn a_polystrata_row_at_a_million_tokens_is_native_and_is_offered_nothing() {
    let preview: ProfilePreview = polystrata_preview(1_048_576, Some(glm().bytes()));
    let reach = preview.context_reach.expect("the file states a length");
    assert_eq!(reach.trained_tokens, 1_048_576);
    assert_eq!(reach.row, ReachRow::None);
    assert_eq!(
        reach.family.map(|family| family.id),
        Some("glm-5.3-flash".to_owned())
    );
    assert_eq!(
        reach.extension, None,
        "one million is its own length, not an extension"
    );
    let ceiling = preview.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (1_048_576, false)
    );
}

#[test]
fn what_the_slider_writes_previews_as_a_managed_row_with_one_set_of_words() {
    let case = case(&swift(), "");
    let text = std::fs::read_to_string(&case.catalog).expect("the catalog");
    let edits = [
        KnobEdit::new("context_per_slot", "524288"),
        KnobEdit::new("rope.scaling", "yarn"),
        KnobEdit::new("rope.scale", "2"),
        KnobEdit::new("rope.original_context", "262144"),
        KnobEdit::new("kv_resident", "32768"),
    ];
    let preview = case.try_preview("plain", &edits).expect("previews");
    let reach = preview.context_reach.as_ref().expect("a length");
    assert_eq!(
        reach.row,
        ReachRow::Managed,
        "exactly what the slider writes"
    );
    let ceiling = preview.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (524_288, true)
    );
    assert!(
        preview
            .identity_change
            .as_ref()
            .is_some_and(|change| change.cache_id.changed)
    );
    let command: Vec<&str> = preview
        .effective_args
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    for want in [
        "--rope-scaling yarn",
        "--rope-scale 2",
        "--yarn-orig-ctx 262144",
        "--max-context 524288",
        "--kv-resident 32768",
    ] {
        assert!(command.contains(&want), "{want} in {command:?}");
    }
    assert_eq!(
        command
            .iter()
            .filter(|text| text.starts_with("--rope-scaling"))
            .count(),
        1
    );
    // The text it applies to loads and states the three fields once.
    let applied = profile_edit::apply(&text, "plain", &edits).expect("applies");
    assert_eq!(
        applied.text.matches("scaling = \"yarn\"").count(),
        1,
        "{}",
        applied.text
    );
}

/// A page's state of one knob, held by the lift's refusal.
fn knob(name: &str, locked: bool) -> super::preview::KnobState {
    super::preview::KnobState {
        name: name.to_owned(),
        knob: name.split('.').next().unwrap_or(name).to_owned(),
        fields: vec![name.to_owned()],
        value: None,
        source: None,
        takes: String::new(),
        gate: if locked {
            super::preview::KnobGate::Locked {
                reason: "the order its options have in args".to_owned(),
                code: "order_not_representable".to_owned(),
                field: Some(name.to_owned()),
                option: None,
                link: "raw-args".to_owned(),
            }
        } else {
            super::preview::KnobGate::Editable
        },
        follows_memory: false,
    }
}

#[test]
fn a_rope_knob_that_cannot_take_a_typed_edit_takes_the_offer_away() {
    use crate::config::{ModelSource, parse_config};
    use crate::launch::LaunchCommand;
    use crate::model_file::gguf::GgufFacts;
    use crate::testkit::plan_of;
    use crate::units::Port;
    let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml"))
        .expect("the fixture catalog");
    let mut row = config.models.remove(0);
    row.source = Some(ModelSource {
        repo: "Qwen/Qwen3.8-Flash-Next".to_owned(),
        revision: None,
        files: vec!["x.gguf".to_owned()],
        sha256: Vec::new(),
    });
    let plan = plan_of(&LaunchCommand {
        program: std::path::PathBuf::from("engine"),
        args: Vec::new(),
        env: Vec::new(),
        model_key: row.key.clone(),
        port: Port::from(8081),
        backend: crate::backend_kind::BackendKind::LlamaCpp,
        backend_label: "llama.cpp".to_owned(),
    });
    let file = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen4exp".to_owned()),
        ..GgufFacts::default()
    };
    let reach_of = |knobs: &[super::preview::KnobState]| {
        super::preview_reach::reach_of(&row, &plan, Some(&file), knobs).expect("a length")
    };
    let free = [knob("rope.scaling", false), knob("rope.scale", false)];
    assert!(
        reach_of(&free).extension.is_some(),
        "the row's recorded source repository names the family"
    );
    let held = [knob("rope.scaling", false), knob("rope.scale", true)];
    let reach = reach_of(&held);
    assert_eq!(
        reach.extension, None,
        "never an offer the page could not write"
    );
    assert_eq!(
        reach.family.map(|family| family.id).as_deref(),
        Some("qwen3.8-flash-next")
    );
    let elsewhere = [knob("sampling.top_k", true)];
    assert!(
        reach_of(&elsewhere).extension.is_some(),
        "a knob that is none of the three rope fields does not matter"
    );
}

#[test]
fn an_unset_of_the_memory_is_refused() {
    let case = case(&swift(), "");
    let refused = case
        .try_preview_edited(
            "plain",
            &StagedEdits {
                set: Vec::new(),
                unset: vec!["context_per_slot".to_owned()],
            },
        )
        .expect_err("the memory is set, never taken out");
    assert!(
        matches!(refused, PreviewError::UnknownField { .. }),
        "{refused}"
    );
}

/// The catalog of one llama.cpp row, as a hand-written one has it: several slots, a total that is
/// past the trained length of the model, and no rope words.
const SWARM: &str = r#"schema = 2

[settings]
default_model = "swarm"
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
key = "swarm"
file = "swarm.gguf"
alias = "swarm"
purpose = "test"
context = 1310720
quant = "Q5"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-np", "16", "-ngl", "99"]

[models.source]
repo = "unsloth/Qwen3.5-9B-GGUF"
files = ["Qwen3.5-9B-Q5_K_M.gguf"]
"#;

#[test]
fn a_llama_cpp_row_of_several_slots_past_the_trained_length_in_total_is_none_and_within_its_file() {
    use super::preview::{MachineMemory, PreviewSource, profile_preview};
    use crate::testkit::{TempDir, toml_path};
    let dir = TempDir::new("desktop-reach-swarm");
    let qwen35 = Gguf::new()
        .string("general.architecture", "qwen35")
        .string("general.name", "Qwen3.5-9B")
        .number("qwen35.context_length", 262_144);
    dir.write("models/swarm.gguf", qwen35.bytes());
    let text = SWARM
        .replace("@MODELS@", &toml_path(&dir.join("models")))
        .replace(
            "@PROGRAM@",
            &toml_path(&dir.join("bin").join("llama-server")),
        );
    let catalog = dir.write("catalog.toml", text.as_bytes());
    let machine = MachineMemory {
        gpu_total_mib: Some(32_000),
        gpu_free_mib: Some(30_000),
        gpu_held_by_model_mib: Some(0),
        ram_total_mib: Some(64_000),
        ram_free_mib: Some(50_000),
    };
    let preview = profile_preview(&PreviewSource::new(&catalog, machine), "swarm", &[])
        .expect("the row previews");
    let reach = preview
        .context_reach
        .as_ref()
        .expect("the file states a length");
    assert_eq!(reach.trained_tokens, 262_144);
    assert_eq!(
        reach.row,
        ReachRow::None,
        "no rope word: nothing is stretched"
    );
    assert_eq!(
        reach.family.as_ref().map(|family| family.id.as_str()),
        Some("qwen3.5-4b-9b"),
        "through the repository the row records"
    );
    let extension = reach
        .extension
        .as_ref()
        .expect("llama.cpp is listed for this family");
    assert_eq!(extension.basis, ReachBasis::Maker);
    assert_eq!(extension.source, "https://huggingface.co/Qwen/Qwen3.5-9B");
    assert_eq!(stops(reach), [(524_288, "2"), (1_048_576, "4")]);
    assert!(extension.companions.is_empty(), "llama.cpp names no window");
    let ceiling = preview.max_context.expect("a length");
    assert_eq!(
        (ceiling.tokens, ceiling.widened_by_rope_scaling),
        (262_144, false),
        "the memory of one request is within the file's length; the total is the slots' sum"
    );
    assert_eq!(preview.lift_required, None);
    assert_eq!(
        std::fs::read_to_string(&catalog).expect("the catalog"),
        text,
        "a preview writes nothing"
    );
}

#[test]
fn a_save_that_changes_nothing_rewrites_not_one_byte_of_the_owners_rows() {
    let case = case(&swift(), RAW_WINDOW);
    let text = std::fs::read_to_string(&case.catalog).expect("the catalog");
    let config = crate::config::parse_config(&text).expect("loads");
    for row in &config.models {
        let lifted = profile_edit::lift_all_with(row.backend_kind().spec(), row, &[], &[])
            .expect("nothing to lift");
        assert_eq!(
            profile_edit::candidate_text(&text, row, &lifted).expect("text"),
            text,
            "{}: the row's words stay where they are",
            row.key
        );
    }
    assert_eq!(
        profile_edit::apply(&text, "half", &[])
            .expect("applies")
            .text,
        text
    );
    // A memory edit alone does not touch the rope words, which stay raw in `args`.
    let applied = profile_edit::apply(
        &text,
        "half",
        &[KnobEdit::new("context_per_slot", "262144")],
    )
    .expect("applies")
    .text;
    assert!(
        applied.contains(
            r#""--rope-scaling", "yarn", "--rope-scale", "2", "--yarn-orig-ctx", "262144""#
        ),
        "{applied}"
    );
}

#[test]
fn picking_a_stop_on_a_row_with_raw_words_leaves_exactly_one_set_in_effect() {
    // The owner's row at 512K, moved to 1M: the three fields are sent whole, the lift takes the raw
    // words into the profile, and the command carries one of each.
    let case = case(&swift(), RAW_WINDOW);
    let edits = [
        KnobEdit::new("context_per_slot", "1048576"),
        KnobEdit::new("rope.scaling", "yarn"),
        KnobEdit::new("rope.scale", "4"),
        KnobEdit::new("rope.original_context", "262144"),
    ];
    let preview = case.try_preview("half", &edits).expect("previews");
    let command: Vec<&str> = preview
        .effective_args
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    for option in ["--rope-scaling", "--rope-scale ", "--yarn-orig-ctx"] {
        assert_eq!(
            command
                .iter()
                .filter(|text| text.starts_with(option))
                .count(),
            1,
            "{option} once in {command:?}"
        );
    }
    assert!(command.contains(&"--rope-scale 4"), "{command:?}");
    let lifted = preview.lift_required.expect("the one-time diff").lifted;
    assert!(
        lifted.iter().any(|text| text == "--rope-scale 2"),
        "the old word left args: {lifted:?}"
    );
    assert_eq!(
        preview.context_reach.expect("a length").row,
        ReachRow::Managed
    );
}
