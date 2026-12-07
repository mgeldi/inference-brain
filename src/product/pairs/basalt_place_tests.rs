//! Where the two shipped Basalt packs run: placed from the floor each states (`own_pack`), given the
//! speed measured on the RTX 5090 they were taken on (`pairs/measured/`), and recommended where the
//! maintainer's statements say so, on a card the engine runs on. Synthetic throughout: nothing reaches
//! the hub and no engine is started.

use super::judge::{self, Pools};
use super::rank::recommend;
use super::shipped;
use super::speed;
use super::synthetic::{Fixture, shipped_offer, shipped_offers};
use super::types::{
    Pair, PairRecommendation, PairSpeed, PickBasis, Placement, PlacementKind, Purpose, PurposeList,
};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine};
use crate::product::recipes::tuning;
use crate::product::{ComputeCap, GpuDevice, HardwareInventory};

const GIB: u64 = 1_024;
/// What the RTX 5090 of the measurements reports, MiB.
const RTX_5090_MIB: u64 = 32_607;
const SMALL: &str = "qwen38-27b-basalt";
const LARGE: &str = "qwen38-flash-next-basalt";

/// A PC with one card named `name` of `card_mib` MiB that reports `cap`, and `ram_gib` GiB of system
/// memory.
fn pc(name: &str, card_mib: u64, cap: Option<ComputeCap>, ram_gib: u64) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some((ram_gib * GIB) << 20),
        gpu: vec![GpuDevice {
            name: name.to_owned(),
            memory_mib: Some(card_mib),
            driver: None,
            compute_cap: cap,
        }],
        ..HardwareInventory::default()
    })
}

/// The 5090 of the measurements (Blackwell, 12.0) with `ram_gib` GiB of system memory.
fn rtx_5090(ram_gib: u64) -> Machine {
    pc(
        "NVIDIA GeForce RTX 5090",
        RTX_5090_MIB,
        Some(ComputeCap::new(12, 0)),
        ram_gib,
    )
}

/// The measurements the build ships, as the evidence the engine ranking and the pairs read.
fn shipped_evidence() -> Vec<Evidence> {
    shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect()
}

/// The recommendation for `machine` over the shipped candidates and the shipped measurements, on
/// Linux with no engine registered (Basalt installs by itself there).
fn recommended(machine: Machine) -> PairRecommendation {
    let mut fixture = Fixture::on(machine);
    fixture.evidence = shipped_evidence();
    recommend(&fixture.world(), &shipped_offers())
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    recommendation
        .lists
        .iter()
        .find(|list| list.purpose == Purpose::General)
        .expect("the general list")
}

/// Every pair of the list that is placed on this PC: the top, the alternatives and each engine's
/// pick and alternatives.
fn placed(list: &PurposeList) -> Vec<&Pair> {
    let picks = list
        .by_engine
        .iter()
        .flat_map(|group| std::iter::once(&group.top).chain(&group.alternatives));
    list.top
        .iter()
        .chain(&list.alternatives)
        .chain(picks)
        .collect()
}

fn placed_pair<'a>(list: &'a PurposeList, id: &str) -> Option<&'a Pair> {
    placed(list).into_iter().find(|pair| pair.id == id)
}

fn listed_too_big<'a>(list: &'a PurposeList, id: &str) -> Option<&'a Pair> {
    list.too_big.iter().find(|pair| pair.id == id)
}

fn basalt_pick(list: &PurposeList) -> &str {
    list.by_engine
        .iter()
        .find(|group| group.backend == BackendKind::Basalt)
        .map(|group| group.top.id.as_str())
        .expect("a Basalt pick")
}

fn measured_speed(pair: &Pair) -> (f64, Option<u64>, Option<u64>) {
    let Some(PairSpeed::Measured {
        tokens_per_second,
        vram_mib,
        ram_mib,
        ..
    }) = pair.speed.as_ref()
    else {
        panic!("{}: not a measured speed: {:?}", pair.id, pair.speed);
    };
    (*tokens_per_second, *vram_mib, *ram_mib)
}

fn placement_of(pair: &Pair) -> &Placement {
    pair.placement.as_ref().expect("a judged pair")
}

#[test]
fn the_5090_with_91_gib_is_recommended_flash_next_and_places_the_27b_beside_it() {
    let recommendation = recommended(rtx_5090(91));
    let list = general(&recommendation);
    let top = list.top.as_ref().expect("a top pick");
    assert_eq!(top.id, LARGE);
    assert_eq!(basalt_pick(list), LARGE);
    // The place is the floor, on the card, with the candidate's own memory (context).
    let place = placement_of(top);
    assert_eq!(place.kind, PlacementKind::Card);
    assert_eq!(
        (place.card_mib, place.ram_mib),
        (Some(28_160), Some(41_268))
    );
    assert_eq!((place.context, place.lowered_from), (32_768, None));
    assert_eq!((place.gpu_layers, place.low_ram), (None, false));
    // The speed is the figure measured on this very rig, and says so.
    assert_eq!(top.basis, PickBasis::Measured);
    assert_eq!(
        measured_speed(top),
        (247.0, Some(RTX_5090_MIB), Some(91 * GIB))
    );
    // The 27B pack is placed too, with its own floor and its own figure.
    let small = placed_pair(list, SMALL).expect("the 27B pack is placed");
    let place = placement_of(small);
    assert_eq!(place.kind, PlacementKind::Card);
    assert_eq!((place.card_mib, place.ram_mib), (Some(16_384), Some(2_458)));
    assert_eq!(measured_speed(small).0, 232.0);
    // Neither is listed among the pairs that do not fit.
    assert!(listed_too_big(list, LARGE).is_none() && listed_too_big(list, SMALL).is_none());
}

#[test]
fn the_5090_with_48_gib_is_recommended_the_27b_and_flash_next_is_listed_with_its_needs() {
    let recommendation = recommended(rtx_5090(48));
    let list = general(&recommendation);
    // The pick of the list and of the engine is the pack whose load keeps 2.4 GiB in RAM, not the
    // one that pins 40.3 GiB.
    assert_eq!(list.top.as_ref().map(|pair| pair.id.as_str()), Some(SMALL));
    assert_eq!(basalt_pick(list), SMALL);
    assert!(placed_pair(list, LARGE).is_none());
    let large = listed_too_big(list, LARGE).expect("Flash-Next is listed as too big");
    assert_eq!(
        (large.needs_card_mib, large.needs_ram_mib),
        (Some(28_160), Some(41_268))
    );
    let small = placed_pair(list, SMALL).expect("the 27B pack is placed");
    assert_eq!(placement_of(small).kind, PlacementKind::Card);
    // 48 GiB is within a factor of two of the 91 GiB the figure was taken with: a comparison figure,
    // shown with its rig, and no claim that the pair is measured on this PC.
    assert_eq!(
        measured_speed(small),
        (232.0, Some(RTX_5090_MIB), Some(91 * GIB))
    );
    assert_eq!(small.basis, PickBasis::Curated);
}

#[test]
fn a_32_gb_card_that_is_not_blackwell_is_offered_neither_pack() {
    let cards = [
        ("NVIDIA Tesla V100 32GB", Some(ComputeCap::new(7, 0))),
        (
            "NVIDIA RTX 5000 Ada Generation",
            Some(ComputeCap::new(8, 9)),
        ),
        // A card that reports no capability is not taken for Blackwell: the install recipe refuses
        // it the same way.
        ("NVIDIA GeForce RTX 5090", None),
    ];
    for (name, cap) in cards {
        let recommendation = recommended(pc(name, RTX_5090_MIB, cap, 91));
        for list in &recommendation.lists {
            for id in [SMALL, LARGE] {
                assert!(placed_pair(list, id).is_none(), "{name}: {id} is placed");
                assert!(
                    listed_too_big(list, id).is_none(),
                    "{name}: {id} is too big"
                );
            }
            assert_eq!(list.left_out.engine_unavailable, 3, "{name}: the engine");
        }
    }
}

#[test]
fn a_pc_whose_card_is_blackwell_among_others_runs_the_packs() {
    // Two cards, one of them Blackwell: the engine has a card it runs on.
    let machine = Machine::of(&HardwareInventory {
        memory_bytes: Some((91 * GIB) << 20),
        gpu: vec![
            GpuDevice {
                name: "NVIDIA GeForce RTX 3090".to_owned(),
                memory_mib: Some(24_576),
                driver: None,
                compute_cap: Some(ComputeCap::new(8, 6)),
            },
            GpuDevice {
                name: "NVIDIA GeForce RTX 5090".to_owned(),
                memory_mib: Some(RTX_5090_MIB),
                driver: None,
                compute_cap: Some(ComputeCap::new(12, 0)),
            },
        ],
        ..HardwareInventory::default()
    });
    // Basalt names one architecture, 12.0, and no other engine names any.
    for kind in BackendKind::ALL {
        let wanted = (kind == BackendKind::Basalt).then_some((12, 0));
        assert_eq!(kind.card_architecture(), wanted, "{}", kind.as_str());
    }
    assert!(machine.runs(BackendKind::Basalt));
    assert!(machine.runs(BackendKind::LlamaCpp));
    assert!(
        !pc(
            "NVIDIA GeForce RTX 3090",
            24_576,
            Some(ComputeCap::new(8, 6)),
            91
        )
        .runs(BackendKind::Basalt)
    );
}

/// The floors of the two packs against the two budgets of the judge: the card keeps a sixteenth of
/// itself and system memory a quarter, and a PC places a pack exactly when what is left holds the
/// floor. One MiB below either budget is the same pair listed with its needs.
#[test]
fn a_pack_is_placed_exactly_when_the_card_and_the_memory_less_their_reserves_hold_its_floor() {
    let place = |id: &str, card_mib: u64, ram_mib: u64| {
        let pools = Pools::of(&super::synthetic::machine_mib(card_mib, ram_mib));
        judge::place(shipped_offer(id), &pools)
    };
    // The 27B: 16384 MiB on the card, 2458 in RAM.
    assert!(place(SMALL, 17_476, 65_536).is_some());
    assert!(place(SMALL, 17_475, 65_536).is_none());
    // Below 16 GiB the memory keeps its floor of 4 GiB, above it a quarter.
    assert!(place(SMALL, 32_607, 6_554).is_some());
    assert!(place(SMALL, 32_607, 6_553).is_none());
    // Flash-Next: 28160 MiB on the card, 41268 in RAM.
    assert!(place(LARGE, 30_037, 55_023).is_some());
    assert!(place(LARGE, 30_036, 55_023).is_none());
    assert!(place(LARGE, 30_037, 55_022).is_none());
    // No card, no memory read: nothing to place on.
    assert!(place(SMALL, 0, 65_536).is_none());
    let unread = Pools::of(&Machine::default());
    assert!(judge::place(shipped_offer(SMALL), &unread).is_none());
}

#[test]
fn a_pack_is_never_estimated_and_no_figure_of_another_class_is_invented() {
    let offer = shipped_offer(LARGE);
    let machine = rtx_5090(91);
    let pools = Pools::of(&machine);
    let place = judge::place(offer, &pools).expect("placed");
    assert_eq!(speed::estimated_tps(offer, &place, &pools), None);
    assert_eq!(speed::estimated_tps_at(offer, &place, &pools, 0), None);
    // A card of 96 GB is more than a factor of two from the 32 GB the figure was taken on: the class
    // rule gives no figure there, and nothing is estimated in its place, so the pair is offered
    // without a speed. It fits all the same (its floor is met), so it is not among the pairs that
    // fit nowhere. (A PC with 32 GiB of system memory was a second case here until a pack's class of
    // system memory became its own floor: the 27B gets its figure there, see
    // `basalt_ram_class_tests`.)
    let strange = [(
        pc(
            "NVIDIA RTX PRO 6000 Blackwell",
            97_887,
            Some(ComputeCap::new(12, 0)),
            128,
        ),
        LARGE,
    )];
    for (machine, id) in strange {
        let mut fixture = Fixture::on(machine);
        fixture.evidence = shipped_evidence();
        let world = fixture.world();
        let offer = shipped_offer(id);
        let place = judge::place(offer, &world.pools).expect("the floor is met");
        assert!(speed::speed_of(offer, &place, &world).is_none(), "{id}");
        let list = recommend(&world, &shipped_offers());
        assert!(
            listed_too_big(general(&list), id).is_none(),
            "{id}: the pack fits, so it is not among the pairs that fit nowhere"
        );
        let pair = placed_pair(general(&list), id).expect("{id}: the pack is placed and offered");
        assert!(
            pair.speed.is_none(),
            "{id}: no figure of another class is invented"
        );
    }
}

/// What the pack arm of the judge leaves alone: the placement of a candidate that is no pack, on the
/// rig the measurements were taken on. The figures are the ones the front end's fixtures
/// (`desktop/ui/src/api/fixturePairs.ts`) state for the same candidates.
#[test]
fn the_placement_of_a_llama_cpp_a_strata_and_an_edge0_pair_is_what_it_was() {
    let pools = Pools::of(&rtx_5090(91));
    let cases = [
        ("qwen3-8b", PlacementKind::Card, 11_450, None, 32_768),
        (
            "gpt-oss-120b",
            PlacementKind::ExpertsInMemory,
            6_546,
            Some(58_256),
            32_768,
        ),
        (
            "strata-swift-1-5-iq3-s",
            PlacementKind::ExpertsInMemory,
            30_570,
            Some(50_373),
            32_768,
        ),
        (
            "strata-unsloth-ud-iq4-xs",
            PlacementKind::ExpertsInMemory,
            30_570,
            Some(59_998),
            32_768,
        ),
        (
            "edge0-145b-q3k",
            PlacementKind::ExpertsInMemory,
            30_570,
            Some(44_920),
            131_072,
        ),
    ];
    for (id, kind, card, ram, context) in cases {
        let place = judge::place(shipped_offer(id), &pools).expect(id);
        assert_eq!(
            (
                place.kind,
                place.card_mib,
                place.ram_mib,
                place.context,
                place.low_ram
            ),
            (kind, Some(card), ram, context, false),
            "{id}"
        );
    }
}
