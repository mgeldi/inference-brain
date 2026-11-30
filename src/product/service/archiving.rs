//! The three archive actions: what a card becomes when its model's data goes, and what brings it
//! back. Each runs on the binding every catalog change runs on — read the pinned text, refuse
//! before anything is written, hand the candidate to the validator, write atomically — and each
//! writes the catalog with the byte-preserving editor (`config_edit::archive`), so a card that
//! stays keeps its comments, its spacing and its order.
//!
//! # What an archive is
//!
//! The owner's words: the disk runs out, the model data goes, and the card is worth keeping as a
//! reference. So `ArchiveModel` deletes the row's artifact and writes `[models.archive]` into the
//! row; the card is then a **card**, and every door that would start it refuses it by its key
//! (`config::archive`). Nothing else of the row is touched: its knobs, its speed history, its
//! prompt cache and its recipes stay, because the reference is the point.
//!
//! # Which files, and which ones stay (D1)
//!
//! The artifact of a row is the file it names — every shard of a split GGUF, and for the engines
//! that read a folder, the directory itself. A file that **another live row uses** stays, and the
//! result names the cards that use it: archiving one of two cards that share a file archives the
//! card, not the weights. When the last live user of a file is archived, the file goes.
//! `freed_bytes` counts what this archive deleted: `0` when the artifact was already gone, and
//! when every file stayed shared.
//!
//! Every delete is bounded to the model directory. Each path is computed from it, and a path that
//! does not lie inside it — a `file` written as `../…`, a shard whose name climbs out — is never
//! deleted and is reported as kept. A symlink is deleted **as the link**, never followed to what
//! it points at (`remove_artifact_explicitly`, the rule the model removal already holds).
//!
//! # The refusals that come before any write or delete
//!
//! A row the catalog does not have, the row the catalog starts as its default, the row it falls
//! back to, the model that runs now, and a row that is archived already: `ArchiveModel` and
//! `ArchiveModels` refuse all five, and the file stays byte-identical. The bulk form refuses a row
//! whose artifact is **present** too: it is the answer to "the file is gone and the card should
//! stop being a problem", while a card with data to delete is archived one at a time, in the
//! dialog that lists the files and their sizes. `UnarchiveModel` refuses a row that is not
//! archived, and a row whose artifact is not there again.
//!
//! # The origin (D3)
//!
//! `ArchiveModel` takes the origin the owner confirmed and writes it as `[models.source]`;
//! `UnarchiveModel` keeps it, because where a card's weights came from outlives the archive. A
//! download that registers a row records the same table (`super::hf::register`), so a card the
//! window added has an origin before it is ever archived.
//!
//! No lock of the service is held across the deletes: the catalog is written first, so a candidate
//! the validator refuses never costs a byte. The row's archived state and its recorded origin are
//! the only keys the editor writes.

use super::actions::ActionResult;
use super::{CatalogBinding, ProductService, remove_artifact_explicitly};
use crate::clock::unix_ms;
use crate::config::{Config, ModelConfig};
use crate::config_edit::{ArchiveWrite, SourceWrite};
use crate::control_error::Cause;
use crate::energy::calendar::{day_name, utc_day};
use crate::human::bytes;
use crate::product::ProductError;
use crate::product::types::ArchiveSource;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// The seconds of a UTC day.
const DAY_SECONDS: u64 = 86_400;
/// The seconds of an hour.
const HOUR_SECONDS: u64 = 3_600;

/// A file of an artifact that the archive left where it was, and why.
const KEPT_SHARED: &str = "shared";
/// A file of an artifact that lies outside the model directory, which this action never deletes.
const KEPT_OUTSIDE: &str = "outside_model_dir";
/// A file of an artifact that was already gone when the archive looked.
const KEPT_GONE: &str = "already_gone";

/// The archived state of a row, and the origin beside it: what one `ArchiveModel` does.
impl ProductService {
    /// `ProductAction::ArchiveModel`: delete the files only this row uses, write its archived
    /// state, and record the origin the owner confirmed when there is one.
    pub(super) fn archive(
        &self,
        pin: &CatalogBinding,
        key: &str,
        source: Option<&ArchiveSource>,
    ) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        let catalog = self.daemon_catalog(pin, &text)?;
        let row = self.archivable_row(&catalog, key)?;
        let artifact = Artifact::of(&catalog, row);
        let at = archived_at(unix_ms());
        let write = ArchiveWrite {
            model: key,
            archived_at: &at,
            freed_bytes: artifact.freed(),
            source: source.map(|source| SourceWrite {
                repo: source.repo.as_str(),
                revision: source.revision.as_deref(),
                files: &source.files,
                sha256: &source.sha256,
            }),
        };
        let candidate = crate::config_edit::set_archive(&text, std::slice::from_ref(&write))
            .map_err(|source| ProductError::CardArchive(Cause::new(source)))?;
        operation.save(&candidate)?;
        let outcome = artifact.delete()?;
        Ok((
            archived_value(key, &at, &outcome, source),
            archived_words(key, &outcome),
        ))
    }

    /// `ProductAction::ArchiveModels`: the rows whose artifact is already gone, archived in **one**
    /// write and deleting nothing. This is the diagnosis's "Archive all N": cards whose file is
    /// missing stop being problems, and the count of the dialog is the count of the write.
    pub(super) fn archive_models(&self, pin: &CatalogBinding, keys: &[String]) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        let catalog = self.daemon_catalog(pin, &text)?;
        let at = archived_at(unix_ms());
        let writes = keys
            .iter()
            .map(|key| {
                let row = self.archivable_row(&catalog, key)?;
                let artifact = Artifact::of(&catalog, row);
                if artifact.any_there() {
                    return Err(ProductError::CardArchive(Cause::new(
                        ArchiveError::ArtifactThere {
                            model: key.clone(),
                            path: artifact.root,
                        },
                    )));
                }
                Ok(ArchiveWrite {
                    model: key,
                    archived_at: &at,
                    freed_bytes: 0,
                    source: None,
                })
            })
            .collect::<Result<Vec<_>, ProductError>>()?;
        let candidate = crate::config_edit::set_archive(&text, &writes)
            .map_err(|source| ProductError::CardArchive(Cause::new(source)))?;
        operation.save(&candidate)?;
        Ok((
            json!({
                "archived": keys,
                "archived_at": at,
                "freed_bytes": 0_u64,
                "deleted": [],
                "kept": [],
            }),
            format!(
                "archived {} card(s); nothing was deleted, their files were already gone",
                keys.len()
            ),
        ))
    }

    /// `ProductAction::UnarchiveModel`: the artifact is there again — a download finished, or the
    /// person chose a file — so the row is a model once more. Its recorded origin stays.
    pub(super) fn unarchive_model(&self, pin: &CatalogBinding, key: &str) -> ActionResult {
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        let catalog = self.daemon_catalog(pin, &text)?;
        let row = catalog.model(key).ok_or_else(|| unknown(key))?;
        if !row.is_archived() {
            return Err(ProductError::CardArchive(Cause::new(
                ArchiveError::NotArchived {
                    model: key.to_owned(),
                },
            )));
        }
        let artifact = Artifact::of(&catalog, row);
        if !artifact.all_there() {
            let path = artifact.missing().unwrap_or_else(|| artifact.root.clone());
            return Err(ProductError::CardArchive(Cause::new(
                ArchiveError::ArtifactGone {
                    model: key.to_owned(),
                    path,
                },
            )));
        }
        // A file chosen for an engine that reads folders (or the other way round) is there and is
        // still no model of this card: it would come back as "not on this PC".
        if !row
            .backend_kind()
            .artifact_available(row.model_ref.as_deref(), &artifact.root)
        {
            return Err(ProductError::CardArchive(Cause::new(
                ArchiveError::WrongKind {
                    model: key.to_owned(),
                    path: artifact.root,
                },
            )));
        }
        let candidate = crate::config_edit::clear_archive(&text, key)
            .map_err(|source| ProductError::CardArchive(Cause::new(source)))?;
        operation.save(&candidate)?;
        Ok((
            json!({
                "unarchived": key,
                "source": row.source.as_ref().map(source_value),
            }),
            format!(
                "model {key} is a live model again; its recorded origin stayed on the card, its \
                 [models.archive] table is gone"
            ),
        ))
    }

    /// The catalog `text` as the daemon loads it: the machine overlay and the user catalog layered
    /// over it, so what is archived is the row the daemon runs and not a shadow of it.
    fn daemon_catalog(&self, pin: &CatalogBinding, text: &str) -> Result<Config, ProductError> {
        pin.load_as_daemon(text)
            .map_err(|source| ProductError::CardArchive(Cause::new(source)))
    }

    /// The row `key`, when archiving it may go on: it is in the catalog, is not archived already,
    /// is not the catalog's default or fallback, and is not the model the daemon runs.
    fn archivable_row<'a>(
        &self,
        catalog: &'a Config,
        key: &str,
    ) -> Result<&'a ModelConfig, ProductError> {
        let row = catalog.model(key).ok_or_else(|| unknown(key))?;
        let refused = |error: ArchiveError| ProductError::CardArchive(Cause::new(error));
        if row.is_archived() {
            return Err(refused(ArchiveError::AlreadyArchived {
                model: key.to_owned(),
            }));
        }
        if catalog.default_key() == Some(row.key.as_str()) {
            return Err(refused(ArchiveError::IsDefault {
                model: row.key.clone(),
            }));
        }
        if catalog.fallback_key() == Some(row.key.as_str()) {
            return Err(refused(ArchiveError::IsFallback {
                model: row.key.clone(),
            }));
        }
        if self.active_model().as_deref() == Some(row.key.as_str()) {
            return Err(refused(ArchiveError::IsRunning {
                model: row.key.clone(),
            }));
        }
        Ok(row)
    }
}

/// Why an archive refused, typed. Every refusal is made before a byte is written or deleted, so a
/// refusal leaves the catalog and the weights exactly as they were.
#[derive(Debug, thiserror::Error)]
pub(super) enum ArchiveError {
    #[error("model `{model}` is not in the catalog")]
    Unknown { model: String },
    #[error("model `{model}` is archived already: its card is the archived state")]
    AlreadyArchived { model: String },
    #[error("model `{model}` is not archived: there is no archive to take off it")]
    NotArchived { model: String },
    #[error(
        "model `{model}` is the catalog's default model: an archived row starts nothing, so name \
         another default first"
    )]
    IsDefault { model: String },
    #[error(
        "model `{model}` is the catalog's fallback model: an archived row starts nothing, so name \
         another fallback first"
    )]
    IsFallback { model: String },
    #[error("model `{model}` is the model the daemon runs: stop it before archiving its card")]
    IsRunning { model: String },
    #[error(
        "model `{model}` has its artifact at {}: archive it on its own, in the dialog that lists \
         the files and their sizes",
        .path.display()
    )]
    ArtifactThere { model: String, path: PathBuf },
    #[error("model `{model}` cannot be unarchived: its artifact is not at {}", .path.display())]
    ArtifactGone { model: String, path: PathBuf },
    #[error(
        "model `{model}` cannot be unarchived: {} is not the kind of model its engine reads (a file where it reads a folder, or a folder where it reads a file)",
        .path.display()
    )]
    WrongKind { model: String, path: PathBuf },
}

/// The refusal every action starts with, for a key the catalog does not have.
fn unknown(key: &str) -> ProductError {
    ProductError::CardArchive(Cause::new(ArchiveError::Unknown {
        model: key.to_owned(),
    }))
}

/// One file of an artifact, as the archive found it.
struct Part {
    /// The path, as the row's `file` named it under the model directory.
    path: PathBuf,
    /// Its bytes: the file's size, for a directory the whole tree under it, `0` for a path that is
    /// not there.
    bytes: u64,
    /// Whether the path is on disk now.
    there: bool,
    /// Why it stays, when it stays.
    kept: Option<Kept>,
}

/// Why one file of an artifact stays.
#[derive(Clone, Debug)]
enum Kept {
    /// The live rows that name the same file (D1).
    Shared(Vec<String>),
    /// The path leaves the model directory: this action never deletes there.
    Outside,
}

/// The artifact of one row: what the row names, and which of those files another live card shares.
struct Artifact {
    /// The file the row names, under the model directory: the path the refusals quote.
    root: PathBuf,
    /// The model directory every delete is bounded to.
    model_dir: PathBuf,
    /// The parts, in the order the artifact names them.
    parts: Vec<Part>,
    /// The work folders the row's arguments name (`<file>.prepared`, `<key>.prepared`: Strata's
    /// pack, PolyStrata's tokenizer folder): deleted with the model, never asked for when it comes
    /// back (a start then offers "finish the setup", which prepares them again).
    work: Vec<Part>,
}

impl Artifact {
    /// The artifact of `row` in `catalog`: the file it names, expanded to every shard of a split
    /// GGUF, or to the directory itself for the engines that read a folder. Each part knows
    /// whether it is on disk, how much it holds, and whether a **live** row of this catalog names
    /// the same path.
    fn of(catalog: &Config, row: &ModelConfig) -> Self {
        let model_dir = catalog.settings.model_dir.clone();
        let root = artifact_root(&model_dir, &row.file);
        let paths = if row.file.trim().is_empty() {
            Vec::new()
        } else if root.is_dir() {
            vec![root.clone()]
        } else {
            crate::backend_kind::artifacts::artifact_files(&root)
        };
        let users = live_users(catalog, &row.key);
        let part = |path: PathBuf| part_of(path, &users, &model_dir);
        let parts = paths.into_iter().map(part).collect();
        let work = work_dirs(&model_dir, row).into_iter().map(part).collect();
        Self {
            root,
            model_dir,
            parts,
            work,
        }
    }

    /// Whether any file of the artifact is on disk.
    fn any_there(&self) -> bool {
        self.parts.iter().any(|part| part.there)
    }

    /// Whether every file of the artifact is on disk: what unarchiving asks, because a split GGUF
    /// missing a shard is not a model.
    fn all_there(&self) -> bool {
        self.parts.iter().all(|part| part.there)
    }

    /// One file that is not there, for the refusal that names it.
    fn missing(&self) -> Option<PathBuf> {
        self.parts
            .iter()
            .find(|part| !part.there)
            .map(|part| part.path.clone())
    }

    /// The bytes this archive will free: what is there, and what stays nobody else's.
    fn freed(&self) -> u64 {
        (self.parts.iter().chain(&self.work))
            .filter(|part| part.there && part.kept.is_none())
            .fold(0_u64, |total, part| total.saturating_add(part.bytes))
    }

    /// Deletes every part that stays nobody's, and reports both lists. The catalog is written
    /// before this runs, so a delete that fails ends the job with the card archived and the words
    /// naming the path that would not go — `UnarchiveModel` is the way back, and no refusal of the
    /// catalog ever cost a byte.
    fn delete(self) -> Result<Outcome, ProductError> {
        let mut deleted = Vec::new();
        let mut kept = Vec::new();
        let mut freed = 0_u64;
        for part in self.parts.into_iter().chain(self.work) {
            let reason = match &part.kept {
                Some(Kept::Shared(cards)) => (KEPT_SHARED, json!(cards)),
                Some(Kept::Outside) => (KEPT_OUTSIDE, Value::Null),
                None if !part.there => (KEPT_GONE, Value::Null),
                None => {
                    remove_artifact_explicitly(&part.path)?;
                    freed = freed.saturating_add(part.bytes);
                    deleted.push(part_value(&part, DELETED, &Value::Null));
                    continue;
                }
            };
            kept.push(part_value(&part, reason.0, &reason.1));
        }
        Ok(Outcome {
            root: self.root,
            model_dir: self.model_dir,
            deleted,
            kept,
            freed,
        })
    }
}

/// The word for a part the archive removed.
const DELETED: &str = "deleted";

/// What one archive did, after the deletes.
struct Outcome {
    /// The file the row named.
    root: PathBuf,
    /// The directory the deletes were bounded to.
    model_dir: PathBuf,
    /// The files it deleted.
    deleted: Vec<Value>,
    /// The files it left, each with the reason.
    kept: Vec<Value>,
    /// The bytes it freed.
    freed: u64,
}

impl Outcome {
    /// The files that stayed because a live card uses them.
    fn shared_files(&self) -> usize {
        self.kept
            .iter()
            .filter(|part| part["kept"] == KEPT_SHARED)
            .count()
    }
}

/// The result a window reads: the state to show on the card, and the files the dialog listed.
fn archived_value(key: &str, at: &str, outcome: &Outcome, source: Option<&ArchiveSource>) -> Value {
    json!({
        "archived": key,
        "archived_at": at,
        "freed_bytes": outcome.freed,
        "model_dir": outcome.model_dir,
        "artifact": outcome.root,
        "deleted": outcome.deleted,
        "kept": outcome.kept,
        "source": source,
    })
}

/// The job's line: what went, what stayed, and why it stayed.
fn archived_words(key: &str, outcome: &Outcome) -> String {
    let shared = outcome
        .kept
        .iter()
        .filter(|part| part["kept"] == KEPT_SHARED)
        .flat_map(|part| {
            part["cards"]
                .as_array()
                .map(|cards| cards.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .collect::<BTreeSet<_>>();
    let outside = outcome
        .kept
        .iter()
        .filter(|part| part["kept"] == KEPT_OUTSIDE)
        .count();
    let gone = outcome
        .kept
        .iter()
        .filter(|part| part["kept"] == KEPT_GONE)
        .count();
    let mut parts = vec![format!(
        "model {key} archived: {} freed",
        bytes(outcome.freed)
    )];
    if !shared.is_empty() {
        let named: Vec<&str> = shared.into_iter().collect();
        parts.push(format!(
            "kept {} file{} that {} use{}",
            outcome.shared_files(),
            plural(outcome.shared_files()),
            named.join(" and "),
            verb(named.len())
        ));
    }
    if outside > 0 {
        parts.push(format!(
            "left {outside} file{} outside the model directory, which this action never deletes",
            plural(outside)
        ));
    }
    if gone > 0 {
        parts.push(format!("{} file{} was already gone", gone, plural(gone)));
    }
    parts.join("; ")
}

/// `s` when the count is one thing and many are named at once, `""` for one.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// `s` when one card uses the file, `""` when several do.
fn verb(cards: usize) -> &'static str {
    if cards == 1 { "s" } else { "" }
}

/// One file of an artifact, as the result names it: its path, its bytes, and why it is in the list.
fn part_value(part: &Part, reason: &str, cards: &Value) -> Value {
    json!({
        "path": part.path,
        "bytes": part.bytes,
        "kept": reason,
        "cards": cards,
    })
}

/// The origin as the result states it, in the shape the catalog's `[models.source]` has.
fn source_value(source: &crate::config::ModelSource) -> Value {
    json!({
        "repo": source.repo,
        "revision": source.revision,
        "files": source.files,
        "sha256": source.sha256,
    })
}

/// The file a row's artifact is, under the model directory: the row's `file`, absolute when the row
/// wrote it so.
fn artifact_root(model_dir: &Path, file: &str) -> PathBuf {
    let named = Path::new(file);
    if named.is_absolute() {
        named.to_path_buf()
    } else {
        model_dir.join(named)
    }
}

/// The artifact files of every **live** row of `catalog` except `key`, keyed by the row: the D1
/// question, asked once per archive. A row of an engine that fetches its own weights names no
/// local artifact and shares nothing.
fn live_users(catalog: &Config, key: &str) -> Vec<(String, Vec<PathBuf>)> {
    let model_dir = &catalog.settings.model_dir;
    catalog
        .models
        .iter()
        .filter(|row| row.key != key && !row.is_archived() && !row.file.trim().is_empty())
        .map(|row| {
            let root = artifact_root(model_dir, &row.file);
            let mut files = if root.is_dir() {
                vec![root]
            } else {
                crate::backend_kind::artifacts::artifact_files(&root)
            };
            files.extend(work_dirs(model_dir, row));
            (row.key.clone(), files)
        })
        .collect()
}

/// One path of an artifact as the archive finds it: its bytes, whether it is there, and why it
/// stays, when it stays (a live row names it, or it lies outside the model directory).
fn part_of(path: PathBuf, users: &[(String, Vec<PathBuf>)], model_dir: &Path) -> Part {
    let shared = users
        .iter()
        .filter(|(_, files)| files.iter().any(|file| overlaps(&path, file)))
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    let kept = if shared.is_empty() {
        (!inside(model_dir, &path) || !really_inside(model_dir, &path)).then_some(Kept::Outside)
    } else {
        Some(Kept::Shared(shared))
    };
    Part {
        bytes: tree_bytes(&path),
        there: path.exists(),
        kept,
        path,
    }
}

/// The work folders `row`'s arguments name inside the model directory: the first component of an
/// argument's path that ends in `.prepared` (Strata's `--pack <models>/<key>.prepared/pack`, a
/// pair's `<model>.prepared/pack`). A row left a 1.5 GB pack behind when it was archived
/// (2026-11-14).
fn work_dirs(model_dir: &Path, row: &ModelConfig) -> Vec<PathBuf> {
    work_dirs_named(model_dir, row.args.iter().map(String::as_str))
}

/// The work folders `args` name inside the model directory, each once: the rule of [`work_dirs`],
/// which the catalog summary lists for the archive dialog too (`catalog::archive_files`).
pub(crate) fn work_dirs_named<'a>(
    model_dir: &Path,
    args: impl Iterator<Item = &'a str>,
) -> Vec<PathBuf> {
    let found: BTreeSet<PathBuf> = args
        .filter_map(work_dir_of)
        .filter(|path| inside(model_dir, path))
        .collect();
    found.into_iter().collect()
}

/// The leading part of `arg`'s path up to the first component that ends in `.prepared`.
fn work_dir_of(arg: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    Path::new(arg).components().find_map(|component| {
        path.push(component);
        (path.extension().is_some_and(|ext| ext == "prepared")).then(|| path.clone())
    })
}

/// Whether `path` lies inside `directory`, read as the text of the two paths says it: no symlink is
/// followed, because the question is what the catalog named, not where the operating system ends
/// up. A `..` that climbs out answers `false`, and that is the case this bounds.
fn inside(directory: &Path, path: &Path) -> bool {
    let base = normalise(directory);
    let found = normalise(path);
    found.starts_with(&base) && base != found
}

/// Whether deleting `part` would take `other` with it, or `other` is `part`: the two name the same
/// file on disk (through any symlink or spelling, compared where they really are), or one lies in
/// the other's directory. The D1 question for a directory artifact that holds another card's file,
/// and for two cards that reach one file by different paths.
fn overlaps(part: &Path, other: &Path) -> bool {
    let part = resolved(part);
    let other = resolved(other);
    other.starts_with(&part) || part.starts_with(&other)
}

/// Whether `path`, followed through every symlink of the folders above it, still lies inside the
/// model directory followed the same way: a folder of the model directory that is a symlink to
/// somewhere else is not the model directory, and nothing is deleted through it. The last
/// component is not followed — a symlink artifact is removed as the link.
fn really_inside(model_dir: &Path, path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let base = resolved(model_dir);
    let folder = resolved(parent);
    folder.starts_with(&base)
}

/// Where `path` really is: canonical when it exists, otherwise its deepest existing ancestor made
/// canonical with the rest of the text appended, normalised. A path nothing of which exists is its
/// normalised text.
fn resolved(path: &Path) -> PathBuf {
    let mut tail = Vec::new();
    let mut probe = normalise(path);
    loop {
        if let Ok(found) = probe.canonicalize() {
            return tail
                .into_iter()
                .rev()
                .fold(found, |acc, part| acc.join(part));
        }
        match (
            probe.file_name().map(std::ffi::OsStr::to_os_string),
            probe.parent(),
        ) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                probe = parent.to_path_buf();
            }
            _ => return normalise(path),
        }
    }
}

/// The path with its `.` components dropped and its `..` taken against the components before them:
/// the text of a path, resolved as far as text can resolve it.
fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // best effort: a `..` above the root of the path has nothing to take off
                let _ = out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The bytes a delete would free at `path`: the file's own size, and for a directory the whole tree
/// under it. A path that is not there is `0`, and a tree that cannot be read is counted as far as
/// it can be read: the number is what the dialog shows and what `freed_bytes` records, never a
/// check anything refuses on. A symlink, a socket or a device counts nothing and is never followed.
pub(crate) fn tree_bytes(path: &Path) -> u64 {
    let found = match std::fs::symlink_metadata(path) {
        Ok(found) => found,
        Err(_) => return 0,
    };
    if !found.is_dir() {
        return found.len();
    }
    let mut total = 0_u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let child = entry.path();
            match std::fs::symlink_metadata(&child) {
                Ok(metadata) if metadata.is_dir() => stack.push(child),
                Ok(metadata) if metadata.is_file() => {
                    total = total.saturating_add(metadata.len());
                }
                Ok(_) | Err(_) => {}
            }
        }
    }
    total
}

/// The archived state's timestamp: the moment `ms` as UTC RFC 3339 to the whole second, with the
/// `Z` that says UTC. The civil date is the calendar module's own (`energy::calendar`), so this is
/// not a second home of that arithmetic.
fn archived_at(ms: u64) -> String {
    let day = day_name(utc_day(ms));
    let of_day = (ms / 1_000) % DAY_SECONDS;
    format!(
        "{day}T{:02}:{:02}:{:02}Z",
        of_day / HOUR_SECONDS,
        of_day / 60 % 60,
        of_day % 60
    )
}

/// The origin of a download, as the row it registers records it: `[models.source]`. The value
/// goes into the row's own fields, so the write of the row and the write of its origin are one
/// write of one file.
#[derive(Clone, Debug)]
pub(super) struct Origin {
    repo: String,
    revision: String,
    files: Vec<String>,
    sha256: Vec<String>,
}

impl Origin {
    /// The origin a verified download states: the repository it came from, the revision its hub
    /// listing named, the one file that arrived and the digest it verified to.
    pub(super) fn of_download(repo: &str, revision: &str, file: &str, sha256: &str) -> Self {
        Self {
            repo: repo.to_owned(),
            revision: revision.to_owned(),
            files: vec![file.to_owned()],
            sha256: vec![sha256.to_owned()],
        }
    }

    /// The origin as the row's JSON states it: the value the download's write puts beside the
    /// row's own fields, in the shape `[models.source]` is read in.
    pub(super) fn value(&self) -> Value {
        json!({
            "repo": self.repo,
            "revision": self.revision,
            "files": self.files,
            "sha256": self.sha256,
        })
    }
}

#[cfg(test)]
mod work_tests {
    use super::{inside, work_dir_of};
    use std::path::{Path, PathBuf};

    /// The pack of an own file (`<key>.prepared`) and of a pair (`<model>.prepared`) is found in the
    /// argument that names it; an argument with no work folder names none.
    #[test]
    fn the_work_folder_is_the_part_of_an_argument_up_to_its_prepared_folder() {
        let models = Path::new("/models");
        let own = work_dir_of("/models/ista-q2-0.prepared/pack").expect("a pack");
        assert_eq!(own, PathBuf::from("/models/ista-q2-0.prepared"));
        assert!(inside(models, &own));
        let pair = work_dir_of("/models/ukisai/Swift/Swift-IQ3_S-00001-of-00002.prepared/mtp/rt");
        assert_eq!(
            pair,
            Some(PathBuf::from(
                "/models/ukisai/Swift/Swift-IQ3_S-00001-of-00002.prepared"
            ))
        );
        for plain in ["--pack", "auto", "4", "/models/model.gguf"] {
            assert_eq!(work_dir_of(plain), None, "{plain}");
        }
    }
}
