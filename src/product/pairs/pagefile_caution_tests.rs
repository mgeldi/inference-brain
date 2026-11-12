//! The reservation caution against the page file Windows keeps: on the maintainer's class (an RTX
//! 5090 with about 94 GiB of memory) a page file Windows manages cautions none of the three Strata
//! pairs, however little commit is free at the moment (measured: Windows grew it from 6 to 20 GiB
//! while the largest started and shrank it afterwards); a fixed one that the charge would pass
//! cautions; a setting that cannot be read cautions nothing. The ranking is the same in every case.

use super::limiting_commit_mib;
use super::rank::recommend;
use super::shipped;
use super::synthetic::{Fixture, machine_mib, shipped_offers};
use super::types::{PairRecommendation, PairRole};
use crate::backend_kind::BackendKind;
use crate::platform::machine::HostMemory;
use crate::platform::pagefile::CommitLimit;
use crate::product::engine_recommendation::Evidence;
use crate::product::recipes::tuning;

const MIB: u64 = 1_048_576;
const SWIFT: &str = "strata-swift-1-5-iq3-s";
const FASTER: &str = "strata-swift-1-5-iq3-xxs";
const BETTER: &str = "strata-unsloth-ud-iq4-xs";
/// The free commit the maintainer's PC showed with a 6 GiB page file: far below every charge.
const TIGHT_MIB: u64 = 60 * 1024;

/// The maintainer's host with `TIGHT_MIB` of commit free and the page file as `limit` says.
fn host(limit: CommitLimit) -> HostMemory {
    HostMemory {
        total_bytes: 95_862 * MIB,
        available_bytes: Some(80_000 * MIB),
        commit_available_bytes: Some(TIGHT_MIB * MIB),
        commit_limit: limit,
    }
}

/// The shipped list on the maintainer's class with Strata registered, judged on `memory`.
fn shipped_on(memory: HostMemory) -> PairRecommendation {
    let mut fixture = Fixture::on(machine_mib(32_607, 95_862));
    fixture.registered = vec![(BackendKind::Strata, "0.1.57".to_owned())];
    fixture.evidence = shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect();
    let mut world = fixture.world();
    world.pools.commit_free_mib = limiting_commit_mib(Some(memory));
    recommend(&world, &shipped_offers())
}

/// The cautions of `id` wherever it is listed, and asserts the ranking of the class: IQ3_S on top,
/// IQ3_XXS the faster, Unsloth the better answers.
fn cautioned(recommendation: &PairRecommendation, id: &str) -> bool {
    let mut cautioned = false;
    for list in &recommendation.lists {
        let top = list.top.as_ref().expect("a top");
        assert_eq!(top.id, SWIFT, "{:?}", list.purpose);
        let roles = (list.alternatives.iter())
            .map(|pair| (pair.id.as_str(), pair.role))
            .collect::<Vec<_>>();
        assert!(roles.contains(&(FASTER, PairRole::Faster)), "{roles:?}");
        assert!(
            roles.contains(&(BETTER, PairRole::BetterAnswers)),
            "{roles:?}"
        );
        let groups =
            (list.by_engine.iter()).flat_map(|g| std::iter::once(&g.top).chain(&g.alternatives));
        cautioned |= (list.top.iter().chain(&list.alternatives).chain(groups))
            .any(|pair| pair.id == id && !pair.cautions.is_empty());
    }
    cautioned
}

#[test]
fn a_page_file_windows_manages_cautions_none_of_the_strata_pairs() {
    let recommendation = shipped_on(host(CommitLimit::Managed));
    for id in [SWIFT, FASTER, BETTER] {
        assert!(!cautioned(&recommendation, id), "{id}");
    }
}

#[test]
fn a_setting_that_cannot_be_read_cautions_nothing() {
    let recommendation = shipped_on(host(CommitLimit::Unknown));
    for id in [SWIFT, FASTER, BETTER] {
        assert!(!cautioned(&recommendation, id), "{id}");
    }
}

#[test]
fn a_fixed_page_file_the_charge_would_pass_cautions_and_keeps_the_ranking() {
    let recommendation = shipped_on(host(CommitLimit::Fixed));
    assert!(cautioned(&recommendation, SWIFT));
}

#[test]
fn only_a_fixed_limit_answers_a_free_commit() {
    assert_eq!(
        limiting_commit_mib(Some(host(CommitLimit::Fixed))),
        Some(TIGHT_MIB)
    );
    assert_eq!(limiting_commit_mib(Some(host(CommitLimit::Managed))), None);
    assert_eq!(limiting_commit_mib(Some(host(CommitLimit::Unknown))), None);
    // A custom size of 2 to 8 GiB: the free commit and the 6 GiB the file may still grow by.
    assert_eq!(
        limiting_commit_mib(Some(host(CommitLimit::GrowsBy(6_144 * MIB)))),
        Some(TIGHT_MIB + 6_144)
    );
    assert_eq!(limiting_commit_mib(None), None);
}
