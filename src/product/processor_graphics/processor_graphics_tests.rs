//! The rule of the processor's graphics as a card, over the adapter lists of synthetic PCs.

use super::*;
use crate::platform::machine::DisplayAdapter;
use crate::product::gpu_adapters::{amd_cards, amd_processor_graphics};

const GIB: u64 = 1024 * 1024 * 1024;

fn adapter(name: &str, hardware_id: &str, bytes: Option<u64>) -> DisplayAdapter {
    DisplayAdapter {
        name: name.into(),
        hardware_id: hardware_id.into(),
        memory_bytes: bytes,
    }
}

/// What the inventory reads of `adapters`: the cards, then the rule.
fn listed(adapters: &[DisplayAdapter]) -> Listed {
    settle(amd_cards(adapters), amd_processor_graphics(adapters))
}

fn strata_halo(bytes: Option<u64>) -> DisplayAdapter {
    adapter(
        "AMD Radeon(TM) 8060S Graphics",
        "PCI\\VEN_1002&DEV_1586",
        bytes,
    )
}

#[test]
fn processor_graphics_alone_with_a_large_share_are_the_pcs_card() {
    let pc = listed(&[strata_halo(Some(96 * GIB))]);
    assert!(pc.processor_graphics);
    assert_eq!(pc.gpu.len(), 1);
    assert_eq!(pc.gpu[0].name, "AMD Radeon(TM) 8060S Graphics");
    assert_eq!(pc.gpu[0].memory_mib, Some(96 * 1024));
}

#[test]
fn a_share_below_four_gib_or_none_stated_is_no_card() {
    for bytes in [Some(2 * GIB), Some(4 * GIB - 1), None] {
        let pc = listed(&[strata_halo(bytes)]);
        assert!(pc.gpu.is_empty(), "{bytes:?}");
        assert!(!pc.processor_graphics, "{bytes:?}");
    }
    assert!(listed(&[strata_halo(Some(4 * GIB))]).processor_graphics);
}

#[test]
fn beside_another_card_the_processor_graphics_stay_out() {
    // This PC: an RTX 5090 (listed by `nvidia-smi`) and the 2 GiB of the processor's graphics.
    let nvidia = GpuDevice {
        name: "NVIDIA GeForce RTX 5090".into(),
        memory_mib: Some(32_607),
        driver: None,
        compute_cap: None,
    };
    let adapters = [strata_halo(Some(96 * GIB))];
    let pc = settle(vec![nvidia], amd_processor_graphics(&adapters));
    assert_eq!(pc.gpu.len(), 1);
    assert_eq!(pc.gpu[0].name, "NVIDIA GeForce RTX 5090");
    assert!(!pc.processor_graphics);
}

#[test]
fn a_discrete_amd_card_beside_processor_graphics_is_the_only_card() {
    let pc = listed(&[
        strata_halo(Some(96 * GIB)),
        adapter(
            "AMD Radeon RX 7900 XTX",
            "PCI\\VEN_1002&DEV_744C",
            Some(24 * GIB),
        ),
    ]);
    assert_eq!(pc.gpu.len(), 1);
    assert_eq!(pc.gpu[0].name, "AMD Radeon RX 7900 XTX");
    assert!(!pc.processor_graphics);
}

#[test]
fn two_adapters_of_a_large_share_are_both_kept() {
    let pc = listed(&[
        adapter(
            "AMD Radeon(TM) Graphics",
            "PCI\\VEN_1002&DEV_1",
            Some(8 * GIB),
        ),
        adapter(
            "AMD Radeon(TM) Graphics",
            "PCI\\VEN_1002&DEV_2",
            Some(8 * GIB),
        ),
    ]);
    assert_eq!(pc.gpu.len(), 2);
    assert!(pc.processor_graphics);
}

#[test]
fn another_maker_is_no_processor_graphics_of_amd() {
    let intel = adapter(
        "Intel(R) Arc(TM) Graphics",
        "PCI\\VEN_8086&DEV_7D55",
        Some(8 * GIB),
    );
    assert!(amd_processor_graphics(&[intel]).is_empty());
}
