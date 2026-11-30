//! The search a person starts: one query, the repositories that answer it, and for each of them
//! the files the hub publishes and the quant this machine fits.
//!
//! A full repository ID opens that repository directly, including native engine model files.
//! The hub's keyword search answers with repositories, not with weights: `GET /api/models` with `gguf` as
//! the filter, ordered by what people download. Each hit is then asked for its files — the one call
//! `files` describes — because the licence, the size of a quant and the SHA-256 the hub publishes
//! for a file are only in the repository's own answer. A hit that will not answer (a gated
//! repository, one that went away between the two calls) is **kept in the listing** with what the
//! search itself said about it, and its refusal as a note: a window that shows six of eight is
//! better served by a page that says which two it could not read than by a search that fails.
//!
//! A full ID must pass the same owner and repository checks as a download before it forms a path.
//! A keyword goes through the request's query encoding. A hit whose id is not a repository name
//! (`owner/name` of the characters a download accepts) is dropped: the id becomes a path of the
//! next request, and the hub's answer is not trusted to keep a path out of it. Nothing is written
//! to disk here, and no token is needed to search: a keyring that cannot be read is a note on the
//! answer, not a failure of it.

use super::Endpoint;
use super::download::is_repository;
use super::files::{
    FitBudget, Gated, HubFile, QuantFit, RepoFiles, RepoInfo, budget_of, licence_of_tags,
};
use super::folder_disk;
use super::model_folder::ModelFolder;
use super::text::plain_text;
use super::{HfError, Hub, MAX_LISTED_FILES, MAX_QUERY_BYTES, MAX_SEARCH_REPOS, TOKEN_CREDENTIAL};
use crate::product::jobs::JobHandle;
use crate::product::service::actions::ActionResult;
use crate::product::types::{HardwareInventory, JobStage};
use crate::product::{ProductError, ProductPaths, ProductService};
use serde::{Deserialize, Serialize};

/// One repository, as the search answers it.
#[derive(Clone, Debug, Serialize)]
pub(super) struct RepoHit {
    /// `owner/name`, as the hub names it.
    pub(super) repo: String,
    /// What the hub reports for it.
    pub(super) downloads: u64,
    pub(super) likes: u64,
    /// Whether serving its files asks for an account that was given access.
    pub(super) gated: bool,
    /// The licence its card records, when one is recorded.
    pub(super) licence: Option<String>,
    /// Its GGUF files, smallest first, at most [`MAX_LISTED_FILES`] of them. The fit read them all.
    /// Empty when the repository would not answer, and for a repository that is one model folder
    /// (`model_folder`): its GGUF files are parts of that folder, no quants of a model.
    pub(super) files: Vec<HubFile>,
    /// The quant this machine fits, with the reason. `None` when the machine states no memory, when
    /// the repository's files could not be read, and for a model folder, which no quant is chosen from.
    pub(super) fit: Option<QuantFit>,
    /// The repository is one released model folder (Edge0's), listed as such: no file to pick, the
    /// size of the whole folder, and the shipped setup entry for it where there is one. `None` for
    /// every other repository.
    pub(super) model_folder: Option<ModelFolder>,
    /// What the hub said when the repository would not answer, in its words, on one line.
    pub(super) note: Option<String>,
    /// The task the hub files it under when that is not generating text (`text-to-speech`,
    /// `feature-extraction`): a model no engine here chats with. `None` for a text model and for one
    /// the hub files under no task, which is most GGUF repositories.
    pub(super) task: Option<String>,
    /// The model architecture the hub read from the repository's GGUF header (`qwen4exp`), when it
    /// states one: a window judges an engine that runs only some architectures by it before a download.
    pub(super) architecture: Option<String>,
}

/// A whole search answer, as a window reads it.
#[derive(Clone, Debug, Serialize)]
pub(super) struct SearchHits {
    /// The query, as it was accepted.
    pub(super) query: String,
    /// The repositories, in the hub's own order.
    pub(super) repos: Vec<RepoHit>,
    /// The credential a person stores to read a gated repository, named in the listing so a window
    /// can say what to do about one without inventing the words.
    pub(super) token_credential: String,
    /// What a window says about the token when the keyring could not be read, or `None`.
    pub(super) token_note: Option<String>,
}

/// The search of `ProductAction::SearchModels`: the hub, the repositories, and the fit of each for
/// this machine.
pub(in crate::product::service) fn search_models(
    service: &ProductService,
    query: &str,
    job: &JobHandle,
) -> ActionResult {
    let query = accepted_query(query)?;
    let snapshot = service.snapshot();
    let hub = Hub::open(&service.inner.keyring, &service.inner.hf_endpoint)
        .map_err(ProductError::from)?
        .for_job(job);
    job.running(
        JobStage::Preflight,
        format!("Searching Hugging Face for `{query}`"),
    );
    let budget = budget_of(&snapshot.hardware);
    let here = Here {
        budget: budget.as_ref(),
        hardware: &snapshot.hardware,
        paths: &service.inner.paths,
    };
    let repos = if is_repository(&query) {
        let info = RepoInfo::read(&hub, &query)?;
        let files = RepoFiles::from_info(&query, &info);
        let hit = HubHit {
            id: query.clone(),
            downloads: info.downloads,
            likes: info.likes,
            pipeline_tag: info.pipeline_tag,
            ..HubHit::default()
        };
        vec![present(hit, files, None, &hub, &here)]
    } else {
        hub.json::<Vec<HubHit>>(Endpoint::search_path(), &search_query(&query))?
            .into_iter()
            .filter(|hit| is_repository(&hit.id))
            .take(MAX_SEARCH_REPOS)
            .map(|hit| one(hit, &hub, &here))
            .collect::<Result<Vec<_>, _>>()?
    };
    let listed = repos.len();
    let answer = SearchHits {
        query,
        repos,
        token_credential: TOKEN_CREDENTIAL.to_owned(),
        token_note: hub.token_note(),
    };
    Ok((
        serde_json::to_value(answer).map_err(ProductError::Json)?,
        format!("Searched Hugging Face: {listed} repositories listed; nothing was downloaded"),
    ))
}

/// What a search knows of this PC besides the hub: its hardware, and where the models folder is.
struct Here<'a> {
    budget: Option<&'a FitBudget>,
    hardware: &'a HardwareInventory,
    paths: &'a ProductPaths,
}

/// One repository of a search, asked for its files. The search's own words about it are kept when
/// its files will not be read, and the refusal becomes the note the window shows.
/// A cancelled search ends; every other refusal of one repository stays a note.
fn one(hit: HubHit, hub: &Hub, here: &Here<'_>) -> Result<RepoHit, ProductError> {
    let (files, note) = match RepoFiles::list(hub, &hit.id) {
        Ok(files) => (files, None),
        Err(error @ HfError::Cancelled(_)) => return Err(ProductError::from(error)),
        Err(error) => (
            RepoFiles {
                repo: hit.id.clone(),
                gated: hit.gated.as_ref().is_some_and(Gated::is_gated),
                licence: licence_of_tags(&hit.tags),
                // The search's own tags state a word or none; a link is only in the repository's
                // card, which is the call that failed.
                licence_link_only: false,
                revision: None,
                files: Vec::new(),
                folder: Vec::new(),
                model_folder: None,
                architecture: None,
            },
            Some(words_of(&error)),
        ),
    };
    Ok(present(hit, files, note, hub, here))
}

fn present(
    hit: HubHit,
    mut files: RepoFiles,
    note: Option<String>,
    hub: &Hub,
    here: &Here<'_>,
) -> RepoHit {
    // A model folder holds GGUF files that are parts of it: no quant is chosen from them, and none
    // is listed.
    let folder = files.model_folder.take().map(|folder| {
        let disk = folder_disk::look(hub.endpoint(), here.paths, &hit.id, &folder.members);
        folder.placed(&hit.id, here.hardware, &disk)
    });
    let fit = here
        .budget
        .filter(|_| {
            folder.is_none()
                && !files
                    .files
                    .iter()
                    .any(|file| super::download::native_model(&file.path))
        })
        .map(|budget| files.fit(budget));
    let task = hit
        .pipeline_tag
        .filter(|tag| !TEXT_TASKS.contains(&tag.as_str()));
    let mut listed = if folder.is_some() {
        Vec::new()
    } else {
        files.files
    };
    listed.truncate(MAX_LISTED_FILES);
    RepoHit {
        repo: hit.id,
        downloads: hit.downloads,
        likes: hit.likes,
        gated: files.gated,
        licence: files.licence,
        files: listed,
        fit,
        model_folder: folder,
        note,
        task,
        architecture: files.architecture,
    }
}

/// The hub's tasks of a model that answers in text, the only kind the engines here serve.
const TEXT_TASKS: [&str; 4] = [
    "text-generation",
    "text2text-generation",
    "image-text-to-text",
    "conversational",
];

/// The hub's search answer for one repository, in the fields this client reads.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubHit {
    id: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    likes: u64,
    #[serde(default)]
    gated: Option<super::files::Gated>,
    #[serde(default)]
    tags: Vec<String>,
    /// The hub's task of the model; the hub writes this one key in snake case.
    #[serde(default, rename = "pipeline_tag")]
    pipeline_tag: Option<String>,
}

/// Keyword searches use the GGUF tag by default and the Basalt tag when named.
fn search_query(query: &str) -> Vec<(&'static str, String)> {
    let tag = if query.to_ascii_lowercase().contains("basalt") {
        "basalt"
    } else {
        "gguf"
    };
    vec![
        ("search", query.to_owned()),
        ("filter", tag.to_owned()),
        ("sort", "downloads".to_owned()),
        ("direction", "-1".to_owned()),
        ("full", "true".to_owned()),
        ("limit", MAX_SEARCH_REPOS.to_string()),
    ]
}

/// The query as it is accepted: trimmed, not empty, without a control character, and short. A long
/// query is refused with words a person can act on, not cut down.
fn accepted_query(query: &str) -> Result<String, ProductError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(ProductError::from(HfError::QueryEmpty));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ProductError::from(HfError::QueryShape));
    }
    if trimmed.len() > MAX_QUERY_BYTES {
        return Err(ProductError::from(HfError::QueryTooLong {
            limit: MAX_QUERY_BYTES,
        }));
    }
    Ok(trimmed.to_owned())
}

/// The words of a refusal, as a listing carries them: one short line, and never a URL.
fn words_of(error: &HfError) -> String {
    plain_text(&error.to_string(), 200)
}
