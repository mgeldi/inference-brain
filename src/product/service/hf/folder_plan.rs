//! The plan of a model folder download: what the tab's "Download and set up" button turns a listing
//! into before the setup chain starts. It reads the hub and the disk, and **writes nothing**.
//!
//! Start at [`plan`]. The listing names one commit; the plan lists the repository again and refuses
//! a commit that moved since the page showed it, then the doors that need no byte: a card that
//! records no licence, a gated repository with no token, no commit, a folder that lacks a file Edge0
//! needs, and a disk without room for what is still to come. Then every member of the folder gets
//! the SHA-256 its download is checked against:
//!
//! - a file the hub keeps in **LFS** has the SHA-256 the hub publishes;
//! - a small file the hub keeps in **git** has none. Its bytes are asked at
//!   `resolve/<commit>/<path>`, their length must be the listed size and their git object id
//!   (`git_blob::object_id`) the `blobId` of the listing; the SHA-256 of exactly those bytes is then
//!   the file's digest, and the ordinary download of the file checks against it. Only a folder file
//!   of at most `git_blob::GIT_KEPT_MAX_BYTES` that is no `.gguf` is taken this way; a `.gguf` and
//!   any larger file without a published SHA-256 stop the plan before a byte of the folder is
//!   written. A git object id guards against a damaged or changed transfer; it says nothing about
//!   who made the file, and neither does the hub's SHA-256.
//!
//! The folder's `model.json` is read first: its `model_name` must be one the pinned engine
//! registers (`EDGE0_MODEL_NAMES`), and a Q3_K name needs at least one per-layer scales file, so a
//! folder the pinned Edge0 would not run is refused after a few kilobytes, not after a hundred
//! gigabytes. Whatever the plan reads into memory is at most `git_blob::GIT_KEPT_MAX_BYTES` (16
//! MiB), also for a file the hub keeps in LFS: a larger one is refused before a byte is asked. The
//! authority at the start stays `edge0-infer inspect` (`launcher::inspect`).
//!
//! **What is verified, and when.** The plan states the digests; the chain after it holds every file
//! to its digest before the row exists. A file already in the models folder with the planned size
//! is hashed whole and must match (else the setup stops and leaves the file alone); every other
//! file is downloaded into staging, hashed whole there and moved into the models folder only when
//! the digest matched. The row is the last write. It records the folder, the repository
//! (`model_ref`) and the context, and **no digest and no commit** (the file downloads run with no
//! `add`, so no `[models.source]` is written either): the evidence is the check that ran, and the
//! setup's log, which names the commit and the number of files checked (`service::folder_setup`).
//!
//! **Every platform.** The paths of the folder are the hub's, with `/`; each is checked as a path
//! this client can write (`download::is_repo_path`: components of ASCII letters, digits, `.`, `_`
//! and `-`, no `..`, no empty one, no `\` or drive, no Windows device name, no trailing dot) before
//! it is a member, and joined component by component (`Names::target`), never as one string. Before
//! a byte is asked for, every member's target and staged partial are held to the longest path the
//! system opens (`MAX_PATH` on Windows, no limit elsewhere), so a folder whose 50th file could never
//! be written is refused at the start, and two members that differ only in the case of their letters
//! are refused (a Windows or macOS disk would hold one of them).
//!
//! The plan holds no lock and touches no file: the large files are downloaded by the chain, one
//! `DownloadModel` each, which asks the hub again for the listing and holds the bytes to the digest
//! stated here. A file that changed in the meantime fails there as a digest that disagrees.

use super::Hub;
use super::download::{
    Names, SPACE_MARGIN_BYTES, is_downloadable_file, is_repository, refuse_unwritable_target,
    target_path_limit,
};
use super::files::RepoFiles;
use super::folder_disk::{self, Disk};
use super::git_blob::{GIT_KEPT_MAX_BYTES, object_id};
use super::model_folder::{
    FolderBlock, Member, ModelFolder, Proof, SIGNATURE, first_missing, is_commit,
};
use super::text::plain_text;
use super::{HfError, MAX_MODEL_BYTES};
use crate::backend_kind::edge0::{EDGE0_MODEL_NAMES, EDGE0_SCALES_SUFFIX};
use crate::product::jobs::JobHandle;
use crate::product::pairs::{FolderFile, FolderSetupRequest};
use crate::product::types::JobStage;
use crate::product::{ProductError, ProductPaths};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The member whose bytes are read first, for the model it names.
const MODEL_FILE: &str = "model.json";

/// A digest to name a staged partial by when the path's length is all that is asked: the version
/// of a partial is the first 16 digits of the file's SHA-256, so any 16 give the same length.
const PART_DIGEST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The `model_name` of a folder that states none, as the refusal names it.
const UNNAMED_MODEL: &str = "unknown";

/// The most characters of a model's name an error carries: it is a folder author's word.
const MAX_NAME_CHARS: usize = 64;

/// The most characters of a left-out file's name the log and the job's result carry.
const MAX_LEFT_OUT_CHARS: usize = 256;

/// What the plan found out: the folder, checked, with the digest of every file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::product::service) struct FolderPlan {
    /// `owner/name`, as the hub names the repository.
    pub(in crate::product::service) repo: String,
    /// The commit the files are asked at.
    pub(in crate::product::service) revision: String,
    /// The licence the card records.
    pub(in crate::product::service) licence: String,
    /// The model the folder's `model.json` names.
    pub(in crate::product::service) model_name: String,
    /// Every file the download takes, with the SHA-256 it is checked against, by path.
    pub(in crate::product::service) files: Vec<FolderFile>,
    /// The other files of the repository, which the download leaves out.
    pub(in crate::product::service) left_out: Vec<String>,
}

/// The two facts every request of the plan is made at.
pub(super) struct At<'a> {
    pub(super) repo: &'a str,
    pub(super) commit: &'a str,
}

/// The part of `model.json` the plan reads.
#[derive(Deserialize)]
struct ModelJson {
    #[serde(default)]
    model_name: Option<String>,
}

/// The request as a shape: a repository this client can write a path from, and a commit id. Checked
/// before a job is made, so that a malformed request costs no thread.
pub(in crate::product::service) fn accept(
    request: &FolderSetupRequest,
) -> Result<(), ProductError> {
    if !is_repository(&request.repo) {
        return Err(HfError::RepoNotFound {
            repo: request.repo.clone(),
        }
        .into());
    }
    if !is_commit(&request.revision) {
        return Err(HfError::FolderNoCommit {
            repo: request.repo.clone(),
        }
        .into());
    }
    Ok(())
}

/// The plan of the folder `request` names: listed again, checked, every file with its digest.
pub(in crate::product::service) fn plan(
    hub: &Hub,
    paths: &ProductPaths,
    request: &FolderSetupRequest,
    job: &JobHandle,
) -> Result<FolderPlan, ProductError> {
    let repo = request.repo.as_str();
    job.running(JobStage::Preflight, "Reading the folder's file list");
    let listed = RepoFiles::list(hub, repo)?;
    let folder = recognised(&listed)?;
    let commit = commit_of(&folder, request)?;
    let licence = listed.require_licence()?.to_owned();
    if listed.gated && !hub.has_token() {
        return Err(hub.gated(repo.to_owned()).into());
    }
    complete(&folder, repo)?;
    lands_well(paths, repo, &folder.members, target_path_limit())?;
    let disk = folder_disk::look(hub.endpoint(), paths, repo, &folder.members);
    room_for(&disk, folder.bytes, repo)?;
    job.running(
        JobStage::Preflight,
        "Checking the small files of the folder",
    );
    let at = At {
        repo,
        commit: &commit,
    };
    let (model_name, files) = proven(hub, &at, &folder, job)?;
    Ok(FolderPlan {
        repo: repo.to_owned(),
        revision: commit,
        licence,
        model_name,
        files,
        left_out: plain_names(&folder.left_out),
    })
}

/// The names of the files the download leaves out as one plain line each: they are the hub's words,
/// and the setup's log and the job's result show them, so no control or invisible character (a
/// newline that would forge a log line) stays in one.
pub(super) fn plain_names(names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|name| plain_text(name, MAX_LEFT_OUT_CHARS))
        .collect()
}

/// The folder the listing is, or the first file of the folder's signature it lacks.
pub(super) fn recognised(listed: &RepoFiles) -> Result<ModelFolder, HfError> {
    listed.model_folder.clone().ok_or_else(|| {
        let file = SIGNATURE
            .iter()
            .find(|wanted| listed.file(wanted).is_none())
            .unwrap_or(&SIGNATURE[0]);
        HfError::FolderIncomplete {
            repo: listed.repo.clone(),
            file: (*file).to_owned(),
        }
    })
}

/// The commit of the listing, when it is the one the page showed.
pub(super) fn commit_of(
    folder: &ModelFolder,
    request: &FolderSetupRequest,
) -> Result<String, HfError> {
    let repo = request.repo.clone();
    let commit = folder
        .revision
        .clone()
        .ok_or_else(|| HfError::FolderNoCommit { repo: repo.clone() })?;
    if !commit.eq_ignore_ascii_case(&request.revision) {
        return Err(HfError::FolderRevisionMoved { repo });
    }
    Ok(commit)
}

/// The folder has every file Edge0 needs.
pub(super) fn complete(folder: &ModelFolder, repo: &str) -> Result<(), HfError> {
    match &folder.block {
        Some(FolderBlock::Incomplete { file }) => Err(HfError::FolderIncomplete {
            repo: repo.to_owned(),
            file: file.clone(),
        }),
        Some(FolderBlock::NoCommit) => Err(HfError::FolderNoCommit {
            repo: repo.to_owned(),
        }),
        None => Ok(()),
    }
}

/// Every member lands where the system can open it, and no two land on one name. A path is a path
/// of the hub, split into components and joined as such (`Names::target`); the target and the
/// staged partial of each (`<file>.<16 digits>.part`, the longer one) are held to the longest path
/// the system opens (`limit`: `MAX_PATH` on Windows, none elsewhere). Two members that differ only
/// in the case of their letters would be one file on a Windows or a macOS disk.
pub(super) fn lands_well(
    paths: &ProductPaths,
    repo: &str,
    members: &[Member],
    limit: Option<usize>,
) -> Result<(), ProductError> {
    let mut names = BTreeSet::new();
    for member in members {
        if !names.insert(member.path.to_ascii_lowercase()) {
            return Err(HfError::UnsafeName {
                name: member.path.clone(),
                detail: "another file of the folder has the same name in other letters, which a \
                         disk that ignores case holds as one file"
                    .to_owned(),
            }
            .into());
        }
        let place = Names::read(repo, &member.path)?;
        refuse_unwritable_target(&place.target(paths), limit)?;
        refuse_unwritable_target(&place.part(paths, PART_DIGEST), limit)?;
    }
    Ok(())
}

/// The disk has room for what is still to come and the margin a download leaves. A disk that
/// cannot be asked is not a refusal here: every file's transfer asks it again before its first byte.
pub(super) fn room_for(disk: &Disk, total: u64, repo: &str) -> Result<(), HfError> {
    let need = disk.still_to_come(total);
    match disk.free_bytes {
        // nothing to download never fills a disk
        Some(free) if need > 0 && need.saturating_add(SPACE_MARGIN_BYTES) > free => {
            Err(HfError::FolderNoRoom {
                repo: repo.to_owned(),
                need,
                free,
            })
        }
        _ => Ok(()),
    }
}

/// The model's name and every member with its digest, after the checks that need the small files'
/// bytes. `model.json` goes first: a model Edge0 does not run ends the plan after a few kilobytes.
fn proven(
    hub: &Hub,
    at: &At<'_>,
    folder: &ModelFolder,
    job: &JobHandle,
) -> Result<(String, Vec<FolderFile>), ProductError> {
    for member in &folder.members {
        admit(at, member)?;
    }
    let first = folder
        .members
        .iter()
        .find(|member| member.path == MODEL_FILE)
        .ok_or_else(|| HfError::FolderIncomplete {
            repo: at.repo.to_owned(),
            file: first_missing(&folder.members).unwrap_or_else(|| MODEL_FILE.to_owned()),
        })?;
    let (named, bytes) = prove(hub, at, first, true)?;
    let model_name = model_name_of(at, &folder.members, &bytes)?;
    let mut files = vec![named];
    for member in folder
        .members
        .iter()
        .filter(|member| member.path != MODEL_FILE)
    {
        job.check_cancelled().map_err(HfError::from)?;
        files.push(prove(hub, at, member, false)?.0);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((model_name, files))
}

/// Whether the member can be proven at all: a SHA-256 the hub publishes, or a git object id on a
/// small file that is no GGUF. Refused before the hub is asked for a byte of the folder.
pub(super) fn admit(at: &At<'_>, member: &Member) -> Result<(), HfError> {
    if member.bytes > MAX_MODEL_BYTES {
        return Err(HfError::TooLarge {
            repo: at.repo.to_owned(),
            file: member.path.clone(),
            bytes: member.bytes,
            limit: MAX_MODEL_BYTES,
        });
    }
    let by_object_id = member.bytes <= GIT_KEPT_MAX_BYTES && !is_downloadable_file(&member.path);
    match &member.proof {
        Proof::Sha256(_) => Ok(()),
        Proof::GitObject(_) if by_object_id => Ok(()),
        Proof::GitObject(_) | Proof::Nothing => Err(HfError::FileUnverifiable {
            repo: at.repo.to_owned(),
            file: member.path.clone(),
        }),
    }
}

/// The member with its digest, and its bytes when they were read: a git-kept file is read and
/// checked against its object id, and so is a file whose bytes the caller needs (`keep`) against the
/// SHA-256 the hub published.
fn prove(
    hub: &Hub,
    at: &At<'_>,
    member: &Member,
    keep: bool,
) -> Result<(FolderFile, Vec<u8>), HfError> {
    match &member.proof {
        Proof::Sha256(digest) if !keep => Ok((file_of(member, digest), Vec::new())),
        Proof::Sha256(digest) => {
            let body = fetch(hub, at, member)?;
            Ok((held_to_sha256(member, digest, &body)?, body))
        }
        Proof::GitObject(listed) => {
            let body = match fetch(hub, at, member) {
                Err(HfError::AnswerTooLarge { .. }) => {
                    return Err(mismatch(
                        at,
                        member,
                        listed,
                        format!("more than {} bytes", member.bytes),
                    ));
                }
                other => other?,
            };
            Ok((held_to_object_id(at, member, listed, &body)?, body))
        }
        Proof::Nothing => Err(HfError::FileUnverifiable {
            repo: at.repo.to_owned(),
            file: member.path.clone(),
        }),
    }
}

/// A file the plan reads whole into memory is at most [`GIT_KEPT_MAX_BYTES`], whatever size the
/// listing states for it: a repository that lists a huge `model.json` (or any file the plan reads)
/// is refused before a byte of it is asked for.
pub(super) fn held_in_memory(at: &At<'_>, member: &Member) -> Result<(), HfError> {
    if member.bytes > GIT_KEPT_MAX_BYTES {
        return Err(HfError::TooLarge {
            repo: at.repo.to_owned(),
            file: member.path.clone(),
            bytes: member.bytes,
            limit: GIT_KEPT_MAX_BYTES,
        });
    }
    Ok(())
}

/// The bytes of the member at the commit: at most its listed size, which is at most
/// [`GIT_KEPT_MAX_BYTES`] ([`held_in_memory`]), else [`HfError::AnswerTooLarge`].
fn fetch(hub: &Hub, at: &At<'_>, member: &Member) -> Result<Vec<u8>, HfError> {
    held_in_memory(at, member)?;
    let url = Names::read(at.repo, &member.path)
        .map_err(|error| HfError::UnsafeName {
            name: member.path.clone(),
            detail: error.to_string(),
        })?
        .url(hub.endpoint(), at.commit)?;
    hub.body_within(&url, member.bytes)
}

/// The member as the plan lists it, with `sha256` as its digest.
fn file_of(member: &Member, sha256: &str) -> FolderFile {
    FolderFile {
        path: member.path.clone(),
        bytes: member.bytes,
        sha256: sha256.to_owned(),
    }
}

/// A member whose bytes the hub published a SHA-256 for, held to it.
pub(super) fn held_to_sha256(
    member: &Member,
    published: &str,
    body: &[u8],
) -> Result<FolderFile, HfError> {
    let actual = sha256_of(body);
    if actual != published {
        return Err(HfError::ChecksumMismatch {
            file: member.path.clone(),
            expected: published.to_owned(),
            actual,
        });
    }
    Ok(file_of(member, &actual))
}

/// A member the hub keeps in git, held to its listed length and git object id; the file it becomes
/// carries the SHA-256 of exactly these bytes.
pub(super) fn held_to_object_id(
    at: &At<'_>,
    member: &Member,
    listed: &str,
    body: &[u8],
) -> Result<FolderFile, HfError> {
    let length = u64::try_from(body.len()).unwrap_or(u64::MAX);
    if length != member.bytes {
        return Err(mismatch(at, member, listed, format!("{length} bytes")));
    }
    let found = object_id(body);
    if found != listed {
        return Err(mismatch(
            at,
            member,
            listed,
            format!("git object {found}, {length} bytes"),
        ));
    }
    Ok(file_of(member, &sha256_of(body)))
}

/// A git-kept file that did not arrive as the listing says: what was listed and what came, in the
/// same words.
fn mismatch(at: &At<'_>, member: &Member, listed: &str, found: String) -> HfError {
    HfError::GitObjectMismatch {
        repo: at.repo.to_owned(),
        file: member.path.clone(),
        listed: format!("git object {listed}, {} bytes", member.bytes),
        found,
    }
}

/// The SHA-256 of `bytes`, in lowercase hex.
fn sha256_of(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The model `model.json` names, when the Edge0 this app sets up runs it (`EDGE0_MODEL_NAMES`) and
/// the folder has what that release needs.
pub(super) fn model_name_of(
    at: &At<'_>,
    members: &[Member],
    bytes: &[u8],
) -> Result<String, HfError> {
    let stated = serde_json::from_slice::<ModelJson>(bytes)
        .ok()
        .and_then(|json| json.model_name)
        .map(|name| plain_text(&name, MAX_NAME_CHARS))
        .filter(|name| !name.is_empty());
    let name = stated.unwrap_or_else(|| UNNAMED_MODEL.to_owned());
    if !EDGE0_MODEL_NAMES.contains(&name.as_str()) {
        return Err(HfError::FolderModelUnknown {
            repo: at.repo.to_owned(),
            name,
        });
    }
    let scales = members
        .iter()
        .any(|member| member.path.starts_with("scales/") && member.path.ends_with(".f32"));
    if name.ends_with(EDGE0_SCALES_SUFFIX) && !scales {
        return Err(HfError::FolderIncomplete {
            repo: at.repo.to_owned(),
            file: "scales/*.f32".to_owned(),
        });
    }
    Ok(name)
}
