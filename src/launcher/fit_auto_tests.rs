//! A llama.cpp row that states no layer count, judged as the engine really runs it.
//!
//! The builds these defaults were qualified on (b11574 and b11960) default to `-ngl auto` with
//! `--fit on`.
//! Measured with its own `llama-fit-params` on a 4B Q5_K_M model at `-c 32768` on a 32 GB card:
//! `-ngl -1`, every layer on the card; with `--fit-target` set to leave 29500 MiB free: `-ngl 7`.
//! So such a row is on
//! the card whenever the resident estimate fits the card's budget, and partly in system memory
//! when it does not. The row's estimate, its verdict and its parts say that, and agree with the
//! OOM preflight wherever the preflight speaks: `Fits` is `gpu`, a block is `does_not_fit`, and a
//! warning is never `gpu` and never `system_memory`: a launch the engine completes in system
//! memory is the row's word alone ("uses system memory"), and the check says nothing then.
//! The engine's fit moves the cache with the layers, so only the allowance and the projector are
//! fixed on the card.

use super::fit::row_fit;
use super::fit_tests::{GIB, MIB, catalog, machine, machines, row_of_plan};
use super::preflight::{Holding, PreflightVerdict};
use crate::launch::projector::ProjectorBytes;
use crate::protocol::models::FitVerdict;

/// The 4B Q5_K_M file of the first-run test, to the MiB.
const FOUR_B: u64 = 2_700 * MIB;

#[test]
fn a_small_model_with_no_layer_count_stands_on_the_card_with_an_estimate() {
    let config = catalog();
    let (row, plan) = row_of_plan(&config, "llama-test", Some(FOUR_B));
    let card = machine(Some(32_607), Some(31_000), Holding::Absent, Some(65_536));

    assert!(!row.offloads_weights, "the arguments state no offload");
    let estimate = row.vram_estimate_mib.expect("the row has an estimate");
    let fit = row_fit(&row, &card);
    let split = fit.split.expect("and parts");
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(split.weights_gpu_mib, Some(2_700), "{split:?}");
    assert_eq!(split.weights_ram_mib, Some(0));
    assert_eq!(
        estimate,
        2_700
            + split.kv_mib.unwrap_or_default()
            + split.projector_mib.unwrap_or_default()
            + split.overhead_mib.unwrap_or_default(),
        "the parts add up to the estimate: one arithmetic"
    );
    // The preflight judges it too, and says the same.
    let preflight = plan.preflight(Some(FOUR_B), ProjectorBytes::Absent, &card);
    assert_eq!(preflight.verdict, PreflightVerdict::Fits);
}

#[test]
fn a_model_the_card_cannot_hold_whole_is_completed_in_system_memory() {
    let config = catalog();
    let (row, _) = row_of_plan(&config, "llama-test", Some(30 * GIB));
    // 30 GiB of weights, a cache and the allowance are past 26000 MiB; the cache and the
    // allowance alone are within it; the host holds the rest.
    let card = machine(Some(32_607), Some(26_000), Holding::Absent, Some(65_536));

    let fit = row_fit(&row, &card);

    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = fit.split.expect("parts");
    assert_eq!(
        split.weights_gpu_mib, None,
        "the card's share is the engine's to decide, and no figure the daemon has"
    );
    assert_eq!(split.weights_ram_mib, Some(30 * 1_024), "{split:?}");
    assert!(
        row.vram_estimate_mib.is_some(),
        "the estimate is still what all of it on the card would take"
    );
}

#[test]
fn weights_past_the_card_and_the_host_together_do_not_fit_whatever_the_engine_does() {
    let config = catalog();
    let (row, _) = row_of_plan(&config, "llama-test", Some(100 * GIB));
    let card = machine(Some(32_607), Some(30_000), Holding::Absent, Some(65_536));

    assert_eq!(row_fit(&row, &card).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn the_cache_goes_to_system_memory_with_the_layers_the_engine_moves() {
    let config = catalog();
    let (row, plan) = row_of_plan(&config, "llama-test", Some(4 * GIB));
    // 4 GiB of weights, a cache of 1275 MiB and the 2048 MiB allowance are 7419 MiB; 3000 MiB are
    // free. The cache and the allowance are past that, the allowance alone is not: the engine's
    // fit moves layers and their cache (measured: `-ngl 7` on a 4B model whose f16 cache is
    // 4.5 GiB, with about 1.5 GiB left), and the launch loads.
    let card = machine(Some(32_607), Some(3_000), Holding::Absent, Some(65_536));

    let fit = row_fit(&row, &card);

    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = fit.split.expect("parts");
    assert_eq!(split.weights_gpu_mib, None);
    assert_eq!(split.weights_ram_mib, Some(4_096));
    assert_eq!(
        split.kv_mib,
        Some(1_275),
        "the size of the whole cache, wherever the engine puts it"
    );
    // The check says nothing: the row's word is the one message (no "may not fit").
    let preflight = plan.preflight(Some(4 * GIB), ProjectorBytes::Absent, &card);
    assert_eq!(preflight.verdict, PreflightVerdict::Unknown);
}

#[test]
fn an_allowance_past_what_the_card_will_have_does_not_load_whatever_the_engine_moves() {
    let config = catalog();
    let (row, plan) = row_of_plan(&config, "llama-test", Some(4 * GIB));
    // Nothing moves the CUDA context and the compute buffers off the card.
    let card = machine(Some(32_607), Some(1_000), Holding::Absent, Some(65_536));

    assert_eq!(row_fit(&row, &card).verdict, FitVerdict::DoesNotFit);
    let preflight = plan.preflight(Some(4 * GIB), ProjectorBytes::Absent, &card);
    assert!(
        matches!(preflight.verdict, PreflightVerdict::Warn { .. }),
        "the check warns where the row says it does not fit: {preflight:?}"
    );
}

#[test]
fn weights_and_cache_past_the_card_and_the_host_together_do_not_fit() {
    let config = catalog();
    // The weights alone are within 32607 + 3000 MiB; the cache of 1275 MiB tips it over.
    let (row, _) = row_of_plan(&config, "llama-test", Some(35_000 * MIB));
    let card = machine(Some(32_607), Some(30_000), Holding::Absent, Some(3_000));

    assert_eq!(row_fit(&row, &card).verdict, FitVerdict::DoesNotFit);
    let (within, _) = row_of_plan(&config, "llama-test", Some(33_000 * MIB));
    assert_eq!(row_fit(&within, &card).verdict, FitVerdict::SystemMemory);
}

#[test]
fn no_card_read_is_unknown_and_never_a_guess() {
    let config = catalog();
    let (row, _) = row_of_plan(&config, "llama-test", Some(FOUR_B));
    let card = machine(None, None, Holding::Absent, Some(65_536));

    assert_eq!(row_fit(&row, &card).verdict, FitVerdict::Unknown);
}

#[test]
fn the_fit_and_the_preflight_agree_wherever_the_preflight_speaks() {
    let config = catalog();
    let mut compared = 0;
    for weights in [FOUR_B, 20 * GIB, 28 * GIB, 100 * GIB] {
        let (row, plan) = row_of_plan(&config, "llama-test", Some(weights));
        for card in machines() {
            let preflight = plan
                .preflight(Some(weights), ProjectorBytes::Absent, &card)
                .verdict;
            let fit = row_fit(&row, &card).verdict;
            match preflight {
                PreflightVerdict::Fits => assert_eq!(fit, FitVerdict::Gpu, "{weights} {card:?}"),
                PreflightVerdict::Block { .. } => {
                    assert_eq!(fit, FitVerdict::DoesNotFit, "{weights} {card:?}");
                }
                // The estimate is past the free memory and the engine cannot complete it: the
                // check warns exactly where the row does not say `gpu` or `system_memory`.
                PreflightVerdict::Warn { .. } => {
                    assert!(
                        !matches!(fit, FitVerdict::Gpu | FitVerdict::SystemMemory),
                        "{weights} {card:?}: {fit:?}"
                    );
                }
                PreflightVerdict::Unknown => {}
            }
            // Said once, by the row: a launch the engine completes in system memory has no
            // finding of the check.
            if fit == FitVerdict::SystemMemory {
                assert_eq!(preflight, PreflightVerdict::Unknown, "{weights} {card:?}");
            }
            compared += 1;
        }
    }
    assert!(compared > 200, "the matrix ran: {compared}");
}
