//! The picture readers the build ships (`[candidate.projector]` of `pairs/candidates.toml`): the
//! pins as the hub lists them, the row of each candidate finds its pin, and what the judge says of
//! them on the classes of card the pairs are offered on. The facts are the hub's, checked by
//! `scripts/check-pair-candidates.py` (2026-11-15, and 2026-12-18 for the Mistral 5 Nano pairs).

use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{Fixture, machine_mib, shipped_offers};
use super::types::{Pair, PlacementKind, Purpose};
use crate::backend_kind::BackendKind;
use crate::product::vision::{RowView, pinned};
use std::path::Path;

/// The pins: candidate, the repository the reader is fetched from, its file, its size and the first
/// eight digits of its SHA-256. Edge0 145B's is a file of its own folder (revision a19f88cc of
/// `Edge0/Edge0-145B-q3k`), the very file the Strata pair of the same base model pins.
const PINS: [(&str, &str, &str, u64, &str); 18] = [
    (
        "qwen4-35b-a3b-q4-k-m",
        "ggml-org/Qwen4-35B-A3B-GGUF",
        "mmproj-Qwen4-35B-A3B-Q8_0.gguf",
        614_194_208,
        "a9a7a9f7",
    ),
    (
        "qwen4-35b-a3b-q8-0",
        "ggml-org/Qwen4-35B-A3B-GGUF",
        "mmproj-Qwen4-35B-A3B-Q8_0.gguf",
        614_194_208,
        "a9a7a9f7",
    ),
    (
        "strata-swift-1-5-iq3-s",
        "ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF",
        "mmproj-Swift-Qwen3.8-Flash-Next-BF16.gguf",
        907_543_520,
        "cd1140f4",
    ),
    (
        "strata-swift-1-5-iq3-xxs",
        "ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF",
        "mmproj-Swift-Qwen3.8-Flash-Next-BF16.gguf",
        907_543_520,
        "cd1140f4",
    ),
    (
        "strata-swift-1-5-iq2-xs",
        "ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF",
        "mmproj-Swift-Qwen3.8-Flash-Next-BF16.gguf",
        907_543_520,
        "cd1140f4",
    ),
    (
        "strata-unsloth-ud-iq4-xs",
        "ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF",
        "mmproj-Qwen3.8-Flash-Next-BF16.gguf",
        907_543_008,
        "b1a82259",
    ),
    (
        "qwen3.6-35b-a3b",
        "unsloth/Qwen3.6-35B-A3B-GGUF",
        "mmproj-F16.gguf",
        899_283_680,
        "8971ee4f",
    ),
    (
        "qwen3.6-35b-a3b-iq4-xs",
        "unsloth/Qwen3.6-35B-A3B-GGUF",
        "mmproj-F16.gguf",
        899_283_680,
        "8971ee4f",
    ),
    (
        "qwen3.5-2b",
        "unsloth/Qwen3.5-2B-GGUF",
        "mmproj-F16.gguf",
        668_227_264,
        "7035e9cb",
    ),
    (
        "qwen3.5-4b",
        "unsloth/Qwen3.5-4B-GGUF",
        "mmproj-F16.gguf",
        672_423_616,
        "cd88edcf",
    ),
    (
        "qwen3.5-9b",
        "unsloth/Qwen3.5-9B-GGUF",
        "mmproj-F16.gguf",
        918_166_080,
        "f70dc350",
    ),
    (
        "mistral-small-3.2-24b",
        "bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF",
        "mmproj-mistralai_Mistral-Small-3.2-24B-Instruct-2506-f16.gguf",
        878_054_144,
        "e41cc032",
    ),
    (
        "edge0-145b-q3k",
        "Edge0/Edge0-145B-q3k",
        "mmproj-BF16.gguf",
        907_543_008,
        "b1a82259",
    ),
    (
        "mistral-5-nano-mxfp4",
        "ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF",
        "mmproj-NemoChonk-Nano-95B-A7B-Preview-Q8_0.gguf",
        1_827_190_752,
        "8684b6ce",
    ),
    (
        "mistral-5-nano-q2-k",
        "ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF",
        "mmproj-NemoChonk-Nano-95B-A7B-Preview-Q8_0.gguf",
        1_827_190_752,
        "8684b6ce",
    ),
    (
        "qwen4-strata-compact",
        "unsloth/Qwen4-35B-A3B-GGUF",
        "mmproj-BF16.gguf",
        902_822_144,
        "db3ccef7",
    ),
    (
        "qwen4-strata-balanced",
        "unsloth/Qwen4-35B-A3B-GGUF",
        "mmproj-BF16.gguf",
        902_822_144,
        "db3ccef7",
    ),
    (
        "qwen4-strata-ultra",
        "unsloth/Qwen4-35B-A3B-GGUF",
        "mmproj-BF16.gguf",
        902_822_144,
        "db3ccef7",
    ),
];

fn offer(id: &str) -> &'static Offer {
    super::synthetic::shipped_offer(id)
}

#[test]
fn the_candidates_pin_the_picture_reader_the_hub_lists_and_no_other_does() {
    for (id, repo, file, bytes, digest) in PINS {
        let reader = offer(id).reader().expect(id);
        assert_eq!(
            (reader.repo.as_str(), reader.file.as_str(), reader.bytes),
            (repo, file, bytes),
            "{id}"
        );
        assert_eq!(reader.sha256.len(), 64, "{id}");
        assert!(
            reader
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()),
            "{id}"
        );
        assert!(reader.sha256.starts_with(digest), "{id}: {}", reader.sha256);
    }
    let mut pinned_ids = shipped_offers()
        .into_iter()
        .filter(|offer| offer.projector.is_some())
        .map(|offer| offer.id.as_str())
        .collect::<Vec<_>>();
    let mut ids = PINS.map(|pin| pin.0).to_vec();
    pinned_ids.sort_unstable();
    ids.sort_unstable();
    assert_eq!(pinned_ids, ids);
}

#[test]
fn the_reader_is_in_the_models_repository_unless_the_pin_names_another() {
    for (id, repo, ..) in PINS {
        let own = offer(id).projector.as_ref().expect(id).repo.is_some();
        assert_eq!(own, offer(id).repo != repo, "{id}");
    }
    assert!(
        offer("strata-unsloth-ud-iq4-xs")
            .projector
            .as_ref()
            .is_some_and(|pin| pin.repo.is_some())
    );
}

/// The row of `offer` as the setup writes it: its repository, its file; the row of a model that is
/// a folder (Edge0's) names the folder.
fn row_of(repo: &str, file: &str) -> RowView {
    let place = if file.ends_with(".bin") {
        repo.to_owned()
    } else {
        format!("{repo}/{file}")
    };
    let text = format!("model_ref = {repo:?}\nfile = {place:?}\n");
    let row: toml::Value = toml::from_str(&text).expect("a row");
    RowView::of(&row, Path::new("/models"))
}

#[test]
fn the_row_of_a_candidate_finds_its_own_pin_and_a_row_of_nothing_shipped_finds_none() {
    for (id, ..) in PINS {
        let candidate = offer(id);
        let found = pinned(&row_of(&candidate.repo, &candidate.file));
        assert_eq!(found, candidate.reader(), "{id}");
    }
    // another file of a repository the Swift candidates share, and a model without a reader
    assert_eq!(
        pinned(&row_of(
            &offer("strata-swift-1-5-iq3-s").repo,
            "Swift-Qwen3.8-Flash-Next-GSQ-RCO-Q8_0-00001-of-00002.gguf"
        )),
        None
    );
    assert_eq!(
        pinned(&row_of(&offer("qwen3-8b").repo, &offer("qwen3-8b").file)),
        None
    );
}

const STRATA: [&str; 4] = [
    "strata-swift-1-5-iq3-s",
    "strata-swift-1-5-iq3-xxs",
    "strata-swift-1-5-iq2-xs",
    "strata-unsloth-ud-iq4-xs",
];

/// `id` alone on a PC with a card of `card_mib` and `ram_gib` GiB, `None` where it is not offered.
fn strata_on(id: &str, card_mib: u64, ram_gib: u64) -> Option<Pair> {
    let mut fixture = Fixture::on(machine_mib(card_mib, ram_gib * 1_024));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let recommendation = recommend(&fixture.world(), &[offer(id)]);
    let general = (recommendation.lists.iter())
        .find(|list| list.purpose == Purpose::General)
        .expect("a list for the purpose");
    general.top.clone()
}

/// Every PC the sweep tries: cards from 4 to 48 GiB in steps of a quarter GiB, beside three sizes of
/// system memory.
fn sweep() -> impl Iterator<Item = (u64, u64)> {
    (4_096..=49_152_u64)
        .step_by(256)
        .flat_map(|card| [32, 64, 128].map(|ram| (card, ram)))
}

#[test]
fn every_shipped_strata_pair_turns_images_on_wherever_a_card_offers_it() {
    // Strata starts its reader with the first picture and holds nothing of it on the card between
    // pictures (measured on 0.1.59 with the card full: a picture read, the card's memory the same
    // before and after), so the reader changes nothing of how the pair is placed and only the
    // disk could say no.
    for id in STRATA {
        let offered = sweep()
            .filter_map(|(card, ram)| Some(((card, ram), strata_on(id, card, ram)?)))
            .collect::<Vec<_>>();
        assert!(
            offered.len() >= 100,
            "{id} is offered on {} PCs",
            offered.len()
        );
        for ((card, ram), pair) in offered {
            let vision = pair.vision.as_ref().expect("a reader");
            assert!(vision.on, "{id} on {card} MiB and {ram} GiB: {vision:?}");
            assert_eq!(vision.cost, None, "{id} on {card} MiB and {ram} GiB");
        }
    }
}

#[test]
fn the_eight_gb_class_gets_images_on_for_every_strata_pair_in_the_place_it_had_without_the_reader()
{
    // The class a pair is offered on at its lowest edge, where counting the reader's 0.85 GiB on the
    // card (the Pack rule's part for a reader that stays) used to turn images off.
    let figures = [
        ("strata-swift-1-5-iq3-s", 16_384, 6_969),
        ("strata-swift-1-5-iq3-xxs", 32_768, 6_973),
        ("strata-swift-1-5-iq2-xs", 32_768, 6_634),
        ("strata-unsloth-ud-iq4-xs", 16_384, 6_812),
    ];
    for (id, context, card_mib) in figures {
        let pair = strata_on(id, 8_192, 128).expect("offered on a card of 8 GiB");
        let vision = pair.vision.as_ref().expect("a reader");
        assert!(
            vision.on && !vision.here && vision.cost.is_none(),
            "{id}: {vision:?}"
        );
        let place = pair.placement.as_ref().expect("a place");
        assert_eq!(
            (place.kind, place.context, place.card_mib),
            (PlacementKind::ExpertsInMemory, context, Some(card_mib)),
            "{id}: the place and the card's figure are those of the pair without a reader"
        );
        // the file is still downloaded: the disk counts it
        assert_eq!(
            pair.download_bytes,
            offer(id).total_bytes().expect("a size") + pair.prepare_bytes + vision.bytes,
            "{id}"
        );
    }
}
