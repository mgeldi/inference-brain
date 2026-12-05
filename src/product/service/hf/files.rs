//! What the hub publishes about the files of one repository, and which of them this machine fits.
//!
//! One call answers it all: `GET /api/models/<repo>?blobs=true&file_sizes=true` carries the card's
//! licence, whether the repository is gated, and every file with its size and — for a large file —
//! the **SHA-256 the hub publishes** under `lfs.sha256`. That digest is the authority a download
//! verifies against; nothing here trusts a name, a size or a digest that is not in the answer.
//!
//! `RepoFiles` is the view a person reads: the GGUF files a download accepts (a file at the top of
//! the repository, named as `download` names a file), each with the **quant** its name states, what
//! it is (a model, one shard of a split model, a multimodal projector, an importance matrix), its
//! bytes and its published digest. `FitBudget` is what this machine can hold, and `RepoFiles::fit`
//! answers with the largest **complete model** that fits it, in a sentence that states the device,
//! the budget, what was kept free, the choice, and why the larger ones were refused. A model split
//! over several files is one complete model when every part is listed (`splits`): one entry, its
//! bytes the sum, its parts listed with it, and a download fetches every part. A lone shard, a
//! projector or an importance matrix is listed and never chosen: none of them is a model on its
//! own. The check compares a file's size with the biggest card (the system memory without one) and
//! is no promise about a launch: a launch that keeps part of the weights in system memory runs a
//! larger file, which the window offers behind an explicit "download it anyway".
//!
//! A file the hub gives **no SHA-256** for is listed with `sha256: None`, and the download refuses
//! it: an LFS pointer's digest is what "verified" means here, and a git object id is a SHA-1, which
//! is not offered as a substitute for a file that is downloaded by itself. A small file of a model
//! folder (`config.json`, `merges.txt`), which the hub keeps in git, is downloaded only for a caller
//! that **states** its SHA-256, and the bytes must arrive as that. Two callers state one: a shipped
//! pair, whose curator recorded it, and the folder download of the tab, which derives it from the
//! bytes of that file after checking them against the git object id of the listing
//! (`model_folder`, `folder_plan`, `git_blob`). Either way the single-file path is unchanged: the
//! bytes are held to a SHA-256.

use super::download::{is_downloadable_file, is_folder_file};
use super::git_blob::plain_object_id;
use super::model_folder::{self, Entry, ModelFolder, Proof};
use super::text::plain_text;
use super::{Endpoint, HfError, Hub, MAX_MODEL_BYTES};
use crate::human;
use crate::launcher::fit::ram_margin;
use crate::product::types::HardwareInventory;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// The bytes kept free of the device for the key/value cache, the engine and its buffers. It is a
/// stated constant of the recommendation, not a measurement: the reason says how much was kept.
const FIT_HEADROOM_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// What a fit keeps free of `budget`: the device's headroom, and for the host's own memory (no
/// card) the reserve every judgement of system memory keeps ([`ram_margin::reserve_bytes`]) when
/// that is more.
fn headroom_of(budget: &FitBudget) -> u64 {
    match budget.gpu {
        Some(_) => FIT_HEADROOM_BYTES,
        None => FIT_HEADROOM_BYTES.max(ram_margin::reserve_bytes(budget.bytes)),
    }
}

/// The most characters of a licence the client keeps: it is an author's word, shown as it is.
const MAX_LICENCE_CHARS: usize = 64;

/// The words an unquantised weights file states.
const UNQUANTISED: [&str; 6] = ["BF16", "F16", "F32", "FP16", "FP32", "Q8"];

/// What one machine can hold, in the words the recommendation states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct FitBudget {
    /// The GPU that is being filled, or `None` for system memory.
    pub(super) gpu: Option<String>,
    /// How much of it is treated as available, in bytes.
    pub(super) bytes: u64,
}

/// What a GGUF file of a repository is, as far as its name says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FileRole {
    /// A complete model in one file: what a fit chooses from and a download is for.
    Model,
    /// One part of a model split over several files (`-00001-of-00003`).
    Shard,
    /// The multimodal projector that goes with a model (`mmproj-…`).
    Projector,
    /// The importance matrix a quantisation was made with.
    ImportanceMatrix,
    /// A file that goes with a model and starts nothing by itself: a draft head for speculative
    /// decoding (`mtp-…`, `…-draft…`) beside the model it drafts for, or a tokenizer alone.
    Helper,
}

/// One file of a repository, as a person sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct HubFile {
    /// The path inside the repository, exactly as the hub names it.
    pub(super) path: String,
    /// The quantisation its name states (`Q4_K_M`, `BF16`), when its name states one.
    pub(super) quant: Option<String>,
    /// What the file is.
    pub(super) role: FileRole,
    /// Its published size, in bytes.
    pub(super) bytes: u64,
    /// The SHA-256 the hub publishes for it, in lowercase hex. `None` when it publishes none.
    pub(super) sha256: Option<String>,
    /// For a model split over several files (`splits`): every part, in order, each a file of its
    /// own with its size and digest. The entry itself is then the whole model — its path the first
    /// part's, its bytes the sum, its digest the first part's when every part has one — and a
    /// download fetches every part. Empty for a file that is a model by itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) parts: Vec<HubFile>,
}

/// One repository, as the hub describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct RepoFiles {
    /// `owner/name`, as the hub names it.
    pub(super) repo: String,
    /// Whether serving the files asks for an account that was given access.
    pub(super) gated: bool,
    /// The licence the card records, in the author's own word (`mit`, `llama3.2`). `None` when
    /// neither the card's `license` nor a `license:<word>` tag states one.
    pub(super) licence: Option<String>,
    /// The card states `other` and only **links** to the licence: there is a licence, and no word
    /// for it, which is a refusal of its own. Not part of what a window reads.
    #[serde(skip)]
    pub(super) licence_link_only: bool,
    /// The commit the listing describes, when the hub names one: the revision the bytes are asked
    /// at, so that a later commit cannot change the file between the listing and the download.
    pub(super) revision: Option<String>,
    /// The GGUF files of the repository a download accepts, smallest first, all of them.
    pub(super) files: Vec<HubFile>,
    /// The files of a model folder (`download::is_folder_file`), which a one-button pair of an engine
    /// that reads the Hugging Face layout downloads by name. Never listed to a person.
    #[serde(skip)]
    pub(super) folder: Vec<HubFile>,
    /// The repository is one released model folder (Edge0's), not a set of GGUF quants
    /// (`model_folder`). `files` still lists its two GGUF files, which the one-button setup of the
    /// shipped pair downloads by name; a window is shown none of them (`search`).
    #[serde(skip)]
    pub(super) model_folder: Option<ModelFolder>,
    /// The model architecture the hub read from the repository's GGUF header
    /// (`general.architecture`, `qwen4exp`), when it states one: what an engine that runs only some
    /// architectures (Strata) is judged by **before** a download, not after it.
    pub(super) architecture: Option<String>,
}

/// An architecture as the hub states it, as one short lower-case word: anything else is not used.
fn plain_architecture(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The quant a machine fits, with the words that say why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct QuantFit {
    /// The file chosen, when one fits.
    pub(super) chosen: Option<HubFile>,
    /// The English explanation for older clients.
    pub(super) reason: String,
    /// Static capacity, separate from live free memory reported by the daemon.
    pub(super) budget: FitBudget,
    /// Space held for the engine and its cache.
    pub(super) reserve_bytes: u64,
}

impl RepoFiles {
    /// Ask the hub about `repo`: its licence, whether it is gated, and its files.
    pub(super) fn list(hub: &Hub, repo: &str) -> Result<Self, HfError> {
        let info = RepoInfo::read(hub, repo)?;
        Ok(Self::from_info(repo, &info))
    }

    /// The view of `repo` that the hub's answer `info` describes.
    pub(super) fn from_info(repo: &str, info: &RepoInfo) -> Self {
        let licence = info.licence();
        RepoFiles {
            repo: repo.to_owned(),
            gated: info.gated.as_ref().is_some_and(Gated::is_gated),
            licence: licence.word(),
            licence_link_only: licence.is_link_only(),
            revision: info.revision(),
            files: super::splits::grouped(info.model_files()),
            folder: info.folder_files(),
            model_folder: info.model_folder(),
            architecture: info
                .gguf
                .as_ref()
                .and_then(|gguf| gguf.architecture.as_deref())
                .map(plain_architecture),
        }
    }

    /// The file the hub names `name`, if the repository has it: a GGUF file, or a file of its folder.
    pub(super) fn file(&self, name: &str) -> Option<&HubFile> {
        // A part of a split model first: the whole model's entry carries the first part's path
        // and the sum of the parts' bytes, and a download is of one file.
        self.files
            .iter()
            .flat_map(|file| &file.parts)
            .chain(self.files.iter().filter(|file| file.parts.is_empty()))
            .chain(&self.folder)
            .find(|file| file.path == name)
    }

    /// The published SHA-256 of `name`, refused with the words the plan asks for when the hub
    /// publishes none — except that a folder file the hub keeps in git (no published SHA-256)
    /// takes `stated`, the digest the caller recorded for it.
    pub(super) fn checksum_or(&self, name: &str, stated: Option<&str>) -> Result<String, HfError> {
        let file = self.file(name).ok_or_else(|| HfError::FileNotFound {
            repo: self.repo.clone(),
            file: name.to_owned(),
        })?;
        let in_git = || {
            stated
                .filter(|_| is_folder_file(name) && !is_downloadable_file(name))
                .map(str::to_ascii_lowercase)
        };
        file.sha256
            .clone()
            .or_else(in_git)
            .ok_or_else(|| HfError::NoChecksum {
                repo: self.repo.clone(),
                file: file.path.clone(),
            })
    }

    /// The licence rule, said in words: a card that records none blocks a download, and so does a
    /// card whose `other` states only a link, which is not a word a person reads before choosing.
    pub(super) fn require_licence(&self) -> Result<&str, HfError> {
        if self.licence_link_only {
            return Err(HfError::LicenceLinkOnly {
                repo: self.repo.clone(),
            });
        }
        self.licence.as_deref().ok_or_else(|| HfError::NoLicence {
            repo: self.repo.clone(),
        })
    }

    /// The complete models of this repository: the files a fit chooses from.
    fn models(&self) -> impl Iterator<Item = &HubFile> {
        self.files
            .iter()
            .filter(|file| file.role == FileRole::Model)
    }

    /// The largest quant of this repository that fits `budget`, with the reason.
    pub(super) fn fit(&self, budget: &FitBudget) -> QuantFit {
        let headroom = headroom_of(budget);
        let usable = budget.bytes.saturating_sub(headroom);
        let fitting = self
            .models()
            .filter(|f| f.bytes <= usable)
            .max_by_key(|f| f.bytes);
        let reason = self.fit_reason(budget, usable, fitting);
        QuantFit {
            chosen: fitting.cloned(),
            reason,
            budget: budget.clone(),
            reserve_bytes: headroom,
        }
    }

    /// The words of one fit: the budget, the choice, and what was refused.
    fn fit_reason(&self, budget: &FitBudget, usable: u64, fitting: Option<&HubFile>) -> String {
        let models = self.models().count();
        if models == 0 {
            return format!(
                "`{}` has no complete GGUF model to choose from{}.",
                self.repo,
                self.set_aside_words()
            );
        }
        let budget_words = format!(
            "{} on {} ({} of it, compared by file size, with {} kept free for the key/value cache and the engine)",
            human::bytes(budget.bytes),
            budget.gpu.as_deref().unwrap_or("the system memory"),
            human::bytes(usable),
            human::bytes(headroom_of(budget))
        );
        match fitting {
            Some(chosen) => {
                let larger = self
                    .models()
                    .filter(|file| file.bytes > chosen.bytes)
                    .count();
                format!(
                    "{} is the largest of the {models} quantisations of `{}` that fits \
                     {budget_words}; {}{}.",
                    chosen.label(),
                    self.repo,
                    larger_words(larger),
                    self.set_aside_words()
                )
            }
            None => format!(
                "nothing of `{}` fits {budget_words}: the smallest is {}, which is {} more than \
                 the free part{}.",
                self.repo,
                self.smallest_label(),
                human::bytes(self.smallest_bytes().saturating_sub(usable)),
                self.set_aside_words()
            ),
        }
    }

    /// The files a fit does not consider, in words; empty when there are none.
    fn set_aside_words(&self) -> String {
        let aside = self.files.len() - self.models().count();
        if aside == 0 {
            return String::new();
        }
        format!(
            " ({aside} listed file(s) are shards, projectors or importance matrices, which are no \
             complete model on their own and were not considered)"
        )
    }

    /// The label of the smallest model, for the words of a fit that found nothing.
    fn smallest_label(&self) -> String {
        self.models()
            .min_by_key(|file| file.bytes)
            .map(HubFile::label)
            .unwrap_or_default()
    }

    /// The bytes of the smallest model, for the words of a fit that found nothing.
    fn smallest_bytes(&self) -> u64 {
        self.models()
            .map(|file| file.bytes)
            .min()
            .unwrap_or_default()
    }
}

impl HubFile {
    /// The file as a person is told about it: its quant when it names one, else its path, and its
    /// size either way.
    fn label(&self) -> String {
        match &self.quant {
            Some(quant) => format!("{quant} ({})", human::bytes(self.bytes)),
            None => format!("{} ({})", self.path, human::bytes(self.bytes)),
        }
    }
}

/// How the larger quantisations are counted in a sentence.
fn larger_words(larger: usize) -> String {
    match larger.cmp(&1) {
        Ordering::Equal => "1 of them is larger".to_owned(),
        Ordering::Greater => format!("{larger} of them are larger"),
        Ordering::Less => "none is larger".to_owned(),
    }
}

/// A hub answer that says the repository is not there, in words a person can act on. A 404 of the
/// API is "no such repository"; every other refusal stands as it is, because a gated repository and
/// a keyring that refused are not the same sentence.
fn not_the_repo(error: HfError, repo: &str) -> HfError {
    match error {
        HfError::Status { status: 404, .. } => HfError::RepoNotFound {
            repo: repo.to_owned(),
        },
        other => other,
    }
}

/// The budget a machine's inventory states: the biggest card it names, and the host's memory when
/// the inventory has no card. `None` when it names neither, which is a fit that recommends nothing.
pub(super) fn budget_of(hardware: &HardwareInventory) -> Option<FitBudget> {
    hardware
        .gpu
        .iter()
        .filter_map(|card| {
            card.memory_mib.map(|mib| FitBudget {
                gpu: Some(card.name.clone()),
                bytes: mib.saturating_mul(1024 * 1024),
            })
        })
        .max_by_key(|budget| budget.bytes)
        .or_else(|| {
            hardware
                .memory_bytes
                .map(|bytes| FitBudget { gpu: None, bytes })
        })
}

/// The words the hub uses for a gated repository: `false`, `true`, `"auto"` or `"manual"`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum Gated {
    Open(bool),
    Approval(String),
}

impl Gated {
    pub(super) fn is_gated(&self) -> bool {
        match self {
            Self::Open(open) => *open,
            Self::Approval(words) => !words.eq_ignore_ascii_case("false"),
        }
    }
}

/// The `license` of a card: one word, or a list of them.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum LicenceField {
    One(String),
    Many(Vec<String>),
}

/// The part of the hub's answer this client reads. An unknown field is left alone: the hub adds
/// fields as it grows, and a listing that stops parsing on one is a broken window.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepoInfo {
    /// Popularity and task shown for a repository opened directly.
    #[serde(default)]
    pub(super) downloads: u64,
    #[serde(default)]
    pub(super) likes: u64,
    #[serde(default, rename = "pipeline_tag")]
    pub(super) pipeline_tag: Option<String>,
    /// The commit the answer describes.
    #[serde(default)]
    sha: Option<String>,
    #[serde(default)]
    gated: Option<Gated>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    card_data: Option<CardData>,
    #[serde(default)]
    siblings: Vec<Sibling>,
    /// What the hub read from the repository's GGUF header (`gguf.architecture`).
    #[serde(default)]
    gguf: Option<HubGguf>,
}

/// The part of the hub's own reading of a GGUF repository this client keeps.
#[derive(Debug, Deserialize)]
struct HubGguf {
    #[serde(default)]
    architecture: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CardData {
    #[serde(default)]
    license: Option<LicenceField>,
    /// The name an author gives a licence that is `other`.
    #[serde(default)]
    license_name: Option<String>,
    /// The URL an author links a licence that is `other` to. Read as the fact that the card points
    /// at a licence and states no word for it: the link is never quoted and never followed.
    #[serde(default)]
    license_link: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Sibling {
    rfilename: String,
    #[serde(default)]
    size: Option<u64>,
    /// The git object id of the file, which the hub lists for every file.
    #[serde(default, rename = "blobId")]
    blob_id: Option<String>,
    #[serde(default)]
    lfs: Option<PublishedLfs>,
}

#[derive(Debug, Deserialize)]
struct PublishedLfs {
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

impl RepoInfo {
    /// Fetch the published file list, revision and card metadata for a validated repository ID.
    pub(super) fn read(hub: &Hub, repo: &str) -> Result<Self, HfError> {
        let query = [
            ("blobs", "true".to_owned()),
            ("file_sizes", "true".to_owned()),
        ];
        hub.json(&Endpoint::info_path(repo), &query)
            .map_err(|error| not_the_repo(error, repo))
    }

    /// The licence the author recorded: the card's `license` first, then a `license:<word>` tag. A
    /// tag that states a word answers for a card whose `other` states only a link: both are the
    /// author's own statement on the same card.
    fn licence(&self) -> CardLicence {
        let card = self.card_data.as_ref();
        let (name, link) = (
            card.and_then(|card| card.license_name.as_deref()),
            card.and_then(|card| card.license_link.as_deref()),
        );
        let stated = card
            .and_then(|card| card.license.as_ref())
            .map(|field| licence_of_field(field, name, link))
            .unwrap_or_default();
        if stated.is_stated() {
            return stated;
        }
        licence_of_tags(&self.tags)
            .map(CardLicence::Stated)
            .unwrap_or(stated)
    }

    /// The commit the answer names, when it is a commit id.
    fn revision(&self) -> Option<String> {
        self.sha
            .as_deref()
            .filter(|sha| {
                (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())
            })
            .map(str::to_ascii_lowercase)
    }

    /// The single-file models a download accepts, in the shape this client publishes: smallest first.
    fn model_files(&self) -> Vec<HubFile> {
        let mut files = self
            .siblings
            .iter()
            .filter(|sibling| is_downloadable_file(&sibling.rfilename))
            .filter_map(Sibling::as_hub_file)
            .collect::<Vec<_>>();
        // A draft head is a helper beside the model it drafts for. A repository whose only
        // models name themselves drafts holds a small model of its own (`…-DRAFT-0.6B…`), which
        // runs by itself: its files are the models. The parts of a split model are a model too:
        // a repository of split models and an MTP head beside them (Unsloth's) keeps the head a
        // helper, never the "file chosen by size".
        if !files
            .iter()
            .any(|file| matches!(file.role, FileRole::Model | FileRole::Shard))
        {
            for file in files
                .iter_mut()
                .filter(|file| file.role == FileRole::Helper && names_a_draft(&file.path))
            {
                file.role = FileRole::Model;
            }
        }
        files.sort_by_key(|file| (file.bytes, file.path.clone()));
        files
    }

    /// The released model folder the repository is, when its files say so (`model_folder`).
    fn model_folder(&self) -> Option<ModelFolder> {
        let entries: Vec<Entry<'_>> = self
            .siblings
            .iter()
            .filter_map(|sibling| {
                Some(Entry {
                    path: sibling.rfilename.as_str(),
                    bytes: sibling.bytes()?,
                    proof: sibling.proof(),
                })
            })
            .collect();
        model_folder::recognise(&entries, self.revision().as_deref())
    }

    /// The files of the model folder, as the hub lists them. A small one is kept in git and has no
    /// published SHA-256 (`sha256: None`): only a caller that states the digest downloads it.
    fn folder_files(&self) -> Vec<HubFile> {
        self.siblings
            .iter()
            .filter(|sibling| {
                is_folder_file(&sibling.rfilename)
                    || sibling.rfilename == crate::backends::strata_qwen4::MTP_FILE
            })
            .filter_map(Sibling::as_hub_file)
            .collect()
    }
}

impl Sibling {
    /// What the listing proves of the file's bytes: the SHA-256 the hub publishes for a file in
    /// LFS, or the git object id of a file it keeps in git. A file with an `lfs` entry is never
    /// taken on its object id: that is the id of the pointer, not of the bytes.
    fn proof(&self) -> Proof {
        match &self.lfs {
            Some(lfs) => lfs
                .sha256
                .as_deref()
                .map(str::to_ascii_lowercase)
                .filter(|digest| is_sha256_hex(digest))
                .map_or(Proof::Nothing, Proof::Sha256),
            None => self
                .blob_id
                .as_deref()
                .and_then(plain_object_id)
                .map_or(Proof::Nothing, Proof::GitObject),
        }
    }

    /// The size the hub states for the file, when it states one.
    fn bytes(&self) -> Option<u64> {
        self.size
            .or_else(|| self.lfs.as_ref().and_then(|lfs| lfs.size))
    }

    /// One file of the answer. A size nobody states is not a file a fit can use, so it is skipped.
    /// A file above [`MAX_MODEL_BYTES`] is skipped for the same reason: this client will not write
    /// it, and a recommendation may not offer it.
    fn as_hub_file(&self) -> Option<HubFile> {
        let bytes = self.bytes()?;
        if bytes > MAX_MODEL_BYTES {
            return None;
        }
        Some(HubFile {
            path: self.rfilename.clone(),
            quant: quant_of(&self.rfilename).map(str::to_owned),
            role: role_of(&self.rfilename),
            bytes,
            sha256: self
                .lfs
                .as_ref()
                .and_then(|lfs| lfs.sha256.clone())
                .map(|digest| digest.to_ascii_lowercase())
                .filter(|digest| is_sha256_hex(digest)),
            parts: Vec::new(),
        })
    }
}

/// What a card states about its licence, as far as this client can show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum CardLicence {
    /// The author's word, in plain text: what a person reads before choosing a model.
    Stated(String),
    /// `other` with a `license_link` and no `license_name`: the card **points** at a licence and
    /// states no word for it. The link is not followed, and it is not the same sentence as a card
    /// that records nothing.
    LinkOnly,
    /// Nothing the card states in a form this client shows.
    #[default]
    Nothing,
}

impl CardLicence {
    /// The word a window shows, when the card states one.
    fn word(&self) -> Option<String> {
        match self {
            Self::Stated(word) => Some(word.clone()),
            Self::LinkOnly | Self::Nothing => None,
        }
    }

    /// Whether the card states a licence only as a link.
    fn is_link_only(&self) -> bool {
        matches!(self, Self::LinkOnly)
    }

    /// Whether the card states a word.
    fn is_stated(&self) -> bool {
        matches!(self, Self::Stated(_))
    }
}

/// The first licence a card field states, when it states one: a real word beats `other`-with-a-link,
/// which beats nothing. A tag has no name and no link to give an `other` one.
fn licence_of_field(field: &LicenceField, name: Option<&str>, link: Option<&str>) -> CardLicence {
    let words: &[String] = match field {
        LicenceField::One(word) => std::slice::from_ref(word),
        LicenceField::Many(words) => words,
    };
    let states = words
        .iter()
        .map(|word| licence_word(word, name, link))
        .collect::<Vec<_>>();
    states
        .iter()
        .find(|state| state.is_stated())
        .or_else(|| states.iter().find(|state| state.is_link_only()))
        .cloned()
        .unwrap_or(CardLicence::Nothing)
}

/// The licence a `license:<word>` tag states.
pub(super) fn licence_of_tags(tags: &[String]) -> Option<String> {
    tags.iter()
        .filter_map(|tag| tag.strip_prefix("license:"))
        .find_map(|word| licence_word(word, None, None).word())
}

/// One licence word of an author, as a message may carry it: plain, short, and a statement. An
/// empty word and `unknown` state nothing; `other` states something only with the name the card
/// gives it; anything else is the author's own word.
fn licence_word(word: &str, name: Option<&str>, link: Option<&str>) -> CardLicence {
    let word = plain_text(word, MAX_LICENCE_CHARS);
    let lower = word.to_ascii_lowercase();
    if lower.is_empty() || lower == "unknown" {
        return CardLicence::Nothing;
    }
    if lower == "other" {
        return named_licence(name, link);
    }
    CardLicence::Stated(word)
}

/// `other` states a licence only with the name the card gives it, and carries that name. A card
/// that names nothing and links to the licence has no word to show: that case is its own refusal,
/// and not "the card records no licence", which is false of it.
fn named_licence(name: Option<&str>, link: Option<&str>) -> CardLicence {
    match name
        .map(|name| plain_text(name, MAX_LICENCE_CHARS))
        .filter(|name| !name.is_empty())
    {
        Some(name) => CardLicence::Stated(format!("other: {name}")),
        None if link.is_some() => CardLicence::LinkOnly,
        None => CardLicence::Nothing,
    }
}

/// What a file is, as far as its name says. Names are the only signal the listing carries.
fn role_of(name: &str) -> FileRole {
    let lower = name.to_ascii_lowercase();
    if lower.contains("mmproj") {
        return FileRole::Projector;
    }
    if lower.contains("imatrix") {
        return FileRole::ImportanceMatrix;
    }
    if is_helper(&lower) {
        return FileRole::Helper;
    }
    if is_shard(&lower) {
        return FileRole::Shard;
    }
    FileRole::Model
}

/// Whether the file of a lowercase path names itself a draft head or a tokenizer: one of the words
/// of its name, cut at every mark that is no letter or digit, is a draft word ([`is_draft_word`]) or
/// `tokenizer`.
fn is_helper(lower: &str) -> bool {
    let file = lower.rsplit('/').next().unwrap_or(lower);
    file.ends_with("-lora.gguf")
        || file == "adapter_model.gguf"
        || file.starts_with("qwen4-35b-a3b-ple-")
        || file.starts_with("ple-qwen4-")
        || file.starts_with("dspark-")
        || file.starts_with("dflash2-")
        || file_words(lower).any(|word| is_draft_word(word) || word == "tokenizer")
}

/// Whether the file of `path` names itself a draft model (`mtp` or `draft`, as [`is_helper`] reads
/// the words): one that a repository of drafts alone offers as its models. An EAGLE head is not one:
/// it runs nothing by itself, wherever it is.
fn names_a_draft(path: &str) -> bool {
    file_words(&path.to_ascii_lowercase()).any(|word| matches!(word, "mtp" | "draft"))
}

/// A word of a file name that marks a draft head for speculative decoding: `mtp`, `draft`, or an
/// EAGLE head (`eagle`, `eagle3`: `eagle3-gpt-oss-20b-Q8_0.gguf` drafts for gpt-oss 20B).
fn is_draft_word(word: &str) -> bool {
    matches!(word, "mtp" | "draft")
        || word
            .strip_prefix("eagle")
            .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The words of the file name of a lowercase path, cut at every mark that is no letter or digit.
fn file_words(lower: &str) -> impl Iterator<Item = &str> {
    let file = lower.rsplit('/').next().unwrap_or(lower);
    file.split(|ch: char| !ch.is_ascii_alphanumeric())
}

/// Whether a lowercase name ends in the `-00001-of-00003.gguf` of a split model.
fn is_shard(lower: &str) -> bool {
    let Some(stem) = lower.strip_suffix(".gguf") else {
        return false;
    };
    let mut parts = stem.rsplit('-');
    let (Some(count), Some(of), Some(index)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    of == "of" && digits(count) && digits(index)
}

/// Whether `digest` is the shape of a SHA-256 as the hub writes it: 64 hex digits.
fn is_sha256_hex(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The quantisation a file name states: the last part of the name without its extension, split at
/// `-` and at `.`, when that part is a quantisation word — `Q4_K_M`, `IQ4_XS`, `Q8_0`, `BF16`,
/// `F16`. Both separators are read: `Widget-7B-Q4_K_M.gguf` and `widget-1.1b-chat.Q2_K.gguf` state
/// theirs. `None` for a name that states none (`model.gguf`, `Qwen3-4B`).
pub(super) fn quant_of(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".gguf").or(name.strip_suffix(".GGUF"))?;
    let tail = stem.rsplit(['-', '.']).next()?;
    quant_word(tail).then_some(tail)
}

/// Whether `word` is a quantisation: an optional `I` (the i-quants), a `Q`, and after it digits and
/// the underscore tiers (`4_K_M`, `8_0`, `2_K`); or one of the words an unquantised file states.
/// Every character is a letter, a digit or an underscore, the word carries a digit, and no tier is
/// empty.
fn quant_word(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    if UNQUANTISED.contains(&upper.as_str()) {
        return true;
    }
    let body = upper.strip_prefix('I').unwrap_or(&upper);
    let Some(rest) = body.strip_prefix('Q') else {
        return false;
    };
    let digits = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
    digits > 0
        && digits <= 3
        && !rest.starts_with('_')
        && !rest.ends_with('_')
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && rest.split('_').all(|tier| !tier.is_empty())
}
