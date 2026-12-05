//! The offer that sets up a model folder the Hugging Face tab listed: the setup chain's input
//! (`Resolved`) made from the files the plan stated (`FolderFile`: path, size, SHA-256), so that the
//! folder runs through the chain of the one-button pair unchanged: the engine first, then every file
//! with its digest, the row, the start.
//!
//! Start at [`resolved_for`]. For a repository a **shipped candidate** sets up, the offer is that
//! candidate with only its files and digests replaced by the plan's: its id, its label, its row's
//! arguments and its floor stay the curated ones. For any other repository the offer is plain: the
//! key is the repository's name in lower case (the catalog write numbers a taken key), the label the
//! repository's name, no arguments (the adapter's own defaults, `backends::edge0::steady_defaults`,
//! give such a row the options the shipped row states), and the engine's default context
//! ([`FOLDER_CONTEXT`]). Such an offer is made for one setup and never listed, ranked or kept.
//!
//! **The picture reader** of the folder is the one the plan lists among its files (the
//! `mmproj…gguf` the plan made a member): it is downloaded and verified with the other files, and
//! the offer pins it (`Offer::projector`, in the folder's own repository) so that the chain's images
//! step switches images on once the row is written, exactly as for the one-button pair of a
//! candidate that pins a reader. A plan with no reader (a folder of an older revision) pins none.
//!
//! The plan is the hub's own listing read once: nothing here asks the hub or the disk.

use super::candidate::{CandidateExtra, CandidateHeader, CandidateProjector};
use super::chain::{SetupDone, SetupResult};
use super::curation::Curation;
use super::offer::Offer;
use super::setup::Resolved;
use super::types::{PlacementKind, QualityTier};
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::FitRule;
use crate::product::ProductError;
use crate::product::vision::{ReaderFile, choose, is_reader_name, prefer_of};
use serde::Serialize;

/// The memory (context) the folder's row is set up with, in tokens: `edge0-infer`'s own default,
/// which the shipped row states too.
pub(crate) const FOLDER_CONTEXT: u32 = 131_072;

/// One file of the folder as the plan stated it: its path in the repository, its size and the
/// SHA-256 the download is checked against (the hub's for a large file, derived from the bytes of a
/// file the hub keeps in git, whose git object id was checked first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderFile {
    pub(crate) path: String,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

/// The setup of the folder `files` of `repo`, under `licence`; `shipped` is the candidate that
/// sets up this repository, when there is one. `None` when the files do not hold the folder's
/// weights file (the plan has refused such a folder before).
pub(crate) fn resolved_for(
    repo: &str,
    licence: &str,
    files: &[FolderFile],
    shipped: Option<&Offer>,
) -> Option<Resolved> {
    let weights = shipped.map_or_else(weights_file, |offer| offer.file.clone());
    let main = files.iter().find(|file| file.path == weights)?;
    let mut offer = shipped
        .cloned()
        .unwrap_or_else(|| plain_offer(repo, licence, &weights));
    offer.size_bytes = Some(main.bytes);
    offer.sha256 = Some(main.sha256.clone());
    offer.extra = files
        .iter()
        .filter(|file| file.path != weights)
        .map(|file| CandidateExtra {
            file: file.path.clone(),
            size_bytes: file.bytes,
            sha256: file.sha256.clone(),
        })
        .collect();
    offer.projector = reader_of(files);
    Some(Resolved {
        context: offer.context,
        placement: PlacementKind::Card,
        size_bytes: main.bytes,
        sha256: main.sha256.clone(),
        offer,
    })
}

/// The picture reader among the plan's files, as the offer pins it: the one the engine's quant
/// words choose, in the folder's own repository.
fn reader_of(files: &[FolderFile]) -> Option<CandidateProjector> {
    let readers: Vec<ReaderFile> = files
        .iter()
        .filter(|file| is_reader_name(file.path.rsplit('/').next().unwrap_or(&file.path)))
        .map(|file| ReaderFile {
            path: file.path.clone(),
            bytes: file.bytes,
        })
        .collect();
    let prefer = prefer_of(BackendKind::Edge0.capabilities().vision).unwrap_or(&[]);
    let chosen = choose(&readers, prefer)?;
    let file = files.iter().find(|file| file.path == chosen.path)?;
    Some(CandidateProjector {
        repo: None,
        file: file.path.clone(),
        size_bytes: file.bytes,
        sha256: file.sha256.clone(),
    })
}

/// The file that names the folder: the engine's expert file (`experts.bin`).
fn weights_file() -> String {
    match BackendKind::Edge0.capabilities().fit {
        FitRule::Folder(rule) => rule.expert_file.to_owned(),
        _ => "experts.bin".to_owned(),
    }
}

/// The offer of a folder no shipped candidate sets up: nothing but what the listing and the
/// engine's defaults say.
fn plain_offer(repo: &str, licence: &str, weights: &str) -> Offer {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    Offer {
        min_engine_version: None,
        id: name.to_ascii_lowercase(),
        label: name.to_owned(),
        summary: String::new(),
        summary_de: String::new(),
        backend: BackendKind::Edge0,
        quality: QualityTier::Good,
        purposes: Vec::new(),
        context: FOLDER_CONTEXT,
        min_context: FOLDER_CONTEXT,
        repo: repo.to_owned(),
        file: weights.to_owned(),
        quant: String::new(),
        licence: licence.to_owned(),
        size_bytes: None,
        sha256: None,
        projector: None,
        header: CandidateHeader::default(),
        extra: Vec::new(),
        prepare: Vec::new(),
        row_args: Vec::new(),
        floor: None,
        low_ram: None,
        curation: Curation::default(),
    }
}

/// What a folder setup that ended well reports: the chain's own result and the files of the
/// repository the folder did not take.
#[derive(Serialize)]
struct FolderDone {
    #[serde(flatten)]
    done: SetupDone,
    left_out: Vec<String>,
}

/// `result` of the chain, with `left_out` (the files of the repository the folder's download left
/// out) added to its value when there are any. A failure, and a result that is not the chain's, stay
/// as they are.
pub(crate) fn with_left_out(result: SetupResult, left_out: Vec<String>) -> SetupResult {
    if left_out.is_empty() {
        return result;
    }
    let (value, words) = result?;
    let Ok(done) = serde_json::from_value::<SetupDone>(value.clone()) else {
        return Ok((value, words));
    };
    let value = serde_json::to_value(FolderDone { done, left_out }).map_err(ProductError::Json)?;
    Ok((value, words))
}
