//! Taking an engine the catalog **configures** out of the configuration (owner feedback F13): the
//! `[backends.<id>]` block of the catalog this service edits, for a runtime the product state
//! registers nothing. The same `ProductAction::RemoveRuntime { id, delete_files: false }` does it,
//! through the same `Operation` (the validator on a staging copy, the atomic write) as every other
//! catalog change; the block is taken out with the existing `remove_backend_table`, and every refusal
//! leaves the file byte for byte as it was.
//!
//! Start at [`ProductService::remove_configured`]. The caller (`service::runtime_actions`) has already
//! refused a runtime the effective catalog runs models on — one rule for a managed, an adopted and a
//! configured runtime alike — and refuses `delete_files` for such an engine beside the adopted one
//! (`ProductError::ConfiguredFilesProtected`: its files are the owner's, in a place the product does
//! not own, so nothing is ever deleted from here). What is judged here, in this order:
//!
//! 1. Nothing defines `id`, in the catalog file or in any layer the daemon reads: the id is not
//!    registered, as it always was (`ProductError::RuntimeNotRegistered`).
//! 2. The **machine overlay** (`inference-brain.local.toml`, the file the loader reads:
//!    `Config::local_config_path`) sets the program of `id`. The overlay is the machine's own file,
//!    which this service never writes, and the loader refuses an overlay that names a runtime the
//!    catalogs no longer declare (`ConfigError::UnknownLocalRuntime`): taking the catalog's block out
//!    would stop the whole catalog loading. So the refusal says which file to edit and which entry to
//!    take out of it first (`ProductError::ConfiguredRuntimeInOverlay`). The entry is **not** removed
//!    from the overlay by this action: writing the machine's file from a catalog change is not a step
//!    the binding supports (one change reads and writes one file), and a half-written pair is what the
//!    owner would inherit.
//! 3. The **user catalog** defines the engine too (a `[backends.<id>]` block of `catalog.toml`, which
//!    wins whole over the catalog being edited): removing the block here changes nothing the daemon
//!    runs, and the winning file is one this app never writes. It is refused with the words
//!    `SetModelEngine` uses for a row the user catalog redefines (`ProductError::ConfiguredRuntimeShadowed`).
//! 4. The candidate, loaded **as the daemon loads it** (`CatalogBinding::load_as_daemon`), must state
//!    no engine of that id any more and must still load. Anything it states is case 3; a candidate
//!    that does not load is refused naming what the loader said (`ProductError::ConfiguredRuntimeUnreadable`).
//!
//! Then, and only then, the write. Nothing here touches a state file, a runtime folder, a model row,
//! the overlay or the user catalog, and no process is started.

use super::actions::ActionResult;
use super::binding::Operation;
use super::configured::defined;
use super::{CatalogBinding, ProductService, remove_backend_table};
use crate::product::ProductError;
use serde_json::json;
use std::path::PathBuf;

impl ProductService {
    /// `RemoveRuntime` for `id` when the product state registers nothing for it: an engine of the
    /// catalog's own blocks. `text` is the catalog this change read and edits; a `delete_files` that
    /// was asked of such an engine is refused by the caller, beside the refusal of an adopted one.
    pub(super) fn remove_configured(
        &self,
        pin: &CatalogBinding,
        operation: &Operation<'_>,
        text: &str,
        id: &str,
    ) -> ActionResult {
        if !defines(text, pin, id) {
            return Err(ProductError::RuntimeNotRegistered { id: id.to_owned() });
        }
        let Some(candidate) = remove_backend_table(text, id)? else {
            // No block of the file this service edits, yet an engine all the same: the entry that
            // counts is the user catalog's, and that file is not this app's to write.
            return Err(ProductError::ConfiguredRuntimeShadowed { id: id.to_owned() });
        };
        if let Some(path) = overlay_that_names(pin, text, id) {
            return Err(ProductError::ConfiguredRuntimeInOverlay {
                id: id.to_owned(),
                path,
            });
        }
        if defines(&candidate, pin, id) {
            return Err(ProductError::ConfiguredRuntimeShadowed { id: id.to_owned() });
        }
        if let Err(source) = pin.load_as_daemon(&candidate) {
            return Err(ProductError::ConfiguredRuntimeUnreadable {
                id: id.to_owned(),
                reason: source.to_string(),
            });
        }
        operation.save(&candidate)?;
        Ok((
            json!({"runtime": id, "files_deleted": false}),
            format!(
                "Removed from the configuration: the entry of `{id}` is gone; its files were left where they are"
            ),
        ))
    }
}

/// Whether the engines of the **effective** catalog (`pin`'s layers over `text`, as the daemon loads
/// them; the catalog file's own blocks when that does not load whole) include one of id `id`.
fn defines(text: &str, pin: &CatalogBinding, id: &str) -> bool {
    defined(pin, text).iter().any(|runtime| runtime.id == id)
}

/// The machine overlay the loader reads for `text`, when it is a file that sets the program of `id`.
/// The path is the loader's own answer (`Config::local_config_path`), so this asks no rule of its own
/// about where that file is; a text that does not load whole has no overlay to ask.
fn overlay_that_names(pin: &CatalogBinding, text: &str, id: &str) -> Option<PathBuf> {
    let loaded = pin.load_as_daemon(text).ok()?;
    if !loaded.local_config_loaded() {
        return None;
    }
    let path = loaded.local_config_path();
    let root = std::fs::read_to_string(path)
        .ok()?
        .parse::<toml::Table>()
        .ok()?;
    let names = root
        .get("backends")
        .and_then(toml::Value::as_table)
        .is_some_and(|backends| backends.contains_key(id));
    names.then(|| path.to_path_buf())
}
