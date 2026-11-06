//! Test-only seam for the Strata staging qualification (`staging::qualify_staging` and
//! `staging::verify_stage_locations`).
//!
//! A staged writeback is declined unless the Strata checkout holds five serializer sources whose
//! digests are pinned, an `engine/BUILD.json`, a tmpfs stage root and a durable directory that is
//! not tmpfs. A fixture cannot reproduce any of that, so without a seam no test reaches the
//! success branch of the writeback decoration. A test names the directories it trusts here and
//! the checks look the path up; every other directory is qualified exactly as in production, and
//! nothing in this module exists outside `cfg(test)`.
//!
//! What stays real for a trusted directory: the stage root must still be a directory owned by
//! this user with mode 0700. What the seam stands in for: the source digests, the engine
//! version, and the filesystem kinds (tmpfs for the stage root, not tmpfs for the durable
//! directory), which depend on how the machine mounts its temporary directory.
//!
//! The registry is keyed by path. Test directories are unique, so tests running in parallel do
//! not see each other's entries, and an entry needs no cleanup.

use crate::sync::LockExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static TRUSTED_RUNTIMES: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
static TRUSTED_STAGE_ROOTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static PINNED_SOURCES: Mutex<Vec<(PathBuf, Pins)>> = Mutex::new(Vec::new());

/// The files of a `SourceHashes` rule: each path under the runtime directory and its digest.
pub(crate) type Pins = &'static [(&'static str, u64)];

/// Treats `runtime` as a Strata checkout whose serializer sources are the qualified ones and whose
/// `engine/BUILD.json` says `engine_version`.
pub(crate) fn trust_runtime(runtime: &Path, engine_version: &str) {
    TRUSTED_RUNTIMES
        .lock_recover()
        .push((runtime.to_path_buf(), engine_version.to_owned()));
}

/// Gives `runtime` the digests `pins` in place of the five pinned serializer sources, and leaves the
/// rest of the qualification as it is: the staging evaluates the rule of the spec (the same
/// declaration, the same evaluator, the same files) with a fixture's own digests, so a test can
/// qualify a checkout through the production path. `trust_runtime` stands in for all of it.
pub(crate) fn pin_sources(runtime: &Path, pins: Pins) {
    PINNED_SOURCES
        .lock_recover()
        .push((runtime.to_path_buf(), pins));
}

/// Skips the filesystem-kind checks of `stage_root` and of the durable directory a stage under
/// it is verified against.
pub(crate) fn trust_stage_filesystems(stage_root: &Path) {
    TRUSTED_STAGE_ROOTS
        .lock_recover()
        .push(stage_root.to_path_buf());
}

/// The engine version a test gave `runtime`, if it trusts it.
pub(super) fn trusted_runtime_version(runtime: &Path) -> Option<String> {
    TRUSTED_RUNTIMES
        .lock_recover()
        .iter()
        .find(|(trusted, _)| trusted == runtime)
        .map(|(_, version)| version.clone())
}

/// The digests a test gave `runtime` in place of the pinned ones, if it did.
pub(super) fn pinned_sources(runtime: &Path) -> Option<Pins> {
    PINNED_SOURCES
        .lock_recover()
        .iter()
        .find(|(pinned, _)| pinned == runtime)
        .map(|(_, pins)| *pins)
}

/// Whether a test trusts the filesystems under `stage_root`.
pub(super) fn trusts_stage_filesystems(stage_root: &Path) -> bool {
    TRUSTED_STAGE_ROOTS
        .lock_recover()
        .iter()
        .any(|trusted| trusted == stage_root)
}
