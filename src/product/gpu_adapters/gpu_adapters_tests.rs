//! The classification of display adapters: which are AMD's discrete cards.
use super::*;

const GIB: u64 = 1024 * 1024 * 1024;

fn adapter(name: &str, hardware_id: &str, memory_bytes: Option<u64>) -> DisplayAdapter {
    DisplayAdapter {
        name: name.into(),
        hardware_id: hardware_id.into(),
        memory_bytes,
    }
}

#[test]
fn the_processor_graphics_next_to_an_nvidia_card_is_no_card() {
    let this_pc = [
        adapter(
            "NVIDIA GeForce RTX 5090",
            "PCI\\VEN_10DE&DEV_2B85",
            Some(32 * GIB),
        ),
        adapter(
            "AMD Radeon(TM) Graphics",
            "PCI\\VEN_1002&DEV_13C0",
            Some(2 * GIB),
        ),
    ];
    assert!(amd_cards(&this_pc).is_empty());
}

#[test]
fn the_processor_graphics_are_handed_over_apart_from_the_cards() {
    let adapters = [
        adapter(
            "AMD Radeon(TM) 8060S Graphics",
            "PCI\\VEN_1002&DEV_1586",
            Some(96 * GIB),
        ),
        adapter(
            "AMD Radeon RX 7900 XTX",
            "PCI\\VEN_1002&DEV_744C",
            Some(24 * GIB),
        ),
        adapter(
            "NVIDIA GeForce RTX 5090",
            "PCI\\VEN_10DE&DEV_2B85",
            Some(32 * GIB),
        ),
    ];
    let apart = amd_processor_graphics(&adapters);
    assert_eq!(apart.len(), 1);
    assert_eq!(apart[0].name, "AMD Radeon(TM) 8060S Graphics");
    assert_eq!(apart[0].memory_mib, Some(96 * 1024));
}

#[test]
fn a_discrete_amd_card_is_one_card_with_its_memory() {
    let cards = amd_cards(&[adapter(
        "AMD Radeon RX 7900 XTX",
        "PCI\\VEN_1002&DEV_744C",
        Some(24 * GIB),
    )]);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].name, "AMD Radeon RX 7900 XTX");
    assert_eq!(cards[0].memory_mib, Some(24 * 1024));
    assert_eq!(cards[0].driver, None);
}

#[test]
fn a_name_without_the_makers_word_gets_it() {
    let cards = amd_cards(&[adapter(
        "Radeon RX 6800",
        "PCI\\VEN_1002&DEV_73BF",
        Some(16 * GIB),
    )]);
    assert_eq!(cards[0].name, "AMD Radeon RX 6800");
}

#[test]
fn an_adapter_of_little_memory_is_integrated_whatever_its_name() {
    let small = adapter(
        "AMD Radeon RX 7900 XTX",
        "PCI\\VEN_1002&DEV_744C",
        Some(2 * GIB),
    );
    assert!(amd_cards(&[small]).is_empty());
}

#[test]
fn a_name_ending_in_graphics_is_integrated_whatever_its_memory() {
    let big = adapter(
        "AMD Radeon 780M Graphics",
        "PCI\\VEN_1002&DEV_15BF",
        Some(16 * GIB),
    );
    assert!(amd_cards(&[big]).is_empty());
}

#[test]
fn an_adapter_of_unstated_memory_and_a_card_name_is_kept() {
    let cards = amd_cards(&[adapter(
        "AMD Radeon RX 7800 XT",
        "PCI\\VEN_1002&DEV_747E",
        None,
    )]);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].memory_mib, None);
}

#[test]
fn another_maker_is_ignored_and_the_vendor_id_has_no_case() {
    let other = adapter("Intel Arc A770", "PCI\\VEN_8086&DEV_56A0", Some(16 * GIB));
    assert!(amd_cards(&[other]).is_empty());
    let lower = adapter(
        "AMD Radeon RX 7900 XTX",
        "pci\\ven_1002&dev_744c",
        Some(24 * GIB),
    );
    assert_eq!(amd_cards(&[lower]).len(), 1);
}

#[test]
fn every_card_of_the_list_comes_in_its_order() {
    let two = [
        adapter(
            "AMD Radeon RX 7900 XTX",
            "PCI\\VEN_1002&DEV_744C",
            Some(24 * GIB),
        ),
        adapter(
            "AMD Radeon RX 6800",
            "PCI\\VEN_1002&DEV_73BF",
            Some(16 * GIB),
        ),
    ];
    let names: Vec<String> = amd_cards(&two).into_iter().map(|card| card.name).collect();
    assert_eq!(names, ["AMD Radeon RX 7900 XTX", "AMD Radeon RX 6800"]);
}
