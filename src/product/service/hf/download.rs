//! The download of one weights file: claimed, staged, resumable, verified, then published.
//!
//! A download never writes into the models folder while it runs. The bytes go to
//! `staging/<owner>/<repo>/<file>.<first 16 digits of the SHA-256>.part`, and only a file whose
//! SHA-256 **is** the digest the hub published is moved to `models/<owner>/<repo>/<file>`, where
//! nothing is ever overwritten (`platform::fs::publish_new`). The digest is part of the partial's
//! name, so a partial of an older version of the file is never resumed as if it were this one; one
//! is removed when the file is downloaded again.
//!
//! `<file>` is the path inside the repository, folders included (`UD-IQ4_XS/Model-00001-of-00004.gguf`):
//! the folders are kept below the repository's folder, in staging and in the models folder, so two
//! files of one name in two folders never meet and the shards of a split model stay beside each
//! other. The URL asks for the path as the hub names it.
//!
//! # One download of one file
//!
//! A file is claimed in the service's registry before the hub is asked anything, and its partial
//! is held under an exclusive lock until the file is published or given up (`claim`). A second
//! request for the same file is refused in words, whether it comes from a double click, a second
//! window or another process.
//!
//! # What becomes of the partial
//!
//! A cancellation, a digest that is not the published one, a size that disagrees with the hub's
//! and a refusal of the hub delete the staged partial, so the models folder holds a weights file
//! or nothing. A transfer that stops moving (`transfer`) and a disk with no room keep what already
//! arrived: the next download of the file continues from it, and the digest of the **whole** file
//! decides. A verified file whose name was taken **in the meantime** stays staged too, and the
//! refusal says where: the look at the name comes before the transfer, so that is the race and not
//! the rule.
//!
//! # The doors in front of the bytes
//!
//! The repository and the file are validated before anything is asked: a component that is not a
//! name, a name that climbs out of a folder, and a name Windows reads as a device are refused as
//! the shapes they are. Two more doors stand **before the hub is asked at all**: a name the models
//! folder already holds (`symlink_metadata`: a file the folder has is not fetched again, and no
//! copy of it is staged), and a target path longer than this system opens a path (Windows
//! `MAX_PATH`: the bytes would arrive and the models folder could never take them). `publish_new`
//! stays the atomic guard for a name that appears between the look and the move.
//!
//! The hub's own listing of the repository is consulted for the licence, the published size, the
//! commit and the published SHA-256. A card with no licence, a card whose `other` states only a
//! link, a file with no published digest, a digest that is not the one the caller expects, and a
//! gated repository with no token are refused **before** a byte is asked for. A small file of a model
//! folder that the hub keeps in git publishes no digest; it is taken only with the SHA-256 the
//! caller states for it (`RepoFiles::checksum_or`), and the bytes must arrive as that. The callers
//! that state one are a shipped pair, whose curator recorded it, and the folder download of the tab,
//! which derives it from the bytes after holding them to the listing's git object id
//! (`folder_plan`); this download holds the bytes to that SHA-256 like any other and knows nothing
//! of how it was stated.
//!
//! # The row, when the flow asked for one
//!
//! The download writes no catalog. A flow that told the person the file would be added sends the
//! row with the action (`DownloadModel::add`), and the step after the file is in place is
//! `register::finish`: the engine and the key are checked before the hub is asked, the row is
//! written through the binding the job is pinned to, and the job's result says `added` or why not.
//!
//! No lock of the service is held here: a download of many gigabytes must not stop a catalog edit,
//! and the only disk state it touches is its own staging file and one new name in the models
//! folder. (The row is the one write that takes the service's operation lock, and only for the
//! moment it is written.)

use super::claim::{Claim, Part};
use super::files::RepoFiles;
use super::publish::{Placed, discard, publish};
use super::register;
use super::transfer::transfer;
use super::{Endpoint, HfError, Hub, MAX_MODEL_BYTES};
use crate::ident::{self, IdentKind};
use crate::platform::fs::private_directory;
use crate::product::jobs::JobHandle;
use crate::product::service::CatalogBinding;
use crate::product::service::actions::ActionResult;
use crate::product::types::{DownloadAdd, DownloadPart, JobStage};
use crate::product::{ProductError, ProductPaths, ProductService};
use std::io;
use std::path::{Path, PathBuf};

/// The free space a transfer leaves on the disk it writes to, beyond the bytes it still has to
/// write: the daemon's state files, the prompt cache and the logs live on that disk too.
pub(crate) const SPACE_MARGIN_BYTES: u64 = 1024 * 1024 * 1024;

/// The suffix of the file a download writes before it verifies.
const PART_SUFFIX: &str = ".part";

/// How many digits of the published SHA-256 name a partial.
const PART_DIGITS: usize = 16;

/// The most bytes of one path component of a download.
const MAX_NAME_BYTES: usize = 96;

/// The revision a file is asked at when the listing names no commit.
const DEFAULT_REVISION: &str = "main";

/// The names of one download, each validated.
pub(super) struct Names {
    pub(super) owner: String,
    pub(super) repo: String,
    pub(super) file: String,
}

impl Names {
    /// `repo` as `owner/name` and `file` as a repository path, each in the form that makes a safe path. The
    /// refusal is the identifier rule's own words: a name with a separator, a drive letter, a `..`
    /// or a control character never becomes a path.
    pub(super) fn read(repo: &str, file: &str) -> Result<Self, ProductError> {
        let (owner, name) = split_repository(repo)?;
        check_file(file)?;
        Ok(Self {
            owner: owner.to_owned(),
            repo: name.to_owned(),
            file: file.to_owned(),
        })
    }

    /// The staged partial of this file at the version whose SHA-256 is `digest`.
    pub(super) fn part(&self, paths: &ProductPaths, digest: &str) -> PathBuf {
        self.part_below(&paths.staging, digest)
    }

    /// The staged partial of this file below the staging folder `staging`.
    fn part_below(&self, staging: &Path, digest: &str) -> PathBuf {
        let version = digest
            .chars()
            .take(PART_DIGITS)
            .collect::<String>()
            .to_ascii_lowercase();
        let root = staging.join(&self.owner).join(&self.repo);
        self.folders(root)
            .join(format!("{}.{version}{PART_SUFFIX}", self.leaf()))
    }

    /// The last component of the file's path: the name it has in its folder.
    fn leaf(&self) -> &str {
        self.file.rsplit('/').next().unwrap_or(&self.file)
    }

    /// `root` and then the folders of the file's path, each its own component.
    fn folders(&self, root: PathBuf) -> PathBuf {
        let folders = self
            .file
            .rsplit_once('/')
            .map_or("", |(folders, _)| folders);
        folders
            .split('/')
            .filter(|folder| !folder.is_empty())
            .fold(root, |path, folder| path.join(folder))
    }

    /// The name this file takes in the models folder.
    pub(super) fn target(&self, paths: &ProductPaths) -> PathBuf {
        let root = paths.models.join(&self.owner).join(&self.repo);
        self.folders(root).join(self.leaf())
    }

    /// The file as the registry of running downloads keys it.
    fn key(&self) -> String {
        format!("{}/{}/{}", self.owner, self.repo, self.file)
    }

    /// The URL of the bytes at `revision`, on the endpoint's own resolve path.
    pub(super) fn url(&self, endpoint: &Endpoint, revision: &str) -> Result<reqwest::Url, HfError> {
        let repo = format!("{}/{}", self.owner, self.repo);
        endpoint.url(&Endpoint::resolve_path(&repo, revision, &self.file))
    }
}

/// Where the file `file` of `repo` lands in the models folder of `paths`, or why it never can (a name
/// that is no path): the one-button setup looks there before it downloads anything.
pub(crate) fn model_target(
    paths: &ProductPaths,
    repo: &str,
    file: &str,
) -> Result<PathBuf, ProductError> {
    Ok(Names::read(repo, file)?.target(paths))
}

/// Where an interrupted download of the file `file` of `repo` at the version whose SHA-256 is
/// `digest` keeps what already arrived, below the staging folder `staging`: the next download of
/// that file continues from it. `None` for a name that is no path.
pub(crate) fn staged_part(staging: &Path, repo: &str, file: &str, digest: &str) -> Option<PathBuf> {
    Names::read(repo, file)
        .ok()
        .map(|names| names.part_below(staging, digest))
}

/// `repo` as `owner` and `name`, each a name that stays inside its folder.
fn split_repository(repo: &str) -> Result<(&str, &str), ProductError> {
    let (owner, name) = repo
        .split_once('/')
        .filter(|(owner, name)| !(owner.is_empty() || name.is_empty() || name.contains('/')))
        .ok_or_else(|| unsafe_name("repository", repo))?;
    ident::validate(IdentKind::Folder("repository owner"), owner, MAX_NAME_BYTES)?;
    ident::validate(IdentKind::Folder("repository name"), name, MAX_NAME_BYTES)?;
    portable("repository", owner)?;
    portable("repository", name)?;
    Ok((owner, name))
}

/// `file` as a path inside the repository that ends in `.gguf`: components joined by `/`, each one
/// a name of ASCII letters, digits, `.`, `_` and `-` (so no empty component, no `.` or `..`, no
/// leading `/`, no backslash, no drive or stream colon, no space) that Windows keeps as written (no
/// device name, no trailing dot). Nothing else becomes a path.
fn check_file(file: &str) -> Result<(), ProductError> {
    if !(is_gguf_name(file)
        || native_model(file)
        || is_folder_file(file)
        || file == crate::backends::strata_qwen4::MTP_FILE)
    {
        return Err(ProductError::from(HfError::UnsafeName {
            name: format!("model file `{file}`"),
            detail:
                "only a GGUF file, a Basalt pack, an NInfer artifact, a supported Strata pack, or a file of a model folder \
                     (`.safetensors`, `.json`, `.txt`, `.bin`, `.f32`, `.jinja`), is downloaded"
                    .to_owned(),
        }));
    }
    repo_path(file)
}

/// A path that ends in `.gguf` and is more than that ending.
fn is_gguf_name(file: &str) -> bool {
    file.ends_with(".gguf") && !file.ends_with("/.gguf") && file != ".gguf"
}

/// A self-contained native model that can be selected and downloaded as one verified file.
pub(super) fn native_model(path: &str) -> bool {
    let leaf = path.rsplit('/').next().unwrap_or_default();
    let strata = (leaf.strip_suffix(".strata"))
        .is_some_and(|stem| !stem.is_empty() && !strata_companion(stem));
    strata
        || [crate::backend_kind::basalt::BASALT_PACK_SUFFIX, ".ninfer"]
            .iter()
            .any(|suffix| leaf.len() > suffix.len() && leaf.ends_with(suffix))
}

/// Whether the name says a `.strata` file is a companion of a model (its picture reader, draft
/// layer or lookup table), which Strata fetches beside the model by itself.
fn strata_companion(stem: &str) -> bool {
    stem.to_ascii_lowercase()
        .split(['-', '_', '.'])
        .any(|word| matches!(word, "vision" | "ple" | "dflash" | "draft") || word.contains("mtp"))
}

/// The endings of the files of a model folder: what an engine reading the Hugging Face layout loads
/// (vLLM, FreeToken: the weights and the configuration and tokenizer files beside them), and the
/// files of a released Edge0 folder besides its GGUF files (`experts.bin` and the other packs, the
/// per-layer scales `scales/l<n>.f32` and the tokenizer's `chat_template.jinja`).
const FOLDER_ENDINGS: [&str; 6] = [".safetensors", ".json", ".txt", ".bin", ".f32", ".jinja"];

/// Whether `file` is a file of a model folder (`model-00001-of-00003.safetensors`, `config.json`,
/// `merges.txt`): a one-button pair of such an engine downloads its folder file by file
/// (`pairs::Offer::is_folder`). The search and the picker still list GGUF files only.
pub(crate) fn is_folder_file(file: &str) -> bool {
    let leaf = file.rsplit('/').next().unwrap_or(file);
    FOLDER_ENDINGS
        .iter()
        .any(|ending| leaf.len() > ending.len() && leaf.ends_with(ending))
}

/// `file` as components joined by `/`, each a name that stays inside its folder and that every
/// filesystem keeps as written. The ending is the caller's.
fn repo_path(file: &str) -> Result<(), ProductError> {
    file.split('/').try_for_each(|component| {
        ident::validate(IdentKind::Key("model file name"), component, MAX_NAME_BYTES)?;
        portable("model file", component)
    })
}

/// Whether `id` is a repository this client can write a path from. The search uses it to drop an id
/// the hub made up.
pub(super) fn is_repository(id: &str) -> bool {
    split_repository(id).is_ok()
}

/// Whether `name` is a file this client can download: the listing offers only such files. A GGUF,
/// which every GGUF engine reads, and a Basalt pack, which only Basalt reads, are single weights
/// files; a folder file is a part of a model folder (vLLM, FreeToken, Edge0).
pub(super) fn is_downloadable_file(name: &str) -> bool {
    (is_gguf_name(name) || native_model(name)) && repo_path(name).is_ok()
}

/// Whether `file` is a path inside a repository this client can write: the rule the candidate check
/// shares with the download (which adds the `.gguf` ending).
pub(crate) fn is_repo_path(file: &str) -> bool {
    repo_path(file).is_ok()
}

/// A name every filesystem keeps as written: not a Windows device (`CON`, `NUL`, `COM1`, with or
/// without an extension), and not ending in a dot, which Windows drops.
fn portable(what: &str, name: &str) -> Result<(), ProductError> {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() == 1 && rest.bytes().all(|b| (b'1'..=b'9').contains(&b)))
    };
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT");
    if device || name.ends_with('.') {
        return Err(unsafe_name(what, name));
    }
    Ok(())
}

/// A name that cannot become a path, in the words that say what is wrong with it.
fn unsafe_name(what: &str, name: &str) -> ProductError {
    ProductError::from(HfError::UnsafeName {
        name: format!("{what} `{name}`"),
        detail: format!(
            "it is not a name of ASCII letters, digits, '.', '_' and '-', at most {MAX_NAME_BYTES} \
             bytes long, that stays inside its folder and is no Windows device name"
        ),
    })
}

/// The most characters of a path the Windows API opens: `MAX_PATH` is 260 **including** the
/// terminating NUL, so 259 UTF-16 code units fit. Longer ones need a `\\?\` prefix, which this
/// client never builds.
pub(super) const WINDOWS_MAX_PATH_CHARS: usize = 259;

/// A target path the system cannot open is refused **up front**: the bytes would arrive, verify,
/// and the models folder could never take them. `limit` is `None` where the system puts no such
/// limit on a path it opens, and the number of code units it counts where it does.
pub(super) fn refuse_unwritable_target(
    path: &Path,
    limit: Option<usize>,
) -> Result<(), ProductError> {
    let chars = utf16_units(path);
    let Some(limit) = limit.filter(|limit| chars > *limit) else {
        return Ok(());
    };
    Err(ProductError::from(HfError::PathTooLong {
        path: path.to_owned(),
        chars,
        limit,
    }))
}

/// The length of `path` in UTF-16 code units, the unit Windows counts. A path that is not valid
/// UTF-8 — a Unix path may be — is measured as its lossy text: an approximation on the system that
/// has no such limit, and exact for every name this client writes, which are ASCII.
fn utf16_units(path: &Path) -> usize {
    path.to_string_lossy().chars().map(char::len_utf16).sum()
}

/// A name in the models folder is not this client's to replace, and a download of it is a whole
/// transfer for nothing: the existing file is found **before** the hub is asked and before a byte
/// is staged. `publish_new` stays the atomic guard for a name that appears in the meantime, and a
/// symlink is a name that is taken: this client does not write through one.
fn refuse_existing_target(
    target: &Path,
    expected: &str,
    job: &JobHandle,
) -> Result<(), ProductError> {
    let metadata = match std::fs::symlink_metadata(target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    // Only the verified-file response lets the UI advance a multi-shard download
    // or register an existing file. A colliding filename alone proves neither.
    if metadata.is_file() && metadata.len() <= MAX_MODEL_BYTES {
        job.running(JobStage::Verifying, "Checking the existing model file");
        verify_local_file(target, expected, job)?;
        return Err(HfError::TargetExists {
            path: target.to_owned(),
        }
        .into());
    }
    Err(HfError::ExistingFileDiffers {
        path: target.to_owned(),
    }
    .into())
}

/// A local cross-engine add of a reviewed build must verify the same shards as a new download.
pub(crate) fn verify_reviewed_shards(
    model: &Path,
    expected: &[String],
    job: &JobHandle,
) -> Result<(), ProductError> {
    if expected.is_empty() {
        return Ok(());
    }
    let parts = crate::backend_kind::artifacts::artifact_files(model);
    if parts.len() != expected.len() || parts.first().is_none_or(|first| first != model) {
        return Err(HfError::ExistingFileDiffers { path: model.into() }.into());
    }
    job.running(JobStage::Verifying, "Checking the reviewed model files");
    for (path, digest) in parts.iter().zip(expected) {
        require_digest_shape(digest)?;
        verify_local_file(path, digest, job)?;
    }
    Ok(())
}

fn verify_local_file(path: &Path, expected: &str, job: &JobHandle) -> Result<(), ProductError> {
    let file = crate::platform::fs::open_regular_within(path, MAX_MODEL_BYTES)?;
    let digest = crate::product::archive::digest_of(file, || job.is_cancelled())?
        .ok_or(crate::product::Cancelled)?;
    if !digest.eq_ignore_ascii_case(expected) {
        return Err(HfError::ExistingFileDiffers { path: path.into() }.into());
    }
    Ok(())
}

/// The limit this system puts on a path it opens: Windows `MAX_PATH`, and no limit elsewhere (a
/// POSIX path of 4096 bytes is not what a home folder runs into).
pub(super) fn target_path_limit() -> Option<usize> {
    cfg!(windows).then_some(WINDOWS_MAX_PATH_CHARS)
}

/// Everything one transfer and one publish need, gathered once the hub has answered, so that the
/// steps of a download take one argument each.
pub(super) struct Plan<'a> {
    pub(super) names: Names,
    pub(super) hub: &'a Hub,
    pub(super) paths: &'a ProductPaths,
    /// The registry's place for this file, which states the bytes this download expects to write
    /// and counts the ones the others expect: the free-space check of a running download is not
    /// the only one on the disk.
    pub(super) claim: &'a Claim<'a>,
    /// The SHA-256 the hub publishes for the file: the digest the bytes must arrive as.
    pub(super) published: String,
    pub(super) licence: String,
    /// The size the hub published, in bytes.
    pub(super) total: u64,
    /// The commit the bytes are asked at.
    pub(super) revision: String,
    pub(super) repo: &'a str,
    pub(super) file: &'a str,
    pub(super) job: &'a JobHandle,
}

/// What the hub's listing says about the file asked for, after every check that needs no byte.
struct Listed {
    published: String,
    licence: String,
    total: u64,
    revision: String,
}

/// What `ProductAction::DownloadModel` asks for.
pub(in crate::product::service) struct Request {
    pub(in crate::product::service) repo: String,
    pub(in crate::product::service) file: String,
    pub(in crate::product::service) expected_sha256: String,
    /// Set by a flow that told the person the file would be added to the catalog.
    pub(in crate::product::service) add: Option<DownloadAdd>,
    /// The other files of a split model, fetched first.
    pub(in crate::product::service) parts: Vec<DownloadPart>,
}

impl Request {
    /// The request of a `DownloadModel` action, from the fields it carries.
    pub(in crate::product::service) fn new(
        repo: String,
        file: String,
        expected_sha256: String,
        add: Option<DownloadAdd>,
        parts: Vec<DownloadPart>,
    ) -> Self {
        Self {
            repo,
            file,
            expected_sha256,
            add,
            parts,
        }
    }
}

/// `ProductAction::DownloadModel`: the bytes of `file` of `repo`, verified against
/// `expected_sha256`, written into the models folder — and, when the request carries `add`, added
/// to the catalog `pin` binds, which is the only thing a download ever writes there
/// (`register`).
pub(in crate::product::service) fn download_model(
    service: &ProductService,
    pin: &CatalogBinding,
    request: &Request,
    job: &JobHandle,
) -> ActionResult {
    // The row can only be added if the engine it names is still installed: that is asked before a
    // byte is, so a download of many gigabytes does not end in a row nobody can write.
    if let Some(add) = &request.add {
        register::precheck(service, add, &request.file, &request.expected_sha256)?;
    }
    for part in &request.parts {
        fetch_part(service, &request.repo, part, job)?;
    }
    let placed = fetch_verified(service, request, job)?;
    Ok(register::finish(service, pin, request, placed, job))
}

/// A part of a split model before its first file. One that is in place with its digest is done: a
/// download that is asked for again goes on with the part it stopped in.
fn fetch_part(
    service: &ProductService,
    repo: &str,
    part: &DownloadPart,
    job: &JobHandle,
) -> Result<(), ProductError> {
    let (file, sha256) = (part.file.clone(), part.expected_sha256.clone());
    let request = Request::new(repo.to_owned(), file, sha256, None, Vec::new());
    match fetch_verified(service, &request, job) {
        Ok(_) | Err(ProductError::HuggingFace(HfError::TargetExists { .. })) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The file, claimed, staged, verified and placed in the models folder.
fn fetch_verified(
    service: &ProductService,
    request: &Request,
    job: &JobHandle,
) -> Result<Placed, ProductError> {
    let (repo, file) = (request.repo.as_str(), request.file.as_str());
    let names = Names::read(repo, file)?;
    require_digest_shape(&request.expected_sha256)?;
    // The two doors that need no byte and no hub: the name in the models folder, and a path the
    // system cannot open. Both are refused before anything is fetched, and `publish_new` stays the
    // atomic guard for a name that appears in the meantime.
    let target = names.target(&service.inner.paths);
    refuse_existing_target(&target, &request.expected_sha256, job)?;
    refuse_unwritable_target(&target, target_path_limit())?;
    // the staged partial is the longer path: `staging`, the folders, and the digest and `.part` after the name
    let part = names.part(&service.inner.paths, &request.expected_sha256);
    refuse_unwritable_target(&part, target_path_limit())?;
    let Some(claim) = service.inner.downloads.claim(&names.key()) else {
        return Err(already_downloading(repo, file));
    };
    let hub = Hub::open(&service.inner.keyring, &service.inner.hf_endpoint)
        .map_err(ProductError::from)?
        .for_job(job);
    let listed = read_listing(&hub, repo, file, &request.expected_sha256)?;
    let plan = Plan {
        names,
        hub: &hub,
        paths: &service.inner.paths,
        claim: &claim,
        published: listed.published,
        licence: listed.licence,
        total: listed.total,
        revision: listed.revision,
        repo,
        file,
        job,
    };
    job.running(
        JobStage::Downloading,
        format!("Downloading {file} of {repo}"),
    );
    let mut part = lock_part(&plan)?;
    match transfer(&plan, &mut part) {
        Ok(written) => publish(&plan, part, written),
        Err(error) => Err(settle_failure(&plan, part, error)),
    }
}

/// The hub's listing of `repo`, and the refusals that need no byte: no licence, no digest, a digest
/// that is not the caller's, a file that is not there or is too large, a gated repository.
fn read_listing(
    hub: &Hub,
    repo: &str,
    file: &str,
    expected_sha256: &str,
) -> Result<Listed, ProductError> {
    let listed = RepoFiles::list(hub, repo).map_err(ProductError::from)?;
    let licence = listed
        .require_licence()
        .map_err(ProductError::from)?
        .to_owned();
    let published = listed
        .checksum_or(file, Some(expected_sha256))
        .map_err(ProductError::from)?;
    if !published.eq_ignore_ascii_case(expected_sha256) {
        return Err(ProductError::from(HfError::DigestDisagreement {
            repo: repo.to_owned(),
            file: file.to_owned(),
            published,
            asked: expected_sha256.to_owned(),
        }));
    }
    let source = listed.file(file).ok_or_else(|| {
        ProductError::from(HfError::FileNotFound {
            repo: repo.to_owned(),
            file: file.to_owned(),
        })
    })?;
    if source.bytes > MAX_MODEL_BYTES {
        return Err(ProductError::from(HfError::TooLarge {
            repo: repo.to_owned(),
            file: file.to_owned(),
            bytes: source.bytes,
            limit: MAX_MODEL_BYTES,
        }));
    }
    if listed.gated && !hub.has_token() {
        return Err(ProductError::from(hub.gated(repo.to_owned())));
    }
    Ok(Listed {
        published: published.to_ascii_lowercase(),
        licence,
        total: source.bytes,
        revision: listed
            .revision
            .clone()
            .unwrap_or_else(|| DEFAULT_REVISION.to_owned()),
    })
}

/// The refusal of a second download of a file that is being downloaded.
fn already_downloading(repo: &str, file: &str) -> ProductError {
    ProductError::from(HfError::AlreadyDownloading {
        repo: repo.to_owned(),
        file: file.to_owned(),
    })
}

/// A SHA-256 in the shape of one: 64 hex digits.
pub(super) fn require_digest_shape(digest: &str) -> Result<(), ProductError> {
    if digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(());
    }
    Err(ProductError::from(HfError::DigestShape))
}

/// The staged partial of this download, opened and locked: the folder is made, the partials of
/// other versions of the file are cleared, and a partial somebody else holds is a refusal.
fn lock_part(plan: &Plan<'_>) -> Result<Part, ProductError> {
    let path = plan.names.part(plan.paths, &plan.published);
    let folder = path
        .parent()
        .ok_or_else(|| unsafe_name("staging path", &path.display().to_string()))?;
    private_directory(folder)?;
    clear_other_versions(folder, plan.names.leaf(), &path);
    Part::lock(&path)?.ok_or_else(|| already_downloading(plan.repo, plan.file))
}

/// Removes the partials of `file` that belong to another version of it, as far as nobody holds
/// them: the file has a new digest, so they can never be resumed.
fn clear_other_versions(folder: &Path, file: &str, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && is_partial_of(&entry.file_name().to_string_lossy(), file) {
            remove_unheld(&path);
        }
    }
}

/// Whether `name` is `<file>.<16 hex digits>.part`.
fn is_partial_of(name: &str, file: &str) -> bool {
    name.strip_prefix(file)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(PART_SUFFIX))
        .is_some_and(|version| {
            version.len() == PART_DIGITS && version.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Deletes the partial at `path` unless another download holds it.
fn remove_unheld(path: &Path) {
    if let Ok(Some(held)) = Part::lock(path) {
        // best effort: a partial the operating system will not release stays in staging
        let _ = std::fs::remove_file(path);
        drop(held);
    }
}

/// What becomes of the staged partial when a transfer ends in `error`: a transfer that stopped
/// moving, a disk with no room and a refusal of the hub (a token that expired) keep what arrived,
/// and everything else deletes it.
fn settle_failure(plan: &Plan<'_>, part: Part, error: ProductError) -> ProductError {
    let kept = matches!(
        &error,
        ProductError::HuggingFace(
            HfError::Interrupted { .. }
                | HfError::NotEnoughSpace { .. }
                | HfError::Status { .. }
                | HfError::Gated { .. }
        )
    ) && part.len().is_ok_and(|len| len > 0);
    if !kept {
        discard(part, &plan.paths.staging);
    }
    error
}

/// The last component of a path, for a message that names a file.
pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
