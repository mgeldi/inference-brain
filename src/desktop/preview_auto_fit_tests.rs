//! The estimate rail for a llama.cpp row that states no layer count (the first-run shape: the
//! wizard writes `args = []`). The pinned build defaults to `-ngl auto` with its fit on, so the
//! engine fills the card first: the rail has an estimate, not "cannot tell yet", and a card that
//! cannot hold it all is a launch the engine completes in system memory, not a refusal. A row
//! that states its layers, or its offload, keeps the rail it always had.

use super::preview::{MachineMemory, PreviewSource, Verdict, profile_preview};
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use std::path::PathBuf;

const MIB: usize = 1_048_576;

/// One row per shape, over a two-MiB weights file: the row whose arguments state nothing, the
/// same row with every layer asked for, and the same row with 20 layers.
const CATALOG: &str = r#"schema = 2

[settings]
default_model = "auto"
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
key = "auto"
file = "weights.gguf"
alias = "auto"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = []

[[models]]
key = "all-layers"
file = "weights.gguf"
alias = "all-layers"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "some-layers"
file = "weights.gguf"
alias = "some-layers"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "20"]
"#;

fn catalog() -> (TempDir, PathBuf) {
    let dir = TempDir::new("preview-auto-fit");
    let text = CATALOG
        .replace("@MODELS@", &toml_path(&dir.join("models")))
        .replace(
            "@PROGRAM@",
            &toml_path(&dir.join("bin").join("llama-server")),
        );
    dir.write(
        "models/weights.gguf",
        Gguf::new().tail(vec![7u8; 2 * MIB]).bytes(),
    );
    let path = dir.write("catalog.toml", text.as_bytes());
    (dir, path)
}

fn machine(card: u64, free: u64, ram: Option<u64>) -> MachineMemory {
    MachineMemory {
        gpu_total_mib: Some(card),
        gpu_free_mib: Some(free),
        gpu_held_by_model_mib: Some(0),
        ram_total_mib: ram,
        ram_free_mib: ram,
    }
}

fn verdict_of(path: &PathBuf, machine: MachineMemory, model: &str) -> (Option<u64>, Verdict) {
    let preview = profile_preview(&PreviewSource::new(path, machine), model, &[])
        .expect("the fixture row previews");
    (preview.estimate.total_mib, preview.verdict)
}

#[test]
fn a_row_that_states_no_layer_count_has_an_estimate_and_fits_a_roomy_card() {
    let (_dir, path) = catalog();

    let (total, verdict) = verdict_of(&path, machine(32_768, 30_000, Some(65_536)), "auto");

    let total =
        total.expect("the engine fills the card first, so the estimate is the resident one");
    assert!(
        total > 2_048,
        "the weights, the allowance and the cache: {total}"
    );
    assert_eq!(verdict, Verdict::Fits { free_mib: 30_000 });
}

#[test]
fn past_the_card_the_engine_moves_layers_to_system_memory_and_the_rail_says_tight() {
    let (_dir, path) = catalog();
    // The estimate is a little over 2 GiB; a card of 2048 MiB cannot hold it, the host can.
    let card = machine(2_048, 2_048, Some(65_536));

    let (total, auto) = verdict_of(&path, card, "auto");
    let (_, all_layers) = verdict_of(&path, card, "all-layers");

    assert!(total.is_some_and(|total| total > 2_048), "{total:?}");
    assert_eq!(auto, Verdict::Tight { free_mib: 2_048 });
    // The same arguments with every layer asked for fail on that card: no fit moves them.
    assert!(
        matches!(all_layers, Verdict::NoFit { .. }),
        "{all_layers:?}"
    );
}

#[test]
fn a_cache_past_the_card_goes_to_system_memory_with_the_layers_and_still_loads() {
    let (_dir, path) = catalog();
    // 2 MiB of weights, a cache and the 2048 MiB allowance: a card of 2100 MiB holds the
    // allowance and not the cache, and the engine moves the cache with its layers.
    let (_, verdict) = verdict_of(&path, machine(2_100, 2_100, Some(65_536)), "auto");

    assert_eq!(verdict, Verdict::Tight { free_mib: 2_100 });
}

#[test]
fn an_allowance_the_card_cannot_hold_loads_nowhere() {
    let (_dir, path) = catalog();
    // Nothing moves the CUDA context and the compute buffers off the card.
    let (_, verdict) = verdict_of(&path, machine(1_500, 1_500, Some(65_536)), "auto");

    assert!(matches!(verdict, Verdict::NoFit { .. }), "{verdict:?}");
}

#[test]
fn weights_past_the_card_and_the_host_together_fit_nowhere() {
    let (_dir, path) = catalog();
    // 2 MiB of weights, a card of 1 MiB and no system memory to speak of.
    let (_, verdict) = verdict_of(&path, machine(1, 1, Some(0)), "auto");

    assert!(matches!(verdict, Verdict::NoFit { .. }), "{verdict:?}");
}

#[test]
fn a_host_that_reports_no_memory_cannot_say_the_weights_do_not_fit() {
    let (_dir, path) = catalog();
    // The block rule needs both totals; without the host's, the engine may still move layers.
    let (_, verdict) = verdict_of(&path, machine(2_048, 2_048, None), "auto");

    assert_eq!(verdict, Verdict::Tight { free_mib: 2_048 });
}

#[test]
fn a_row_that_states_a_partial_layer_count_keeps_no_estimate() {
    let (_dir, path) = catalog();

    let (total, verdict) = verdict_of(&path, machine(32_768, 30_000, Some(65_536)), "some-layers");

    assert_eq!(total, None, "the card's share of the weights is no figure");
    assert_eq!(verdict, Verdict::Unknown);
}
