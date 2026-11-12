//! The roles the maintainer gives pairs on a class of hardware: an engine's pick, its alternatives
//! by role, the overall top among the engines' picks, and the machines below the class, on synthetic
//! candidates (the class is that of a 32 GB card with 90000 MiB of system memory or more).

use super::commit_caution_tests::{CARD_MIB, FREE_MIB, RAM_MIB, pack};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{Fixture, Spec, machine_mib, offers_of};
use super::types::{Pair, PairRecommendation, PairRole, PurposeList};
use crate::backend_kind::BackendKind;

/// A `[[candidate.curated]]` table for the class of the 32 GB card with 90000 MiB.
fn stated(role: &str, card_mib: u64, ram_mib: u64) -> String {
    format!(
        "\n[[candidate.curated]]\nrole = \"{role}\"\ncard_mib = {card_mib}\nram_mib = {ram_mib}\nstated_on = \"2026-11-11\"\n"
    )
}

fn ids(pairs: &[Pair]) -> Vec<(&str, PairRole)> {
    pairs.iter().map(|p| (p.id.as_str(), p.role)).collect()
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    &recommendation.lists[0]
}

fn ranked(offers: &[Offer], fixture: &Fixture) -> PairRecommendation {
    let refs = offers.iter().collect::<Vec<_>>();
    recommend(&fixture.world(), &refs)
}

/// One engine's three candidates: a speed and a balanced quantisation of one repository, and a
/// quality model of another that the order alone would pick.
fn three(speed: &'static str, balanced: &'static str, quality: &'static str) -> Vec<Offer> {
    let spec = |id, repo, q, curated| Spec {
        quality: q,
        curated,
        ..Spec::new(id, repo)
    };
    let mut offers = offers_of(&[
        spec("speedy", "example-org/Example-S-GGUF", "good", speed),
        spec("balanced", "example-org/Example-T-GGUF", "strong", balanced),
        spec("best", "example-org/Example-Q-GGUF", "very_strong", quality),
    ]);
    // Two quantisations of one repository: the parser refuses the same file twice.
    offers[1].repo = offers[0].repo.clone();
    offers[1].file = "Example-Q8_0.gguf".to_owned();
    offers
}

fn statements() -> [String; 3] {
    [
        stated("speed", 32_000, 90_000),
        stated("balanced", 32_000, 90_000),
        stated("quality", 32_000, 90_000),
    ]
}

#[test]
fn on_the_class_the_balanced_statement_picks_and_speed_and_quality_are_alternatives_in_that_order()
{
    let [speed, balanced, quality] = statements().map(String::leak).map(|s| &*s);
    let offers = three(speed, balanced, quality);
    let recommendation = ranked(&offers, &Fixture::new(Some(32), 94));
    let list = general(&recommendation);
    let top = list.top.as_ref().expect("a top");
    assert_eq!(
        (top.id.as_str(), top.role),
        ("balanced", PairRole::Recommended)
    );
    let group = &list.by_engine[0];
    assert_eq!(group.backend, BackendKind::LlamaCpp);
    assert_eq!(
        (group.top.id.as_str(), group.top.role),
        ("balanced", PairRole::Balanced)
    );
    // The speed pair shares the pick's repository and is still offered, before the quality one.
    let expected = [
        ("speedy", PairRole::Faster),
        ("best", PairRole::BetterAnswers),
    ];
    assert_eq!(ids(&group.alternatives), expected);
    assert_eq!(ids(&list.alternatives), expected);
    // Without the statements the order alone picks the best answers.
    let plain = three("", "", "");
    let control = ranked(&plain, &Fixture::new(Some(32), 94));
    assert_eq!(
        general(&control).top.as_ref().map(|p| p.id.as_str()),
        Some("best")
    );
}

#[test]
fn a_machine_below_the_class_ranks_as_if_nothing_were_stated() {
    let [speed, balanced, quality] = statements().map(String::leak).map(|s| &*s);
    let (with, without) = (three(speed, balanced, quality), three("", "", ""));
    for (card, ram) in [(32, 64), (24, 94), (16, 32)] {
        let fixture = Fixture::new(Some(card), ram);
        assert_eq!(
            ranked(&with, &fixture),
            ranked(&without, &fixture),
            "{card}/{ram}"
        );
    }
}

#[test]
fn of_several_balanced_statements_the_higher_class_wins_and_equals_go_by_the_order() {
    let high = stated("balanced", 32_000, 90_000);
    let low = stated("balanced", 16_000, 30_000);
    let offers = |first: &'static str, second: &'static str| {
        offers_of(&[
            Spec {
                quality: "good",
                curated: first,
                ..Spec::new("first", "example-org/Example-A-GGUF")
            },
            Spec {
                quality: "very_strong",
                curated: second,
                ..Spec::new("second", "example-org/Example-B-GGUF")
            },
        ])
    };
    let (high, low): (&'static str, &'static str) = (high.leak(), low.leak());
    let fixture = Fixture::new(Some(32), 94);
    let pick = |offers: Vec<Offer>| {
        let recommendation = ranked(&offers, &fixture);
        general(&recommendation).by_engine[0].top.id.clone()
    };
    assert_eq!(pick(offers(high, low)), "first", "the higher class");
    assert_eq!(pick(offers(low, high)), "second");
    assert_eq!(
        pick(offers(high, high)),
        "second",
        "the same class: the order"
    );
}

/// The pack of the measured machine, curated balanced there, beside a plain very strong pair of the
/// other engine that the order alone would put first.
fn two_engines(balanced_pack: bool, free_commit: u64) -> PairRecommendation {
    let mut offers = vec![pack()];
    if balanced_pack {
        offers.extend(offers_of(&[Spec {
            curated: stated("balanced", 32_000, 90_000).leak(),
            ..Spec::new("unused", "example-org/Example-U-GGUF")
        }]));
        offers[0].curation = offers.remove(1).curation;
    }
    offers.extend(offers_of(&[Spec {
        quality: "very_strong",
        ..Spec::new("example-plain", "example-org/Example-Plain-GGUF")
    }]));
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(free_commit);
    recommend(&world, &refs)
}

#[test]
fn the_overall_top_is_the_curated_pick_unless_it_has_a_caution_and_heads_its_group() {
    let clean = two_engines(true, 90 * 1024);
    let list = general(&clean);
    let top = list.top.as_ref().expect("a top");
    assert_eq!(top.id, "example-prepared");
    assert_eq!(list.by_engine[0].top.id, top.id, "the top heads its group");
    let backends = list.by_engine.iter().map(|g| g.backend).collect::<Vec<_>>();
    assert_eq!(backends, [BackendKind::Strata, BackendKind::LlamaCpp]);
    assert_eq!(list.by_engine[0].top.role, PairRole::Balanced);
    assert_eq!(list.by_engine[1].top.role, PairRole::Recommended);

    // The commit is tight: the balanced statement lifts the rule, the curated pick stays the top
    // and keeps its caution.
    let tight = two_engines(true, FREE_MIB);
    let list = general(&tight);
    assert_eq!(
        list.top.as_ref().map(|p| p.id.as_str()),
        Some("example-prepared")
    );
    assert_eq!(list.by_engine[0].top.id, "example-prepared");
    assert_eq!(list.by_engine[0].top.cautions.len(), 1);

    // Without the statement the caution demotes the pack: a clean pair is the top.
    let tight = two_engines(false, FREE_MIB);
    let list = general(&tight);
    assert_eq!(
        list.top.as_ref().map(|p| p.id.as_str()),
        Some("example-plain")
    );

    // Uncurated, the pair with the better score is the top, as before.
    let plain = two_engines(false, 90 * 1024);
    assert_eq!(
        general(&plain).top.as_ref().map(|p| p.id.as_str()),
        Some("example-plain")
    );
}

/// WIN-120: a fast pair of another repository (here a small model) is not a second "Faster" beside
/// the stated one: a role is given once, and the rest is "Also good".
#[test]
fn a_stated_role_is_not_given_a_second_time_by_merit() {
    let [speed, balanced, quality] = statements().map(String::leak).map(|s| &*s);
    let mut offers = three(speed, balanced, quality);
    offers.extend(offers_of(&[Spec {
        quality: "good",
        size_bytes: 1_200_000_000,
        ..Spec::new("tiny", "example-org/Example-Tiny-GGUF")
    }]));
    let recommendation = ranked(&offers, &Fixture::new(Some(32), 94));
    let roles: Vec<PairRole> = general(&recommendation)
        .alternatives
        .iter()
        .map(|pair| pair.role)
        .collect();
    let faster = roles
        .iter()
        .filter(|role| **role == PairRole::Faster)
        .count();
    assert_eq!(faster, 1, "{roles:?}");
}
