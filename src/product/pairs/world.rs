//! The facts the ranking reads, gathered once: this machine, the engines of the product with the
//! route and the build of each, what the catalog already holds, the free disk space, the measured
//! evidence, and what those measurements say about an estimate on this PC (`calibrate`).
//! `recommend_with` builds a world from a product snapshot and asks `World::calibrate` of it once; a
//! test builds one by hand.
//!
//! Nothing here judges: `judge`, `speed` and `rank` do, over a `World`.

use super::calibrate::{Calibration, factors};
use super::judge::Pools;
use super::offer::Offer;
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{
    EngineRank, EngineRanking, Evidence, Machine, reference_build,
};
use crate::product::service::hf::staged_part;
use crate::product::{
    BackendSupport, CatalogState, ModelSummary, ProductPlatform, ProductSnapshot,
    RuntimeRegistration,
};
use std::path::Path;

/// One engine as the pair recommendation sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EngineFact {
    pub(crate) kind: BackendKind,
    /// The engine ranking's row: the place and the route.
    pub(crate) rank: EngineRank,
    /// The registered version, when the engine is installed in a catalog that is there. Empty when
    /// the registration states none.
    pub(crate) installed: Option<String>,
    /// The build the person gets, which a measurement is compared against.
    pub(crate) reference: Option<String>,
    /// The variant the registered runtime states (`cuda13`, `cuda-13.4`), empty when it states
    /// none: the flavour a measurement of that runtime is filed under, as a recipe files its own.
    pub(crate) flavour: String,
    /// The system the engine's build is for.
    pub(crate) platform: ProductPlatform,
}

impl EngineFact {
    /// Whether the product can have this engine on the PC: it is installed, or its route can be used.
    pub(crate) fn usable(&self) -> bool {
        self.installed.is_some() || self.rank.route.is_available()
    }

    /// Whether the build runs the format of `offer`. FreeToken's Windows packages ship the kernels
    /// of GGUF models alone: a folder of safetensors would need a compiler on the PC.
    pub(crate) fn reads(&self, offer: &Offer) -> bool {
        !(self.kind == BackendKind::FreeToken
            && self.platform == ProductPlatform::Windows
            && offer.is_folder())
    }
}

/// Everything the ranking reads about this PC.
pub(crate) struct World<'a> {
    pub(crate) machine: &'a Machine,
    pub(crate) pools: Pools,
    pub(crate) engines: Vec<EngineFact>,
    /// The rows of the catalog, for the models already here.
    pub(crate) models: &'a [ModelSummary],
    /// Free bytes of the disk the models folder is on; `None` when it could not be read.
    pub(crate) free_disk_bytes: Option<u64>,
    /// The models folder the setup downloads into (`<models>/<owner>/<repo>/<file>`); `None` in a
    /// world that reads no disk.
    pub(crate) models_dir: Option<&'a Path>,
    /// The staging folder an interrupted download keeps its partial in (`hf::staged_part`); `None`
    /// in a world that reads no disk.
    pub(crate) staging_dir: Option<&'a Path>,
    pub(crate) evidence: &'a [Evidence],
    /// What this PC's own measured figures say an estimate is worth here, per placement kind
    /// (`calibrate`). Asked once, by [`World::calibrate`], before the ranking reads a speed.
    pub(crate) calibration: Calibration,
}

impl World<'_> {
    pub(crate) fn engine(&self, kind: BackendKind) -> Option<&EngineFact> {
        self.engines.iter().find(|engine| engine.kind == kind)
    }

    /// The factors the estimates of `offers` are multiplied by on this PC: the measured figures of
    /// the candidates that have one, over the estimate each of them would be given here. Once per
    /// recommendation, so that no candidate pays for the others' figures.
    pub(crate) fn calibrate(&mut self, offers: &[&Offer]) {
        self.calibration = factors(
            offers,
            self.machine,
            &self.engines,
            &self.pools,
            self.evidence,
        );
    }

    /// The key of an available catalog row that is this candidate's model: nothing to download.
    pub(crate) fn already_here(&self, offer: &Offer) -> Option<String> {
        row_of(self.models, offer)
    }

    /// The bytes of `offer`'s files (the model file and every `extra`) that are already on this PC
    /// where the setup's download would take them up: a file whole in the models folder is not
    /// fetched again (`hf::download`), and a file an interrupted setup left part of in the staging
    /// folder continues from that part, so only the rest is still to come. A whole file of another
    /// size counts for nothing, a partial at most the size the candidate states. **This stats
    /// files**, up to two per file of the candidate.
    pub(crate) fn found_bytes(&self, offer: &Offer) -> u64 {
        let Some(models) = self.models_dir else {
            return 0;
        };
        let root = offer
            .repo
            .split('/')
            .fold(models.to_path_buf(), |path, part| path.join(part));
        let files = std::iter::once((
            offer.file.as_str(),
            offer.size_bytes,
            offer.sha256.as_deref(),
        ))
        .chain(offer.extra.iter().map(|extra| {
            (
                extra.file.as_str(),
                Some(extra.size_bytes),
                Some(extra.sha256.as_str()),
            )
        }));
        files
            .filter_map(|(file, size, digest)| {
                let size = size?;
                let path = file
                    .split('/')
                    .fold(root.clone(), |path, part| path.join(part));
                match std::fs::metadata(path) {
                    Ok(metadata) => (metadata.is_file() && metadata.len() == size).then_some(size),
                    Err(_) => self
                        .staged_bytes(offer, file, digest?)
                        .map(|part| part.min(size)),
                }
            })
            .fold(0_u64, u64::saturating_add)
    }

    /// The bytes an interrupted download of `file` of `offer` at the version `digest` left in the
    /// staging folder, `None` where it left nothing.
    fn staged_bytes(&self, offer: &Offer, file: &str, digest: &str) -> Option<u64> {
        let part = staged_part(self.staging_dir?, &offer.repo, file, digest)?;
        std::fs::metadata(part)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|metadata| metadata.len())
    }

    /// What the setup would still add to the row of [`Self::already_here`]: a product row the
    /// candidate has moved past (`upgrade::behind`) stays set up and usable, and its setup adds
    /// what it lacks.
    pub(crate) fn upgrade(&self, offer: &Offer) -> Option<super::types::PairUpgrade> {
        let key = row_of(self.models, offer)?;
        (self.models.iter())
            .find(|row| row.key == key)
            .and_then(|row| super::upgrade::upgrade_of(row, offer))
    }
}

/// The key of an available row of `models` that is `offer`'s model: its file on the same backend, or
/// for a model folder a row of the candidate's engine that names the repository's folder.
pub(crate) fn row_of(models: &[ModelSummary], offer: &Offer) -> Option<String> {
    matching_row(models.iter(), offer)
}

/// Matches only among the rows that the caller can use. The setup chain restricts
/// versioned candidates to a compatible registered runtime before it reuses a row.
pub(super) fn matching_row<'a>(
    mut models: impl Iterator<Item = &'a ModelSummary>,
    offer: &Offer,
) -> Option<String> {
    let relative = if offer.is_folder() {
        &offer.repo
    } else {
        &offer.file
    };
    let suffix: std::path::PathBuf = relative.split('/').collect();
    models
        .find(|model| {
            model.available
                && model.file_fault.is_none()
                && model.backend == offer.backend.as_str()
                && model.model_ref.as_deref() == Some(offer.repo.as_str())
                && Path::new(&model.artifact).ends_with(&suffix)
        })
        .map(|row| row.key.clone())
}

/// The engines of `ranking` with their installed version and reference build. `registered` is the
/// engines the runtimes register (`engine_recommendation::registered_engines`); `catalog_present` is
/// whether the catalog file is there: a registered runtime counts as installed only then.
pub(crate) fn engine_facts(
    ranking: &EngineRanking,
    registered: &[(BackendKind, String)],
    support: &[BackendSupport],
    catalog_present: bool,
) -> Vec<EngineFact> {
    ranking
        .engines
        .iter()
        .map(|rank| {
            let platform = support
                .iter()
                .find(|row| row.backend == rank.backend.as_str())
                .map_or(ProductPlatform::current(), |row| row.platform.clone());
            EngineFact {
                kind: rank.backend,
                rank: rank.clone(),
                installed: catalog_present
                    .then(|| {
                        registered
                            .iter()
                            .find(|(kind, _)| *kind == rank.backend)
                            .map(|(_, version)| version.clone())
                    })
                    .flatten(),
                reference: reference_build(rank.backend, registered, &rank.route, &platform),
                flavour: String::new(),
                platform,
            }
        })
        .collect()
}

/// The variant of the runtime registered for `kind` that `registered_engines` names the version of
/// (the first): what its folder names after the version, as a managed install names it
/// (`InstallPlan::folder`: `0.1.57-cuda13`, `b11960-cuda-13.4`). Empty when there is no such
/// runtime or its folder names no variant (an adopted one, the processor build). Reads no disk.
pub(crate) fn registered_flavour(runtimes: &[RuntimeRegistration], kind: BackendKind) -> String {
    runtimes
        .iter()
        .find(|runtime| runtime.backend.parse::<BackendKind>().ok() == Some(kind))
        .and_then(|runtime| {
            let folder = runtime.runtime_dir.as_ref()?.file_name()?.to_str()?;
            let variant = folder
                .strip_prefix(runtime.version.as_str())?
                .strip_prefix('-')?;
            Some(variant.to_owned())
        })
        .unwrap_or_default()
}

/// Whether the snapshot's catalog file is there.
pub(crate) fn catalog_present(snapshot: &ProductSnapshot) -> bool {
    snapshot.catalog_state == CatalogState::Present
}

/// The free disk space is reported in steps of this many bytes, rounded down. A reading that moved
/// with every log line would make every poll of the window a new snapshot; a quarter of a GiB is
/// within the margin the download keeps anyway, and it rounds towards the safe side.
pub(crate) const DISK_STEP_BYTES: u64 = 256 * 1024 * 1024;

/// `free` rounded down to a whole `DISK_STEP_BYTES`.
pub(crate) fn rounded_down(free: u64) -> u64 {
    free - free % DISK_STEP_BYTES
}

/// The free bytes of the disk `path` is on, rounded down to `DISK_STEP_BYTES`, asked of the nearest
/// ancestor that exists (the models folder is made by the first download). `None` when none can be
/// read.
pub(crate) fn free_disk_bytes(path: &Path) -> Option<u64> {
    path.ancestors()
        .find_map(|ancestor| crate::platform::fs::free_bytes(ancestor).ok())
        .map(rounded_down)
}
