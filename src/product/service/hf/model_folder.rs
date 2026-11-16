//! A repository that is one released model folder and not a set of GGUF quants (Edge0's). Such a
//! repository holds the engine's whole folder (`model.json`, `experts.bin`, two GGUF files, the
//! packs, the tokenizer, about seventy files); neither GGUF file is a model, and a download of one
//! would add a row that cannot start. The search lists the folder as what it is and offers no file.
//!
//! Start at [`recognise`]. A repository is an Edge0 folder when its top level holds `model.json`,
//! `experts.bin` and `model-skeleton.gguf` together (a repository that merely has a `model.json`
//! beside GGUF files is not). The folder's size is the sum of the files the one-button setup of the
//! shipped pair downloads: every GGUF and folder file ([`download::is_folder_file`]) except the
//! pictures and licence texts (`assets/`, `third-party/`), a picture reader (`mmproj…`, which
//! Edge0 does not take through Inference Brain) and the release's own notes (`release-scope.json`,
//! `model-bench.json`). On the pinned revision of `Edge0/Edge0-145B-q3k` that is 68 files, the
//! 105,367,159,157 bytes `pairs/candidates.toml` states.
//!
//! The folder is **not downloaded** from this tab: the hub keeps the small files of a folder in git
//! and publishes no SHA-256 for them (57 of the 68 files of the Q3_K folder), and a download is
//! verified or it does not happen (`files::RepoFiles::checksum_or`). The shipped pair's setup states
//! those digests as its curator recorded them; for any other repository there is no source of them.

use super::download::{is_downloadable_file, is_folder_file, is_repo_path};
use crate::backend_kind::BackendKind;
use crate::product::pairs::FolderSetup;
use crate::units::saturating_u32_from_usize;
use serde::Serialize;

/// The top-level files that together name an Edge0 folder.
const EDGE0_SIGNATURE: [&str; 3] = ["model.json", "experts.bin", "model-skeleton.gguf"];

/// The folders of a repository that are no part of the model (pictures, licence texts).
const FOLDERS_LEFT_OUT: [&str; 2] = ["assets", "third-party"];

/// The top-level files of a release that the engine does not read (its own notes).
const FILES_LEFT_OUT: [&str; 2] = ["model-bench.json", "release-scope.json"];

/// A picture reader's name starts with this; Edge0 reads no images through Inference Brain.
const PROJECTOR_PREFIX: &str = "mmproj";

/// A repository that is a released model folder, as the search answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct ModelFolder {
    /// The engine that runs the folder (`edge0`).
    pub(super) engine: &'static str,
    /// How many files the folder's download takes.
    pub(super) files: u32,
    /// Their size together, in bytes.
    pub(super) bytes: u64,
    /// The shipped setup entry for this very repository, with what its figures say of this PC;
    /// `None` for a folder no shipped candidate sets up.
    pub(super) setup: Option<FolderSetup>,
}

/// The folder that `files` (every path of the repository with its size) make up, when they make up
/// an Edge0 folder.
pub(super) fn recognise(files: &[(&str, u64)]) -> Option<ModelFolder> {
    let named = |wanted: &str| files.iter().any(|(path, _)| *path == wanted);
    if !EDGE0_SIGNATURE.iter().all(|wanted| named(wanted)) {
        return None;
    }
    let members: Vec<u64> = files
        .iter()
        .filter(|(path, _)| is_member(path))
        .map(|(_, bytes)| *bytes)
        .collect();
    Some(ModelFolder {
        engine: BackendKind::Edge0.as_str(),
        files: saturating_u32_from_usize(members.len()),
        bytes: members
            .iter()
            .fold(0, |sum, bytes| sum.saturating_add(*bytes)),
        setup: None,
    })
}

/// Whether the file `path` of an Edge0 repository is one the folder's download takes.
fn is_member(path: &str) -> bool {
    let kind_is_read = is_downloadable_file(path) || is_folder_file(path);
    kind_is_read && is_repo_path(path) && !is_left_out(path)
}

/// Whether `path` is one of the files a folder's download leaves out.
fn is_left_out(path: &str) -> bool {
    let (top, leaf) = match path.split_once('/') {
        Some((folder, rest)) => (Some(folder), rest.rsplit('/').next().unwrap_or(rest)),
        None => (None, path),
    };
    top.is_some_and(|folder| FOLDERS_LEFT_OUT.contains(&folder))
        || leaf.to_ascii_lowercase().starts_with(PROJECTOR_PREFIX)
        || (top.is_none() && FILES_LEFT_OUT.contains(&path))
}
