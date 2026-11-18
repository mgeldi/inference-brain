//! The picture reader of a pair: whether the one button turns images on by itself, and what it
//! costs when it does not. Start at `decide`; the ranking calls `settle`, the chain `images_now`.
//!
//! **The rule** (design "Vision by default", 3.2). A candidate that pins a reader
//! (`[candidate.projector]`) gets images **on** when, with the reader's bytes counted, the product's
//! own fit gives the answer it gives without them: the same placement kind, the same memory
//! (context), the same low-RAM mode, a caution in both runs or in neither, and the disk has room for
//! the reader. It is two runs of `judge::place`, the second with `ProjectorBytes::Known(bytes)`, and
//! nothing is downloaded to find out. Anything else leaves images **off** and says the first thing
//! that changed ([`VisionCost`]): less memory (`LowersMemory`), no room beside the model (`NoRoom`),
//! or only the disk (`DiskShort`). A reader that is off is never downloaded.
//!
//! An engine that starts its reader on demand (`VisionSwitch::reader_on_demand`: Strata, whose
//! candidates state no batch) holds nothing of it on the card between pictures, so the second run
//! counts none there: such a pair is on wherever it is offered, and only the disk can say no. So is
//! a reader that is a program of its own on the processor (`VisionSwitch::reader_on_processor`:
//! Edge0's, about a gigabyte of system memory and nothing of the card), which is why the pair of
//! Edge0 145B is on on every class it is offered on; so is an engine that runs the encoder inside
//! itself and adds nothing of the card (`VisionSwitch::adds_nothing_to_the_card`: Basalt's
//! `--vision dynamic`, whose projector lies inside the model file).
//! The ranking states the decision on the pair (`Pair::vision`), and an `on` pair is the pair with
//! the reader counted: its card figure and its download include it, so the wizard's bar agrees with
//! the model's row once it is set up. The chain decides again when it runs (`images_now`), after the
//! model is in place, from the same arithmetic on the machine as it is then; for a reader on the
//! processor it asks the disk alone, because no placement of the pair can change (and a model
//! folder no candidate sets up states no figures to place it by).

use super::judge::{self, Pools};
use super::offer::Offer;
use super::rank::seconds_for;
use super::types::{Pair, PairCaution, PairVision, Placement, VisionCost};
use super::world::{World, free_disk_bytes, row_of};
use crate::launch::projector::ProjectorBytes;
use crate::platform::machine::host_memory;
use crate::product::engine_recommendation::Machine;
use crate::product::types::{ModelSummary, ProductSnapshot};
use crate::product::vision::ReaderDownload;
use std::collections::BTreeSet;
use std::path::Path;

/// What the decision reads of the PC.
#[derive(Clone, Copy)]
struct Room<'a> {
    pools: &'a Pools,
    /// The rows of the catalog: a model that is here may already own a reader.
    models: &'a [ModelSummary],
    /// The models folder, where a reader fetched before lies; `None` in a world that reads no disk.
    models_dir: Option<&'a Path>,
    /// Free bytes of the disk the models folder is on, `None` when it could not be read.
    free_disk_bytes: Option<u64>,
}

/// The pair as the setup places it without the reader.
struct Placed<'a> {
    placement: &'a Placement,
    cautions: &'a [PairCaution],
    /// What the setup still downloads for the pair, the reader aside.
    download_bytes: u64,
}

/// What the reader decided for a pair, and the pair as it is with the reader counted.
struct Decision {
    vision: PairVision,
    /// The placement and cautions with the reader counted; only when images are on.
    counted: Option<(Placement, Vec<PairCaution>)>,
}

/// The decision for `offer`, `None` when it pins no reader.
fn decide(offer: &Offer, room: &Room<'_>, first: &Placed<'_>) -> Option<Decision> {
    let reader = offer.reader()?;
    let here = room.holds(offer, &reader);
    let switch = offer.backend.capabilities().vision;
    let off_the_card = switch.reader_on_demand() || switch.adds_nothing_to_the_card();
    let projector = if off_the_card {
        ProjectorBytes::Absent
    } else {
        ProjectorBytes::Known(reader.bytes)
    };
    let counted = judge::place_with(offer, room.pools, projector).map(|placement| {
        let cautions = judge::cautions_with(offer, &placement, room.pools, projector);
        (placement, cautions)
    });
    let added = if here { 0 } else { reader.bytes };
    let short = added > 0
        && judge::disk_short(
            first.download_bytes.saturating_add(added),
            room.free_disk_bytes,
        );
    let cost = changed(first.placement, first.cautions, counted.as_ref())
        .or(short.then_some(VisionCost::DiskShort));
    let on = cost.is_none();
    Some(Decision {
        vision: PairVision {
            bytes: reader.bytes,
            on,
            here,
            cost,
        },
        counted: counted.filter(|_| on),
    })
}

/// The first thing the reader changes of how a pair is placed, `None` when it changes nothing:
/// `before` is the place without it, with the cautions it carries, `counted` the place and cautions
/// with it. The same kinds of caution in both runs is no change (their figures may differ).
pub(super) fn changed(
    before: &Placement,
    cautions_before: &[PairCaution],
    counted: Option<&(Placement, Vec<PairCaution>)>,
) -> Option<VisionCost> {
    let Some((after, cautions)) = counted else {
        return Some(VisionCost::NoRoom);
    };
    if after.kind != before.kind {
        Some(VisionCost::NoRoom)
    } else if after.context < before.context {
        Some(VisionCost::LowersMemory {
            from: before.context,
            to: after.context,
        })
    } else if after.low_ram != before.low_ram || kinds(cautions) != kinds(cautions_before) {
        Some(VisionCost::NoRoom)
    } else {
        None
    }
}

/// Which kinds of caution a pair carries, each once.
fn kinds(cautions: &[PairCaution]) -> BTreeSet<String> {
    cautions
        .iter()
        .map(|caution| match caution {
            PairCaution::CommitTight { .. } => "commit_tight".to_owned(),
        })
        .collect()
}

impl Room<'_> {
    /// Whether the reader is on this PC already: its file whole where the setup puts it, or owned
    /// by the catalog row of the model.
    fn holds(&self, offer: &Offer, reader: &ReaderDownload) -> bool {
        let at_pin = self.models_dir.is_some_and(|models| {
            let path = (reader.repo.split('/').chain(reader.file.split('/')))
                .fold(models.to_path_buf(), |path, part| path.join(part));
            std::fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() == reader.bytes)
        });
        at_pin || self.row_owns_reader(offer)
    }

    fn row_owns_reader(&self, offer: &Offer) -> bool {
        let key = row_of(self.models, offer);
        let row = self
            .models
            .iter()
            .find(|row| Some(&row.key) == key.as_ref());
        row.and_then(|row| row.vision.as_ref()?.reader.as_ref())
            .is_some_and(|reader| reader.here)
    }
}

/// States the reader's decision on `pair` (a judged pair of `offer`), and makes the pair the one
/// with the reader counted when images are on.
pub(super) fn settle(world: &World<'_>, offer: &Offer, pair: &mut Pair) {
    let Some(placement) = pair.placement.as_ref() else {
        return;
    };
    let room = Room {
        pools: &world.pools,
        models: world.models,
        models_dir: world.models_dir,
        free_disk_bytes: world.free_disk_bytes,
    };
    let first = Placed {
        placement,
        cautions: &pair.cautions,
        download_bytes: pair.download_bytes,
    };
    let Some(decision) = decide(offer, &room, &first) else {
        return;
    };
    if let Some((placement, cautions)) = decision.counted {
        pair.placement = Some(placement);
        pair.cautions = cautions;
        if !decision.vision.here {
            pair.download_bytes = pair.download_bytes.saturating_add(decision.vision.bytes);
            pair.download_seconds = seconds_for(pair.download_bytes);
        }
    }
    pair.vision = Some(decision.vision);
}

/// What the setup does about the reader of `offer` on the PC `facts` describe, once the model is in
/// place: the same two runs as the list, with only the reader still to download.
pub(super) fn images_now(offer: &Offer, facts: &ProductSnapshot) -> ImagesNow {
    let mut pools = Pools::of(&Machine::of(&facts.hardware));
    pools.commit_free_mib = super::limiting_commit_mib(host_memory());
    let room = Room {
        pools: &pools,
        models: &facts.catalog.models,
        models_dir: Some(&facts.paths.models),
        free_disk_bytes: free_disk_bytes(&facts.paths.models),
    };
    if offer
        .backend
        .capabilities()
        .vision
        .adds_nothing_to_the_card()
    {
        return disk_only(offer, &room);
    }
    let Some(placement) = judge::place(offer, &pools) else {
        return ImagesNow::Off;
    };
    let cautions = judge::cautions(offer, &placement, &pools);
    let first = Placed {
        placement: &placement,
        cautions: &cautions,
        download_bytes: 0,
    };
    match decide(offer, &room, &first).map(|decision| decision.vision) {
        Some(PairVision { on: true, .. }) => ImagesNow::On,
        Some(PairVision {
            cost: Some(VisionCost::DiskShort),
            ..
        }) => ImagesNow::DiskShort,
        _ => ImagesNow::Off,
    }
}

/// The decision for a reader that is a program of its own on the processor: it changes nothing of how
/// the pair is placed, so the judge is not asked (a folder no candidate sets up states no figures
/// to place it by, and its reader is as easy as the shipped pair's), and only the disk can say no.
fn disk_only(offer: &Offer, room: &Room<'_>) -> ImagesNow {
    let Some(reader) = offer.reader() else {
        return ImagesNow::Off;
    };
    let added = if room.holds(offer, &reader) {
        0
    } else {
        reader.bytes
    };
    if added > 0 && judge::disk_short(added, room.free_disk_bytes) {
        ImagesNow::DiskShort
    } else {
        ImagesNow::On
    }
}

/// What the chain decides about images once the model is in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImagesNow {
    /// The reader changes nothing of how the pair is placed, and the disk has room for it.
    On,
    /// Images stay off, as the list said or because the PC is not as the list judged it.
    Off,
    /// The only thing against the reader is the disk: the card may have said "Reads images" when
    /// the disk still had room.
    DiskShort,
}

/// What the setup says of a reader the disk no longer has room for (`SetupProgress::vision_failed`).
pub(super) const NO_DISK_ROOM: &str = "there is no room on the disk for the picture reader";
