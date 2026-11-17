//! What system memory holds for a Pack launch that states a KV window: the whole cache the engine
//! pins there while it streams the window. At a million tokens that is 12 GiB (12,672 MiB at the
//! 12,672 bytes a token of Qwen3.8 Flash Next at `int8`), and the figure a row shows for system
//! memory used to leave it out while the verdict counted it. A row that states no window pins
//! nothing and is as it was, so the pair recommendation's figures do not move.

use super::pack;
use super::tests::{self, roomy};
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, PackFigures, PleIo};
use crate::launcher::preflight::Holding;
use crate::protocol::models::FitVerdict;

/// A million tokens at 12,672 bytes a token, and the 32,768-token window of them the card holds.
const PINNED_MIB: u64 = 12_672;
const WINDOW_MIB: u64 = 396;
const DENSE_MIB: u64 = 8_192;
const EXPERT_MIB: u64 = 4_096;
const HOST_MIB: u64 = 2_400;

/// A Strata launch over the fixture's dense part and experts, with `window` MiB of KV on the card
/// and `pinned` MiB of it in RAM.
fn figures(window: u64, pinned: u64) -> PackFigures {
    PackFigures {
        dense_mib: Some(DENSE_MIB),
        expert_mib: Some(EXPERT_MIB),
        table_mib: Some(0),
        kv_window_mib: Some(window),
        kv_pinned_mib: Some(pinned),
        reserve_mib: Some(512),
        projector_mib: Some(0),
        draft_mib: Some(0),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: HOST_MIB,
        ..PackFigures::default()
    }
}

#[test]
fn a_million_tokens_with_a_window_show_the_window_on_the_card_and_the_whole_cache_in_system_memory()
{
    let split = pack::split(figures(WINDOW_MIB, PINNED_MIB)).expect("a model to place");
    assert_eq!(split.kv_mib, Some(WINDOW_MIB), "the card holds the window");
    assert_eq!(
        split.weights_ram_mib,
        Some(EXPERT_MIB + PINNED_MIB + HOST_MIB),
        "system memory holds the experts, the whole pinned cache and the engine's host part"
    );
    let memory = roomy();
    let placed = pack::placed(figures(WINDOW_MIB, PINNED_MIB), split, &memory);
    assert_eq!(placed.kv_mib, Some(WINDOW_MIB));
    assert_eq!(
        placed.weights_ram_mib,
        Some(EXPERT_MIB + PINNED_MIB + HOST_MIB),
        "the same once the verdict has placed the experts"
    );
    assert_eq!(
        pack::ram_holds_mib(figures(WINDOW_MIB, PINNED_MIB), &memory),
        Some(EXPERT_MIB + PINNED_MIB + HOST_MIB),
        "and the figure the pair recommendation reads"
    );
}

#[test]
fn the_pinned_cache_is_system_memory_and_never_the_cards() {
    let memory = roomy();
    let with = pack::card_holds_mib(figures(WINDOW_MIB, PINNED_MIB), &memory).expect("placed");
    let without = pack::card_holds_mib(figures(WINDOW_MIB, 0), &memory).expect("placed");
    assert_eq!(
        with, without,
        "what the card holds does not move with the pinned cache"
    );
}

#[test]
fn a_row_that_states_no_window_pins_nothing_and_its_figures_are_as_they_were() {
    // Nothing streams: the whole cache of the context stands on the card.
    let whole = 264;
    let split = pack::split(figures(whole, 0)).expect("a model to place");
    assert_eq!(split.kv_mib, Some(whole));
    assert_eq!(split.weights_ram_mib, Some(EXPERT_MIB + HOST_MIB));
    assert_eq!(
        pack::ram_holds_mib(figures(whole, 0), &roomy()),
        Some(EXPERT_MIB + HOST_MIB)
    );
}

#[test]
fn the_figure_shown_and_the_verdict_count_the_same_pinned_cache() {
    // 14,000 MiB of RAM leave 9,904 usable after the engine's 4 GiB: 12,672 pinned MiB do not fit,
    // however few experts there are, and a launch without the window does.
    let small = tests::machine(Some(32_768), Some(30_000), Holding::Absent, Some(14_000));
    assert_eq!(
        pack::verdict(figures(WINDOW_MIB, PINNED_MIB), &small),
        FitVerdict::DoesNotFit
    );
    assert_ne!(
        pack::verdict(figures(264, 0), &small),
        FitVerdict::DoesNotFit
    );
    let shown = pack::split(figures(WINDOW_MIB, PINNED_MIB))
        .and_then(|split| split.weights_ram_mib)
        .expect("a figure");
    assert!(
        shown > 14_000 - 4_096,
        "the figure shown (the {shown} MiB) is the one the verdict refused over"
    );
}
