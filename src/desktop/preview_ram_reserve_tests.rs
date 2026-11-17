//! The reserve of system memory the preview serves beside the host's figures
//! (`launcher::fit::ram_margin`): the page compares what the programs running now leave after a
//! launch with it, and holds no number of its own.

use super::preview::MachineMemory;
use super::preview_reach_tests::{case, swift};

#[test]
fn the_ram_facts_serve_the_reserve_of_the_host_beside_its_total_and_what_is_free() {
    // The host of the live run: 92 GB, five percent of which is more than the 4 GiB floor.
    let served = MachineMemory {
        ram_total_mib: Some(94_208),
        ram_free_mib: Some(1_000),
        ..MachineMemory::default()
    }
    .ram_facts();
    assert_eq!(
        (served.total_mib, served.free_mib, served.reserve_mib),
        (Some(94_208), Some(1_000), Some(4_710))
    );
    let unread = MachineMemory::default().ram_facts();
    assert_eq!(
        unread.reserve_mib, None,
        "no host figure, no reserve to serve"
    );
}

#[test]
fn a_preview_carries_the_reserve_of_its_host() {
    // The preview's synthetic host has 64,000 MiB: the floor.
    let preview = case(&swift(), "")
        .try_preview("plain", &[])
        .expect("the row previews");
    assert_eq!(preview.ram.total_mib, Some(64_000));
    assert_eq!(preview.ram.reserve_mib, Some(4_096));
    let json = serde_json::to_value(&preview).expect("serialises");
    assert_eq!(json["ram"]["reserve_mib"], 4_096);
}
