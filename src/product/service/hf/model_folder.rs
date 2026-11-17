//! A repository that is one released model folder and not a set of GGUF quants (Edge0's). Such a
//! repository holds the engine's whole folder (`model.json`, `experts.bin`, two GGUF files, the
//! packs, the tokenizer, about seventy files); neither GGUF file is a model, and a download of one
//! would add a row that cannot start. The search lists the folder as what it is and offers no file;
//! the tab downloads and sets up the folder whole (`folder_plan`, then the setup chain).
//!
//! Start at [`recognise`]. A repository is an Edge0 folder when its top level holds `model.json`,
//! `experts.bin` and `model-skeleton.gguf` together (a repository that merely has a `model.json`
//! beside GGUF files is not). The folder's **members** are the files the one-button setup of the
//! shipped pair downloads: every GGUF and folder file ([`download::is_folder_file`]) except the
//! pictures and licence texts (`assets/`, `third-party/`) and the release's own notes
//! (`release-scope.json`, `model-bench.json`). **The picture reader is a member**: the
//! `mmproj…gguf` that holds the images of the model (the one the engine's quant words choose when
//! there are several, the others are left out) is downloaded and verified with the folder, so that
//! the row written at the end can read images (`ModelFolder::vision` says the folder holds one). On
//! the pinned revision of `Edge0/Edge0-145B-q3k` that is 69 files: the 68 files and 105,367,159,157
//! bytes `pairs/candidates.toml` states for the folder, and `mmproj-BF16.gguf`, 907,543,008 bytes,
//! the pair's `[candidate.projector]`. A folder of an older revision has no reader and is as valid
//! as before; the model page's switch fetches one for it. Every other file of the repository is
//! **left out**, and named so (`ModelFolder::left_out`).
//!
//! **What the listing proves of a member** is kept with it ([`Proof`]): the SHA-256 the hub
//! publishes for a file it keeps in LFS, or the git object id (`blobId`) of a small file it keeps in
//! git. The plan turns the second into a SHA-256 by reading the bytes (`folder_plan`, `git_blob`);
//! nothing is downloaded here.
//!
//! **Whether the tab can download it** is the folder's `block`: the listing names no commit
//! (`no_commit`), or lacks a file Edge0 needs (`incomplete`, with the first missing file): the
//! entries of `EDGE0_MODEL_FILES` and the default D/U projection of the launch. The window words
//! both; the same refusals stand at the start of the job (`HfError::FolderNoCommit`,
//! `FolderIncomplete`), because a listing can change between the page and the press.

use super::download::{is_downloadable_file, is_folder_file, is_repo_path};
use super::folder_disk::Disk;
use crate::backend_kind::BackendKind;
use crate::backend_kind::edge0::EDGE0_MODEL_FILES;
use crate::backend_kind::fit_rules::FitRule;
use crate::product::pairs::{FolderFit, FolderSetup, folder_fit, folder_setup};
use crate::product::types::HardwareInventory;
use crate::product::vision::{ReaderFile, choose, is_reader_name, prefer_of};
use crate::units::saturating_u32_from_usize;
use serde::Serialize;

/// The top-level files that together name an Edge0 folder.
pub(super) const SIGNATURE: [&str; 3] = ["model.json", "experts.bin", "model-skeleton.gguf"];

/// The folders of a repository that are no part of the model (pictures, licence texts).
const FOLDERS_LEFT_OUT: [&str; 2] = ["assets", "third-party"];

/// The top-level files of a release that the engine does not read (its own notes).
const FILES_LEFT_OUT: [&str; 2] = ["model-bench.json", "release-scope.json"];

/// The digits of a commit id: a git SHA-1, or a SHA-256 in a repository of that format.
const COMMIT_DIGITS: [usize; 2] = [40, 64];

/// One file of a repository as its listing states it.
#[derive(Clone, Debug)]
pub(super) struct Entry<'a> {
    pub(super) path: &'a str,
    pub(super) bytes: u64,
    pub(super) proof: Proof,
}

/// What the listing proves of a file's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Proof {
    /// A file the hub keeps in LFS: the SHA-256 it publishes, in lowercase hex.
    Sha256(String),
    /// A small file the hub keeps in git: its git object id (SHA-1), in lowercase hex.
    GitObject(String),
    /// Nothing usable: no digest the hub published, no object id.
    Nothing,
}

/// One file of the folder: what a download of it takes, and what the listing proves of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Member {
    pub(super) path: String,
    pub(super) bytes: u64,
    pub(super) proof: Proof,
}

/// Why the tab cannot download the folder, as the window words it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub(super) enum FolderBlock {
    /// The listing names no commit, so no file can be asked at one and none can be checked.
    NoCommit,
    /// The folder lacks a file Edge0 needs: the first one missing.
    Incomplete { file: String },
}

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
    /// The commit of the listing: what the download is asked to be at, and what the files are
    /// checked as of. `None` when the listing names none (`block`).
    pub(super) revision: Option<String>,
    /// Whether this PC runs the folder, and whether the answer is measured or worked out.
    pub(super) fit: FolderFit,
    /// Whether the folder holds a picture reader among its members (`mmproj…gguf`): the model
    /// reads images once the row names it, which the setup does when the engine has its reader
    /// program. A folder of an older revision says `false` and gets one from the switch of the
    /// model page.
    pub(super) vision: bool,
    /// The bytes of the members that are already whole in the models folder (by name and size).
    pub(super) here_bytes: u64,
    /// What the download still has to fetch: `bytes` less the members that are whole and less what
    /// an interrupted download left in staging. The plan's disk check reads this figure
    /// (`folder_plan::room_for`, which adds the margin), so the window offers a press exactly when
    /// the plan would accept it.
    pub(super) need_bytes: u64,
    /// The free bytes of the disk the models folder is on; `None` when it could not be read.
    pub(super) free_bytes: Option<u64>,
    /// Why the tab does not offer the download, or `None` when it does.
    pub(super) block: Option<FolderBlock>,
    /// The files the download takes, by path, with what the listing proves of each.
    #[serde(skip)]
    pub(super) members: Vec<Member>,
    /// The other files of the repository, by path: README, pictures, licence texts, the start script.
    #[serde(skip)]
    pub(super) left_out: Vec<String>,
}

/// Whether `revision` is a commit id as the hub names one: all of its 40 (or 64) hex digits.
pub(super) fn is_commit(revision: &str) -> bool {
    COMMIT_DIGITS.contains(&revision.len()) && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The folder that `entries` (every file of the repository, with its size and what the listing
/// proves of it) make up at `revision`, when they make up an Edge0 folder.
pub(super) fn recognise(entries: &[Entry<'_>], revision: Option<&str>) -> Option<ModelFolder> {
    let named = |wanted: &str| entries.iter().any(|entry| entry.path == wanted);
    if !SIGNATURE.iter().all(|wanted| named(wanted)) {
        return None;
    }
    let (taken, mut rest): (Vec<&Entry<'_>>, Vec<&Entry<'_>>) =
        entries.iter().partition(|entry| is_member(entry.path));
    let (taken, other_readers) = one_reader(taken);
    rest.extend(other_readers);
    let vision = taken.iter().any(|entry| is_reader(entry.path));
    let mut members: Vec<Member> = taken
        .into_iter()
        .map(|entry| Member {
            path: entry.path.to_owned(),
            bytes: entry.bytes,
            proof: entry.proof.clone(),
        })
        .collect();
    members.sort_by(|a, b| a.path.cmp(&b.path));
    let mut left_out: Vec<String> = rest.iter().map(|entry| entry.path.to_owned()).collect();
    left_out.sort();
    let revision = revision.filter(|revision| is_commit(revision));
    let total = members
        .iter()
        .fold(0_u64, |sum, member| sum.saturating_add(member.bytes));
    Some(ModelFolder {
        engine: BackendKind::Edge0.as_str(),
        files: saturating_u32_from_usize(members.len()),
        bytes: total,
        setup: None,
        revision: revision.map(str::to_owned),
        fit: FolderFit::UNKNOWN,
        vision,
        here_bytes: 0,
        need_bytes: total,
        free_bytes: None,
        block: block_of(&members, revision),
        members,
        left_out,
    })
}

/// The first file Edge0 needs that `members` lack, in the order the engine's document lists them,
/// then the D/U projection a launch picks by default.
pub(super) fn first_missing(members: &[Member]) -> Option<String> {
    let projection = match BackendKind::Edge0.capabilities().fit {
        FitRule::Folder(rule) => rule.projection_files.first().map(|(_, file)| *file),
        _ => None,
    };
    EDGE0_MODEL_FILES
        .iter()
        .copied()
        .chain(projection)
        .find(|wanted| !members.iter().any(|member| member.path == *wanted))
        .map(str::to_owned)
}

/// Why the folder of `members` cannot be downloaded at `revision`, if it cannot.
fn block_of(members: &[Member], revision: Option<&str>) -> Option<FolderBlock> {
    if revision.is_none() {
        return Some(FolderBlock::NoCommit);
    }
    first_missing(members).map(|file| FolderBlock::Incomplete { file })
}

impl ModelFolder {
    /// The folder with what only this PC knows: the shipped entry that sets it up, whether the PC
    /// runs it, what of it is already in the models folder and how much room the disk has.
    pub(super) fn placed(self, repo: &str, hardware: &HardwareInventory, disk: &Disk) -> Self {
        let size_of = |file: &str| {
            self.members
                .iter()
                .find(|member| member.path == file)
                .map(|member| member.bytes)
        };
        let fit = folder_fit(repo, hardware, size_of);
        Self {
            setup: folder_setup(repo, hardware),
            fit,
            here_bytes: disk.whole_bytes,
            need_bytes: disk.still_to_come(self.bytes),
            free_bytes: disk.free_bytes,
            ..self
        }
    }
}

/// Whether `path` names a picture reader: a GGUF whose name says `mmproj`.
fn is_reader(path: &str) -> bool {
    is_reader_name(path.rsplit('/').next().unwrap_or(path))
}

/// `taken` with one picture reader at most, the one the engine's quant words choose (BF16, then F16,
/// then the larger file), and the readers it gave up. A folder rarely holds more than one.
fn one_reader<'e, 'p>(taken: Vec<&'e Entry<'p>>) -> (Vec<&'e Entry<'p>>, Vec<&'e Entry<'p>>) {
    let (readers, mut kept): (Vec<&Entry<'p>>, Vec<&Entry<'p>>) =
        taken.into_iter().partition(|entry| is_reader(entry.path));
    let files: Vec<ReaderFile> = readers
        .iter()
        .map(|entry| ReaderFile {
            path: entry.path.to_owned(),
            bytes: entry.bytes,
        })
        .collect();
    let prefer = prefer_of(BackendKind::Edge0.capabilities().vision).unwrap_or(&[]);
    let chosen = choose(&files, prefer).map(|file| file.path.clone());
    let (chosen, given_up): (Vec<&Entry<'p>>, Vec<&Entry<'p>>) = readers
        .into_iter()
        .partition(|entry| Some(entry.path) == chosen.as_deref());
    kept.extend(chosen);
    (kept, given_up)
}

/// Whether the file `path` of an Edge0 repository is one the folder's download takes (a picture
/// reader is one, and [`one_reader`] keeps a single one).
fn is_member(path: &str) -> bool {
    let kind_is_read = is_downloadable_file(path) || is_folder_file(path);
    kind_is_read && is_repo_path(path) && !is_left_out(path)
}

/// Whether `path` is one of the files a folder's download leaves out.
fn is_left_out(path: &str) -> bool {
    let top = path.split_once('/').map(|(folder, _)| folder);
    top.is_some_and(|folder| FOLDERS_LEFT_OUT.contains(&folder))
        || (top.is_none() && FILES_LEFT_OUT.contains(&path))
}
