//! What this PC already holds of a model folder, and how much room the models folder's disk has:
//! the two facts the tab shows beside the folder's size (`here_bytes`, `free_bytes`) and the plan
//! refuses a download by (`folder_plan`).
//!
//! Start at [`look`]. A member is **whole** when the models folder holds a file of its path and its
//! size (`download::model_target`); it is then kept and not fetched again, as the chain does. A
//! member the setup was interrupted in has its partial in staging: the partial of the version whose
//! SHA-256 the listing states (`download::staged_part`) counts as arrived, at most the member's size.
//! This **stats files**, up to two per member, and reads none of them.

use super::Endpoint;
use super::download::{model_target, staged_part};
use super::model_folder::{Member, Proof};
use crate::product::ProductPaths;

/// The disk as the folder sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Disk {
    /// The bytes of the members that are whole in the models folder.
    pub(super) whole_bytes: u64,
    /// The bytes of the other members that an interrupted setup left in staging.
    pub(super) staged_bytes: u64,
    /// The free bytes of the disk the models folder is on; `None` when it could not be read.
    pub(super) free_bytes: Option<u64>,
}

impl Disk {
    /// What is still to download of a folder of `total` bytes: the members that are not whole,
    /// less what staging already holds of them.
    pub(super) fn still_to_come(&self, total: u64) -> u64 {
        total
            .saturating_sub(self.whole_bytes)
            .saturating_sub(self.staged_bytes)
    }
}

/// The disk of `repo`'s `members` below `paths`, and the room `endpoint` says the models folder's
/// disk has.
pub(super) fn look(
    endpoint: &Endpoint,
    paths: &ProductPaths,
    repo: &str,
    members: &[Member],
) -> Disk {
    let (mut whole_bytes, mut staged_bytes) = (0_u64, 0_u64);
    for member in members {
        if is_whole(paths, repo, member) {
            whole_bytes = whole_bytes.saturating_add(member.bytes);
        } else {
            staged_bytes = staged_bytes.saturating_add(staged(paths, repo, member));
        }
    }
    Disk {
        whole_bytes,
        staged_bytes,
        // the models folder is made by the first download: the nearest folder that exists is asked
        free_bytes: paths
            .models
            .ancestors()
            .find_map(|folder| endpoint.free_space(folder).ok()),
    }
}

/// Whether the models folder holds a file of the member's path and size.
fn is_whole(paths: &ProductPaths, repo: &str, member: &Member) -> bool {
    model_target(paths, repo, &member.path)
        .ok()
        .and_then(|target| std::fs::metadata(target).ok())
        .is_some_and(|file| file.is_file() && file.len() == member.bytes)
}

/// The bytes an interrupted download of the member left in staging: only a member whose SHA-256 the
/// listing states has a partial that is named for its version.
fn staged(paths: &ProductPaths, repo: &str, member: &Member) -> u64 {
    let Proof::Sha256(digest) = &member.proof else {
        return 0;
    };
    staged_part(&paths.staging, repo, &member.path, digest)
        .and_then(|part| std::fs::metadata(part).ok())
        .filter(std::fs::Metadata::is_file)
        .map_or(0, |part| part.len().min(member.bytes))
}
