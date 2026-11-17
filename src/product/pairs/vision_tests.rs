//! What the picture reader does to a pair (`pairs::vision`): images on when the reader changes
//! nothing of how the pair is placed and the disk has room, else off with the first thing that
//! changed; the pair with the reader counted when they are on; the download with and without it.
//! Shipped candidates on synthetic machines; the reader file is sparse where a test needs it there.

use super::commit_caution_tests::{RAM_MIB, pack};
use super::judge::{self, COMMIT_HEADROOM_MIB, DISK_MARGIN_BYTES, Pools};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{Fixture, catalog_row, machine_mib, shipped_offer};
use super::types::{Pair, PairCaution, PairVision, Placement, PlacementKind, Purpose, VisionCost};
use super::vision::changed;
use crate::backend_kind::BackendKind;
use crate::launch::projector::ProjectorBytes;
use crate::product::types::{VisionOffer, VisionReader, VisionSwitchWord};
use crate::testkit::TempDir;
use serde_json::json;

const MIB: u64 = 1_048_576;

/// The pair the ranking makes of `offer` alone on the PC of `fixture`.
fn judged(fixture: &Fixture, offer: &Offer) -> Pair {
    let recommendation = recommend(&fixture.world(), &[offer]);
    let general = (recommendation.lists.iter())
        .find(|list| list.purpose == Purpose::General)
        .expect("a list for the purpose");
    general.top.clone().expect("the pair is offered")
}

fn vision(pair: &Pair) -> &PairVision {
    pair.vision.as_ref().expect("the pair reads images")
}

fn placement(pair: &Pair) -> &Placement {
    pair.placement.as_ref().expect("a placement")
}

/// The reader's bytes as the judge counts them.
fn counted(offer: &Offer) -> ProjectorBytes {
    ProjectorBytes::Known(offer.reader().expect("a pinned reader").bytes)
}

/// A PC with a card of `card_mib` and `ram_mib` of system memory, and the pair on it.
fn on(card_mib: u64, ram_mib: u64, id: &str) -> Pair {
    let fixture = Fixture::on(machine_mib(card_mib, ram_mib));
    judged(&fixture, shipped_offer(id))
}

#[test]
fn a_reader_that_fits_beside_the_model_is_on_and_counted_in_the_pair() {
    let offer = shipped_offer("qwen3.5-9b");
    let fixture = Fixture::new(Some(24), 64);
    let world = fixture.world();
    let pair = judged(&fixture, offer);
    let (size, reader) = (
        offer.total_bytes().expect("a size"),
        offer.reader().expect("a pin").bytes,
    );

    assert_eq!(
        pair.vision,
        Some(PairVision {
            bytes: 918_166_080,
            on: true,
            here: false,
            cost: None,
        })
    );
    // the place is the second run's, so the wizard's bar agrees with the row once it is set up
    let without = judge::place(offer, &world.pools).expect("placed");
    let with = judge::place_with(offer, &world.pools, counted(offer)).expect("placed");
    assert_eq!(placement(&pair), &with);
    assert_eq!(
        with.card_mib,
        without.card_mib.map(|mib| mib + reader / MIB),
        "the reader's whole MiB on the card"
    );
    assert_eq!(
        (with.kind, with.context, with.low_ram),
        (without.kind, without.context, without.low_ram)
    );
    assert_eq!(pair.download_bytes, size + reader);
    assert_eq!(
        pair.download_seconds,
        (pair.download_bytes * 8).div_ceil(100_000_000)
    );
}

#[test]
fn a_reader_that_is_on_the_pc_adds_nothing_to_the_download() {
    let temp = TempDir::new("pairs-vision-here");
    let offer = shipped_offer("qwen3.5-9b");
    let reader = offer.reader().expect("a pin");
    let file = temp.join("models").join(&reader.repo).join(&reader.file);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    // a sparse file of the pinned size: only its length is looked at
    let sparse = std::fs::File::create(&file).expect("the file");
    sparse.set_len(reader.bytes).expect("a length");
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.models_dir = Some(temp.join("models"));

    let pair = judged(&fixture, offer);

    assert_eq!(
        (vision(&pair).on, vision(&pair).here),
        (true, true),
        "{:?}",
        pair.vision
    );
    assert_eq!(pair.download_bytes, offer.total_bytes().expect("a size"));

    // a file of another size is no reader
    sparse.set_len(reader.bytes - 1).expect("a length");
    let pair = judged(&fixture, offer);
    assert!(!vision(&pair).here);
    assert_eq!(
        pair.download_bytes,
        offer.total_bytes().expect("a size") + reader.bytes
    );
}

#[test]
fn a_model_that_is_here_brings_the_reader_in_its_download_unless_its_row_owns_one() {
    let offer = shipped_offer("qwen3.5-9b");
    let reader = offer.reader().expect("a pin");
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.models = vec![catalog_row("mine", &offer.repo, &offer.file, true)];

    let pair = judged(&fixture, offer);

    assert_eq!(pair.already_here.as_deref(), Some("mine"));
    assert_eq!(
        (vision(&pair).on, vision(&pair).here, pair.download_bytes),
        (true, false, reader.bytes),
        "a second press of the setup brings the reader"
    );

    // the row already reads images: nothing is left to fetch
    fixture.models[0].vision = Some(VisionOffer {
        switch: VisionSwitchWord::Projector,
        can: Some(true),
        reader: Some(VisionReader {
            bytes: Some(reader.bytes),
            here: true,
            on_demand: false,
            on_processor: false,
        }),
    });
    let pair = judged(&fixture, offer);
    assert_eq!(
        (vision(&pair).on, vision(&pair).here, pair.download_bytes),
        (true, true, 0)
    );
}

#[test]
fn one_rung_lower_with_the_reader_is_less_memory_and_the_pair_stays_as_it_was() {
    let offer = shipped_offer("qwen3.5-9b");
    let pair = on(10_240, 64 * 1_024, "qwen3.5-9b");

    assert_eq!(
        vision(&pair).cost,
        Some(VisionCost::LowersMemory {
            from: 32_768,
            to: 16_384
        })
    );
    assert!(!vision(&pair).on);
    let pools = Pools::of(&machine_mib(10_240, 64 * 1_024));
    assert_eq!(
        placement(&pair),
        &judge::place(offer, &pools).expect("placed"),
        "the pair is the one without the reader"
    );
    assert_eq!(
        pair.download_bytes,
        offer.total_bytes().expect("a size"),
        "a reader that stays off is not downloaded"
    );
}

#[test]
fn another_place_with_the_reader_is_no_room() {
    // 6 GiB hold the 4B model at its least memory; with the reader it goes to the processor
    let pair = on(6_144, 16 * 1_024, "qwen3.5-4b");
    assert_eq!(placement(&pair).kind, PlacementKind::Card);
    assert_eq!(vision(&pair).cost, Some(VisionCost::NoRoom));
    assert!(!vision(&pair).on);
    let pools = Pools::of(&machine_mib(6_144, 16 * 1_024));
    let moved = judge::place_with(
        shipped_offer("qwen3.5-4b"),
        &pools,
        counted(shipped_offer("qwen3.5-4b")),
    );
    assert_eq!(
        moved.map(|moved| moved.kind),
        Some(PlacementKind::Processor)
    );
}

#[test]
fn no_place_at_all_with_the_reader_is_no_room() {
    let offer = shipped_offer("mistral-small-3.2-24b");
    // a PC with no card: the whole model in system memory, and one size of memory that holds it
    // without the reader and not with it
    let ram_mib = (16_384..65_536_u64)
        .step_by(64)
        .find(|ram_mib| {
            let pools = Pools::of(&machine_mib(0, *ram_mib));
            judge::place(offer, &pools).is_some()
                && judge::place_with(offer, &pools, counted(offer)).is_none()
        })
        .expect("a memory the reader alone tips over");

    let pair = on(0, ram_mib, "mistral-small-3.2-24b");

    assert_eq!(placement(&pair).kind, PlacementKind::Processor);
    assert_eq!(vision(&pair).cost, Some(VisionCost::NoRoom));
    assert!(!vision(&pair).on);
}

#[test]
fn a_full_disk_leaves_images_off_and_the_pair_on_its_list() {
    let offer = shipped_offer("qwen3.5-2b");
    let (size, reader) = (
        offer.total_bytes().expect("a size"),
        offer.reader().expect("a pin").bytes,
    );
    let mut fixture = Fixture::new(Some(24), 64);

    fixture.free_disk_bytes = Some(size + DISK_MARGIN_BYTES + reader - 1);
    let pair = judged(&fixture, offer);
    assert_eq!(vision(&pair).cost, Some(VisionCost::DiskShort));
    assert!(!vision(&pair).on);
    assert_eq!(
        pair.download_bytes, size,
        "the model fits, the reader is left"
    );

    fixture.free_disk_bytes = Some(size + DISK_MARGIN_BYTES + reader);
    let pair = judged(&fixture, offer);
    assert!(vision(&pair).on, "{:?}", pair.vision);
    assert_eq!(pair.download_bytes, size + reader);
}

#[test]
fn a_reader_the_engine_starts_on_demand_costs_the_card_nothing_and_the_disk_its_file() {
    let offer = shipped_offer("strata-swift-1-5-iq3-s");
    let reader = offer.reader().expect("a pin").bytes;
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let pools = Pools::of(&machine_mib(24 * 1_024, 64 * 1_024));

    let pair = judged(&fixture, offer);

    assert!(vision(&pair).on, "{:?}", pair.vision);
    assert_eq!(
        placement(&pair),
        &judge::place(offer, &pools).expect("placed"),
        "the place and the card's figure are those without the reader"
    );
    let download = pair.download_bytes;
    // the file is still fetched, so a disk that cannot take it leaves images off
    fixture.free_disk_bytes = Some(download + DISK_MARGIN_BYTES - 1);
    let pair = judged(&fixture, offer);
    assert_eq!(vision(&pair).cost, Some(VisionCost::DiskShort));
    assert_eq!(pair.download_bytes, download - reader);
    fixture.free_disk_bytes = Some(download + DISK_MARGIN_BYTES);
    assert!(vision(&judged(&fixture, offer)).on);
}

/// A place of `kind` at `context`, otherwise as the judge states it.
fn at(kind: PlacementKind, context: u32) -> Placement {
    Placement {
        kind,
        context,
        lowered_from: None,
        card_mib: Some(10_000),
        ram_mib: None,
        gpu_layers: None,
        low_ram: false,
    }
}

#[test]
fn the_reader_changes_nothing_when_the_place_the_memory_the_mode_and_the_cautions_stay() {
    let caution = PairCaution::CommitTight {
        needs_mib: 2,
        free_mib: 1,
    };
    let before = at(PlacementKind::ExpertsInMemory, 32_768);
    let same = |after: Placement, cautions: Vec<PairCaution>| Some((after, cautions));

    // as it was, and a caution in both runs (its figures may differ): nothing changes
    let other_figures = PairCaution::CommitTight {
        needs_mib: 9,
        free_mib: 1,
    };
    for (before_cautions, cautions) in [
        (vec![], vec![]),
        (vec![caution], vec![caution]),
        (vec![caution], vec![other_figures]),
    ] {
        let counted = same(before.clone(), cautions);
        assert_eq!(changed(&before, &before_cautions, counted.as_ref()), None);
    }
    // a caution that comes, and one that goes
    let counted = same(before.clone(), vec![caution]);
    assert_eq!(
        changed(&before, &[], counted.as_ref()),
        Some(VisionCost::NoRoom)
    );
    let counted = same(before.clone(), vec![]);
    assert_eq!(
        changed(&before, &[caution], counted.as_ref()),
        Some(VisionCost::NoRoom)
    );
    // the low-RAM mode
    let low = Placement {
        low_ram: true,
        ..before
    };
    let counted = same(low, vec![]);
    assert_eq!(
        changed(&before, &[], counted.as_ref()),
        Some(VisionCost::NoRoom)
    );
    // another kind of place, and no place at all
    let counted = same(at(PlacementKind::Processor, 32_768), vec![]);
    assert_eq!(
        changed(&before, &[], counted.as_ref()),
        Some(VisionCost::NoRoom)
    );
    assert_eq!(changed(&before, &[], None), Some(VisionCost::NoRoom));
    // the same kind of place with less memory says how much less; another kind never does
    let counted = same(at(PlacementKind::ExpertsInMemory, 8_192), vec![]);
    assert_eq!(
        changed(&before, &[], counted.as_ref()),
        Some(VisionCost::LowersMemory {
            from: 32_768,
            to: 8_192
        })
    );
    let counted = same(at(PlacementKind::Card, 8_192), vec![]);
    assert_eq!(
        changed(&before, &[], counted.as_ref()),
        Some(VisionCost::NoRoom)
    );
}

#[test]
fn the_reader_is_charged_to_the_commit_of_a_pack_that_holds_every_expert_on_the_card() {
    // a card large enough for every expert: the reader is then a part of the commit as well, so
    // the smallest free commit that clears the pack without the reader does not clear it with
    let offer = pack();
    let pools = Pools::of(&machine_mib(80 * 1_024, RAM_MIB));
    let first = judge::place(&offer, &pools).expect("placed");
    let clears = |free: u64, projector: ProjectorBytes| {
        let pools = Pools {
            commit_free_mib: Some(free),
            ..pools
        };
        judge::cautions_with(&offer, &first, &pools, projector).is_empty()
    };
    let edge = (0..300_000_u64)
        .find(|free| clears(*free, ProjectorBytes::Absent))
        .expect("a free commit that clears the pack");

    assert!(edge > COMMIT_HEADROOM_MIB, "{edge}");
    assert!(!clears(edge, ProjectorBytes::Known(900 * MIB)));
    assert!(clears(edge + 900, ProjectorBytes::Known(900 * MIB)));
}

#[test]
fn a_pair_without_a_reader_and_a_pair_that_is_not_judged_state_no_vision() {
    let fixture = Fixture::new(Some(24), 64);
    assert_eq!(judged(&fixture, shipped_offer("qwen3-8b")).vision, None);

    // the pair that fits nowhere is listed with what it needs, and is not judged
    let small = Fixture::new(Some(4), 8);
    let recommendation = recommend(&small.world(), &[shipped_offer("qwen3.6-35b-a3b")]);
    let list = &recommendation.lists[0];
    assert!(list.top.is_none());
    assert_eq!(list.too_big.len(), 1);
    assert_eq!(list.too_big[0].vision, None);
}

#[test]
fn the_vision_part_is_on_the_wire_as_the_window_reads_it() {
    let on = PairVision {
        bytes: 907_543_520,
        on: true,
        here: false,
        cost: None,
    };
    assert_eq!(
        serde_json::to_value(&on).expect("serialises"),
        json!({"bytes": 907_543_520, "on": true, "here": false})
    );
    for (cost, wire) in [
        (
            VisionCost::LowersMemory {
                from: 32_768,
                to: 16_384,
            },
            json!({"kind": "lowers_memory", "from": 32_768, "to": 16_384}),
        ),
        (VisionCost::NoRoom, json!({"kind": "no_room"})),
        (VisionCost::DiskShort, json!({"kind": "disk_short"})),
    ] {
        let off = PairVision {
            on: false,
            cost: Some(cost),
            ..on.clone()
        };
        assert_eq!(
            serde_json::to_value(&off).expect("serialises"),
            json!({"bytes": 907_543_520, "on": false, "here": false, "cost": wire})
        );
    }
}
