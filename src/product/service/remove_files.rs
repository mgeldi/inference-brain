//! The files "Remove … Also delete the model file" takes with a row: every member the row
//! owns, and only what the product can prove is the row's.
//!
//! Start at [`OwnedFiles::of`]. A row owns:
//!
//! - its **model file**: the file it names, expanded to every shard of a split GGUF by the one shard
//!   rule (`backend_kind::artifacts::artifact_files`), or the folder itself for an engine that reads
//!   a folder. A shard that is not there is no member, and a file another card names stays;
//! - the **prepared folders** its own arguments name: a `<name>.prepared` folder that the
//!   preparation of a model made beside the model file (`pairs::places`) or in the model folder
//!   (`poly_tokenizer`), recognised only when one of the row's `args` names a path inside it — the
//!   row's own words are the proof — and only when no other card's arguments name it too;
//! - its **picture reader**: the projector file its `mmproj` names, when that file lies in the
//!   catalog's `model_dir` on the disk (a reader the product fetched or found beside the model; a
//!   path that climbs out with `..` or goes through a link out of the folder is not) and no other
//!   card, archived or not, names it too — the reader of Unsloth's weights may be another
//!   repository's file that a second model reads, and then it stays;
//! - the **folders the product made** for it: once the files are gone, each folder above the model
//!   file that is now empty, up to and never including the catalog's `model_dir` (the folders of a
//!   Hugging Face download, `<models>/<owner>/<repo>`). A folder that still holds anything stays.
//!
//! A path is deleted as itself: a symlink as the link (`remove_artifact_explicitly`). The catalog is
//! written before this runs (`ProductService::remove_model`), so a delete that fails names the path
//! that would not go and the card is already gone, as the removal always did.

use super::actions::{holder_of_file, registered_artifact};
use super::archiving::tree_bytes;
use super::remove_artifact_explicitly;
use crate::product::ProductError;
use crate::product::vision::RowView;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The word that ends the name of a folder the preparation of a model made.
const PREPARED: &str = "prepared";

/// What a removal with "also delete the model file" deletes for one row.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct OwnedFiles {
    /// The file the row names, whether or not it is there.
    root: PathBuf,
    /// The catalog's model folder, which the clean-up of empty folders never reaches.
    model_dir: PathBuf,
    /// The model file, or every shard of it that is there, or the model's folder.
    model: Vec<PathBuf>,
    /// The prepared folders the row's arguments name and no other card's do.
    prepared: Vec<PathBuf>,
    /// The picture reader the row names, when it is the row's alone and lies in the model folder.
    reader: Option<PathBuf>,
}

/// What a removal deleted.
pub(super) struct Removed {
    deleted: Vec<PathBuf>,
    freed: u64,
}

impl Removed {
    /// The result's account of the files: each path that went, and the bytes freed.
    pub(super) fn value(&self) -> Value {
        json!({ "deleted": self.deleted, "freed_bytes": self.freed })
    }
}

impl OwnedFiles {
    /// The members of row `key` in the catalog `text`, as the removal deletes them. `None` when the
    /// catalog names no file for the row, so a removal that must delete it can say it cannot.
    pub(super) fn of(text: &str, key: &str) -> Option<Self> {
        let root = registered_artifact(text, key)?;
        let root_table = text.parse::<toml::Table>().ok()?;
        let model_dir = PathBuf::from(root_table.get("settings")?.get("model_dir")?.as_str()?);
        let model = if holder_of_file(text, &root, key).is_some() {
            Vec::new()
        } else if root.is_dir() {
            vec![root.clone()]
        } else {
            crate::backend_kind::artifacts::artifact_files(&root)
                .into_iter()
                .filter(|shard| shard == &root || shard.exists())
                .collect()
        };
        let prepared = prepared_of(&root_table, key)
            .into_iter()
            .filter(|folder| prepared_beside(folder, &root, &model_dir))
            .filter(|folder| !others_name(&root_table, key, folder))
            .collect();
        let reader = reader_of(&root_table, key, &model_dir);
        Some(Self {
            root,
            model_dir,
            model,
            prepared,
            reader,
        })
    }

    /// Deletes every member that is still there (a file the person deleted or moved is gone already,
    /// which is what was asked for): the model file first, then the prepared folders that are there, then the folders left empty above the model file.
    pub(super) fn delete(self) -> Result<Removed, ProductError> {
        let mut deleted = Vec::new();
        let mut freed = 0_u64;
        let present = self
            .prepared
            .iter()
            .filter(|folder| folder.is_dir())
            .cloned();
        let reader = self.reader.iter().cloned();
        for path in self.model.iter().cloned().chain(present).chain(reader) {
            if is_gone(&path) {
                continue;
            }
            let bytes = tree_bytes(&path);
            remove_artifact_explicitly(&path)?;
            freed = freed.saturating_add(bytes);
            deleted.push(path);
        }
        if !self.model.is_empty() {
            remove_empty_folders(&self.root, &self.model_dir);
        }
        if let Some(reader) = &self.reader {
            remove_empty_folders(reader, &self.model_dir);
        }
        Ok(Removed { deleted, freed })
    }
}

/// Whether nothing is at `path`. A path that cannot be looked at is not gone: its delete says why.
fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// The picture reader row `key` of the parsed catalog `root` names, when it is a file in `model_dir`
/// and no other row names the same file.
fn reader_of(root: &toml::Table, key: &str, model_dir: &Path) -> Option<PathBuf> {
    let rows = || {
        root.get("models")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
    };
    let named = |row: &toml::Value| RowView::of(row, model_dir).reader;
    let own = rows()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
        .and_then(named)?;
    let shared = rows()
        .filter(|row| row.get("key").and_then(toml::Value::as_str) != Some(key))
        .filter_map(named)
        .any(|other| same_file(&other, &own));
    (own.is_file() && lies_in(&own, model_dir) && !shared).then_some(own)
}

/// Whether the folder of `file` is `model_dir` or below it **on the disk**: both are resolved, so a
/// `..` in the path and a folder that is a link out of the model folder do not pass. A path that
/// cannot be resolved does not either, and its file is never deleted.
fn lies_in(file: &Path, model_dir: &Path) -> bool {
    let real = |path: &Path| -> Option<PathBuf> { crate::platform::fs::canonical_path(path).ok() };
    let (Some(folder), Some(root)) = (file.parent().and_then(real), real(model_dir)) else {
        return false;
    };
    folder.starts_with(root)
}

/// Whether two paths are one file on this PC.
fn same_file(left: &Path, right: &Path) -> bool {
    let real = |path: &Path| -> Option<PathBuf> { crate::platform::fs::canonical_path(path).ok() };
    real(left).is_some_and(|left| real(right) == Some(left))
}

/// The `args` of row `key` in the parsed catalog `root`, as strings.
fn args_of<'a>(root: &'a toml::Table, key: &str) -> Vec<&'a str> {
    root.get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
        .filter_map(|row| row.get("args").and_then(toml::Value::as_array))
        .flatten()
        .filter_map(toml::Value::as_str)
        .collect()
}

/// The `.prepared` folders the arguments of row `key` name a path inside, each once.
fn prepared_of(root: &toml::Table, key: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for arg in args_of(root, key) {
        let folder = Path::new(arg)
            .ancestors()
            .find(|ancestor| ancestor.extension().and_then(|word| word.to_str()) == Some(PREPARED));
        if let Some(folder) = folder.filter(|folder| folder.is_absolute())
            && !found.iter().any(|known| known == folder)
        {
            found.push(folder.to_path_buf());
        }
    }
    found
}

/// Whether `folder` lies where the product puts a prepared folder: beside the model file, or in the
/// model folder.
fn prepared_beside(folder: &Path, model: &Path, model_dir: &Path) -> bool {
    folder
        .parent()
        .is_some_and(|parent| Some(parent) == model.parent() || parent == model_dir)
}

/// Whether a row other than `key` names a path inside `folder` in its arguments.
fn others_name(root: &toml::Table, key: &str, folder: &Path) -> bool {
    root.get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("key").and_then(toml::Value::as_str))
        .filter(|other| *other != key)
        .any(|other| {
            args_of(root, other)
                .iter()
                .any(|arg| Path::new(arg).starts_with(folder))
        })
}

/// Removes each folder above `model` that is empty now, up to and never including `model_dir`; a
/// folder outside `model_dir`, or one that still holds anything, ends the walk.
fn remove_empty_folders(model: &Path, model_dir: &Path) {
    for folder in model.ancestors().skip(1) {
        if folder == model_dir || !folder.starts_with(model_dir) {
            return;
        }
        // `remove_dir` removes only an empty folder: one that holds anything answers an error.
        if std::fs::remove_dir(folder).is_err() {
            return;
        }
    }
}
