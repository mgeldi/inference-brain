//! The recommendations a ranked snapshot carries (`ProductService::ranked_snapshot`): the order of
//! the engines (`engine_recommendation`, R2-1) and the model + engine pairs (`pairs`, T-09Z3). Both
//! read directories (the recipes, a machine's own candidates), and the window's watch asks for the
//! snapshot several times a second, so each keeps what it read until its directory changes. They
//! share the recipes' cache: the pairs read the same measured evidence the engines are ordered by.
//! The pairs keep one more thing here, in their own library: the measured figures of this PC's own
//! use (`pairs::usage`), read from the speed history and the model files and stamped by the two
//! files, the version registered on each engine, the candidates and this PC's rig — read again only
//! when a stamp moves, so a watch that asks four times a second reads nothing four times a second.
//!
//! The service holds one `Rankings`; this module exists so that the service names one field and one
//! call, and the next recommendation is added here and not there.

use super::engine_recommendation::{self, Library};
use super::pairs::{self, Offer};
use super::types::ProductSnapshot;
use std::path::Path;

/// The caches of the recommendations of a ranked snapshot.
#[derive(Default)]
pub(super) struct Rankings {
    recipes: Library,
    pairs: pairs::Library,
}

impl Rankings {
    /// Fills `engine_ranking` of `snapshot` from the recipes under `root`, then `pairs`, which reads
    /// the ranking. `system_gbps` is this PC's own memory bandwidth where `pairs::membw` has
    /// measured it, and `None` while the speed estimate assumes it. No lock is held while a
    /// directory is read.
    pub(super) fn fill(
        &self,
        snapshot: &mut ProductSnapshot,
        root: &Path,
        system_gbps: Option<f64>,
    ) {
        snapshot.engine_ranking =
            engine_recommendation::rank_snapshot(snapshot, &self.recipes, &root.join("recipes"));
        snapshot.pairs =
            pairs::recommend_snapshot(snapshot, &self.pairs, &self.recipes, system_gbps);
    }

    /// Every candidate the one-button setup may set up: the shipped ones and the machine's own under
    /// `root` (kept until the directory changes, like the recommendation's).
    pub(super) fn offers(&self, root: &Path) -> Vec<Offer> {
        pairs::offers(&self.pairs, root)
    }
}
