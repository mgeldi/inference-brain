//! Corners of the ranking that the other test files leave open: legacy pairs beside cautioned
//! current ones, statements of two engines, a statement role of another engine in the overall
//! list, the basis of the whole recommendation and a balanced pick that answers slowly.

use super::commit_caution_tests::{CARD_MIB, FREE_MIB, RAM_MIB, pack};
use super::curation::{Curated, CuratedRole};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{
    Fixture, GIB, Spec, figure, machine_mib, offers_of, shipped_offers, tested,
};
use super::types::{
    Pair, PairBasis, PairLead, PairRecommendation, PairRole, PairSpeed, PickBasis, PurposeList,
    QualityTier,
};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::Evidence;

const LEGACY: &str = "standing = \"legacy\"";

fn statement(role: CuratedRole, card_mib: u64, ram_mib: u64) -> Curated {
    Curated {
        role,
        card_mib,
        ram_mib,
        stated_on: "2026-11-11".to_owned(),
        maintainer: true,
    }
}

fn stated(role: &str, card_mib: u64, ram_mib: u64) -> &'static str {
    format!(
        "\n[[candidate.curated]]\nrole = \"{role}\"\ncard_mib = {card_mib}\nram_mib = {ram_mib}\nstated_on = \"2026-11-11\"\n"
    )
    .leak()
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    &recommendation.lists[0]
}

fn ids(pairs: &[Pair]) -> Vec<&str> {
    pairs.iter().map(|pair| pair.id.as_str()).collect()
}

fn top_id(list: &PurposeList) -> &str {
    list.top.as_ref().map_or("", |pair| pair.id.as_str())
}

/// The measured machine of the pack, with the pack's engine registered and `commit` of free commit.
fn on_pack_pc(offers: &[Offer], commit: u64) -> PairRecommendation {
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(commit);
    recommend(&world, &refs)
}

#[test]
fn a_legacy_only_engine_keeps_one_older_model_when_every_current_pair_has_a_caution() {
    let legacy = |id, repo, quality| Spec {
        quality,
        keys: LEGACY,
        ..Spec::new(id, repo)
    };
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[
        legacy("old-a", "example-org/Example-OldA-GGUF", "very_strong"),
        legacy("old-b", "example-org/Example-OldB-GGUF", "good"),
    ]));
    let recommendation = on_pack_pc(&offers, FREE_MIB);
    let list = general(&recommendation);
    let top = list.top.as_ref().expect("a top");
    assert_eq!(
        (top.id.as_str(), top.cautions.len()),
        ("example-prepared", 1)
    );
    assert_eq!(top.role, PairRole::Recommended);
    assert!(
        list.alternatives.is_empty(),
        "{:?}",
        ids(&list.alternatives)
    );
    let backends = list.by_engine.iter().map(|g| g.backend).collect::<Vec<_>>();
    assert_eq!(backends, [BackendKind::Strata, BackendKind::LlamaCpp]);
    let older = &list.by_engine[1];
    assert_eq!(
        (older.top.id.as_str(), older.top.role),
        ("old-a", PairRole::OlderModel)
    );
    assert!(older.alternatives.is_empty());
    assert!(list.by_engine[0].alternatives.is_empty());
}

#[test]
fn a_legacy_pair_with_a_balanced_statement_never_leads_beside_a_current_pair() {
    let offers = offers_of(&[
        Spec::new("current", "example-org/Example-Current-GGUF"),
        Spec {
            quality: "very_strong",
            keys: LEGACY,
            curated: stated("balanced", 32_000, 90_000),
            ..Spec::new("old", "example-org/Example-Old-GGUF")
        },
    ]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommend(&Fixture::new(Some(32), 94).world(), &refs);
    let list = general(&recommendation);
    assert_eq!(top_id(list), "current");
    assert!(list.alternatives.is_empty());
    assert_eq!(list.by_engine.len(), 1);
    assert_eq!(list.by_engine[0].top.id, "current");
    assert!(list.by_engine[0].alternatives.is_empty());
}

/// The pack and a plain very strong llama.cpp pair, each curated balanced as given, on ample commit.
fn two_balanced(pack_class: (u64, u64), plain_class: (u64, u64)) -> String {
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[Spec {
        quality: "very_strong",
        ..Spec::new("example-plain", "example-org/Example-Plain-GGUF")
    }]));
    for (offer, (card, ram)) in offers.iter_mut().zip([pack_class, plain_class]) {
        offer.curation.curated = vec![statement(CuratedRole::Balanced, card, ram)];
    }
    let recommendation = on_pack_pc(&offers, 90 * 1_024);
    top_id(general(&recommendation)).to_owned()
}

#[test]
fn of_two_engines_with_a_balanced_pick_the_higher_class_is_the_top() {
    let (high, low) = ((32_000, 90_000), (16_000, 30_000));
    assert_eq!(two_balanced(high, low), "example-prepared");
    assert_eq!(two_balanced(low, high), "example-plain");
}

#[test]
fn a_statement_role_of_another_engine_is_no_role_in_the_overall_list_without_the_merit() {
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[
        Spec {
            quality: "basic",
            curated: stated("quality", 32_000, 90_000),
            ..Spec::new("example-lesser", "example-org/Example-Lesser-GGUF")
        },
        Spec {
            curated: stated("speed", 32_000, 90_000),
            ..Spec::new("example-heavy", "example-org/Example-Heavy-GGUF")
        },
    ]));
    // The top is two tiers above the others, so no one of them is near enough to play `faster`.
    offers[0].quality = QualityTier::VeryStrong;
    offers[0].curation.curated = vec![statement(CuratedRole::Balanced, 32_000, 90_000)];
    let recommendation = on_pack_pc(&offers, 90 * 1_024);
    let list = general(&recommendation);
    assert_eq!(top_id(list), "example-prepared");
    let lesser = list
        .alternatives
        .iter()
        .find(|pair| pair.id == "example-lesser")
        .expect("the lesser pair is an alternative");
    assert_ne!(
        lesser.role,
        PairRole::BetterAnswers,
        "a lower tier is no better"
    );
    let heavy = list
        .alternatives
        .iter()
        .find(|pair| pair.id == "example-heavy")
        .expect("the heavy pair is an alternative");
    assert_ne!(
        heavy.role,
        PairRole::Faster,
        "a speed statement gives no role to a pair two tiers below"
    );
}

#[test]
fn a_figure_from_other_hardware_shows_its_speed_and_makes_no_basis_measured() {
    let mut fixture = Fixture::new(Some(24), 64);
    // Within the class rule (one card of up to twice the memory) but not this PC's own card.
    fixture.evidence = vec![figure("gpt-oss-20b", tested(), 91.0, 32)];
    let offers = shipped_offers();
    let recommendation = recommend(&fixture.world(), &offers);
    let shown = recommendation.lists.iter().flat_map(|list| {
        let picks = list.by_engine.iter().map(|group| &group.top);
        list.top.iter().chain(&list.alternatives).chain(picks)
    });
    let comparison = shown
        .clone()
        .find(|pair| pair.id == "gpt-oss-20b")
        .expect("the pair with the figure is shown");
    assert!(matches!(comparison.speed, Some(PairSpeed::Measured { .. })));
    assert_ne!(comparison.basis, PickBasis::Measured);
    assert!(
        shown
            .into_iter()
            .all(|pair| pair.basis != PickBasis::Measured)
    );
    assert_eq!(recommendation.basis, PairBasis::Estimated);
}

#[test]
fn a_balanced_pick_that_answers_slowly_leads_as_the_best_but_slow() {
    let offers = offers_of(&[
        Spec {
            quality: "strong",
            curated: stated("balanced", 16_000, 30_000),
            ..Spec::new("example-balanced", "example-org/Example-Balanced-GGUF")
        },
        Spec::new("example-quick", "example-org/Example-Quick-GGUF"),
    ]);
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.evidence = vec![Evidence {
        backend: BackendKind::LlamaCpp,
        build: tested().to_owned(),
        flavour: String::new(),
        model: refs[0].model_key(),
        tokens_per_second: 11.0,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(24 * GIB),
        gpu_count: Some(1),
        ram_mib: Some(64 * GIB),
    }];
    let recommendation = recommend(&fixture.world(), &refs);
    let list = general(&recommendation);
    let group = &list.by_engine[0];
    assert_eq!(
        (group.top.id.as_str(), group.top.role),
        ("example-balanced", PairRole::Balanced)
    );
    assert_eq!(group.top.lead, Some(PairLead::BestButSlow));
    assert_eq!(top_id(list), "example-balanced");
    assert_eq!(
        list.top.as_ref().and_then(|pair| pair.lead),
        Some(PairLead::BestButSlow)
    );
}
