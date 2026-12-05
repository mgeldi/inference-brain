//! The recommended model + engine pair: which model to offer with which engine on this PC,
//! computed in the library and not in the window, as the engine ranking is (R2-1). For each purpose
//! (everyday use, coding) the top pair, up to three alternatives with the role each plays, and the
//! pair that must be set up by hand.
//!
//! **Start here.** `recommend_snapshot` is the door the product service uses; `rank::recommend` is
//! the ranking over a `World`. The data flows in one direction:
//!
//! - `candidate` and `check` read a candidates file (`pairs/candidates.toml`, embedded by `shipped`,
//!   plus the machine's own `<data root>/pairs/*.toml` through `library`) into `Offer`s;
//! - `judge` places each offer on the machine with the daemon's own memory arithmetic, `speed` says
//!   how fast it answers (measured by a tuning recipe where one counts, else estimated), `calibrate`
//!   works out from the measured figures of the other candidates how far off an estimate is **on this
//!   PC** and by how much to multiply it, `rank` orders them, picks the roles and says why a list is
//!   empty;
//! - `usage` puts the models the person already ran **on this PC** into that same evidence, from the
//!   speed history `model_history` keeps: a measured figure of this machine, made of the catalog row
//!   of a profile's model, the file it names and its size on disk. Its figures are kept by
//!   `pairs::Library` (a stamp of the two files, the registered versions, the candidates and this
//!   PC's rig), so the window's watch reads them when something moved and not at every look;
//! - `reach` is beside the ranking too: the table `pairs/context.toml`, the evidence per model family
//!   of how far its memory may be stretched, which the model page's Memory slider reads
//!   (`launch::context_reach`; `desktop::preview_reach`) and a setup never does: a pair is set up at
//!   the memory it was measured at;
//! - `types` is what crosses to the window as `ProductSnapshot::pairs`, as codes: the window words
//!   them;
//! - `membw` is beside the ranking, not inside it: the measurement of *this* PC's system memory
//!   bandwidth, which `speed` uses for the memory the weights and the experts sit in. The product
//!   service asks it for a ranked snapshot, and it is the one module of this tree that starts a
//!   thread and writes a file (`<data root>/hardware/memory-bandwidth.json`).
//!
//! **What a ranking never does.** No call to the hub, no process, no file written: the candidates are
//! files the build ships or the person put in the data directory, the sizes and digests are the
//! hub's as a curator recorded them (`scripts/check-pair-candidates.py` checks them against the hub
//! by hand), the speed history is only read (never locked, never written) and its figures are kept
//! until a stamp moves, and the free disk space is the one measuring of the machine. The setup that
//! follows the recommendation downloads on the person's behalf.
//!
//! `docs/configuration.md` ("Model and engine pairs") is the reference for the format.

mod calibrate;
mod candidate;
mod chain;
mod check;
mod curation;
mod error;
mod folder_offer;
mod folder_setup;
mod gpus;
mod judge;
mod library;
/// This PC's own memory bandwidth, asked by the product service for a ranked snapshot (`service`):
/// the one module of this tree that starts a thread and writes a file, hence visible beside it.
pub(crate) mod membw;
mod offer;
mod own_pack;
mod prepared;
mod progress;
mod rank;
mod reach;
mod setup;
mod shipped;
mod speed;
pub(crate) mod strata_ple;
mod types;
mod upgrade;
mod usage;
mod vision;
mod world;

#[cfg(test)]
mod basalt_floor_tests;
#[cfg(test)]
mod basalt_pair_tests;
#[cfg(test)]
mod basalt_place_tests;
#[cfg(test)]
mod basalt_ram_class_tests;
#[cfg(test)]
mod calibrate_tests;
#[cfg(test)]
mod candidate_projector_tests;
#[cfg(test)]
mod candidate_tests;
#[cfg(test)]
mod chain_prepared_tests;
#[cfg(test)]
mod chain_vision_tests;
#[cfg(test)]
mod commit_caution_tests;
#[cfg(test)]
mod curation_tests;
#[cfg(test)]
mod edge0_folder_tests;
#[cfg(test)]
mod engine_lists_tests;
#[cfg(test)]
mod folder_fit_tests;
#[cfg(test)]
mod folder_offer_tests;
#[cfg(test)]
mod folder_reader_tests;
#[cfg(test)]
mod folder_setup_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod gpus_tests;
#[cfg(test)]
mod judge_reserve_tests;
#[cfg(test)]
mod judge_tests;
#[cfg(test)]
mod membw_tests;
#[cfg(test)]
mod pagefile_caution_tests;
#[cfg(test)]
mod prepared_tests;
#[cfg(test)]
mod rank_gaps_tests;
#[cfg(test)]
mod rank_tests;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod roles_tests;
#[cfg(test)]
mod scripted_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod shipped_tests;
#[cfg(test)]
mod small_class_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod speed_tests;
#[cfg(test)]
pub(crate) mod synthetic;
#[cfg(test)]
mod tier24_tests;
#[cfg(test)]
mod upgrade_tests;
#[cfg(test)]
mod usage_tests;
#[cfg(test)]
mod vision_edge0_tests;
#[cfg(test)]
mod vision_shipped_tests;
#[cfg(test)]
mod vision_tests;
#[cfg(test)]
mod windows_table_tests;
#[cfg(test)]
mod wire_tests;

use super::engine_recommendation::{self, Machine};
use super::types::ProductSnapshot;
use crate::model_history::{self, ModelProfileHistory};
use crate::platform::machine::{HostMemory, host_memory};
use calibrate::Calibration;
use std::path::Path;
use world::World;

pub(crate) use candidate::PrepareNeed;
pub(crate) use chain::run as run_setup;
pub(crate) use folder_offer::{FolderFile, resolved_for, with_left_out};
pub(crate) use folder_setup::{FolderFit, FolderSetup, folder_fit, folder_setup, shipped_folder};
pub(crate) use library::Library;
pub(crate) use offer::Offer;
pub(crate) use prepared::{ExpandError, Run, marker_of, places, runs};
pub use progress::{
    FailBecause, FolderSetupRequest, PairSetupRequest, PartState, SetupPart, SetupProgress,
    SkipBecause,
};
pub(crate) use reach::table as context_table;
pub use setup::SetupError;
pub(crate) use setup::{Resolved, SetupDoor, validate as validate_setup};
pub(crate) use shipped::MEASURED;
pub(crate) use shipped::candidates as shipped_candidates;
pub use types::{
    JudgedOn, LeftOut, ManualBecause, NothingFits, Pair, PairBasis, PairLead, PairMachine,
    PairRecommendation, PairRole, PairSpeed, PairVision, PickBasis, Placement, PlacementKind, Pool,
    ProcessorBecause, Purpose, PurposeList, QualityTier, SetupRoute, SpeedClass, VisionCost,
};

/// The directory of a machine's own candidates, under the product data root.
const DATA_DIR: &str = "pairs";
/// The directory of the tuning recipes, under the product data root.
const RECIPES_DIR: &str = "recipes";

/// Every candidate the setup may set up under the product data root `root`: the shipped ones and the
/// machine's own (`<root>/pairs`), in that order.
pub(crate) fn offers(library: &Library, root: &Path) -> Vec<Offer> {
    let loaded = library.read(&root.join(DATA_DIR));
    shipped::candidates()
        .iter()
        .cloned()
        .chain(loaded.offers)
        .collect()
}

/// The engines of a ranked snapshot as the recommendation sees them: the route of each and the version
/// installed in a catalog that is there. The setup asks them to refuse a pair the list would not offer.
pub(crate) fn engines_of(snapshot: &ProductSnapshot) -> Vec<world::EngineFact> {
    let mut facts = world::engine_facts(
        &snapshot.engine_ranking,
        &engine_recommendation::registered_engines(&snapshot.runtimes),
        &snapshot.support,
        world::catalog_present(snapshot),
    );
    for fact in &mut facts {
        fact.flavour = world::registered_flavour(&snapshot.runtimes, fact.kind);
    }
    facts
}

/// The recommendation for `snapshot`, which must be ranked (`engine_ranking` filled): the shipped
/// candidates and the machine's own, judged on the machine's hardware and ranked with the measured
/// evidence of the shipped recipes and of the recipes directory (kept by their libraries until the
/// directories change). The one read of the machine is the free disk space of the models folder.
/// `system_gbps` is this PC's own memory bandwidth where `membw` has measured it, and `None` while
/// the estimate assumes it. No lock is held while it reads.
pub(crate) fn recommend_snapshot(
    snapshot: &ProductSnapshot,
    library: &Library,
    recipes: &engine_recommendation::Library,
    system_gbps: Option<f64>,
) -> PairRecommendation {
    let host = Host {
        free_disk_bytes: world::free_disk_bytes(&snapshot.paths.models),
        system_gbps,
        // Read once, here, with no lock held: the free commit is a fact of the host the pools stand for.
        commit_free_mib: limiting_commit_mib(host_memory()),
    };
    recommend_on(snapshot, library, recipes, host)
}

/// The free commit a pair's caution is judged against, MiB: only where the commit limit is fixed
/// (`HostMemory::limiting_commit_bytes`), so a page file Windows grows by itself cautions nothing.
fn limiting_commit_mib(memory: Option<HostMemory>) -> Option<u64> {
    memory?
        .limiting_commit_bytes()
        .map(|bytes| bytes / 1_048_576)
}

/// The facts of the host the recommendation is judged on, read at the edge: a test states its own
/// and does not ask the disk or the system it runs on.
#[derive(Clone, Copy)]
struct Host {
    free_disk_bytes: Option<u64>,
    system_gbps: Option<f64>,
    commit_free_mib: Option<u64>,
}

/// [`recommend_on`] for a host that reports no commit.
#[cfg(test)]
fn recommend_with(
    snapshot: &ProductSnapshot,
    library: &Library,
    recipes: &engine_recommendation::Library,
    free_disk_bytes: Option<u64>,
    system_gbps: Option<f64>,
) -> PairRecommendation {
    let host = Host {
        free_disk_bytes,
        system_gbps,
        commit_free_mib: None,
    };
    recommend_on(snapshot, library, recipes, host)
}

/// The recommendation for `snapshot` on the host `host` states.
fn recommend_on(
    snapshot: &ProductSnapshot,
    library: &Library,
    recipes: &engine_recommendation::Library,
    host: Host,
) -> PairRecommendation {
    let machine = Machine::of(&snapshot.hardware);
    let loaded = library.read(&snapshot.paths.root.join(DATA_DIR));
    let engines = engines_of(snapshot);
    let selected: Vec<_> = shipped::candidates()
        .iter()
        .chain(&loaded.offers)
        .map(|offer| strata_ple::for_machine(offer, &machine))
        .collect();
    let offers: Vec<&Offer> = selected.iter().map(AsRef::as_ref).collect();
    let mut evidence = recipes
        .read(&snapshot.paths.root.join(RECIPES_DIR))
        .evidence;
    // A model of the catalog that the person has already run here speaks with the speed this PC
    // answered it at. The figures are kept by `pairs::Library` until a stamp moves — the history
    // file, the catalog file, a registered version, a candidate, this PC's rig — so the window's
    // watch, which asks for a ranked snapshot up to four times a second, reads the history and the
    // model files only when one of them did.
    let history_path = model_history::history_path(&snapshot.paths.logs);
    let source = usage::Source {
        history_path: &history_path,
        catalog_path: &snapshot.paths.catalog,
        models: &snapshot.catalog.models,
        offers: &offers,
        engines: &engines,
        machine: &machine,
    };
    evidence.append(&mut library.usage_figures(&source, &read_history));
    let mut pools = judge::Pools::of(&machine);
    pools.system_gbps = host.system_gbps;
    pools.commit_free_mib = host.commit_free_mib;
    let mut world = World {
        pools,
        machine: &machine,
        engines,
        models: &snapshot.catalog.models,
        free_disk_bytes: host.free_disk_bytes,
        models_dir: Some(&snapshot.paths.models),
        staging_dir: Some(&snapshot.paths.staging),
        evidence: &evidence,
        calibration: Calibration::default(),
    };
    // What this PC's measured figures say about an estimate here, asked of every candidate once,
    // before the ranking reads a single speed.
    world.calibrate(&offers);
    let mut recommendation = rank::recommend(&world, &offers);
    recommendation.skipped = loaded.skipped;
    recommendation
}

/// The profiles of the history at `path`, as the module that owns it loaded them: the profiles of
/// `<log dir>/telemetry/model-speeds.json`, bounded by that loader and read without its writer lock.
/// A history that is not there, or cannot be read, is no evidence and no error.
fn read_history(path: &Path) -> Vec<ModelProfileHistory> {
    model_history::read_profiles(path).unwrap_or_default()
}
