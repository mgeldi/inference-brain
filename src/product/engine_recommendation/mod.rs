//! Which engine to offer first, computed in the library and not in the window (R2-1): every engine
//! the product has an adapter for, in order of recommendation, with the reasons behind the place
//! and how the engine gets onto the PC.
//!
//! The order is a pure function (`rank::recommend`) over three kinds of fact: this machine
//! (`machine`: its cards, their maker and memory, the system memory), what each engine declares and
//! supports (`BackendKind::capabilities().profile`, and the support rows of
//! `recipes::support_matrix`), and measured throughput where there is any (`evidence`: the
//! `[throughput]` of tuning recipes that are marked `measured`, read by `library`). The declared
//! order comes first; a measurement reorders only the engines it compared, and carries the engine
//! build it was taken on. No engine is named in the rule. `rank_snapshot` is the door the product
//! service uses.
//!
//! `ProductSnapshot::engine_ranking` carries the result, as the codes of `types`: the window words
//! them. Nothing here starts a process, a download or a model; the recipes directory is read, a file
//! that cannot be read is left out and named (`EngineRanking::skipped`), and a directory that cannot
//! be read leaves the order to the declarations and says so (`RankingBasis::Unreadable`).
//!
//! Start at `rank::recommend`; the measured side is `evidence::compare`.

mod evidence;
mod library;
mod machine;
mod rank;
mod types;

#[cfg(test)]
mod measured_tests;
#[cfg(test)]
mod rank_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod strata_gpu_tests;
#[cfg(test)]
mod synthetic;
#[cfg(test)]
mod unknown_version_tests;
#[cfg(test)]
mod wire_tests;

use super::types::{ProductSnapshot, RuntimeRegistration};
use crate::backend_kind::BackendKind;
use std::path::Path;

pub(crate) use evidence::{Evidence, measured_for, measured_for_pack, version_numbers};
pub(crate) use library::Library;
pub(crate) use machine::Machine;
#[cfg(test)]
pub(crate) use rank::recommend;
pub(crate) use rank::reference_build;
pub use types::{EngineRank, EngineRanking, InstallRoute, RankingBasis, Reason, Unavailable};

/// The engines the runtimes register, with their versions: the builds the person has.
pub(crate) fn registered_engines(runtimes: &[RuntimeRegistration]) -> Vec<(BackendKind, String)> {
    runtimes
        .iter()
        .filter_map(|runtime| {
            let kind = runtime.backend.parse::<BackendKind>().ok()?;
            Some((kind, runtime.version.clone()))
        })
        .collect()
}

/// The ranking for `snapshot`, with the evidence of the recipes in `recipes_dir` (kept by `library`
/// until the directory changes).
pub(crate) fn rank_snapshot(
    snapshot: &ProductSnapshot,
    library: &Library,
    recipes_dir: &Path,
) -> EngineRanking {
    let machine = Machine::of(&snapshot.hardware);
    let registered = registered_engines(&snapshot.runtimes);
    let loaded = library.read(recipes_dir);
    let mut ranking = rank::recommend(&machine, &snapshot.support, &registered, &loaded.evidence);
    ranking.skipped = loaded.skipped;
    if loaded.unreadable {
        ranking.basis = RankingBasis::Unreadable;
    }
    ranking
}
