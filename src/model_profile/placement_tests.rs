//! Where a llama.cpp launch puts its weights when its arguments do not say: the builds the rule
//! was qualified on (b11574, and again b11960) default to `-ngl auto` and `--fit on`, so a row
//! with `args = []` leaves the layer count to the engine, which fills the card first. A launch is `AutoFit` only
//! then; every statement of the arguments (a layer count, `--cpu-moe`, `-ot`, the fit turned off)
//! wins over it.
use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn a_row_that_states_no_layer_count_is_left_to_the_engines_fit() {
    for (name, launch) in [
        ("no arguments at all", args(&[])),
        (
            "other options only",
            args(&["-fa", "on", "--parallel", "1"]),
        ),
        ("auto spelled out", args(&["-ngl", "auto"])),
        ("fit asked for", args(&["--fit", "on"])),
        ("fit back on", args(&["-fit", "off", "--fit", "on"])),
        ("auto with the fit on", args(&["--gpu-layers=auto"])),
    ] {
        assert_eq!(
            weight_placement(BackendKind::LlamaCpp, &launch),
            WeightPlacement::AutoFit,
            "{name}"
        );
    }
}

#[test]
fn what_the_arguments_state_wins_over_the_engines_fit() {
    for (name, launch, placement) in [
        ("all layers", args(&["-ngl", "all"]), WeightPlacement::Card),
        (
            "99 is every layer",
            args(&["-ngl", "99"]),
            WeightPlacement::Card,
        ),
        ("fit off", args(&["-fit", "off"]), WeightPlacement::Card),
        (
            "auto with the fit off",
            args(&["-ngl", "auto", "--fit", "off"]),
            WeightPlacement::Card,
        ),
        (
            "some layers",
            args(&["-ngl", "20"]),
            WeightPlacement::Offloaded,
        ),
        (
            "a layer count the fit cannot read",
            args(&["-ngl", "many"]),
            WeightPlacement::Offloaded,
        ),
        (
            "experts in system memory",
            args(&["--cpu-moe"]),
            WeightPlacement::Offloaded,
        ),
        (
            "an override",
            args(&["-ot", "exps=CPU"]),
            WeightPlacement::Offloaded,
        ),
        (
            "a layer count after the fit was left on",
            args(&["--fit", "on", "-ngl", "12"]),
            WeightPlacement::Offloaded,
        ),
    ] {
        assert_eq!(
            weight_placement(BackendKind::LlamaCpp, &launch),
            placement,
            "{name}"
        );
    }
}

#[test]
fn an_engine_without_a_layer_count_keeps_its_weights_on_the_card() {
    for kind in [
        BackendKind::NInfer,
        BackendKind::Vllm,
        BackendKind::FreeToken,
    ] {
        assert_eq!(
            weight_placement(kind, &args(&[])),
            WeightPlacement::Card,
            "{kind:?}"
        );
    }
}

#[test]
fn only_a_statement_of_the_arguments_is_an_offload() {
    assert!(!offloads_weights(BackendKind::LlamaCpp, &args(&[])));
    assert!(offloads_weights(
        BackendKind::LlamaCpp,
        &args(&["-ngl", "7"])
    ));
}
