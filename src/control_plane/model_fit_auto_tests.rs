//! The served model list for a llama.cpp row that states no layer count (the row the wizard
//! writes): the document a client reads says what the pinned build really does with it. Its
//! default is `-ngl auto` with the fit on, so the engine puts every layer on the card when the
//! parts fit the budget and moves layers to system memory when they do not.
//!
//! The board is the observer's synthetic sample (32607 MiB, 30317 free), and a model that runs
//! holds 12000 MiB of it, which a restart frees: the budget is the whole card.

use super::model_fit_tests::{machine, observe, plane_stating, row, rows};
use crate::testkit::TempDir;

#[test]
fn a_row_with_no_layer_count_that_the_card_holds_is_on_the_gpu_with_an_estimate() {
    let temp = TempDir::new("model-fit-auto");
    // 28500 MiB of weights, the cache of 153600 tokens at q8_0 (1275 MiB) and the 2048 MiB
    // allowance are 31823 MiB, within the 32607 MiB the card will have.
    let (plane, supervisor) = plane_stating(&temp, 28_500, &[]);
    observe(&plane, &supervisor, Some(12_000));
    let rows = rows(&plane);

    let served = row(&rows, "llama-test");

    assert_eq!(served["offloads_weights"], false, "{served}");
    assert_eq!(served["vram_estimate_mib"], 31_823, "{served}");
    assert_eq!(served["fit"]["verdict"], "gpu", "{served}");
    assert_eq!(served["fit"]["split"]["weights_gpu_mib"], 28_500);
    assert_eq!(served["fit"]["split"]["weights_ram_mib"], 0);
    assert_eq!(machine(&plane)["gpu_budget_mib"], 32_607);
}

#[test]
fn a_row_with_no_layer_count_the_card_cannot_hold_whole_is_completed_in_system_memory() {
    let temp = TempDir::new("model-fit-auto");
    // 31000 MiB of weights and the same cache and allowance are past the card; the host has the
    // rest, and the cache and the allowance alone fit the card.
    let (plane, supervisor) = plane_stating(&temp, 31_000, &[]);
    observe(&plane, &supervisor, Some(12_000));
    let rows = rows(&plane);

    let served = row(&rows, "llama-test");

    assert_eq!(served["fit"]["verdict"], "system_memory", "{served}");
    assert!(
        served["fit"]["split"]["weights_gpu_mib"].is_null(),
        "the card's share is the engine's to decide: {served}"
    );
    assert_eq!(served["fit"]["split"]["weights_ram_mib"], 31_000);
    assert_eq!(served["offloads_weights"], false, "no argument offloads");
}

#[test]
fn a_row_that_states_its_layers_is_still_the_offload_rule() {
    let temp = TempDir::new("model-fit-auto");
    let (plane, supervisor) = plane_stating(&temp, 28_500, &["-ngl", "20"]);
    observe(&plane, &supervisor, Some(12_000));
    let rows = rows(&plane);

    let served = row(&rows, "llama-test");

    assert_eq!(served["offloads_weights"], true, "{served}");
    assert!(served["vram_estimate_mib"].is_null(), "{served}");
    assert_eq!(served["fit"]["verdict"], "system_memory", "{served}");
}
