//! The setup entry of a model folder on the Hugging Face tab: the shipped candidate whose folder a
//! repository is, found by the repository's name, and whether its own figures place it on the PC.
//! Synthetic PCs; nothing reaches the hub.

use super::folder_setup::folder_setup;
use crate::product::{GpuDevice, HardwareInventory};

const REPO: &str = "Edge0/Edge0-145B-q3k";

fn pc(card_mib: Option<u64>, ram_mib: Option<u64>) -> HardwareInventory {
    HardwareInventory {
        memory_bytes: ram_mib.map(|mib| mib << 20),
        gpu: card_mib
            .map(|mib| GpuDevice {
                name: "NVIDIA GeForce RTX 5090".to_owned(),
                memory_mib: Some(mib),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    }
}

#[test]
fn the_shipped_edge0_folder_is_set_up_by_its_candidate_and_judged_on_the_pc() {
    // The class the candidate was measured on: a 32 GB card and about 94 GiB of memory.
    let rig = folder_setup(REPO, &pc(Some(32_607), Some(93_184))).expect("the shipped candidate");
    assert_eq!(
        (rig.pair.as_str(), rig.label.as_str()),
        ("edge0-145b-q3k", "Edge0 145B Q3_K")
    );
    assert_eq!(
        rig.runs,
        Some(true),
        "the candidate's own figures place it on its own rig"
    );
    // A small PC is below even the low-RAM floor of the candidate.
    let small = folder_setup(REPO, &pc(Some(8_192), Some(16_384))).expect("the same entry");
    assert_eq!(small.pair, rig.pair);
    assert_eq!(
        small.runs,
        Some(false),
        "16 GiB of memory is below every floor the candidate states"
    );
}

#[test]
fn a_pc_that_states_no_memory_is_not_judged() {
    let no_card = folder_setup(REPO, &pc(None, Some(93_184))).expect("the entry");
    let no_memory = folder_setup(REPO, &pc(Some(32_607), None)).expect("the entry");
    assert_eq!((no_card.runs, no_memory.runs), (None, None));
}

#[test]
fn the_repository_is_found_by_its_name_whatever_its_case_and_no_other_is() {
    let rig = pc(Some(32_607), Some(93_184));
    assert!(folder_setup("edge0/edge0-145b-Q3K", &rig).is_some());
    for other in [
        "Edge0/Edge0-145B-NVFP4",
        "Edge0/Edge0-120B-q3k",
        "someone/else",
        "",
    ] {
        assert!(folder_setup(other, &rig).is_none(), "{other}");
    }
}
