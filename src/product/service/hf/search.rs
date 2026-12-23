//! The search a person starts: one query, the repositories that answer it, and for each of them
//! the files the hub publishes and the quant this machine fits.
//!
//! A full repository ID opens that repository directly, including native engine model files.
//! The hub's keyword search answers with repositories, not with weights: `GET /api/models` once
//! for the format of each engine (`gguf`, `strata`, `basalt`, `ninfer`), ordered by what is trending. Each hit is then asked for its files — the one call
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
    /// `feature-extraction`): a model no engine here chats with. `None` for every other task, a new
    /// one included: the engine decides about a model, not the hub's word for it.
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
        hits_of(&hub, &query)?
            .into_iter()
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
        .filter(|tag| NO_TEXT_TASKS.contains(&tag.as_str()));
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

/// The hub's tasks of a model that does not answer in text, which no engine here chats with. The
/// list names what is ruled out, so a task the hub adds later rules nothing out.
const NO_TEXT_TASKS: [&str; 22] = [
    "audio-classification",
    "audio-to-audio",
    "automatic-speech-recognition",
    "depth-estimation",
    "feature-extraction",
    "fill-mask",
    "image-classification",
    "image-feature-extraction",
    "image-segmentation",
    "image-to-3d",
    "image-to-image",
    "image-to-video",
    "object-detection",
    "sentence-similarity",
    "text-classification",
    "text-ranking",
    "text-to-3d",
    "text-to-audio",
    "text-to-image",
    "text-to-speech",
    "text-to-video",
    "token-classification",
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
    /// How much the hub sees a repository asked for right now: what its own search is ordered by.
    #[serde(default)]
    trending_score: f64,
}

/// The tags the hub files the formats of the engines here under. A repository may carry one only:
/// a `.strata` or a `.basalt` pack is no GGUF.
const FORMAT_TAGS: [&str; 4] = ["gguf", "strata", "basalt", "ninfer"];

/// The formats a query is searched in: the ones it names, or every one.
fn formats_of(query: &str) -> Vec<&'static str> {
    let query = query.to_ascii_lowercase();
    let named: Vec<_> = (FORMAT_TAGS.into_iter())
        .filter(|tag| query.contains(tag))
        .collect();
    if named.is_empty() {
        FORMAT_TAGS.to_vec()
    } else {
        named
    }
}

/// The repositories of a keyword search: the leading ones of each format in turn, so that the many
/// GGUF files of a model do not push out the one pack made for an engine, and then in the hub's
/// own order over all of them.
fn hits_of(hub: &Hub, query: &str) -> Result<Vec<HubHit>, ProductError> {
    let formats = formats_of(query)
        .into_iter()
        .map(|tag| hub.json(Endpoint::search_path(), &search_query(query, tag)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(merged(formats))
}

/// The order of [`hits_of`]; a name that is no repository, and a second mention, is dropped.
fn merged(formats: Vec<Vec<HubHit>>) -> Vec<HubHit> {
    let mut formats: Vec<_> = (formats.into_iter())
        .map(|hits| hits.into_iter().filter(|hit| is_repository(&hit.id)))
        .collect();
    let mut found: Vec<HubHit> = Vec::new();
    while found.len() < MAX_SEARCH_REPOS {
        let before = found.len();
        for format in &mut formats {
            let new = format.find(|hit| !found.iter().any(|known| known.id == hit.id));
            found.extend(new);
        }
        if found.len() == before {
            break;
        }
    }
    found.truncate(MAX_SEARCH_REPOS);
    found.sort_by(|left, right| right.trending_score.total_cmp(&left.trending_score));
    found
}

/// One search of the hub in one format, by what is asked for now: a model of this week has no
/// downloads to be sorted by yet.
fn search_query(query: &str, tag: &'static str) -> Vec<(&'static str, String)> {
    vec![
        ("search", query.to_owned()),
        ("filter", tag.to_owned()),
        ("sort", "trendingScore".to_owned()),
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

#[cfg(test)]
mod tests {
    use super::{HubHit, MAX_SEARCH_REPOS, formats_of, merged};

    fn hit(id: &str, trending_score: f64) -> HubHit {
        HubHit {
            id: id.to_owned(),
            trending_score,
            ..HubHit::default()
        }
    }

    #[test]
    fn the_one_pack_of_an_engine_is_listed_beside_many_gguf_repositories() {
        let gguf = (0..20).map(|at| hit(&format!("acme/widget-{at}-gguf"), f64::from(90 - at)));
        let strata = vec![
            hit("engine/widget-strata", 40.0),
            hit("not a repository", 99.0),
        ];
        let basalt = vec![
            hit("acme/widget-0-gguf", 90.0),
            hit("maker/widget-basalt", 200.0),
        ];
        let found = merged(vec![gguf.collect(), strata, basalt, Vec::new()]);
        let names: Vec<_> = found.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(names.len(), MAX_SEARCH_REPOS);
        assert_eq!(names[..2], ["maker/widget-basalt", "acme/widget-0-gguf"]);
        assert_eq!(names.last(), Some(&"engine/widget-strata"));
    }

    #[test]
    fn a_query_that_names_a_format_asks_for_that_one() {
        assert_eq!(formats_of("Gemma 4 Basalt"), ["basalt"]);
        assert_eq!(formats_of("gemma 4").len(), 4);
    }
}
