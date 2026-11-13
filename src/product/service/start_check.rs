//! What the service refuses before it asks the daemon to switch (WIN-210, WIN-213): a card whose
//! model file is not on this PC, and one whose file is named like a GGUF and is none, or not a whole
//! one. The daemon's switch stops the model that runs before the new engine reads the file, so a
//! file the engine cannot load would take the working model down and fail only then; refused
//! here, **nothing was stopped**, and the job's result carries a code the window words itself,
//! without the path.
//!
//! Start at [`refuse_unstartable`]. What is not this check's stays the daemon's: a key the catalog
//! has no row for (an alias, a role), a catalog that cannot be read, a remote `model_ref`, a row
//! that names no file, a file under a relative `model_dir` and an archived card are let through, and the daemon answers them as it
//! always did. "Start anyway" bypasses the memory preflight only, never this.

use super::actions::registered_artifact;
use crate::product::ProductError;
use crate::product::file_fault::artifact_fault;

/// `Ok` when the start of `key` may go to the daemon; the refusal when the catalog `text` names a
/// model file for it that is not here, or is no whole GGUF.
pub(super) fn refuse_unstartable(text: &str, key: &str) -> Result<(), ProductError> {
    let Ok(root) = text.parse::<toml::Table>() else {
        return Ok(());
    };
    let Some(row) = root
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
    else {
        return Ok(());
    };
    let names_file = row
        .get("file")
        .and_then(toml::Value::as_str)
        .is_some_and(|file| !file.trim().is_empty());
    if !names_file || row.get("model_ref").is_some() || row.get("archive").is_some() {
        return Ok(());
    }
    // A relative place is the loader's to resolve (beside the catalog, a `~`): not judged here.
    let Some(path) = registered_artifact(text, key).filter(|path| path.is_absolute()) else {
        return Ok(());
    };
    if !path.exists() {
        return Err(ProductError::ModelFileGone {
            key: key.to_owned(),
            path,
        });
    }
    match artifact_fault(&path) {
        Some((path, fault)) => Err(crate::product::file_fault::refusal(path, fault)),
        None => Ok(()),
    }
}
