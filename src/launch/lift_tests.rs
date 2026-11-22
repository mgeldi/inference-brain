//! The lift of raw arguments into the typed profile (M-3): an edit of one field lifts the whole
//! group the field belongs to, with the readings the row has for the others; the tokens that were
//! lifted leave `args` and every other token keeps its value and its place.

use super::knobs::{PrecedenceNote, RowKeys};
use super::lift::{KnobEdit, LiftError, LiftResult, lift};
use super::resolve::typed_row;
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::Profile;
use crate::config::schema_v2::{
    ExpertsInRam, GpuLayers, KvPair, KvPrecision, Placement, RopeScaling, Sampling, SlotPolicy,
    SpeculativeMode, VisionProjector,
};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn edit(knob: Knob, field: &'static str, value: &str) -> KnobEdit {
    KnobEdit {
        knob,
        field,
        value: value.to_owned(),
    }
}

/// The lift of `row` on llama.cpp from an empty profile, with the row's `context` key.
fn lifted(row: &[&str], context: u32, edit: &KnobEdit) -> (Profile, LiftResult) {
    let mut profile = Profile::default();
    let result = lift_into(&mut profile, row, context, edit).unwrap();
    (profile, result)
}

fn lift_into(
    profile: &mut Profile,
    row: &[&str],
    context: u32,
    edit: &KnobEdit,
) -> Result<LiftResult, LiftError> {
    let keys = RowKeys {
        context: Some(context),
        ..RowKeys::default()
    };
    lift(
        BackendKind::LlamaCpp.spec(),
        &args(row),
        profile,
        edit,
        &keys,
    )
}

/// What a typed render writes for `profile`, without any raw tail.
fn rendered(profile: &Profile) -> Vec<String> {
    typed_row(BackendKind::LlamaCpp.spec(), "row", profile, &[])
        .unwrap()
        .args
}

#[test]
fn lifting_kv_v_lifts_kv_k() {
    let row = [
        "--jinja",
        "-ctk",
        "q8_0",
        "--cache-ram",
        "8192",
        "-ctv",
        "turbo4",
        "-fa",
        "on",
    ];
    let (profile, result) = lifted(&row, 65536, &edit(Knob::Kv, "v", "turbo4"));

    assert_eq!(
        profile.kv,
        Some(KvPrecision::Pair(KvPair {
            k: Some("q8_0".into()),
            v: Some("turbo4".into()),
        }))
    );
    assert_eq!(
        result.args,
        args(&["--jinja", "--cache-ram", "8192", "-fa", "on"])
    );
    assert_eq!(result.lifted, ["-ctk q8_0", "-ctv turbo4"]);
    assert_eq!(
        rendered(&profile),
        args(&["-ctk", "q8_0", "-ctv", "turbo4"])
    );
}

#[test]
fn lifting_slots_lifts_context_per_slot_slots_and_policy() {
    let (profile, result) = lifted(
        &["-np", "8", "-c", "614400"],
        614_400,
        &edit(Knob::Slots, "count", "8"),
    );

    assert_eq!(profile.slots, Some(8));
    assert_eq!(profile.context_per_slot, Some(76_800));
    assert_eq!(profile.slot_policy, Some(SlotPolicy::SplitEvenly));
    assert!(result.args.is_empty(), "{:?}", result.args);
    assert_eq!(result.lifted, ["-np 8", "-c 614400", "context = 614400"]);
    // The context is the adapter's own and the policy needs no flag beside an explicit count.
    assert_eq!(rendered(&profile), args(&["-np", "8"]));
    assert_eq!(
        profile.v1_context(BackendKind::LlamaCpp, &[]),
        Some(614_400),
        "the typed fields work out to the number the row had"
    );
}

#[test]
fn a_unified_cache_lifts_to_a_shared_pool_whose_ceiling_is_the_context() {
    let (profile, result) = lifted(
        &["--host", "0.0.0.0", "-np", "2", "--kv-unified"],
        24_576,
        &edit(Knob::Slots, "count", "2"),
    );

    assert_eq!(profile.slots, Some(2));
    assert_eq!(profile.context_per_slot, Some(24_576));
    assert_eq!(profile.slot_policy, Some(SlotPolicy::SharedPool));
    assert_eq!(result.args, args(&["--host", "0.0.0.0"]));
    assert_eq!(rendered(&profile), args(&["-np", "2", "--kv-unified"]));
}

#[test]
fn a_row_without_np_keeps_the_engines_own_slot_count() {
    // The server runs four slots in one pool; a lift does not state that.
    let (profile, result) = lifted(&["--jinja"], 32_768, &edit(Knob::Slots, "context", "16384"));

    assert_eq!(profile.slots, None);
    assert_eq!(profile.slot_policy, None);
    assert_eq!(profile.context_per_slot, Some(16_384));
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(result.context, Some(32_768));
    assert_eq!(rendered(&profile), Vec::<String>::new());
    // The tokens that say nothing stay where they were.
    let row = ["-np", "-1", "--no-kv-unified", "-c", "32768"];
    let (profile, result) = lifted(&row, 32_768, &edit(Knob::Slots, "context", "16384"));
    assert_eq!(result.args, args(&["-np", "-1", "--no-kv-unified"]));
    assert_eq!((profile.slots, profile.slot_policy), (None, None));
}

#[test]
fn a_policy_cannot_be_set_where_the_row_states_no_count() {
    let refused = lift_into(
        &mut Profile::default(),
        &["--jinja"],
        32_768,
        &edit(Knob::Slots, "unified", "off"),
    );
    assert_eq!(refused, Err(LiftError::SlotCountUnstated));
}

#[test]
fn only_an_edit_of_the_count_states_one() {
    let (profile, result) = lifted(&["--jinja"], 32_768, &edit(Knob::Slots, "count", "6"));

    // The pool the server ran stays one pool, with the ceiling of every request unchanged.
    assert_eq!(profile.slots, Some(6));
    assert_eq!(profile.slot_policy, Some(SlotPolicy::SharedPool));
    assert_eq!(profile.context_per_slot, Some(32_768));
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(rendered(&profile), args(&["-np", "6", "--kv-unified"]));
}

#[test]
fn a_slot_count_the_server_rejects_is_not_lifted_around() {
    for row in [["-np", "0"], ["-np", "many"]] {
        let refused = lift_into(
            &mut Profile::default(),
            &row,
            32_768,
            &edit(Knob::Slots, "context", "16384"),
        );
        assert_eq!(refused, Err(LiftError::SlotCountUnreadable), "{row:?}");
    }
    // Replacing the count is the way out.
    let (profile, result) = lifted(&["-np", "0"], 32_768, &edit(Knob::Slots, "count", "2"));
    assert_eq!(profile.slots, Some(2));
    assert!(result.args.is_empty());
}

#[test]
fn editing_slots_alone_keeps_per_slot_context_and_changes_c() {
    let (profile, _) = lifted(&["-np", "8"], 614_400, &edit(Knob::Slots, "count", "6"));

    assert_eq!(profile.context_per_slot, Some(76_800));
    assert_eq!(profile.slots, Some(6));
    assert_eq!(
        profile.v1_context(BackendKind::LlamaCpp, &[]),
        Some(460_800)
    );
    assert_eq!(rendered(&profile), args(&["-np", "6"]));
}

#[test]
fn a_context_not_divisible_by_np_reads_as_other_and_the_lift_keeps_c() {
    let (profile, result) = lifted(
        &["-np", "3", "-c", "1000"],
        1000,
        &edit(Knob::Slots, "count", "3"),
    );

    assert_eq!(profile.slots, Some(3));
    assert_eq!(profile.context_per_slot, None);
    assert_eq!(result.args, args(&["-c", "1000"]));
    assert!(result.lifted.iter().all(|entry| !entry.contains("context")));
    // A per-slot context that is not a multiple of 256 is the same case.
    let (profile, result) = lifted(&["-np", "4"], 4100, &edit(Knob::Slots, "count", "4"));
    assert_eq!(profile.context_per_slot, None);
    assert!(result.args.is_empty());
}

#[test]
fn accumulating_flags_keep_source_order() {
    let row = ["-ot", "A", "-ot", "B", "--n-cpu-moe", "34", "--jinja"];
    let (profile, result) = lifted(&row, 65536, &edit(Knob::Placement, "gpu_layers", "all"));

    assert_eq!(
        profile.placement,
        Some(Placement {
            gpu_layers: Some(GpuLayers::All),
            moe_experts_in_ram: Some(ExpertsInRam::Layers(34)),
            offload_rules: vec!["A".into(), "B".into()],
            ..Placement::default()
        })
    );
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(
        rendered(&profile),
        args(&["-ngl", "all", "-ot", "A", "-ot", "B", "--n-cpu-moe", "34"])
    );
}

#[test]
fn placement_tokens_in_an_order_the_typed_render_cannot_write_stay_raw() {
    // The first rule that matches a tensor decides, so `--n-cpu-moe` before `-ot` is not
    // `-ot` before `--n-cpu-moe`: the lift leaves the ordered tokens where they are.
    let row = ["--n-cpu-moe", "34", "-ot", "A", "--jinja"];
    let (profile, result) = lifted(&row, 65536, &edit(Knob::Placement, "gpu_layers", "all"));

    assert_eq!(
        profile.placement,
        Some(Placement {
            gpu_layers: Some(GpuLayers::All),
            ..Placement::default()
        })
    );
    assert_eq!(result.args, args(&row));
}

#[test]
fn unknown_tokens_stay_in_the_tail_verbatim() {
    let row = ["--timeout", "1800", "-ctk", "q8_0", "--swa-full"];
    let (profile, result) = lifted(&row, 65536, &edit(Knob::Kv, "k", "q8_0"));

    assert_eq!(result.args, args(&["--timeout", "1800", "--swa-full"]));
    assert_eq!(
        profile.kv,
        Some(KvPrecision::Pair(KvPair {
            k: Some("q8_0".into()),
            v: None,
        }))
    );
}

#[test]
fn an_unparsable_value_becomes_other_and_renders_unchanged() {
    // A layer count the profile has no number for.
    let (profile, result) = lifted(
        &["-ngl", "-1"],
        4096,
        &edit(Knob::Placement, "gpu_layers", "-1"),
    );
    let layers = profile
        .placement
        .as_ref()
        .and_then(|p| p.gpu_layers.clone());
    assert_eq!(layers, Some(GpuLayers::Other("-1".into())));
    assert!(result.args.is_empty());
    assert_eq!(rendered(&profile), args(&["-ngl", "-1"]));

    // A word of the profile.
    let (profile, _) = lifted(
        &["-ngl", "all"],
        4096,
        &edit(Knob::Placement, "gpu_layers", "all"),
    );
    assert_eq!(rendered(&profile), args(&["-ngl", "all"]));

    // A comma list of methods is carried as it was written.
    let list = "draft-mtp,ngram-mod";
    let (profile, _) = lifted(
        &["--spec-type", list],
        4096,
        &edit(Knob::Speculative, "method", list),
    );
    let mode = profile.speculative.as_ref().and_then(|s| s.mode.clone());
    assert_eq!(mode, Some(SpeculativeMode::Other(list.into())));
    assert_eq!(rendered(&profile), args(&["--spec-type", list]));
}

#[test]
fn the_words_of_the_profile_are_written_in_the_engines() {
    let (profile, _) = lifted(&[], 4096, &edit(Knob::Speculative, "method", "mtp"));
    assert_eq!(rendered(&profile), args(&["--spec-type", "draft-mtp"]));
    // And the engine's word reads back as the profile's.
    let (profile, result) = lifted(
        &["--spec-type", "draft-mtp"],
        4096,
        &edit(Knob::Speculative, "method", "draft-mtp"),
    );
    let mode = profile.speculative.as_ref().and_then(|s| s.mode.clone());
    assert_eq!(mode, Some(SpeculativeMode::Mtp));
    assert!(result.args.is_empty());
}

#[test]
fn inline_and_repeated_forms_of_a_lifted_flag_are_lifted_together() {
    let row = ["--temp=0.3", "--jinja", "--temp", "0.4"];
    let (profile, result) = lifted(&row, 4096, &edit(Knob::Sampling, "temperature", "0.4"));

    let sampling = profile.sampling.unwrap();
    assert_eq!(sampling.temperature.as_deref(), Some("0.4"));
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(result.lifted, ["--temp=0.3", "--temp 0.4"]);
}

#[test]
fn a_number_keeps_the_spelling_the_row_wrote() {
    let row = ["--top-p", "0.80", "--min-p", "0.0"];
    let (profile, _) = lifted(&row, 4096, &edit(Knob::Sampling, "top_p", "0.80"));
    let sampling = profile.sampling.clone().unwrap();
    assert_eq!(sampling.top_p.as_deref(), Some("0.80"));
    assert_eq!(rendered(&profile), args(&["--top-p", "0.80"]));
    // A value that is no number is not read; the edit replaces the occurrence it would override.
    let (profile, result) = lifted(
        &["--top-k", "many"],
        4096,
        &edit(Knob::Sampling, "top_k", "40"),
    );
    assert!(result.args.is_empty(), "{:?}", result.args);
    assert_eq!(profile.sampling.and_then(|s| s.top_k), Some("40".into()));
    // Where it is not the edited field it stays where it was.
    let (_, result) = lifted(
        &["--top-k", "many", "--top-p", "0.9"],
        4096,
        &edit(Knob::Sampling, "top_p", "0.9"),
    );
    assert_eq!(result.args, args(&["--top-k", "many"]));
}

#[test]
fn a_json_blob_is_not_reserialised_and_one_key_edit_touches_only_that_key() {
    let blob = r#"{"preserve_thinking":true,"enable_thinking":false}"#;
    let row = ["--jinja", "--chat-template-kwargs", blob, "-fa", "on"];
    let (profile, result) = lifted(
        &row,
        4096,
        &edit(
            Knob::Reasoning,
            "template_kwargs",
            r#"{"enable_thinking":true}"#,
        ),
    );

    assert_eq!(
        result.args,
        args(&[
            "--jinja",
            "--chat-template-kwargs",
            r#"{"preserve_thinking":true,"enable_thinking":true}"#,
            "-fa",
            "on"
        ])
    );
    assert!(result.lifted.is_empty());
    assert_eq!(profile, Profile::default());
}

#[test]
fn a_json_edit_keeps_the_blank_space_of_the_keys_it_does_not_touch() {
    let blob = "{ \"a\" : [1, 2],\n  \"b\": {\"x\": 1} , \"c\":\"s\" }";
    let row = ["--chat-template-kwargs", blob];
    let (_, result) = lifted(
        &row,
        4096,
        &edit(Knob::Reasoning, "template_kwargs", r#"{"c":false,"d":1}"#),
    );

    assert_eq!(
        result.args[1],
        "{ \"a\" : [1, 2],\n  \"b\": {\"x\": 1} , \"c\":false,\"d\":1 }"
    );
    // A row with no blob gets one.
    let (_, result) = lifted(
        &["--jinja"],
        4096,
        &edit(Knob::Reasoning, "template_kwargs", r#"{"a":1}"#),
    );
    assert_eq!(
        result.args,
        args(&["--jinja", "--chat-template-kwargs", r#"{"a":1}"#])
    );
}

#[test]
fn an_edit_the_field_refuses_is_an_error_and_changes_nothing() {
    let mut profile = Profile::default();
    let hot = edit(Knob::Sampling, "temperature", "hot");
    let refused = lift_into(&mut profile, &["--temp", "0.5"], 4096, &hot);
    assert!(
        matches!(refused, Err(LiftError::ValueRefused { .. })),
        "{refused:?}"
    );
    // Numbers the profile can hold, and the field's rule does not admit.
    let hot = edit(Knob::Sampling, "temperature", "5");
    let refused = lift_into(&mut profile, &[], 4096, &hot);
    assert!(
        matches!(refused, Err(LiftError::ValueRefused { .. })),
        "{refused:?}"
    );
    let shapeless = edit(Knob::Reasoning, "template_kwargs", "[1]");
    let refused = lift_into(&mut profile, &["--jinja"], 4096, &shapeless);
    assert!(
        matches!(refused, Err(LiftError::ValueRefused { .. })),
        "{refused:?}"
    );
    // A blob that is not an object cannot take a key.
    let blob = ["--chat-template-kwargs", "[1]"];
    let keyed = edit(Knob::Reasoning, "template_kwargs", r#"{"a":1}"#);
    let refused = lift_into(&mut profile, &blob, 4096, &keyed);
    assert!(
        matches!(refused, Err(LiftError::ValueRefused { .. })),
        "{refused:?}"
    );
    let unknown = edit(Knob::Sampling, "no_such_field", "1");
    let refused = lift_into(&mut profile, &[], 4096, &unknown);
    assert!(
        matches!(refused, Err(LiftError::UnknownField { .. })),
        "{refused:?}"
    );
    // A field with no place in the profile cannot be lifted.
    let load_mode = edit(Knob::Placement, "load_mode", "mmap");
    let refused = lift_into(&mut profile, &[], 4096, &load_mode);
    assert!(
        matches!(refused, Err(LiftError::NoTypedForm { .. })),
        "{refused:?}"
    );
    assert_eq!(profile, Profile::default());
}

#[test]
fn lifting_what_is_lifted_changes_nothing() {
    let row = ["-ctk", "q8_0", "--jinja", "-ctv", "q8_0"];
    let (mut profile, first) = lifted(&row, 4096, &edit(Knob::Kv, "k", "q8_0"));
    let before = profile.clone();
    let second = {
        let keys = RowKeys::default();
        lift(
            BackendKind::LlamaCpp.spec(),
            &first.args,
            &mut profile,
            &edit(Knob::Kv, "k", "q8_0"),
            &keys,
        )
        .unwrap()
    };
    assert_eq!(profile, before);
    assert_eq!(second.args, first.args);
}

#[test]
fn a_raw_token_that_overrode_a_typed_value_is_noted_when_the_lift_takes_it() {
    let mut profile = Profile {
        sampling: Some(Sampling {
            temperature: Some("0.3".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let result = lift_into(
        &mut profile,
        &["--temp", "0.9"],
        4096,
        &edit(Knob::Sampling, "temperature", "0.9"),
    )
    .unwrap();

    assert_eq!(
        result.notes,
        [PrecedenceNote::RawOverridesTyped {
            knob: Knob::Sampling
        }]
    );
    let sampling = profile.sampling.unwrap();
    assert_eq!(sampling.temperature.as_deref(), Some("0.9"));
    assert!(result.args.is_empty());
}

#[test]
fn a_placeholder_is_carried_as_written_and_never_expanded() {
    // The draft model sits behind `${model_dir}` in the catalog file; the profile keeps the text.
    let path = "${model_dir}/example-llama/draft.gguf";
    let row = ["-md", path, "--spec-type", "draft-mtp", "--jinja"];
    let (profile, result) = lifted(&row, 4096, &edit(Knob::Speculative, "draft_model", path));

    let model = profile.speculative.as_ref().and_then(|s| s.model.clone());
    assert_eq!(model.as_deref(), Some(path));
    assert_eq!(result.args, args(&["--spec-type", "draft-mtp", "--jinja"]));
    assert_eq!(rendered(&profile), args(&["-md", path]));
}

#[test]
fn the_rope_trio_lifts_together_and_the_off_word_is_none_to_the_engine() {
    let row = [
        "--rope-scaling",
        "none",
        "--jinja",
        "--rope-scale",
        "4",
        "--yarn-orig-ctx",
        "4096",
    ];
    let (profile, result) = lifted(&row, 8192, &edit(Knob::Rope, "scaling", "off"));

    let rope = profile.rope.clone().unwrap();
    assert_eq!(rope.scaling, Some(RopeScaling::Off));
    assert_eq!(rope.scale.as_deref(), Some("4"));
    assert_eq!(rope.original_context, Some(4096));
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(
        rendered(&profile),
        args(&[
            "--rope-scaling",
            "none",
            "--rope-scale",
            "4",
            "--yarn-orig-ctx",
            "4096"
        ])
    );
}

#[test]
fn a_raw_argument_that_sets_the_same_value_under_another_name_stops_the_lift() {
    // `--reasoning` and the `enable_thinking` key write one value; the later one wins. Moving
    // `--reasoning` ahead of the blob would let the blob win.
    let blob = r#"{"enable_thinking":false}"#;
    let row = [
        "--chat-template-kwargs",
        blob,
        "--reasoning",
        "on",
        "--jinja",
    ];
    let refused = lift_into(
        &mut Profile::default(),
        &row,
        4096,
        &edit(Knob::Reasoning, "mode", "on"),
    );
    assert!(
        matches!(
            refused,
            Err(LiftError::CarrierInTail {
                field: "mode",
                option: "--chat-template-kwargs"
            })
        ),
        "{refused:?}"
    );
    // A blob that sets another key, or none, is no carrier; one that cannot be read is.
    for blob in [r#"{"preserve_thinking":true}"#, "{}"] {
        let row = ["--chat-template-kwargs", blob, "--reasoning", "on"];
        let (profile, result) = lifted(&row, 4096, &edit(Knob::Reasoning, "mode", "on"));
        assert_eq!(result.args, args(&["--chat-template-kwargs", blob]));
        assert_eq!(rendered(&profile), args(&["--reasoning", "on"]));
    }
    let broken = ["--chat-template-kwargs", "{", "--reasoning", "on"];
    let refused = lift_into(
        &mut Profile::default(),
        &broken,
        4096,
        &edit(Knob::Reasoning, "mode", "on"),
    );
    assert!(
        matches!(refused, Err(LiftError::CarrierInTail { .. })),
        "{refused:?}"
    );
}

#[test]
fn underscores_in_a_long_option_are_hyphens_to_the_engine() {
    // `--cache_type_k q4_0` is `--cache-type-k q4_0`: it came before `-ctk q8_0` and lost to it.
    let row = ["--cache_type_k", "q4_0", "-ctk", "q8_0", "--jinja"];
    let (profile, result) = lifted(&row, 4096, &edit(Knob::Kv, "k", "q8_0"));
    assert_eq!(result.args, args(&["--jinja"]));
    assert_eq!(rendered(&profile), args(&["-ctk", "q8_0"]));
    assert_eq!(result.lifted, ["--cache_type_k q4_0", "-ctk q8_0"]);

    // The ordered guard sees `--n_cpu_moe` before `-ot`: the pair keeps the order it has.
    let row = ["--n_cpu_moe", "34", "-ot", "A", "--jinja"];
    let (profile, result) = lifted(&row, 4096, &edit(Knob::Placement, "gpu_layers", "all"));
    assert_eq!(result.args, args(&row));
    assert_eq!(
        profile
            .placement
            .and_then(|placement| placement.moe_experts_in_ram),
        None
    );
}

#[test]
fn an_edit_of_placement_rules_in_an_order_the_render_cannot_write_is_refused() {
    let row = ["--n-cpu-moe", "34", "-ot", "A"];
    let mut profile = Profile::default();
    let refused = lift_into(
        &mut profile,
        &row,
        4096,
        &edit(Knob::Placement, "tensor_overrides", "B=CPU"),
    );
    assert_eq!(
        refused,
        Err(LiftError::OrderNotRepresentable {
            field: "tensor_overrides"
        })
    );
    assert_eq!(profile, Profile::default());
}

#[test]
fn a_raw_rule_beside_typed_ones_stays_where_it_is() {
    // The typed rule renders first, then the raw tail: lifting the raw one into the typed list
    // would put it before `--n-cpu-moe`, which comes first in the tail.
    let mut profile = Profile {
        placement: Some(Placement {
            offload_rules: vec!["A=CUDA0".into()],
            ..Placement::default()
        }),
        ..Profile::default()
    };
    let row = ["-ot", "B=CPU", "--n-cpu-moe", "4"];
    let result = lift_into(
        &mut profile,
        &row,
        4096,
        &edit(Knob::Placement, "gpu_layers", "all"),
    )
    .unwrap();
    assert_eq!(result.args, args(&row));
    let placement = profile.placement.unwrap();
    assert_eq!(placement.offload_rules, ["A=CUDA0"]);
    assert_eq!(placement.moe_experts_in_ram, None);
}

#[test]
fn the_projector_switch_is_an_edit_that_drops_the_raw_projector() {
    let (profile, result) = lifted(
        &["--mmproj", "m.gguf", "--jinja"],
        4096,
        &edit(Knob::Vision, "projector", "off"),
    );
    let projector = profile.vision.and_then(|vision| vision.projector);
    assert_eq!(projector, Some(VisionProjector::Off));
    assert_eq!(result.args, args(&["--jinja"]));
}

#[test]
fn the_policy_of_a_stated_count_is_edited_and_keeps_the_figure_of_one_slot() {
    let row = ["-np", "4", "--kv-unified"];
    let (profile, result) = lifted(&row, 8192, &edit(Knob::Slots, "unified", "off"));
    assert_eq!(profile.slot_policy, Some(SlotPolicy::SplitEvenly));
    assert_eq!(
        (profile.slots, profile.context_per_slot),
        (Some(4), Some(8192))
    );
    assert!(result.args.is_empty());
    assert_eq!(rendered(&profile), args(&["-np", "4"]));

    let (profile, _) = lifted(
        &["-np", "4"],
        8192,
        &edit(Knob::Slots, "unified", "shared_pool"),
    );
    assert_eq!(profile.slot_policy, Some(SlotPolicy::SharedPool));
    assert_eq!(rendered(&profile), args(&["-np", "4", "--kv-unified"]));
}

#[test]
fn a_value_outside_the_domain_of_its_option_stays_raw() {
    // A scale below one is a value the profile can hold and the option does not take: the
    // catalog would refuse it where it loads, so the lift leaves it where it is.
    let row = ["--rope-scale", "0.5", "--yarn-orig-ctx", "4096", "--jinja"];
    let (profile, result) = lifted(&row, 8192, &edit(Knob::Rope, "scaling", "yarn"));
    assert_eq!(result.args, args(&["--rope-scale", "0.5", "--jinja"]));
    let rope = profile.rope.unwrap();
    assert_eq!(rope.original_context, Some(4096));
    assert_eq!(rope.scale, None);
    // The same group in range lifts whole.
    let row = ["--rope-scale", "4", "--yarn-orig-ctx", "4096"];
    let (profile, result) = lifted(&row, 8192, &edit(Knob::Rope, "scaling", "yarn"));
    assert!(result.args.is_empty());
    assert_eq!(profile.rope.unwrap().scale.as_deref(), Some("4"));
}
