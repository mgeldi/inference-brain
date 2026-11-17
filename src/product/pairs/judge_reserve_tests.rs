//! The recommendation keeps the one reserve of system memory every fit keeps
//! (`launcher::fit::ram_margin`) and a quarter of the memory besides, so a pair it offers never
//! leaves the host less than the model list's own verdict would.

use super::judge::{Pools, RAM_RESERVE_DIVISOR, RAM_RESERVE_MIN_MIB};
use crate::launcher::fit::ram_margin::{self, reserve_mib};

const GIB: u64 = 1_024;

fn pools(ram_mib: u64) -> Pools {
    Pools {
        card_mib: None,
        cards: 0,
        ram_mib: Some(ram_mib),
        card_gbps: None,
        processor_graphics: false,
        system_gbps: None,
        commit_free_mib: None,
    }
}

#[test]
fn a_pair_never_leaves_the_host_less_than_the_fit_reserve_and_a_quarter_stays_free() {
    assert_eq!(RAM_RESERVE_MIN_MIB, ram_margin::RESERVE_MIN_MIB);
    for ram in [8 * GIB, 16 * GIB, 64 * GIB, 92 * GIB, 128 * GIB, 512 * GIB] {
        let budget = pools(ram).ram_budget().expect("a budget");
        let kept = ram - budget;
        assert!(kept >= reserve_mib(ram), "{ram}: {kept} MiB kept");
        assert_eq!(
            kept,
            RAM_RESERVE_MIN_MIB.max(ram / RAM_RESERVE_DIVISOR),
            "{ram}"
        );
    }
}
