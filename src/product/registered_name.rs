//! The name of a model row that is registered from a file, when the file is one of the library's.
//!
//! The window names a row it registers after its file (`Qwen3.5-2B-Q4_K_M`), because a file the
//! person chose says nothing else. A file that **is** a candidate of the shipped library
//! (`pairs/candidates.toml`) has a name a person reads (`Qwen3.5 2B`) and a repository: the file
//! stands where a download of that repository puts it (`<org>/<repo>/<file>` at the end of its
//! path), or the draft names the repository and the file has the candidate's name, and its size is
//! the candidate's. Such a row takes the candidate's label and, when it names none, its repository,
//! so that the recommendation sees it as `already_here` and does not offer the model again.
//!
//! A name the person typed stands: only the file's own name (or none) is replaced. A file of another
//! size, another repository, or a folder that is not the repository's, is left as it is.
//!
//! Start at [`with_library_name`], the sibling of `registered_quant::with_file_quant`: the
//! registration of a file (`ProductService`) and the add of a finished download
//! (`service::hf::register`) both call it.

use super::pairs::{Offer, shipped_candidates};
use super::types::ModelDraft;
use std::path::{Path, PathBuf};

/// `draft`, with the label and the repository of the library candidate its artifact is.
pub(crate) fn with_library_name(mut draft: ModelDraft) -> ModelDraft {
    let Some(offer) = library_offer(&draft.artifact, draft.model_ref.as_deref()) else {
        return draft;
    };
    if is_file_name(&draft.display_name, &draft.artifact) {
        draft.display_name = offer.label.clone();
    }
    if draft.model_ref.is_none() {
        draft.model_ref = Some(offer.repo.clone());
    }
    draft
}

/// The shipped candidate `artifact` is a copy of, by repository, file and size.
fn library_offer(artifact: &Path, model_ref: Option<&str>) -> Option<&'static Offer> {
    let size = std::fs::metadata(artifact).ok().map(|meta| meta.len());
    shipped_candidates().iter().find(|offer| {
        let file = offer.file.split('/').collect::<PathBuf>();
        let placed = match model_ref {
            Some(repo) => repo == offer.repo && artifact.ends_with(&file),
            None => artifact.ends_with(Path::new(&offer.repo).join(&file)),
        };
        placed && offer.size_bytes.is_none_or(|bytes| size == Some(bytes))
    })
}

/// Whether `name` is no name a person gave: empty, or the artifact's file name without its
/// extension (what the window suggests).
fn is_file_name(name: &str, artifact: &Path) -> bool {
    let name = name.trim();
    name.is_empty()
        || artifact
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy() == name)
}
