//! The engines a catalog already defines, counted as installed engines.
//!
//! A catalog can be written, or migrated from an older layout, with its engines in `[backends.*]`
//! blocks: a kind and the path of the program, in the catalog or in the machine overlay beside it
//! (`inference-brain.local.toml`). The daemon runs models on them every day, yet nothing was ever
//! installed or adopted through the product, so its state file (`product-state.json`) knows none of
//! them. The Engines screen, the ranking, the pickers and the fit verdicts all ask the product
//! snapshot which engines are registered; this module is the answer for those blocks, so they are
//! registered too, with [`RuntimeOwnership::Configured`]: "from your configuration".
//!
//! Start at [`from_config`] (the effective `Config`, catalog and overlay, to registrations),
//! [`from_text`] (the catalog's own `[backends]` table, for a catalog that does not load whole) and
//! [`merge`] (those next to the state file's managed and adopted ones).
//!
//! - **Which blocks count.** Every runtime the effective catalog declares with a program of its own.
//!   A runtime the loader made up for a legacy catalog (a bare command looked up on `PATH`) is not
//!   a block anyone wrote, so it does not count. A block whose program is not there still counts:
//!   it is the same engine, broken, and the Engines facts say `program_missing` with its path.
//! - **Nothing is repaired.** The product never edits, repairs, rolls back, moves or deletes the
//!   files of such an engine. `RollbackRuntime` finds it in no state file and refuses it, and the
//!   service refuses to write a block of that id (`ProductError::ConfiguredRuntimeBlock`), so the
//!   program a block names stays the owner's. `RemoveRuntime { delete_files: false }` is the one
//!   action that takes the **entry** out: `service::remove_configured` removes the `[backends.<id>]`
//!   block of the catalog the service edits — never the files, never the machine overlay, never a
//!   block the user catalog redefines, and refused while the effective catalog runs a model on it.
//! - **The version** is read from the engine's files and never by running the program
//!   (`product::engine_version`, [`Run::Never`]): this runs on every refresh of the snapshot. A
//!   version no file states is the empty string, which the window words as "version unknown".
//! - **No duplicates, and no engine lost.** A managed or adopted registration is also a
//!   `[backends.<id>]` block of the catalog it was written to, with the same id: [`merge`] keeps the
//!   registration of the state file and drops that block. Another block is dropped only when it is the
//!   *same engine*: the same kind, the same absolute program path as written (links are never
//!   followed, so two Python environments whose interpreters link to one system interpreter are two
//!   engines), the same runtime directory, and no model row names it.
//!
//! Nothing here starts a process, takes a lock or writes; the effective `Config` is loaded by the
//! caller (`service::configured`).

mod raw;

pub(crate) use raw::from_text;

use super::engine_version::{self, Place, Run};
use super::types::{RuntimeOwnership, RuntimeRegistration};
use crate::backends::adapter::adapter;
use crate::config::{BackendProgramOrigin, BackendRuntime, Config};
use crate::platform::fs::canonical_path;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The runtimes the effective catalog `config` declares, by id.
pub(crate) fn from_config(config: &Config) -> Vec<RuntimeRegistration> {
    config
        .backends
        .iter()
        .filter(|(_, runtime)| runtime.program_origin == BackendProgramOrigin::Declared)
        .map(|(id, runtime)| registration(id, runtime))
        .collect()
}

fn registration(id: &str, runtime: &BackendRuntime) -> RuntimeRegistration {
    let place = Place {
        program: &runtime.program,
        runtime_dir: runtime.runtime_dir.as_deref(),
    };
    let version = engine_version::detect(adapter(runtime.kind).program(), &place, Run::Never)
        .version
        .map(|found| found.text)
        .unwrap_or_default();
    RuntimeRegistration {
        id: id.to_owned(),
        backend: runtime.kind.as_str().to_owned(),
        label: id.to_owned(),
        version,
        program: runtime.program.clone(),
        runtime_dir: runtime.runtime_dir.clone(),
        ownership: RuntimeOwnership::Configured,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// `persisted` (the state file's registrations) and the `configured` ones that none of them
/// describes, in order of id. `referenced` are the runtimes a model row names: such a block is a
/// runtime models run on, and only a registration of its own id hides it.
pub(crate) fn merge(
    persisted: Vec<RuntimeRegistration>,
    configured: Vec<RuntimeRegistration>,
    referenced: &BTreeSet<String>,
) -> Vec<RuntimeRegistration> {
    let mut merged = persisted;
    let known = merged.len();
    for entry in configured {
        let described = merged[..known].iter().any(|have| {
            have.id == entry.id || (!referenced.contains(&entry.id) && same_engine(have, &entry))
        });
        if !described {
            merged.push(entry);
        }
    }
    merged.sort_by(|left, right| left.id.cmp(&right.id));
    merged
}

/// Whether two registrations are one engine: the same kind, the same absolute program path and the
/// same runtime directory, **both sides read the same way**: the folders a path goes through are
/// resolved (an adoption writes them so, a block of the catalog is as its owner wrote it) and the
/// name of the file is kept. The file itself is never followed: an interpreter that is a link to the
/// system's is the way a Python environment names itself, so following it would make every
/// environment on one base interpreter the same program. The price is that a native program that is a
/// link (`llama-server` to `llama-server-b6871`), which an adoption resolves whole, can show twice, once
/// as adopted and once as the owner wrote it; nothing is lost by that, and the owner's block is
/// never hidden for a name that differs.
fn same_engine(left: &RuntimeRegistration, right: &RuntimeRegistration) -> bool {
    left.backend == right.backend
        && left.program.is_absolute()
        && under_resolved_folders(&left.program) == under_resolved_folders(&right.program)
        && left.runtime_dir.as_deref().map(resolved) == right.runtime_dir.as_deref().map(resolved)
}

/// `path` as it is, with the links of its folders resolved when they can be (a path that is not
/// there is as it was written).
fn resolved(path: &Path) -> PathBuf {
    canonical_path(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `program` with its folders resolved and its own name kept.
fn under_resolved_folders(program: &Path) -> PathBuf {
    match (program.parent(), program.file_name()) {
        (Some(folder), Some(name)) => resolved(folder).join(name),
        _ => program.to_path_buf(),
    }
}

#[cfg(test)]
mod tests;
