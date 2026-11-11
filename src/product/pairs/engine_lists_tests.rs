//! Several quantisations of one repository as separate candidates, and the list per engine: three
//! invented tiers of one prepared engine with floors in the shape of an upstream memory ladder
//! (system memory plus card, less 5 GiB: 38, 46 and 62 GiB), on synthetic machines.

use super::check;
use super::curation::Standing;
use super::judge::{self, Needs};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{
    Fixture, GIB, PREPARED_TAIL, Spec, offers_of, prepared_file, shipped_offers,
};
use super::types::{Pair, PairRecommendation, PairRole, Purpose, PurposeList};
use crate::backend_kind::BackendKind;

/// The floors of the three tiers: the thresholds plus the 5 GiB the ladder subtracts.
const TIERS: [(&str, &str, &str, &str, u64); 3] = [
    (
        "tier-iq3-s",
        "example-org/Example-A-GGUF",
        "Example-IQ3_S.gguf",
        "very_strong",
        62,
    ),
    (
        "tier-iq3-xxs",
        "example-org/Example-A-GGUF",
        "Example-IQ3_XXS.gguf",
        "strong",
        46,
    ),
    (
        "tier-iq2-xs",
        "example-org/Example-B-GGUF",
        "Example-IQ2_XS.gguf",
        "good",
        38,
    ),
];

/// One prepared candidate of a tier: `prepared_file` with the id, repository, file, quality and the
/// floor of the tier put in, without its `schema` line.
fn tier((id, repo, file, quality, threshold): (&str, &str, &str, &str, u64)) -> String {
    let floor = PREPARED_TAIL.replace(
        "memory_mib = 62000",
        &format!("memory_mib = {}", (threshold + 5) * GIB),
    );
    prepared_file(&floor)
        .replace("example-prepared", id)
        .replace("example-org/Example-Prepared-GGUF", repo)
        .replace("Example-Q4_K_M.gguf", file)
        .replacen("quality = \"good\"", &format!("quality = \"{quality}\""), 1)
        .replace("ram_mib = 48000", &format!("ram_mib = {}", 24 * GIB))
        .replacen("schema = 1\n", "", 1)
}

fn tiers() -> Vec<Offer> {
    let text = format!("schema = 1\n{}", TIERS.map(tier).concat());
    check::parse("tiers.toml", &text).expect("valid tiers")
}

/// A fixture with the prepared engine installed, a 12 GiB card and `total_gib` of card and memory.
fn fixture(total_gib: u64) -> Fixture {
    let mut fixture = Fixture::new(Some(12), total_gib - 12);
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    fixture
}

fn general(recommendation: &PairRecommendation) -> &PurposeList {
    recommendation
        .lists
        .iter()
        .find(|list| list.purpose == Purpose::General)
        .expect("general")
}

fn for_engine(list: &PurposeList, backend: BackendKind) -> Option<&super::types::EngineList> {
    list.by_engine.iter().find(|group| group.backend == backend)
}

fn ids(pairs: &[Pair]) -> Vec<&str> {
    pairs.iter().map(|pair| pair.id.as_str()).collect()
}

#[test]
fn two_quantisations_of_one_repository_are_two_candidates_and_a_real_duplicate_is_refused() {
    let offers = tiers();
    assert_eq!(offers.len(), 3);
    assert_eq!(offers[0].repo, offers[1].repo);
    let twice = format!(
        "schema = 1\n{}",
        [TIERS[0], TIERS[0]]
            .map(|tier_| tier(("x", tier_.1, tier_.2, tier_.3, tier_.4)))
            .concat()
    );
    assert!(check::parse("twice.toml", &twice).is_err());
    let again = TIERS[0];
    let same_file = format!(
        "schema = 1\n{}{}",
        tier(again),
        tier(("tier-copy", again.1, again.2, again.3, again.4))
    );
    assert!(check::parse("copy.toml", &same_file).is_err());
}

#[test]
fn each_machine_gets_the_highest_tier_it_reaches_as_the_engines_recommendation() {
    let offers = tiers();
    let refs = offers.iter().collect::<Vec<_>>();
    // Card and memory 45, 55, 75 and 130 GiB: 40, 50, 70 and 125 GiB after the 5 GiB.
    for (total, top, alternatives) in [
        (45, "tier-iq2-xs", &[][..]),
        (55, "tier-iq3-xxs", &["tier-iq2-xs"][..]),
        (75, "tier-iq3-s", &["tier-iq2-xs"][..]),
        (130, "tier-iq3-s", &["tier-iq2-xs"][..]),
    ] {
        let fixture = fixture(total);
        let recommendation = recommend(&fixture.world(), &refs);
        let list = general(&recommendation);
        let group = for_engine(list, BackendKind::Strata).expect("a group for the engine");
        assert_eq!(group.top.id, top, "{total} GiB");
        // One repository is shown once, so the second quantisation of the top's repository is not an
        // alternative; the other repository's tier is, when it fits.
        assert_eq!(ids(&group.alternatives), alternatives, "{total} GiB");
    }
}

#[test]
fn a_machine_below_every_floor_gets_no_recommendation_for_that_engine_but_for_the_others() {
    let mut offers = tiers();
    offers.extend(offers_of(&[Spec::new(
        "example-plain",
        "example-org/Example-Plain-GGUF",
    )]));
    let refs = offers.iter().collect::<Vec<_>>();
    let fixture = fixture(40);
    let recommendation = recommend(&fixture.world(), &refs);
    let list = general(&recommendation);
    assert!(for_engine(list, BackendKind::Strata).is_none());
    assert_eq!(
        list.top.as_ref().map(|pair| pair.id.as_str()),
        Some("example-plain")
    );
    assert_eq!(list.by_engine.len(), 1);
}

#[test]
fn the_list_per_engine_holds_each_engine_with_a_fit_once_and_the_top_heads_its_group() {
    let mut offers = tiers();
    offers.extend(offers_of(&[Spec::new(
        "example-plain",
        "example-org/Example-Plain-GGUF",
    )]));
    let refs = offers.iter().collect::<Vec<_>>();
    let fixture = fixture(130);
    let recommendation = recommend(&fixture.world(), &refs);
    let list = general(&recommendation);
    let backends = list
        .by_engine
        .iter()
        .map(|group| group.backend)
        .collect::<Vec<_>>();
    assert_eq!(backends.len(), 2);
    assert!(backends.contains(&BackendKind::Strata) && backends.contains(&BackendKind::LlamaCpp));
    assert_eq!(list.by_engine[0].top, *list.top.as_ref().expect("a top"));
}

/// The tiers with the first `legacy` of them legacy, and one plain current llama.cpp candidate.
fn legacy_tiers_and_plain(legacy: usize) -> Vec<Offer> {
    let mut offers = tiers();
    for offer in offers.iter_mut().take(legacy) {
        offer.curation.standing = Standing::Legacy;
    }
    offers.extend(offers_of(&[Spec::new(
        "example-plain",
        "example-org/Example-Plain-GGUF",
    )]));
    offers
}

#[test]
fn an_engine_with_only_legacy_pairs_keeps_its_best_one_after_the_current_engines() {
    let offers = legacy_tiers_and_plain(3);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommend(&fixture(130).world(), &refs);
    let list = general(&recommendation);
    let backends = list.by_engine.iter().map(|g| g.backend).collect::<Vec<_>>();
    assert_eq!(backends, [BackendKind::LlamaCpp, BackendKind::Strata]);
    let older = &list.by_engine[1];
    assert_eq!(older.top.id, "tier-iq3-s");
    assert_eq!(older.top.role, PairRole::OlderModel);
    assert!(older.alternatives.is_empty());
    let overall = list.top.iter().chain(&list.alternatives);
    assert!(
        overall
            .map(|p| p.id.as_str())
            .all(|id| id == "example-plain")
    );
}

#[test]
fn an_engine_with_a_current_pair_shows_no_legacy_pair() {
    let offers = legacy_tiers_and_plain(1);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommend(&fixture(130).world(), &refs);
    let list = general(&recommendation);
    let strata = for_engine(list, BackendKind::Strata).expect("the engine");
    assert_eq!(strata.top.id, "tier-iq3-xxs");
    assert_ne!(strata.top.role, PairRole::OlderModel);
    assert!(
        ids(&strata.alternatives)
            .iter()
            .all(|id| *id != "tier-iq3-s")
    );
}

#[test]
fn nothing_current_anywhere_keeps_every_legacy_pair_as_before() {
    let mut offers = legacy_tiers_and_plain(3);
    offers[3].curation.standing = Standing::Legacy;
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommend(&fixture(130).world(), &refs);
    let list = general(&recommendation);
    assert_eq!(list.by_engine.len(), 2);
    assert!(
        list.by_engine
            .iter()
            .all(|g| g.top.role != PairRole::OlderModel)
    );
    assert_eq!(
        list.top.as_ref().map(|p| p.role),
        Some(PairRole::Recommended)
    );
}

#[test]
fn the_overall_top_is_the_first_of_the_list_per_engine_on_every_machine() {
    let mut offers = shipped_offers().into_iter().cloned().collect::<Vec<_>>();
    offers.extend(tiers());
    let refs = offers.iter().collect::<Vec<_>>();
    for (card, ram) in [
        (None, 16),
        (Some(8), 16),
        (Some(24), 64),
        (Some(32), 96),
        (Some(12), 200),
    ] {
        let mut fixture = Fixture::new(card, ram);
        fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
        let recommendation = recommend(&fixture.world(), &refs);
        for list in &recommendation.lists {
            // The same pair; only the role may differ: an engine's pick can be marked `balanced`
            // where the overall top is the recommended one.
            let same = |pair: &Pair| Pair {
                role: PairRole::Recommended,
                ..pair.clone()
            };
            assert_eq!(
                list.by_engine.first().map(|group| same(&group.top)),
                list.top.as_ref().map(same),
                "{card:?} {ram}"
            );
            let mut seen = Vec::new();
            for group in &list.by_engine {
                assert!(!seen.contains(&group.backend));
                seen.push(group.backend);
            }
        }
    }
}

#[test]
fn a_prepared_candidate_needs_what_its_floor_says() {
    let offers = tiers();
    let Needs { card_mib, ram_mib } = judge::needs(&offers[0]);
    assert_eq!(ram_mib, Some(24 * GIB));
    // The floor asks 67 GiB of card and memory together, 24 GiB of it memory.
    assert_eq!(card_mib, Some(43 * GIB));
    assert_eq!(
        judge::demand_mib(&offers[0], super::types::Pool::System),
        Some(24 * GIB)
    );
}
