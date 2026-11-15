//! The screen-reserve floor and the notice of a Pack row below it, over synthetic figures.

use super::screen_reserve::{floor_mib, launch_mib, short};
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, PackFigures, PleIo};
use crate::launcher::fit::tests::machine;
use crate::launcher::preflight::{Holding, MemoryFacts};
use crate::protocol::models::FitReserveDto;

/// A Strata launch of `dense_mib` dense and 4 GiB of experts that states `reserve_mib`.
fn figures(reserve_mib: Option<u64>, dense_mib: u64) -> PackFigures {
    PackFigures {
        dense_mib: Some(dense_mib),
        expert_mib: Some(4_096),
        table_mib: Some(0),
        kv_window_mib: Some(66),
        kv_pinned_mib: Some(0),
        reserve_mib,
        default_reserve_mib: None,
        projector_mib: Some(0),
        draft_mib: Some(0),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: 0,
    }
}

/// A card of `card` MiB with 30000 MiB free and 64 GiB of system memory.
fn host(card: Option<u64>) -> MemoryFacts {
    machine(card, Some(30_000), Holding::Absent, Some(65_536))
}

#[test]
fn the_floor_is_one_gib_or_a_sixteenth_of_the_card() {
    assert_eq!(floor_mib(12_288), 1_024);
    assert_eq!(floor_mib(32_607), 2_037);
}

#[test]
fn the_setup_launches_with_a_twelfth_of_the_card_and_never_below_the_floor() {
    // 2037 MiB on a 32 GB card left 1.4 to 1.75 GiB free once the engine had sized its cache
    assert_eq!(launch_mib(32_607), 2_717);
    assert_eq!(launch_mib(98_304), 8_192);
    for card in [4_096, 12_288, 16_384, 32_607, 98_304] {
        assert!(launch_mib(card) >= floor_mib(card), "{card}");
    }
}

#[test]
fn no_card_gets_less_than_2717_mib_of_launch_reserve() {
    // A twelfth gave a 24 GB card 2047 MiB (the value that flickered on the 32 GB card) and a
    // 16 GB card 1364 MiB; what the desktop needs does not shrink with the card (2026-11-14).
    for (card, reserve) in [
        (4_096, 2_717),
        (6_144, 2_717),
        (8_188, 2_717),
        (12_282, 2_717),
        (16_376, 2_717),
        (24_564, 2_717),
        (24_576, 2_717),
        (32_607, 2_717),
        (49_140, 4_095),
    ] {
        assert_eq!(launch_mib(card), reserve, "{card} MiB");
    }
}

#[test]
fn a_placed_row_below_the_floor_carries_the_figures() {
    assert_eq!(
        short(figures(Some(1_500), 8_192), &host(Some(32_607))),
        Some(FitReserveDto {
            stated_mib: 1_500,
            floor_mib: 2_037
        })
    );
}

#[test]
fn a_reserve_at_the_floor_or_none_stated_or_no_card_size_carries_nothing() {
    assert_eq!(
        short(figures(Some(2_037), 8_192), &host(Some(32_607))),
        None
    );
    assert_eq!(short(figures(None, 8_192), &host(Some(32_607))), None);
    assert_eq!(short(figures(Some(1_500), 8_192), &host(None)), None);
}

#[test]
fn a_row_that_does_not_fit_carries_nothing() {
    // The dense part alone is past the card's 30000 MiB: the verdict is `does_not_fit`.
    assert_eq!(
        short(figures(Some(1_500), 40_000), &host(Some(32_607))),
        None
    );
}
