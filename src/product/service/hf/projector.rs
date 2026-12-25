//! The picture reader's two dealings with the hub: which files of a repository may be it, and the
//! fetch of one into the models folder.
//!
//! A reader is a GGUF the repository's listing names as a projector (`FileRole::Projector`) and
//! publishes a SHA-256 for. The fetch is the download of any model file (`download_model`): claimed,
//! staged, verified against that digest and published by a rename, so a digest that disagrees leaves
//! no file and the caller writes no row. A file of the right name and size that is already in the
//! models folder is the reader and is not fetched again. Start at [`list`] and [`fetch`].

use super::download::{Request, download_model, model_target};
use super::files::{FileRole, RepoFiles};
use super::{HfError, Hub};
use crate::product::jobs::JobHandle;
use crate::product::service::CatalogBinding;
use crate::product::vision::ReaderDownload;
use crate::product::{ProductError, ProductService};
use std::path::PathBuf;

/// The readers `repo` lists with a published digest, none for a repository the hub does not know.
pub(in crate::product::service) fn list(
    service: &ProductService,
    repo: &str,
    job: &JobHandle,
) -> Result<Vec<ReaderDownload>, ProductError> {
    let hub = Hub::open(&service.inner.keyring, &service.inner.hf_endpoint)
        .map_err(ProductError::from)?
        .for_job(job);
    let listed = match RepoFiles::list(&hub, repo) {
        Ok(listed) => listed,
        Err(HfError::RepoNotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(listed
        .files
        .iter()
        .filter(|file| file.role == FileRole::Projector)
        .filter_map(|file| {
            Some(ReaderDownload {
                repo: repo.to_owned(),
                file: file.path.clone(),
                bytes: file.bytes,
                sha256: file.sha256.clone()?,
            })
        })
        .collect())
}

/// The reader in the models folder, fetched and verified first unless it is already there.
pub(in crate::product::service) fn fetch(
    service: &ProductService,
    pin: &CatalogBinding,
    reader: &ReaderDownload,
    job: &JobHandle,
) -> Result<PathBuf, ProductError> {
    let target = model_target(&service.inner.paths, &reader.repo, &reader.file)?;
    let here = std::fs::metadata(&target)
        .is_ok_and(|found| found.is_file() && found.len() == reader.bytes);
    if !here {
        let request = Request::new(
            reader.repo.clone(),
            reader.file.clone(),
            reader.sha256.clone(),
            None,
            Vec::new(),
        );
        download_model(service, pin, &request, job)?;
    }
    Ok(target)
}
