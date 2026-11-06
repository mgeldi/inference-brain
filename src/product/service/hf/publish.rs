//! The last step of a download: the digest of the staged file, then its move into the models folder.
//!
//! The digest is read through the handle that holds the partial's lock: no second reader, no
//! window in which another download could open the file, and on Windows the only reader that a
//! byte-range lock lets through. The handle stays open across the move, so the file is never
//! written by anyone else between the check and the new name. The check can be cancelled (a file
//! of many gigabytes takes minutes to read), and a cancel that arrives before the new name exists
//! ends the job without a file.

use super::HfError;
use super::claim::Part;
use super::download::Plan;
use crate::human;
use crate::platform::fs::{private_directory, publish_new};
use crate::product::archive::digest_of;
use crate::product::types::JobStage;
use crate::product::{Cancelled, ProductError};
use serde_json::{Map, Value, json};
use std::io;
use std::path::{Path, PathBuf};

/// A verified file in its place in the models folder: the result a window reads, the words that
/// say what happened to the file, and where it is. What becomes of the catalog is the next step's
/// (`register::finish`), which ends the words and may add to the result.
pub(super) struct Placed {
    /// Where the file is: the name it took in the models folder.
    pub(super) target: PathBuf,
    /// The job's result, an object: repository, file, path, size, digest and licence.
    pub(super) result: Map<String, Value>,
    /// The revision the hub's listing named and the bytes were asked at: what the row's
    /// `[models.source]` records beside the digest, so a later "download again" asks for the same
    /// bytes (`AR1`).
    pub(super) revision: String,
    /// The sentence about the file, without a word about the catalog.
    pub(super) words: String,
}

/// Verifies the staged file against the published digest and moves it into the models folder. A
/// digest that is not the published one deletes the file and says so; nothing is written to the
/// models folder either way.
pub(super) fn publish(
    plan: &Plan<'_>,
    mut part: Part,
    written: u64,
) -> Result<Placed, ProductError> {
    plan.job.running(
        JobStage::Verifying,
        "Checking the SHA-256 the hub published",
    );
    let actual = match verify(plan, &mut part) {
        Ok(Some(actual)) => actual,
        Ok(None) => return Err(scrap(plan, part, ProductError::Cancelled(Cancelled))),
        Err(source) => return Err(scrap(plan, part, ProductError::from(source))),
    };
    if !actual.eq_ignore_ascii_case(&plan.published) {
        let mismatch = HfError::ChecksumMismatch {
            file: plan.file.to_owned(),
            expected: plan.published.clone(),
            actual,
        };
        return Err(scrap(plan, part, ProductError::from(mismatch)));
    }
    if plan.job.is_cancelled() {
        return Err(scrap(plan, part, ProductError::Cancelled(Cancelled)));
    }
    place(plan, part, written)
}

/// The digest of the whole staged file, `None` when the job was cancelled while it was read.
fn verify(plan: &Plan<'_>, part: &mut Part) -> io::Result<Option<String>> {
    part.seek(0)?;
    digest_of(part.file(), || plan.job.is_cancelled())
}

/// Moves the verified, still locked file to its name in the models folder.
fn place(plan: &Plan<'_>, part: Part, written: u64) -> Result<Placed, ProductError> {
    let target = plan.names.target(plan.paths);
    let kept = |source: io::Error| {
        ProductError::from(HfError::PublishFailed {
            path: target.clone(),
            staged: part.path().to_owned(),
            source,
        })
    };
    let directory = target.parent().ok_or_else(|| {
        kept(io::Error::other(
            "the model file has no folder in the models folder",
        ))
    })?;
    private_directory(directory).map_err(kept)?;
    plan.job.running(
        JobStage::Publishing,
        "Writing the file to the models folder",
    );
    publish_new(part.path(), &target).map_err(|source| match source.kind() {
        // The bytes arrived and verified, and the name was taken between the look at it and this
        // move: `publish_new` is the atomic guard. Only the name was taken. The verified file stays
        // staged, where the next attempt finds it, and the refusal says where it is.
        io::ErrorKind::AlreadyExists => ProductError::from(HfError::TargetTaken {
            path: target.clone(),
            staged: part.path().to_owned(),
        }),
        _ => kept(source),
    })?;
    let staged = part.path().to_owned();
    drop(part);
    prune(&staged, &plan.paths.staging);
    Ok(done(plan, &target, written))
}

/// The result a window shows, and the sentence about the file.
fn done(plan: &Plan<'_>, target: &Path, written: u64) -> Placed {
    let mut result = Map::new();
    for (key, value) in [
        ("repo", json!(plan.repo)),
        ("file", json!(plan.file)),
        ("path", json!(target)),
        ("bytes", json!(written)),
        ("sha256", json!(plan.published)),
        ("licence", json!(plan.licence)),
    ] {
        result.insert(key.to_owned(), value);
    }
    Placed {
        target: target.to_owned(),
        result,
        revision: plan.revision.clone(),
        words: format!(
            "{} of {}: {} written to the models folder and verified against the SHA-256 the hub \
             publishes (licence {})",
            plan.file,
            plan.repo,
            human::bytes(written),
            plan.licence
        ),
    }
}

/// Deletes the staged partial and ends with `error`.
fn scrap(plan: &Plan<'_>, part: Part, error: ProductError) -> ProductError {
    discard(part, &plan.paths.staging);
    error
}

/// Deletes a staged partial, on every way out of a transfer that did not finish, and with it the
/// empty folders of the repository's own staging path.
pub(super) fn discard(part: Part, staging_root: &Path) {
    let staged = part.path().to_owned();
    // best effort: a partial the operating system will not release stays in staging
    let _ = std::fs::remove_file(&staged);
    // The handle goes before the folders are pruned: a folder holding an open file is not empty.
    drop(part);
    prune(&staged, staging_root);
}

/// Removes the folders a staged file lived in, deepest first, as far as they are empty and **below**
/// `staging_root`, which is the product's own layout and stays. Staging is scratch: a finished job,
/// successful or refused, leaves no directory of its own behind, and a folder that is not empty is
/// nobody else's to touch.
fn prune(staged: &Path, staging_root: &Path) {
    let mut directory = staged.parent();
    while let Some(current) = directory.filter(|path| *path != staging_root) {
        if std::fs::remove_dir(current).is_err() {
            return;
        }
        directory = current.parent();
    }
}
