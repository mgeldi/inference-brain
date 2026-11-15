//! The choice of Strata's engine build as a table of cards: the three machines of the acceptance
//! list, every capability against the four drivers that matter (below the oldest floor, at it, one
//! step under the CUDA 13 floor, at it), and the figures that could not be read. The table is the
//! one Strata's own `arch_covers` and `select_engine` give for the v0.2.13 feed's `archs` (the same as v0.2.11's) and
//! `min_driver`.
use super::*;

fn driver(text: &str) -> Option<DriverVersion> {
    Some(text.parse().unwrap())
}

fn cap(text: &str) -> Option<ComputeCap> {
    Some(text.parse().unwrap())
}

fn choose(driver_text: &str, cap_text: &str) -> Result<StrataVariant, VariantRefusal> {
    strata_variant(driver(driver_text), cap(cap_text))
}

/// What a row of the table expects.
#[derive(Clone, Copy, Debug)]
enum Expect {
    Cuda13,
    Cuda12,
    /// The driver is below 575.51: refused, with that floor.
    TooOld,
    /// The card is below 6.0: refused whatever the driver.
    NoCode,
}

use Expect::{Cuda12, Cuda13, NoCode, TooOld};

/// The drivers of the columns.
const DRIVERS: [&str; 4] = ["570.86", "575.51", "580.64", "580.65"];

/// Capability, then the outcome on each of `DRIVERS`.
const TABLE: [(&str, [Expect; 4]); 17] = [
    ("3.5", [NoCode, NoCode, NoCode, NoCode]),
    ("5.2", [NoCode, NoCode, NoCode, NoCode]),
    ("6.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("6.1", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("7.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("7.5", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("8.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("8.6", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("8.7", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("8.9", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("9.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("10.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("10.3", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("11.0", [TooOld, Cuda12, Cuda12, Cuda12]),
    ("12.0", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("12.1", [TooOld, Cuda12, Cuda12, Cuda13]),
    ("13.0", [TooOld, Cuda12, Cuda12, Cuda13]),
];

#[test]
fn every_capability_takes_the_build_strata_would_select_on_each_driver() {
    for (capability, row) in TABLE {
        for (driver_text, expect) in DRIVERS.into_iter().zip(row) {
            let got = choose(driver_text, capability);
            let context = format!("capability {capability} on driver {driver_text}");
            match expect {
                Cuda13 => assert_eq!(got, Ok(StrataVariant::Cuda13), "{context}"),
                Cuda12 => assert_eq!(got, Ok(StrataVariant::Cuda12), "{context}"),
                TooOld => assert_eq!(
                    got,
                    Err(VariantRefusal::DriverTooOld {
                        found: driver_text.parse().unwrap(),
                        floor: DriverVersion::new(575, 51),
                    }),
                    "{context}"
                ),
                NoCode => assert_eq!(
                    got,
                    Err(VariantRefusal::CardUnsupported {
                        cap: capability.parse().unwrap()
                    }),
                    "{context}"
                ),
            }
        }
    }
}

#[test]
fn the_cards_of_the_acceptance_list_take_the_build_they_are_built_for() {
    let table = [
        ("RTX 5090", "615.78", "12.0", StrataVariant::Cuda13),
        ("RTX 3060", "580.65", "8.6", StrataVariant::Cuda13),
        ("GTX 1080", "575.51", "6.1", StrataVariant::Cuda12),
    ];
    for (card, driver, capability, expected) in table {
        assert_eq!(choose(driver, capability), Ok(expected), "{card}");
    }
}

#[test]
fn a_driver_of_the_570_series_is_refused_with_the_floor_in_words() {
    let refusal = choose("570.86", "8.6").unwrap_err();
    assert_eq!(
        refusal,
        VariantRefusal::DriverTooOld {
            found: DriverVersion::new(570, 86),
            floor: DriverVersion::new(575, 51),
        }
    );
    assert_eq!(
        refusal.to_string(),
        "NVIDIA driver 570.86 is older than 575.51, the oldest driver a Strata engine runs on; update the driver to 575.51 or newer"
    );
    // A bare major reads as `570.0`.
    assert!(matches!(
        choose("570", "6.1"),
        Err(VariantRefusal::DriverTooOld { .. })
    ));
}

#[test]
fn an_old_driver_that_cannot_report_a_capability_is_told_to_update_it() {
    // `compute_cap` arrived with drivers far older than the floor: the PC that takes the inventory's
    // retry path states no capability, and the floor is what a person can act on.
    assert_eq!(
        strata_variant(driver("470.1"), None),
        Err(VariantRefusal::DriverTooOld {
            found: DriverVersion::new(470, 1),
            floor: DriverVersion::new(575, 51),
        })
    );
    // A card that no driver helps is told so even then.
    assert_eq!(
        strata_variant(driver("470.1"), cap("5.2")),
        Err(VariantRefusal::CardUnsupported {
            cap: ComputeCap::new(5, 2)
        })
    );
}

#[test]
fn the_capability_is_unknown_only_where_the_driver_is_new_enough() {
    assert_eq!(
        strata_variant(driver("575.51"), None),
        Err(VariantRefusal::CapabilityUnknown)
    );
    assert_eq!(
        strata_variant(driver("615.78"), None),
        Err(VariantRefusal::CapabilityUnknown)
    );
    assert_eq!(
        strata_variant(None, cap("12.0")),
        Err(VariantRefusal::DriverUnknown)
    );
    assert_eq!(
        strata_variant(None, None),
        Err(VariantRefusal::DriverUnknown)
    );
}

#[test]
fn the_patch_of_a_linux_driver_does_not_count_against_a_floor() {
    assert_eq!(choose("580.65.06", "8.6"), Ok(StrataVariant::Cuda13));
    assert_eq!(choose("575.51.03", "6.1"), Ok(StrataVariant::Cuda12));
}

#[test]
fn the_refusal_texts_name_the_floor_and_the_card() {
    assert_eq!(
        choose("615.78", "5.2").unwrap_err().to_string(),
        "a card with compute capability 5.2 is older than any Strata engine is built for (compute capability 6.0 or newer)"
    );
    assert_eq!(
        strata_variant(driver("575.51"), None)
            .unwrap_err()
            .to_string(),
        "the card's compute capability could not be read, so no Strata engine can be chosen for this card"
    );
}

#[test]
fn a_variant_names_itself_as_the_release_packages_do() {
    assert_eq!(StrataVariant::Cuda13.to_string(), "cuda13");
    assert_eq!(StrataVariant::Cuda12.as_str(), "cuda12");
    assert_eq!(StrataVariant::Cuda13.driver_floor().to_string(), "580.65");
    assert_eq!(StrataVariant::Cuda12.driver_floor().to_string(), "575.51");
    let lowest = StrataVariant::PREFERRED
        .into_iter()
        .map(StrataVariant::driver_floor)
        .min();
    assert_eq!(lowest, Some(StrataVariant::oldest_driver()));
}

#[test]
fn the_two_cover_rules_are_the_ones_of_cuda() {
    // Machine code: same major, equal or newer minor. sm_86 runs on 8.7 and 8.9, not on 8.0 or 9.0.
    let sm86 = Arch::Machine(ComputeCap::new(8, 6));
    assert!(sm86.covers(ComputeCap::new(8, 6)));
    assert!(sm86.covers(ComputeCap::new(8, 7)));
    assert!(sm86.covers(ComputeCap::new(8, 9)));
    assert!(!sm86.covers(ComputeCap::new(8, 0)));
    assert!(!sm86.covers(ComputeCap::new(9, 0)));
    // PTX: its own capability and every newer one, across majors.
    let compute89 = Arch::Ptx(ComputeCap::new(8, 9));
    assert!(compute89.covers(ComputeCap::new(8, 9)));
    assert!(compute89.covers(ComputeCap::new(9, 0)));
    assert!(compute89.covers(ComputeCap::new(12, 1)));
    assert!(!compute89.covers(ComputeCap::new(8, 6)));
}
