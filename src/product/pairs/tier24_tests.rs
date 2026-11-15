//! The 24 GB class with the shipped candidates on Windows: a colleague's RTX 4090 with 47.6 GiB of
//! RAM, and its neighbours with 32 and 64 GiB. Strata reaches them through its low-RAM floors
//! (`judge::low_ram_applies`); a pair measured on a 32 GB card stays estimated on them.

use super::calibrate::Calibration;
use super::judge::{self, Pools};
use super::rank::recommend;
use super::shipped;
use super::synthetic::{shipped_offer, shipped_offers};
use super::types::{Pair, PairRecommendation, PickBasis, PlacementKind, Purpose, PurposeList};
use super::world::{World, engine_facts};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine, recommend as rank_engines};
use crate::product::recipes::{support_matrix_for, tuning};
use crate::product::{GpuDevice, HardwareInventory, ProductPlatform};

/// What an RTX 4090 reports, MiB.
const RTX_4090_MIB: u64 = 24_564;
/// 47.6 GiB, as the colleague's wizard read it.
const RAM_47_6_GIB_MIB: u64 = 48_742;

fn rtx_4090(ram_mib: u64) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some(ram_mib << 20),
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 4090".to_owned(),
            memory_mib: Some(RTX_4090_MIB),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    })
}

/// The recommendation on `machine` under Windows, Strata registered, the shipped measurements (all
/// of a 32 GB card) as evidence.
fn on_windows(machine: &Machine) -> PairRecommendation {
    let support = support_matrix_for(&ProductPlatform::Windows);
    let registered = vec![(BackendKind::Strata, "0.1.57".to_owned())];
    let evidence: Vec<Evidence> = shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect();
    let ranking = rank_engines(machine, &support, &registered, &evidence);
    let mut world = World {
        machine,
        pools: Pools::of(machine),
        engines: engine_facts(&ranking, &registered, &support, true),
        models: &[],
        free_disk_bytes: Some(2_048 << 30),
        models_dir: None,
        staging_dir: None,
        evidence: &evidence,
        calibration: Calibration::default(),
    };
    world.calibrate(&shipped_offers());
    recommend(&world, &shipped_offers())
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    recommendation
        .lists
        .iter()
        .find(|list| list.purpose == Purpose::General)
        .expect("the general list")
}

fn group(list: &PurposeList, backend: BackendKind) -> Vec<&Pair> {
    list.by_engine
        .iter()
        .filter(|group| group.backend == backend)
        .flat_map(|group| std::iter::once(&group.top).chain(&group.alternatives))
        .collect()
}

/// One line per shown pair, for the report: the list and the engines' groups.
fn describe(list: &PurposeList) -> String {
    let line = |pair: &Pair| {
        let place = pair
            .placement
            .as_ref()
            .map(|p| (p.kind, p.card_mib, p.ram_mib, p.context));
        format!(
            "{} {:?} {:?} {:?} {:?}",
            pair.id, pair.role, pair.basis, pair.speed, place
        )
    };
    let mut out: Vec<String> = list
        .top
        .iter()
        .chain(&list.alternatives)
        .map(line)
        .collect();
    for engine in &list.by_engine {
        out.push(format!("[{}]", engine.backend.as_str()));
        out.extend(
            std::iter::once(&engine.top)
                .chain(&engine.alternatives)
                .map(line),
        );
    }
    out.push(format!("left out {:?}", list.left_out));
    out.join("\n")
}

#[test]
fn a_4090_with_47_6_gib_is_offered_swift_iq2_xs_on_top_and_iq3_xxs_as_better_answers() {
    // The order the maintainer agreed to on 2026-11-14; nobody has measured the class, so every
    // pick of it reads as estimated, none as the maintainer's recommendation.
    let machine = rtx_4090(RAM_47_6_GIB_MIB);
    let recommendation = on_windows(&machine);
    let list = general(&recommendation);
    println!("4090 / 47.6 GiB:\n{}", describe(list));
    let top = list.top.as_ref().expect("a top pick");
    assert_eq!(top.id, "strata-swift-1-5-iq2-xs");
    assert_eq!(top.basis, PickBasis::Estimated);
    assert!(
        matches!(top.speed, Some(super::types::PairSpeed::Estimated { .. })),
        "a figure of a 32 GB card is no speed of this PC: {:?}",
        top.speed
    );
    let placement = top.placement.as_ref().expect("judged");
    assert_eq!(placement.kind, PlacementKind::ExpertsInMemory);
    assert!(placement.low_ram, "the low-RAM mode is said");
    // In the low-RAM mode system memory holds only the experts the card does not.
    let ram = placement.ram_mib.expect("a figure");
    assert!(ram < RAM_47_6_GIB_MIB, "{ram} MiB in RAM");
    let better = (list.alternatives.iter())
        .find(|pair| pair.id == "strata-swift-1-5-iq3-xxs")
        .expect("IQ3_XXS beside it");
    assert_eq!(better.role, super::types::PairRole::BetterAnswers);
    assert_eq!(better.basis, PickBasis::Estimated);
    let pools = Pools::of(&machine);
    assert!(judge::low_ram_applies(
        shipped_offer("strata-swift-1-5-iq2-xs"),
        &pools
    ));
    // IQ3_S read about 30 GB per answer in the emulation: listed as too large, with what it needs.
    let iq3s = (list.too_big.iter())
        .find(|pair| pair.id == "strata-swift-1-5-iq3-s")
        .expect("IQ3_S in the warned list");
    assert!(
        iq3s.needs_ram_mib
            .is_some_and(|need| need > RAM_47_6_GIB_MIB)
    );
    let shown = list.top.iter().chain(&list.alternatives);
    let groups = list
        .by_engine
        .iter()
        .flat_map(|group| std::iter::once(&group.top).chain(&group.alternatives));
    for pair in shown.chain(groups) {
        assert_ne!(
            pair.basis,
            PickBasis::Curated,
            "{}: no statement of the maintainer here",
            pair.id
        );
    }
}

#[test]
fn a_4090_with_32_gib_gets_swift_iq2_xs_and_one_with_64_gib_swift_iq3_s() {
    let small = on_windows(&rtx_4090(32_358));
    let list = general(&small);
    println!("4090 / 31.6 GiB:\n{}", describe(list));
    let strata = group(list, BackendKind::Strata);
    assert_eq!(
        strata.first().map(|pair| pair.id.as_str()),
        Some("strata-swift-1-5-iq2-xs")
    );
    assert!(strata.iter().all(|pair| !pair.id.contains("iq3")));

    let large = on_windows(&rtx_4090(64_536));
    let list = general(&large);
    println!("4090 / 63 GiB:\n{}", describe(list));
    let strata = group(list, BackendKind::Strata);
    let pick = strata.first().expect("Strata has a group here");
    assert_eq!(pick.id, "strata-swift-1-5-iq3-s");
    // Every expert in RAM there: no low-RAM mode.
    let pools = Pools::of(&rtx_4090(64_536));
    assert!(!judge::low_ram_applies(
        shipped_offer("strata-swift-1-5-iq3-s"),
        &pools
    ));
}

#[test]
fn a_low_ram_floor_stands_below_a_stated_floor_and_adds_plain_words_to_the_row() {
    use super::check;
    use super::prepared::{low_ram_args, row_fields_on};
    use super::synthetic::{PREPARED_TAIL, machine_mib, prepared_file};
    let low = "\n[candidate.low_ram]\nram_mib = 30000\nmemory_mib = 50000\nrow_args = [\"--resident-experts\"]\n";
    let offer = check::parse("p.toml", &prepared_file(&format!("{PREPARED_TAIL}{low}")))
        .expect("valid")
        .remove(0);
    // 16 GB + 40 GB: below the floor (48000 MiB of RAM), at the low-RAM floor.
    let small = Pools::of(&machine_mib(16_384, 40_960));
    assert!(judge::low_ram_applies(&offer, &small));
    assert_eq!(low_ram_args(&offer, &small), ["--resident-experts"]);
    let model = std::path::Path::new("/models/example-org/Example-Prepared-GGUF/model.gguf");
    let row =
        row_fields_on(&offer, &super::prepared::places(&offer, model), &small).expect("expands");
    assert_eq!(row.last().map(String::as_str), Some("--resident-experts"));
    // At the floor the row is the candidate's own; below the low-RAM floor nothing applies.
    let large = Pools::of(&machine_mib(16_384, 65_536));
    assert!(!judge::low_ram_applies(&offer, &large));
    assert!(low_ram_args(&offer, &large).is_empty());
    assert!(!judge::low_ram_applies(
        &offer,
        &Pools::of(&machine_mib(16_384, 16_384))
    ));
    // Above the floor, without a floor, or naming a place: refused.
    for bad in [
        low.replace("30000", "50000"),
        low.replace("[\"--resident-experts\"]", "[\"{work}/x\"]"),
        low.replace("[\"--resident-experts\"]", "[]"),
    ] {
        assert!(
            check::parse("p.toml", &prepared_file(&format!("{PREPARED_TAIL}{bad}"))).is_err(),
            "{bad}"
        );
    }
    let no_floor = PREPARED_TAIL.replace(
        "[candidate.floor]\nram_mib = 48000\nmemory_mib = 62000\n",
        "",
    );
    assert!(check::parse("p.toml", &prepared_file(&format!("{no_floor}{low}"))).is_err());
}

/// The pairs that fit nowhere are listed after the ones that fit, one for each the footnote counts,
/// with what they need and the place a setup would ask: on 32 GiB Swift IQ3_S and the Unsloth file
/// need more memory than the PC has.
#[test]
fn the_pairs_that_do_not_fit_are_listed_with_what_they_need() {
    let small = on_windows(&rtx_4090(32_358));
    for list in &small.lists {
        assert_eq!(
            list.too_big.len(),
            usize::try_from(list.left_out.too_big).unwrap(),
            "{:?}",
            list.purpose
        );
        for pair in &list.too_big {
            let place = pair.placement.as_ref().expect("the place a setup asks");
            assert_eq!(place.card_mib, None, "{}", pair.id);
            assert!(pair.needs_ram_mib.is_some() || pair.needs_card_mib.is_some());
            let fits = list
                .top
                .iter()
                .chain(&list.alternatives)
                .any(|shown| shown.id == pair.id);
            assert!(!fits, "{} is listed as fitting too", pair.id);
        }
    }
    let general = general(&small);
    let ids: Vec<&str> = general
        .too_big
        .iter()
        .map(|pair| pair.id.as_str())
        .collect();
    assert!(ids.contains(&"strata-swift-1-5-iq3-s"), "{ids:?}");
    let iq3s = (general.too_big.iter())
        .find(|pair| pair.id == "strata-swift-1-5-iq3-s")
        .unwrap();
    assert_eq!(
        iq3s.placement.as_ref().unwrap().kind,
        PlacementKind::ExpertsInMemory
    );
    assert!(iq3s.needs_ram_mib.unwrap() > 32_358);
}
