//! The overall top of each class of PC on the shipped candidates, with Strata registered and the
//! shipped measurements: the table that shows what a small PC is offered, and that no legacy pair
//! is the top where a current pair is offered.

use super::curation::Standing;
use super::curation_tests::{AMPLE, shipped_on};
use super::synthetic::{machine_mib, shipped_offers};
use super::types::{Purpose, PurposeList};
use std::collections::HashSet;

const SWIFT: &str = "strata-swift-1-5-iq3-s";
const XS: &str = "qwen3.6-35b-a3b-iq4-xs";

/// (card GiB, RAM GiB, the top for general use, the top for coding), by the machine's nominal sizes.
/// A class with no current pair that fits keeps a legacy top: 8 GiB of RAM holds none of the
/// Qwen3.5 files, so the 0.6B model stays there.
const TOPS: [(u64, u64, &str, &str); 17] = [
    (0, 8, "qwen3-0.6b", ""),
    (0, 16, "qwen3.5-4b", "qwen3.5-4b"),
    (0, 32, "gpt-oss-20b", "gpt-oss-20b"),
    (0, 128, "gpt-oss-20b", "gpt-oss-20b"),
    (8, 16, "gpt-oss-20b", "gpt-oss-20b"),
    (8, 32, XS, XS),
    (12, 16, "gpt-oss-20b", "gpt-oss-20b"),
    (12, 32, XS, XS),
    (16, 16, "gpt-oss-20b", "gpt-oss-20b"),
    (16, 32, "gpt-oss-20b", "gpt-oss-20b"),
    (16, 64, "gpt-oss-20b", "gpt-oss-20b"),
    (16, 128, "gpt-oss-120b", "gpt-oss-120b"),
    (24, 32, "gpt-oss-20b", "gpt-oss-20b"),
    (24, 64, SWIFT, SWIFT),
    (24, 128, SWIFT, SWIFT),
    (32, 64, SWIFT, SWIFT),
    (32, 80, SWIFT, SWIFT),
];

fn top_id(list: &PurposeList) -> &str {
    list.top.as_ref().map_or("", |pair| pair.id.as_str())
}

#[test]
fn the_overall_top_of_each_class_is_the_one_stated_and_a_current_pair_where_one_fits() {
    let legacy = shipped_offers()
        .iter()
        .filter(|offer| offer.curation.standing == Standing::Legacy)
        .map(|offer| offer.id.clone())
        .collect::<HashSet<_>>();
    for (card, ram, general, coding) in TOPS {
        let recommendation = shipped_on(machine_mib(card * 1_024, ram * 1_024), AMPLE);
        for (purpose, expected) in [(Purpose::General, general), (Purpose::Coding, coding)] {
            let list = recommendation
                .lists
                .iter()
                .find(|list| list.purpose == purpose)
                .expect("a list");
            let found = top_id(list);
            assert_eq!(found, expected, "{card} GiB card, {ram} GiB, {purpose:?}");
            let current_offered = list
                .top
                .iter()
                .chain(&list.alternatives)
                .any(|pair| !legacy.contains(&pair.id));
            assert!(
                !legacy.contains(found) || !current_offered,
                "{card}/{ram} {purpose:?}: a legacy top beside a current pair"
            );
        }
    }
}
