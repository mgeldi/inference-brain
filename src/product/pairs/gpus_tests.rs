//! The card's bandwidth by its name: the longest pattern of `pairs/gpus.toml` that is part of the
//! name wins, a laptop name matches only a laptop row and a laptop row never matches a desktop
//! name, the match ignores case, and a name the table does not carry is `None` — which is what
//! leaves the memory-size class as the fallback (`class_gbps`).

use super::gpus::{bandwidth_gbps, card_gbps, class_gbps, table};

#[test]
fn the_shipped_table_parses() {
    // `include_str!` of the file the build ships: an empty table would be a defect of the build.
    assert!(
        table().len() > 40,
        "the shipped table parses into rows, got {}",
        table().len()
    );
    assert!(
        table().iter().all(|row| !row.pattern.is_empty()),
        "no row matches everything"
    );
    assert!(
        table().iter().all(|row| row.bandwidth_gbps > 0),
        "a row of no bandwidth would silence the estimate"
    );
}

#[test]
fn a_card_is_known_by_its_name() {
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 5090"), Some(1792));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4090"), Some(1008));
    assert_eq!(bandwidth_gbps("AMD Radeon RX 7900 XTX"), Some(960));
    assert_eq!(bandwidth_gbps("NVIDIA A100-SXM4-40GB"), Some(1555));
    assert_eq!(bandwidth_gbps("NVIDIA A100-SXM4-80GB"), Some(2039));
    assert_eq!(bandwidth_gbps("NVIDIA A100 80GB PCIe"), Some(1935));
}

#[test]
fn the_longest_pattern_that_is_part_of_the_name_wins() {
    // A 4060 Ti is not a 4060, and a 5070 Ti not a 5070: both rows match, the longer one speaks.
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4060 Ti"), Some(288));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4060"), Some(272));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 5070 Ti"), Some(896));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 5070"), Some(672));
    assert_eq!(
        bandwidth_gbps("NVIDIA GeForce RTX 4070 Ti SUPER"),
        Some(672)
    );
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4070 SUPER"), Some(504));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 3090 Ti"), Some(1008));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 3090"), Some(936));
    assert_eq!(bandwidth_gbps("NVIDIA RTX PRO 6000"), Some(1792));
}

#[test]
fn a_laptop_card_is_not_the_desktop_card_of_the_same_name() {
    assert_eq!(
        bandwidth_gbps("NVIDIA GeForce RTX 4090 Laptop GPU"),
        Some(576)
    );
    assert_eq!(
        bandwidth_gbps("NVIDIA GeForce RTX 5090 Laptop GPU"),
        Some(896)
    );
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4080 Laptop"), Some(432));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4070 Laptop"), Some(256));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4060 Laptop"), Some(256));
    // And a laptop row never answers for a desktop card of the same name.
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 4090"), Some(1008));
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 5090"), Some(1792));
}

#[test]
fn the_match_ignores_case() {
    assert_eq!(bandwidth_gbps("nvidia geforce rtx 5090"), Some(1792));
    assert_eq!(bandwidth_gbps("RTX 5090"), Some(1792));
    assert_eq!(
        bandwidth_gbps("NVIDIA GeForce RTX 4090 LAPTOP GPU"),
        Some(576)
    );
    assert_eq!(bandwidth_gbps("amd radeon rx 7900 xtx"), Some(960));
}

#[test]
fn a_card_the_table_does_not_carry_is_answered_none() {
    for name in [
        "Example Card",
        "NVIDIA TITAN RTX",
        "AMD Radeon RX 6800",
        "Intel Arc A770",
        "Apple M3 Max",
        // A workstation card whose name holds another card's: no part of a name may stand for it.
        "NVIDIA RTX A1000",
        "",
    ] {
        assert_eq!(bandwidth_gbps(name), None, "{name:?} is not in the table");
    }
}

#[test]
fn a_card_of_the_memory_size_class_keeps_the_bandwidth_the_estimate_assumed() {
    for (card_mib, gbps) in [
        (8 * 1024, 300),
        (8 * 1024 + 1, 400),
        (12 * 1024, 400),
        (12 * 1024 + 1, 450),
        (16 * 1024, 450),
        (16 * 1024 + 1, 900),
        (24 * 1024, 900),
        (24 * 1024 + 1, 1_000),
    ] {
        assert_eq!(class_gbps(card_mib), gbps, "{card_mib} MiB");
    }
}

#[test]
fn strix_halo_is_known_by_its_model_number_in_the_name_windows_writes() {
    // "Radeon(TM) 8060S": the "(TM)" would break a pattern that read "Radeon 8060S".
    assert_eq!(bandwidth_gbps("AMD Radeon(TM) 8060S Graphics"), Some(256));
    assert_eq!(bandwidth_gbps("AMD Radeon(TM) 8050S Graphics"), Some(256));
    assert_eq!(bandwidth_gbps("AMD Radeon 780M Graphics"), None);
}

#[test]
fn processor_graphics_never_take_the_class_of_their_size() {
    // A 780M with 16 GiB assigned: the class of 16 GiB (450) describes a card, not shared DDR5.
    let name = Some("AMD Radeon 780M Graphics");
    assert_eq!(class_gbps(16 * 1024), 450);
    assert_eq!(card_gbps(name, 16 * 1024, true), None);
    assert_eq!(card_gbps(name, 16 * 1024, false), Some(450));
    // The name's row answers first on either kind of card.
    assert_eq!(
        card_gbps(Some("AMD Radeon(TM) 8060S Graphics"), 96 * 1024, true),
        Some(256)
    );
}

#[test]
fn a_named_card_that_is_in_the_table_answers_over_its_class() {
    // The 32 GiB card of the benchmark: a name the table carries, so 1792 and not the class's 1000.
    assert_eq!(bandwidth_gbps("NVIDIA GeForce RTX 5090"), Some(1792));
    assert_eq!(class_gbps(32_607), 1_000);
}
