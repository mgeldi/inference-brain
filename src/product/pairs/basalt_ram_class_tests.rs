//! The class of system memory of a Basalt pack's measured speed: the pack's own floor, not a factor
//! of two around the 91 GiB the figures were taken with (`engine_recommendation::measured_for_pack`).
//! The 27B pack keeps all but 2.4 GiB on the card, so a PC with little system memory that meets its
//! floor gets the figure; Flash-Next pins 40.3 GiB and a small PC stays below its floor. The card
//! class rule is as it was. Synthetic throughout: nothing reaches the hub and no engine is started.

use super::judge;
use super::rank::recommend;
use super::shipped;
use super::speed;
use super::synthetic::{Fixture, shipped_offer, shipped_offers};
use super::types::{Pair, PairRecommendation, PairSpeed, PickBasis, Purpose, PurposeList};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine, measured_for, measured_for_pack};
use crate::product::recipes::tuning;
use crate::product::{ComputeCap, GpuDevice, HardwareInventory};

const GIB: u64 = 1_024;
/// What the RTX 5090 of the measurements reports, MiB.
const RTX_5090_MIB: u64 = 32_607;
const SMALL: &str = "qwen38-27b-basalt";
const LARGE: &str = "qwen38-flash-next-basalt";

fn pc(name: &str, card_mib: u64, ram_gib: u64) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some((ram_gib * GIB) << 20),
        gpu: vec![GpuDevice {
            name: name.to_owned(),
            memory_mib: Some(card_mib),
            driver: None,
            compute_cap: Some(ComputeCap::new(12, 0)),
        }],
        ..HardwareInventory::default()
    })
}

/// The 5090 of the measurements with `ram_gib` GiB of system memory.
fn rtx_5090(ram_gib: u64) -> Machine {
    pc("NVIDIA GeForce RTX 5090", RTX_5090_MIB, ram_gib)
}

fn shipped_evidence() -> Vec<Evidence> {
    shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect()
}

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

fn too_big<'a>(list: &'a PurposeList, id: &str) -> Option<&'a Pair> {
    list.too_big.iter().find(|pair| pair.id == id)
}

/// The pairs of the list that are placed on this PC: the top, the alternatives and each engine's
/// pick and alternatives.
fn placed<'a>(list: &'a PurposeList, id: &str) -> Option<&'a Pair> {
    let picks = list
        .by_engine
        .iter()
        .flat_map(|group| std::iter::once(&group.top).chain(&group.alternatives));
    list.top
        .iter()
        .chain(&list.alternatives)
        .chain(picks)
        .find(|pair| pair.id == id)
}

/// The 27B on a 5090 with 32 GiB: recommended, placed on the card with its floor, and given the
/// figure measured on the 91 GiB rig, shown with that rig and not as measured on this PC.
#[test]
fn a_5090_with_32_gib_is_recommended_the_27b_with_its_measured_speed() {
    let recommendation = recommended(rtx_5090(32));
    let list = general(&recommendation);
    let top = list.top.as_ref().expect("a top pick");
    assert_eq!(top.id, SMALL);
    assert!(
        too_big(list, SMALL).is_none(),
        "the 27B fits and has a speed"
    );
    let Some(PairSpeed::Measured {
        tokens_per_second,
        vram_mib,
        ram_mib,
        ..
    }) = top.speed.as_ref()
    else {
        panic!("a measured speed: {:?}", top.speed);
    };
    assert_eq!(
        (*tokens_per_second, *vram_mib, *ram_mib),
        (232.0, Some(RTX_5090_MIB), Some(91 * GIB))
    );
    // The statement of the maintainer (card from 31000 MiB, memory from 30000 MiB) applies; the
    // figure is of another PC's memory, so the basis is not "measured on this rig".
    assert_eq!(top.basis, PickBasis::Curated);
    let place = top.placement.as_ref().expect("placed");
    assert_eq!((place.card_mib, place.ram_mib), (Some(16_384), Some(2_458)));
}

/// Flash-Next pins 40.3 GiB of system memory: its floor, not the class rule, keeps the 32 GiB PC
/// from it, and it is listed with what it needs.
#[test]
fn flash_next_stays_too_big_on_a_5090_with_32_gib() {
    let recommendation = recommended(rtx_5090(32));
    let list = general(&recommendation);
    let large = too_big(list, LARGE).expect("Flash-Next is listed as too big");
    assert_eq!(
        (large.needs_card_mib, large.needs_ram_mib),
        (Some(28_160), Some(41_268))
    );
    assert!(large.speed.is_none());
    let machine = rtx_5090(32);
    let mut fixture = Fixture::on(machine);
    fixture.evidence = shipped_evidence();
    let world = fixture.world();
    assert!(judge::place(shipped_offer(LARGE), &world.pools).is_none());
}

/// The figure follows the floor: a PC with 12 GiB meets the 27B's 2.4 GiB and gets it, a PC with
/// 4 GiB does not meet it and is placed nothing, so it is listed with its needs and no speed.
#[test]
fn the_27b_gets_its_figure_wherever_the_floor_is_met_and_nowhere_else() {
    let recommendation = recommended(rtx_5090(12));
    let list = general(&recommendation);
    // Other engines' models lead on a PC like this; the 27B is Basalt's pick, with its figure.
    let pick = list
        .by_engine
        .iter()
        .find(|group| group.backend == BackendKind::Basalt)
        .map(|group| &group.top)
        .expect("a Basalt pick");
    assert_eq!(pick.id, SMALL);
    assert!(matches!(pick.speed, Some(PairSpeed::Measured { .. })));

    let mut fixture = Fixture::on(rtx_5090(4));
    fixture.evidence = shipped_evidence();
    let world = fixture.world();
    assert!(judge::place(shipped_offer(SMALL), &world.pools).is_none());
    let recommendation = recommend(&world, &shipped_offers());
    let small = too_big(general(&recommendation), SMALL).expect("listed with its needs");
    assert!(small.speed.is_none());
}

/// The card rule is as it was: a card of 96 GB is more than twice the 32 GB the figure was taken on,
/// so the 27B is placed there by its floor and gets no figure, and nothing is estimated in its place.
#[test]
fn the_card_class_still_decides() {
    let machine = pc("NVIDIA RTX PRO 6000 Blackwell", 97_887, 32);
    let mut fixture = Fixture::on(machine);
    fixture.evidence = shipped_evidence();
    let world = fixture.world();
    let offer = shipped_offer(SMALL);
    let place = judge::place(offer, &world.pools).expect("the floor is met");
    assert!(speed::speed_of(offer, &place, &world).is_none());
    let recommendation = recommend(&world, &shipped_offers());
    // The pack fits and is offered; the class rule gives no figure on a card of another class and
    // nothing is estimated in its place.
    let list = general(&recommendation);
    assert!(too_big(list, SMALL).is_none(), "the 27B fits");
    let pair = placed(list, SMALL).expect("the 27B is offered");
    assert!(pair.speed.is_none());
}

/// The door itself: for the same figure and the same PC, an engine's ordinary rule asks the system
/// memory to be within a factor of two of the rig's, and the pack's rule asks the floor only.
#[test]
fn only_the_pack_door_leaves_the_system_memory_to_the_floor() {
    let machine = rtx_5090(32);
    let evidence = shipped_evidence();
    let model = shipped_offer(SMALL).model_key();
    assert!(measured_for(&machine, &evidence, BackendKind::Basalt, &model, None).is_none());
    let measured = measured_for_pack(&machine, &evidence, BackendKind::Basalt, &model, None)
        .expect("a figure for the pack");
    assert_eq!(measured.tokens_per_second, 232.0);
    // A card of another class is no figure through either door.
    let other = pc("NVIDIA RTX PRO 6000 Blackwell", 97_887, 128);
    assert!(measured_for_pack(&other, &evidence, BackendKind::Basalt, &model, None).is_none());
}
