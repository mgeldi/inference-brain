//! Throwing away the staged partial of a download that an app that ended left behind (WIN-262).
//!
//! A download whose app was killed keeps its partial in staging
//! (`staging/<owner>/<repo>/<file>.<16 digits>.part`), so that the same download started again
//! continues it. The window offers "Continue" (the same `DownloadModel` again) and "Discard", which
//! is this: the partial of exactly that file at exactly that version is deleted, with the folders of
//! the repository's staging path it leaves empty. A partial a running download holds is refused, as
//! a second download of the file is; a partial that is not there is nothing to do. Start at
//! [`discard_download`].

use super::claim::Part;
use super::download::{Names, require_digest_shape};
use super::error::HfError;
use super::publish::discard;
use crate::product::service::ProductService;
use crate::product::service::actions::ActionResult;
use crate::product::{ProductAction, ProductError};
use serde_json::json;

/// Deletes the staged partial of `file` of `repo` at the version whose SHA-256 is `sha256`, the
/// fields of the `DiscardDownload` that `action` is; any other action is nothing to do.
pub(in crate::product::service) fn discard_download(
    service: &ProductService,
    action: &ProductAction,
) -> ActionResult {
    let ProductAction::DiscardDownload {
        repo,
        file,
        expected_sha256: sha256,
    } = action
    else {
        return Ok((json!({"discarded": false}), "Nothing to discard".into()));
    };
    // The digest names the partial's path, so it is checked before it names one.
    require_digest_shape(sha256)?;
    let names = Names::read(repo, file)?;
    let path = names.part(&service.inner.paths, sha256);
    if !path.is_file() {
        return Ok((
            json!({"discarded": false}),
            format!("No partial download of {file} is left"),
        ));
    }
    let part = Part::lock(&path)?.ok_or_else(|| {
        ProductError::from(HfError::AlreadyDownloading {
            repo: repo.to_owned(),
            file: file.to_owned(),
        })
    })?;
    discard(part, &service.inner.paths.staging);
    Ok((
        json!({"discarded": true}),
        format!("The partial download of {file} was deleted"),
    ))
}
