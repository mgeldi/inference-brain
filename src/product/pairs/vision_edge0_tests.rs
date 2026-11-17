//! What the picture reader does to the shipped Edge0 145B pair (`pairs::vision`): the reader is a
//! program of its own on the processor and takes nothing of the card, so the pair has images on on
//! every class it is offered on, in the place it has without the reader; the disk alone can say no,
//! and says so by the reader's bytes; the reader is counted once in the download, and not at all
//! where it is on the PC already. Shipped candidate on synthetic machines; the reader file is sparse
//! where a test needs it there.

use super::judge::{self, DISK_MARGIN_BYTES, Pools};
use super::offer::Offer;
use super::rank::recommend;
use super::synthetic::{Fixture, shipped_offer};
use super::types::{Pair, PairVision, Purpose, VisionCost};
use crate::backend_kind::BackendKind;
use crate::launch::projector::ProjectorBytes;
use crate::testkit::TempDir;

const ID: &str = "edge0-145b-q3k";

/// The pair the ranking makes of the shipped Edge0 pair alone on `fixture`, `None` where it is not
/// offered.
fn on(fixture: &Fixture) -> Option<Pair> {
    let offer: &Offer = shipped_offer(ID);
    let recommendation = recommend(&fixture.world(), &[offer]);
    let general = (recommendation.lists.iter())
        .find(|list| list.purpose == Purpose::General)
        .expect("a list for the purpose");
    general.top.clone()
}

fn registered(mut fixture: Fixture) -> Fixture {
    fixture.registered = vec![(BackendKind::Edge0, "0.2.0".to_owned())];
    fixture
}

/// Every PC of a sweep: cards from 12 to 48 GiB and three sizes of system memory.
fn sweep() -> impl Iterator<Item = (u64, u64)> {
    (12..=48_u64).flat_map(|card| [48, 64, 128].map(|ram| (card, ram)))
}

#[test]
fn the_pair_has_images_on_wherever_it_is_offered_in_the_place_it_has_without_the_reader() {
    let offer = shipped_offer(ID);
    let mut offered = 0;
    for (card, ram) in sweep() {
        let fixture = registered(Fixture::new(Some(card), ram));
        let Some(pair) = on(&fixture) else { continue };
        offered += 1;
        let vision = pair.vision.as_ref().expect("a reader");
        assert!(vision.on, "{card} GiB and {ram} GiB: {vision:?}");
        assert_eq!(vision.cost, None, "{card} GiB and {ram} GiB");
        let pools = Pools::of(&fixture.machine);
        assert_eq!(
            pair.placement.as_ref(),
            judge::place(offer, &pools).as_ref(),
            "{card} GiB and {ram} GiB: the place and the card's figure are those without the reader"
        );
        // the reader is no more a cost to the judge than it is to the card
        assert_eq!(
            judge::place_with(offer, &pools, ProjectorBytes::Absent),
            judge::place(offer, &pools),
            "{card} GiB and {ram} GiB"
        );
    }
    assert!(
        offered >= 20,
        "the pair is offered on {offered} PCs of the sweep"
    );
}

#[test]
fn the_download_counts_the_reader_once_and_a_reader_that_is_here_not_at_all() {
    let offer = shipped_offer(ID);
    let reader = offer.reader().expect("the pin");
    let size = offer.total_bytes().expect("a size");
    let fixture = registered(Fixture::new(Some(32), 94));

    let pair = on(&fixture).expect("offered on the class it was measured on");
    assert_eq!(
        pair.vision,
        Some(PairVision {
            bytes: 907_543_008,
            on: true,
            here: false,
            cost: None,
        })
    );
    assert_eq!(pair.download_bytes, size + reader.bytes, "once");

    // the reader is in the folder already (a folder of the new revision, or one the switch fetched
    // it into): nothing of it is to download
    let temp = TempDir::new("pairs-edge0-reader-here");
    let file = temp.join("models").join(&reader.repo).join(&reader.file);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    std::fs::File::create(&file)
        .expect("the file")
        .set_len(reader.bytes)
        .expect("a length");
    let mut here = registered(Fixture::new(Some(32), 94));
    here.models_dir = Some(temp.join("models"));
    let pair = on(&here).expect("offered");
    let vision = pair.vision.as_ref().expect("a reader");
    assert_eq!((vision.on, vision.here), (true, true));
    assert_eq!(pair.download_bytes, size);
}

#[test]
fn a_full_disk_is_the_only_thing_that_leaves_images_off() {
    let offer = shipped_offer(ID);
    let (size, reader) = (
        offer.total_bytes().expect("a size"),
        offer.reader().expect("the pin").bytes,
    );
    let mut fixture = registered(Fixture::new(Some(32), 94));

    // room for the model and its margin, a byte short of the reader
    fixture.free_disk_bytes = Some(size + DISK_MARGIN_BYTES + reader - 1);
    let pair = on(&fixture).expect("the pair is still on its list");
    let vision = pair.vision.as_ref().expect("a reader");
    assert_eq!(
        (vision.on, vision.cost),
        (false, Some(VisionCost::DiskShort))
    );
    assert_eq!(
        pair.download_bytes, size,
        "the model fits, the reader is left"
    );

    fixture.free_disk_bytes = Some(size + DISK_MARGIN_BYTES + reader);
    let pair = on(&fixture).expect("offered");
    assert!(pair.vision.as_ref().expect("a reader").on);
    assert_eq!(pair.download_bytes, size + reader);
}

#[test]
fn the_measured_recipe_of_the_pair_still_names_the_model_of_the_new_revision() {
    // The recipe is keyed by the model's repository, file and size; the weights file of revision
    // a19f88cc is the one of the first revision, so the figure measured on it counts as before.
    use super::shipped::MEASURED;
    use crate::product::recipes::tuning;
    let offer = shipped_offer(ID);
    let recipe = tuning::parse(MEASURED[0]).expect("the Edge0 recipe parses");
    assert_eq!(recipe.id, "measured-edge0-145b-q3k-rtx5090-edge0-0.2.0");
    assert_eq!(
        (
            recipe.model.repo.as_str(),
            recipe.model.file.as_str(),
            recipe.model.size_bytes
        ),
        (offer.repo.as_str(), offer.file.as_str(), offer.size_bytes)
    );
}
