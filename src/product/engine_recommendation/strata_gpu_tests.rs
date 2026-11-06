//! A PC without an NVIDIA card gets no Strata engine to choose a build for: the ranking marks the
//! engine as needing a card (`Unavailable::NeedsGpu`) before any driver or capability is looked at,
//! and a card of another maker does not stand in for one.
use super::machine::Machine;
use super::rank::recommend;
use super::types::{InstallRoute, Unavailable};
use crate::backend_kind::{BackendKind, GpuVendor};
use crate::product::recipes::support_matrix_for;
use crate::product::{GpuDevice, HardwareInventory, ProductPlatform};

fn strata_route(hardware: &HardwareInventory) -> InstallRoute {
    let ranking = recommend(
        &Machine::of(hardware),
        &support_matrix_for(&ProductPlatform::Linux),
        &[],
        &[],
    );
    ranking
        .engines
        .into_iter()
        .find(|engine| engine.backend == BackendKind::Strata)
        .map(|engine| engine.route)
        .expect("the ranking lists Strata")
}

fn card(name: &str) -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: name.to_owned(),
            memory_mib: Some(16_384),
            driver: Some("580.65".to_owned()),
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

#[test]
fn no_card_at_all_leaves_strata_needing_an_nvidia_card() {
    assert_eq!(
        strata_route(&HardwareInventory::default()),
        InstallRoute::Unavailable(Unavailable::NeedsGpu {
            vendors: vec![GpuVendor::Nvidia]
        })
    );
}

#[test]
fn a_card_of_another_maker_leaves_strata_needing_an_nvidia_card() {
    assert_eq!(
        strata_route(&card("AMD Radeon RX 7900 XTX")),
        InstallRoute::Unavailable(Unavailable::NeedsGpu {
            vendors: vec![GpuVendor::Nvidia]
        })
    );
}

#[test]
fn an_nvidia_card_whose_capability_is_not_stated_is_still_a_card() {
    assert!(strata_route(&card("NVIDIA GeForce GTX 1080")).is_available());
}
