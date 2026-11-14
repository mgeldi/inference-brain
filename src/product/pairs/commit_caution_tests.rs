//! The caution a pack pair carries when the host's free commit is tight: the measured machine of
//! (an RTX 5090 with 93.6 GiB of memory and 77.6 GiB of free commit; the figures of the
//! Swift 1.5 IQ3_S files: 4425 MiB dense, 27466 MiB table, 47963 MiB experts), the boundary of the
//! rule, the hosts that report no commit, and the ranking that keeps such a pair off the top.

use super::check;
use super::judge::{self, COMMIT_HEADROOM_MIB, Pools};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{
    Fixture, GIB, PREPARED_TAIL, Spec, machine_mib, offers_of, prepared_file, shipped_offers,
};
use super::types::{PairCaution, PairRecommendation, Purpose, PurposeList};
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::STRATA_ENGINE_HOST_MIB as ENGINE_HOST_MIB;

const MIB: u64 = 1_048_576;
pub(super) const CARD_MIB: u64 = 32_607;
pub(super) const RAM_MIB: u64 = 95_846;
/// The card less its reserve (1 in 16 of it), which is the budget a pack placement is judged on.
const CARD_BUDGET_MIB: u64 = CARD_MIB - CARD_MIB / 16;
const DENSE_MIB: u64 = 4_425;
const EXPERT_MIB: u64 = 47_963;
const TABLE_MIB: u64 = 27_466;
/// The commit the launch rule charges for the measured pack: the card's budget (the experts it
/// holds and the dense part with its cache), every expert once more in the arena, and the engine's
/// host process.
const NEED_MIB: u64 = CARD_BUDGET_MIB + EXPERT_MIB + ENGINE_HOST_MIB;
/// Free commit before the start on the measured machine: 77.6 GiB.
pub(super) const FREE_MIB: u64 = 79_462;

/// The measured pack as a candidate: a dense part, experts and a table in two files, and floors
/// that the measured machine clears.
pub(super) fn pack() -> Offer {
    let size = (DENSE_MIB + EXPERT_MIB + TABLE_MIB) * MIB - 1_000;
    let text = prepared_file(PREPARED_TAIL)
        .replacen(
            "size_bytes = 5027783488",
            &format!("size_bytes = {size}"),
            1,
        )
        .replacen(
            "dense_bytes = 1073741824",
            &format!(
                "dense_bytes = {}\ntable_bytes = {}",
                DENSE_MIB * MIB,
                TABLE_MIB * MIB
            ),
            1,
        )
        .replace("ram_mib = 48000", &format!("ram_mib = {}", 62 * GIB))
        .replace("memory_mib = 62000", &format!("memory_mib = {}", 67 * GIB));
    check::parse("pack.toml", &text).expect("valid").remove(0)
}

fn pools(commit_free_mib: Option<u64>) -> Pools {
    Pools {
        commit_free_mib,
        ..Pools::of(&machine_mib(CARD_MIB, RAM_MIB))
    }
}

fn cautions(commit_free_mib: Option<u64>) -> Vec<PairCaution> {
    let (offer, pools) = (pack(), pools(commit_free_mib));
    let placement = judge::place(&offer, &pools).expect("the pack is placed");
    judge::cautions(&offer, &placement, &pools)
}

#[test]
fn the_measured_machine_in_the_measured_state_is_cautioned_with_the_rounded_figures() {
    assert_eq!(
        NEED_MIB, 80_933,
        "the card budget, every expert once more and the engine's host"
    );
    assert_eq!(
        cautions(Some(FREE_MIB)),
        vec![PairCaution::CommitTight {
            needs_mib: 85_248,
            free_mib: 79_360,
        }]
    );
}

#[test]
fn enough_free_commit_a_host_that_reports_none_and_the_boundary_are_not_cautioned() {
    assert!(cautions(Some(90 * GIB)).is_empty());
    assert!(cautions(None).is_empty());
    let edge = NEED_MIB + COMMIT_HEADROOM_MIB;
    assert!(cautions(Some(edge)).is_empty(), "equal counts as fitting");
    assert_eq!(cautions(Some(edge - 1)).len(), 1);
}

#[test]
fn a_pair_that_is_not_a_pack_is_never_cautioned() {
    // A prepared model and a folder that states its floor (Edge0) split their experts over the card
    // and system memory; every other pair is no pack.
    for offer in shipped_offers()
        .into_iter()
        .filter(|offer| !offer.prepares() && !(offer.is_folder() && offer.floor.is_some()))
    {
        let pools = pools(Some(1));
        if let Some(placement) = judge::place(offer, &pools) {
            assert!(judge::cautions(offer, &placement, &pools).is_empty());
        }
    }
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    (recommendation.lists.iter())
        .find(|list| list.purpose == Purpose::General)
        .expect("general")
}

/// The pack beside an ordinary pair that the measured machine runs with no caution.
fn ranked(commit_free_mib: Option<u64>) -> PairRecommendation {
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[Spec {
        quality: "basic",
        ..Spec::new("example-plain", "example-org/Example-Plain-GGUF")
    }]));
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = commit_free_mib;
    recommend(&world, &refs)
}

fn first_id(list: &PurposeList) -> &str {
    (list.by_engine.first()).map_or("", |group| group.top.id.as_str())
}

fn top_id(list: &PurposeList) -> &str {
    list.top.as_ref().map_or("", |pair| pair.id.as_str())
}

#[test]
fn a_cautioned_pack_stays_listed_but_a_clean_pair_is_the_top() {
    let clean = ranked(Some(90 * GIB));
    assert_eq!(top_id(general(&clean)), "example-prepared");
    let tight = ranked(Some(FREE_MIB));
    let list = general(&tight);
    assert_eq!(top_id(list), "example-plain");
    let group = (list.by_engine.iter())
        .find(|group| group.backend == BackendKind::Strata)
        .expect("the pack is still listed in its engine's group");
    assert_eq!(group.top.id, "example-prepared");
    assert_eq!(group.top.cautions.len(), 1);
    assert!(list.top.as_ref().expect("a top").cautions.is_empty());
    // The overall top still heads its own engine's group (its `lead` is worded per group).
    assert_eq!(first_id(list), top_id(list));
}

#[test]
fn a_host_that_reports_no_commit_ranks_as_before() {
    let before = ranked(None);
    assert_eq!(top_id(general(&before)), "example-prepared");
    assert!(before.lists.iter().all(|list| {
        (list.by_engine.iter().map(|group| &group.top))
            .chain(list.top.iter())
            .all(|pair| pair.cautions.is_empty())
    }));
}

#[test]
fn a_cautioned_pack_alone_is_still_the_top_of_its_list() {
    let offers = [pack()];
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(FREE_MIB);
    let recommendation = recommend(&world, &refs);
    let list = general(&recommendation);
    assert_eq!(top_id(list), "example-prepared");
    assert_eq!(first_id(list), top_id(list));
}
