//! The rule of the processor's graphics as a card, over the adapter lists of synthetic PCs.

use super::*;
use crate::platform::machine::DisplayAdapter;
use crate::product::gpu_adapters::{amd_cards, amd_processor_graphics};

const GIB: u64 = 1024 * 1024 * 1024;

fn adapter(name: &str, hardware_id: &str, bytes: u64) -> DisplayAdapter {
    DisplayAdapter {
        name: name.into(),
        hardware_id: hardware_id.into(),
        memory_bytes: Some(bytes),
    }
}

fn strata_halo(bytes: u64) -> DisplayAdapter {
    adapter(
        "AMD Radeon(TM) 8060S Graphics",
        "PCI\\VEN_1002&DEV_1586",
        bytes,
    )
}

#[test]
fn beside_a_dedicated_card_the_processor_graphics_stay_out() {
    // This PC: an RTX 5090 (listed by `nvidia-smi`) and processor graphics: unchanged.
    let nvidia = GpuDevice {
        name: "NVIDIA GeForce RTX 5090".into(),
        memory_mib: Some(32_607),
        driver: None,
        compute_cap: None,
    };
    let adapters = [strata_halo(96 * GIB)];
    let pc = settle(vec![nvidia], amd_processor_graphics(&adapters));
    assert_eq!(pc.gpu.len(), 1);
    assert_eq!(pc.gpu[0].name, "NVIDIA GeForce RTX 5090");
    assert!(!pc.processor_graphics);
}

#[test]
fn alone_with_four_gib_or_more_of_their_own_they_are_the_pcs_card() {
    let adapters = [strata_halo(96 * GIB)];
    let pc = settle(amd_cards(&adapters), amd_processor_graphics(&adapters));
    assert!(pc.processor_graphics);
    assert_eq!(pc.gpu.len(), 1);
    assert_eq!(pc.gpu[0].memory_mib, Some(96 * 1024));
    let edge = [strata_halo(4 * GIB)];
    assert!(settle(amd_cards(&edge), amd_processor_graphics(&edge)).processor_graphics);
}

#[test]
fn below_four_gib_or_from_another_maker_they_are_no_card() {
    let small = [strata_halo(4 * GIB - 1)];
    let pc = settle(amd_cards(&small), amd_processor_graphics(&small));
    assert!(pc.gpu.is_empty() && !pc.processor_graphics);
    let intel = [adapter(
        "Intel(R) Arc(TM) Graphics",
        "PCI\\VEN_8086&DEV_7D55",
        8 * GIB,
    )];
    let pc = settle(amd_cards(&intel), amd_processor_graphics(&intel));
    assert!(pc.gpu.is_empty() && !pc.processor_graphics);
}
