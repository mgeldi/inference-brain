//! The engines a catalog names in its own `[backends]` table, read from the text alone.
//!
//! The fallback of `configured_runtimes` for a catalog that does not load as the daemon loads it (a
//! key the machine overlay does not allow, a role that names no model): the effective catalog is
//! unknown, but the blocks of the catalog file itself are plain TOML, and an Engines screen that
//! shows none of them would offer to install over engines that are there. The overlay is not
//! applied, so a program the overlay sets reads as the catalog's own.

use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::product::engine_version::{self, Place, Run};
use crate::product::types::{RuntimeOwnership, RuntimeRegistration};
use std::path::{Path, PathBuf};

/// The runtimes `text`, the catalog at `catalog`, declares in `[backends.*]` with a known kind and
/// a program. A path that is not absolute is read beside the catalog, as the loader reads it.
pub(crate) fn from_text(catalog: &Path, text: &str) -> Vec<RuntimeRegistration> {
    let Ok(root) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let directory = catalog.parent().unwrap_or_else(|| Path::new(""));
    let Some(blocks) = root.get("backends").and_then(toml::Value::as_table) else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter_map(|(id, block)| registration(id, block, directory))
        .collect()
}

fn registration(id: &str, block: &toml::Value, directory: &Path) -> Option<RuntimeRegistration> {
    let kind = block.get("kind")?.as_str()?.parse::<BackendKind>().ok()?;
    let program = beside(directory, block.get("program")?.as_str()?);
    let runtime_dir = block
        .get("runtime_dir")
        .and_then(toml::Value::as_str)
        .map(|path| beside(directory, path));
    let place = Place {
        program: &program,
        runtime_dir: runtime_dir.as_deref(),
    };
    let version = engine_version::detect(adapter(kind).program(), &place, Run::Never)
        .version
        .map(|found| found.text)
        .unwrap_or_default();
    Some(RuntimeRegistration {
        id: id.to_owned(),
        backend: kind.as_str().to_owned(),
        label: id.to_owned(),
        version,
        program,
        runtime_dir,
        ownership: RuntimeOwnership::Configured,
        source: None,
        integrity: None,
        previous: Vec::new(),
    })
}

fn beside(directory: &Path, value: &str) -> PathBuf {
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        directory.join(path)
    }
}
