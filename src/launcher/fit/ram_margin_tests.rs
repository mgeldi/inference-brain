//! The one reserve of system memory and the Pack rule's verdict that keeps it (the recommendation's
//! budget, the Hugging Face fit and the facts the preview serves to the window have their own tests
//! beside them). A launch that leaves the host less than the reserve is not judged as fitting.
//!
//! The figures are those of a live run on an RTX 5090 with 92 GB of RAM: Swift 1.5 (IQ3_S) at a
//! million tokens on Strata, 29.9 GB on the card and 61.7 GB in system memory, which the model list
//! called fitting and which the system's out-of-memory guard ended the moment a request came, since
//! the programs running beside it held the rest.

use super::pack;
use super::ram_margin::{RESERVE_DIVISOR, RESERVE_MIN_MIB, reserve_bytes, reserve_mib};
use super::tests::machine;
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, PackFigures, PleIo};
use crate::launcher::preflight::Holding;
use crate::protocol::models::FitVerdict;

const GIB: u64 = 1_024;

#[test]
fn the_reserve_is_four_gib_or_five_percent_of_the_memory_whichever_is_more() {
    assert_eq!((RESERVE_MIN_MIB, RESERVE_DIVISOR), (4 * GIB, 20));
    assert_eq!(reserve_mib(16 * GIB), 4 * GIB, "the floor");
    assert_eq!(reserve_mib(64 * GIB), 4 * GIB, "3.2 GiB is below it");
    assert_eq!(
        reserve_mib(80 * GIB),
        4 * GIB,
        "5 % of 80 GiB is exactly 4 GiB"
    );
    assert_eq!(
        reserve_mib(92 * GIB),
        94_208 / 20,
        "4,710 MiB on the 92 GB host"
    );
    assert_eq!(reserve_mib(128 * GIB), 6_553, "5 % of 128 GiB");
    assert_eq!(reserve_bytes(92 * GIB * 1_048_576), 4_710 * 1_048_576);
    assert_eq!(reserve_mib(0), 4 * GIB, "an unread host keeps the floor");
}

/// A Strata launch whose experts all stand in RAM (the arena) beside `pinned` MiB of KV cache.
fn arena(expert: u64, pinned: u64) -> PackFigures {
    PackFigures {
        dense_mib: Some(8_192),
        expert_mib: Some(expert),
        table_mib: Some(0),
        kv_window_mib: Some(396),
        kv_pinned_mib: Some(pinned),
        reserve_mib: Some(512),
        projector_mib: Some(0),
        draft_mib: Some(0),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: 2_400,
        ..PackFigures::default()
    }
}

#[test]
fn the_pack_verdict_keeps_five_percent_of_a_large_host_not_four_gib_alone() {
    // 100,000 MiB of RAM: the reserve is 5,000 MiB. 95,500 MiB held in RAM leave 4,500 MiB, which
    // the engine's own 4 GiB headroom would allow and the reserve does not.
    let host = machine(Some(32_768), Some(30_000), Holding::Absent, Some(100_000));
    assert_eq!(reserve_mib(100_000), 5_000);
    assert_eq!(
        pack::verdict(arena(80_000, 15_500), &host),
        FitVerdict::DoesNotFit,
        "95,500 MiB held leave less than the reserve"
    );
    assert_ne!(
        pack::verdict(arena(80_000, 14_900), &host),
        FitVerdict::DoesNotFit,
        "94,900 MiB held leave the reserve"
    );
}

#[test]
fn a_host_of_up_to_eighty_gib_judges_as_it_did_with_the_engines_four_gib() {
    // 65,536 MiB: 5 % is 3,276, below the floor, so the line is 61,440 MiB held, as it was.
    let host = machine(Some(32_768), Some(30_000), Holding::Absent, Some(65_536));
    assert_ne!(
        pack::verdict(arena(46_400, 15_000), &host),
        FitVerdict::DoesNotFit,
        "61,400 MiB held"
    );
    assert_eq!(
        pack::verdict(arena(46_500, 15_000), &host),
        FitVerdict::DoesNotFit,
        "61,500 MiB held"
    );
}

#[test]
fn the_live_figures_fit_by_the_total_and_the_page_judges_them_by_what_runs_beside_them() {
    // 92 GB of RAM, 61.7 GB of it the launch's (the arena's experts and the pinned cache): by the
    // total the host has 30 GB left, far above the reserve, and the daemon, which reads the total
    // and nothing of the other programs, says it fits. What the programs running now hold is the
    // page's to subtract (`rail.ts`), against this reserve, which the preview serves
    // (`desktop::preview_ram_reserve_tests`).
    let ram = 94_208;
    let host = machine(Some(32_607), Some(31_700), Holding::Absent, Some(ram));
    let (expert, pinned) = (63_181 - 14_848 - 2_400, 14_848);
    assert_ne!(
        pack::verdict(arena(expert, pinned), &host),
        FitVerdict::DoesNotFit
    );
}
