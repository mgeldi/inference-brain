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
//! size, another repository, or a folder that is not the repository's, is no library file; its row is
//! named readably all the same: the name the GGUF header states (`general.name`, with the edition
//! the file names and the header leaves out, `Abliterated`), else the
//! name of the repository the row names, else the file's or folder's name without the quantisation
//! and shard words at its end (`Qwen3.5-2B-Q4_K_M` is `Qwen3.5-2B`).
//!
//! Start at [`with_library_name`], the sibling of `registered_quant::with_file_quant`: the
//! registration of a file (`ProductService`) and the add of a finished download
//! (`service::hf::register`) both call it.

use super::pairs::{Offer, shipped_candidates};
use super::types::ModelDraft;
use crate::model_file::gguf::{self, Want};
use std::path::{Path, PathBuf};

/// The words that tell an edited edition of a model from the original.
const EDITIONS: [&str; 3] = ["Abliterated", "Uncensored", "Heretic"];

/// `draft`, with the label and the repository of the library candidate its artifact is.
pub(crate) fn with_library_name(mut draft: ModelDraft) -> ModelDraft {
    let Some(offer) = library_offer(&draft.artifact, draft.model_ref.as_deref()) else {
        if is_file_name(&draft.display_name, &draft.artifact) {
            draft.display_name = readable_name(&draft.artifact, draft.model_ref.as_deref());
        }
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
/// extension (what the window suggests), or a folder's whole name (`qwen3-0.6b`, whose dot is
/// part of the name).
fn is_file_name(name: &str, artifact: &Path) -> bool {
    let name = name.trim();
    let is =
        |part: Option<&std::ffi::OsStr>| part.is_some_and(|part| part.to_string_lossy() == name);
    name.is_empty() || is(artifact.file_stem()) || is(artifact.file_name())
}

/// The name the window proposes for the file or folder `artifact` a person chose, before it is
/// added: the name the row gets when the proposal is kept (the library candidate's label, else
/// [`readable_name`]), so that the dialog and the card say one name.
pub fn proposed_name(artifact: &Path) -> String {
    library_offer(artifact, None).map_or_else(
        || readable_name(artifact, None),
        |offer| offer.label.clone(),
    )
}

/// A name a person reads for a row of `artifact` that is no library file: the GGUF header's
/// `general.name`, else the name part of the repository `model_ref` names, else the artifact's
/// name without its extension and the quantisation and shard words at its end.
fn readable_name(artifact: &Path, model_ref: Option<&str>) -> String {
    let stated = gguf::named_gguf(artifact)
        .then(|| gguf::read(artifact, Want::Metadata).ok())
        .flatten()
        .and_then(|facts| facts.name)
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .map(|name| with_edition(name, artifact, model_ref));
    let repository = || {
        let name = model_ref?.rsplit('/').next()?;
        Some(cleaned(name.strip_suffix("-GGUF").unwrap_or(name)))
    };
    stated
        .or_else(repository)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| cleaned(&stem_of(artifact)))
}

/// `name` with the edition the file's or the repository's name states and `name` does not: many
/// converters leave the original model's title in an edited edition's header.
fn with_edition(name: String, artifact: &Path, model_ref: Option<&str>) -> String {
    let title = name.to_ascii_lowercase();
    if EDITIONS
        .iter()
        .any(|word| title.contains(&word.to_ascii_lowercase()))
    {
        return name;
    }
    let source = format!("{} {}", stem_of(artifact), model_ref.unwrap_or_default());
    let source = source.to_ascii_lowercase();
    match EDITIONS
        .iter()
        .find(|word| source.contains(&word.to_ascii_lowercase()))
    {
        Some(word) => format!("{name} {word}"),
        None => name,
    }
}

/// The artifact's name without the extension of a file (`.gguf`, `.ninfer`), a folder's whole.
fn stem_of(artifact: &Path) -> String {
    let part = if artifact.is_dir() {
        artifact.file_name()
    } else {
        artifact.file_stem()
    };
    part.map(|part| part.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `name` without the words at its end that say how it is stored, not what it is: a shard
/// (`-00001-of-00004`), a quantisation (`Q4_K_M`, `UD-IQ4_XS`, `MXFP4`, `BF16`). A name that is
/// only such words is kept as it is.
fn cleaned(name: &str) -> String {
    let mut parts: Vec<&str> = name.split(['-', '.']).collect();
    let mut kept = name.len();
    while parts.len() > 1 && parts.last().is_some_and(|part| storage_word(part, &parts)) {
        let last = parts.pop().unwrap_or_default();
        kept = kept.saturating_sub(last.len() + 1);
    }
    name.get(..kept).unwrap_or(name).to_owned()
}

/// Whether `part`, the last of `parts`, is a word of storage: a quantisation, `UD`, or the
/// `00001` / `of` / `00004` of a shard.
fn storage_word(part: &str, parts: &[&str]) -> bool {
    let lower = part.to_ascii_lowercase();
    let digits = !lower.is_empty() && lower.bytes().all(|byte| byte.is_ascii_digit());
    let shard = digits && lower.len() == 5 || lower == "of" && parts.len() > 2;
    let quant = ["bf16", "f16", "f32", "fp16", "fp32", "mxfp4", "ud"].contains(&lower.as_str())
        || (lower.starts_with('q') || lower.starts_with("iq"))
            && lower
                .trim_start_matches('i')
                .trim_start_matches('q')
                .starts_with(|c: char| c.is_ascii_digit());
    shard || quant
}
