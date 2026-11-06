//! The fields an edit can name and the fields a lift reports having set: what `ib profile set`
//! offers the person and writes into the file.

use super::knobs::RowKeys;
use super::lift::{KnobEdit, ProfileWrite, edit_of, field_names, lift};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::Profile;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn writes_of(kind: BackendKind, row: &[&str], context: u32, edit: &KnobEdit) -> Vec<ProfileWrite> {
    let keys = RowKeys {
        context: Some(context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    lift(kind.spec(), &args(row), &mut profile, edit, &keys)
        .unwrap()
        .writes
}

fn write(field: &'static str, words: &[&str], list: bool) -> ProfileWrite {
    ProfileWrite {
        field,
        words: args(words),
        list,
    }
}

#[test]
fn the_fields_are_the_places_of_the_profile_the_engine_declares() {
    let llama = field_names(BackendKind::LlamaCpp.spec());
    for field in [
        "context_per_slot",
        "slots",
        "slot_policy",
        "placement.gpu_layers",
        "kv.k",
        "kv.v",
        "speculative.model",
        "reasoning.mode",
        "sampling.temperature",
        "max_output_tokens",
        "rope.scaling",
    ] {
        assert!(llama.contains(&field), "{field} in {llama:?}");
    }
    // No engine has a field for the preset name, and llama.cpp has no pool of its own.
    assert!(!llama.contains(&"sampling.preset"), "{llama:?}");
    assert!(!llama.contains(&"kv_pool"), "{llama:?}");
    let mut once = llama.clone();
    once.dedup();
    assert_eq!(once, llama, "each name once");
    let ninfer = field_names(BackendKind::NInfer.spec());
    assert!(ninfer.contains(&"kv_pool") && ninfer.contains(&"context_per_slot"));
    assert!(!ninfer.contains(&"placement.gpu_layers"), "{ninfer:?}");
}

#[test]
fn an_edit_is_the_declared_field_whose_cell_takes_the_value() {
    let spec = BackendKind::LlamaCpp.spec();
    let edit = edit_of(spec, "sampling.temperature", "0.6").unwrap();
    assert_eq!(
        edit,
        KnobEdit {
            knob: Knob::Sampling,
            field: "temperature",
            value: "0.6".to_owned(),
        }
    );
    // A count of layers and the flag for all of them write the same place of the profile.
    let layers = edit_of(spec, "placement.moe_experts_in_ram", "12").unwrap();
    assert_eq!(layers.field, "cpu_moe_layers");
    let all = edit_of(spec, "placement.moe_experts_in_ram", "on").unwrap();
    assert_eq!(all.field, "cpu_moe");
    // A value no cell takes still names the first, so the lift refuses it in its own words.
    let refused = edit_of(spec, "placement.moe_experts_in_ram", "many").unwrap();
    assert_eq!(refused.field, "cpu_moe_layers");
    assert_eq!(edit_of(spec, "sampling.warmth", "1"), None);
    assert_eq!(edit_of(spec, "sampling.preset", "x"), None);
}

#[test]
fn a_switch_is_on_or_off_to_the_cells_and_true_or_false_as_the_catalog_writes_it() {
    let spec = BackendKind::LlamaCpp.spec();
    for (given, taken) in [
        ("on", "on"),
        ("off", "off"),
        ("true", "on"),
        ("false", "off"),
    ] {
        let edit = edit_of(spec, "reasoning.preserve", given).unwrap();
        assert_eq!((edit.field, edit.value.as_str()), ("preserve", taken));
    }
    // A word that is neither stays as given, for the lift to refuse in its own words.
    let edit = edit_of(spec, "reasoning.preserve", "maybe").unwrap();
    assert_eq!(edit.value, "maybe");
    // Another field does not get the alias: `true` is a reasoning mode llama.cpp takes as written.
    assert_eq!(
        edit_of(spec, "reasoning.mode", "true").unwrap().value,
        "true"
    );
}

#[test]
fn a_lift_reports_the_edited_field_and_each_field_it_lifted_with_it() {
    let edit = KnobEdit {
        knob: Knob::Kv,
        field: "v",
        value: "turbo4".to_owned(),
    };
    let writes = writes_of(
        BackendKind::LlamaCpp,
        &["--jinja", "-ctk", "q8_0", "-ctv", "f16"],
        4096,
        &edit,
    );
    assert_eq!(
        writes,
        [
            write("kv.k", &["q8_0"], false),
            write("kv.v", &["turbo4"], false)
        ]
    );
}

#[test]
fn a_field_that_holds_a_list_is_reported_as_one() {
    let edit = KnobEdit {
        knob: Knob::Placement,
        field: "tensor_overrides",
        value: "blk.0.ffn=CPU".to_owned(),
    };
    let writes = writes_of(
        BackendKind::LlamaCpp,
        &["-ot", "a=CPU", "-ot", "b=CPU"],
        4096,
        &edit,
    );
    assert_eq!(
        writes,
        [write("placement.offload_rules", &["blk.0.ffn=CPU"], true)]
    );
    // A field that accumulates raw tokens but holds one value in the profile is not a list.
    let edit = KnobEdit {
        knob: Knob::Speculative,
        field: "method",
        value: "mtp".to_owned(),
    };
    let writes = writes_of(BackendKind::LlamaCpp, &[], 4096, &edit);
    assert_eq!(writes, [write("speculative.mode", &["mtp"], false)]);
}

#[test]
fn the_slots_report_their_count_policy_and_context() {
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "8".to_owned(),
    };
    let writes = writes_of(
        BackendKind::LlamaCpp,
        &["-np", "8", "-c", "614400"],
        614_400,
        &edit,
    );
    assert_eq!(
        writes,
        [
            write("slots", &["8"], false),
            write("slot_policy", &["split_evenly"], false),
            write("context_per_slot", &["76800"], false),
        ]
    );
}
