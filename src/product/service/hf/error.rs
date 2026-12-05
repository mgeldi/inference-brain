//! Why one Hugging Face call failed, in words a window shows as it stands.
//!
//! Every variant is plain data: no `reqwest` error and no `serde_json` error is kept as a source,
//! because the text of both can carry a URL. The hub answers a `resolve` request with a **302 to a
//! signed CDN URL** whose query holds an access policy and a signature, and a request carries the
//! user's token in `Authorization`. Neither belongs in a message: `Unreachable`, `Status`,
//! `Malformed` and `Interrupted` name the **host**, the **status**, and the hub's own words, all
//! of which this client wrote, never a URL it was handed. `tests` in `hf/hub_tests.rs` plant a
//! canary token and scan every error text, so a variant that starts to carry a raw cause fails.
//!
//! The three `transparent` variants forward a cause that carries no secret: an operating-system
//! error, a name that is not a name, and the user's cancellation.

use crate::human;
use crate::ident::IdentError;
use crate::product::Cancelled;
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum HfError {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A repository, a file name or a digest is not in the form this client writes paths from.
    #[error(transparent)]
    Identifier(#[from] IdentError),
    #[error(transparent)]
    Cancelled(#[from] Cancelled),

    // ---- the guard on where a request goes
    /// The URL a request would go to is outside the rule: not HTTPS, or not a Hugging Face host.
    #[error("only the Hugging Face hosts over HTTPS may be contacted; `{target}` is not one")]
    OffEndpoint { target: String },
    /// The hub answered a redirect whose target is not a Hugging Face host. Nothing was sent
    /// there: the hop is judged before the request that would follow it.
    #[error(
        "the hub redirected to `{target}`, which is not a Hugging Face host; the transfer stopped"
    )]
    RedirectOffEndpoint { target: String },
    #[error("the hub redirected more than {limit} times for one request")]
    TooManyRedirects { limit: usize },

    // ---- the call itself
    /// The request did not complete: no connection, a stalled read, a dead peer. `host` is the
    /// host this client asked, and `detail` is the kind of failure in this client's words.
    #[error("cannot reach `{host}`: {detail}")]
    Unreachable { host: String, detail: String },
    /// The hub answered a status that is not a success. `words` is the hub's own explanation
    /// (`X-Error-Message`, else a short line of the body), never anything this client sent.
    #[error("the hub answered {status} for `{target}`: {words}")]
    Status {
        status: u16,
        target: String,
        words: String,
    },
    /// The body is not the shape this client reads. `detail` names the field path and the kind of
    /// mismatch; the bytes are not quoted, because a body can echo what was sent.
    #[error("the hub's answer is not the shape this client reads: {detail}")]
    Malformed { detail: String },
    /// An answer is bigger than the budget of an API reply, so it was not read.
    #[error("the hub sent more than {limit} bytes of answer, so it was not read")]
    AnswerTooLarge { limit: u64 },

    // ---- what the hub says about the repository
    #[error("repository `{repo}` is not on the hub (or is not readable without a token)")]
    RepoNotFound { repo: String },
    #[error("`{file}` is not a file of repository `{repo}`")]
    FileNotFound { repo: String, file: String },
    /// The repository asks for a token and the keyring has none. The words name the credential to
    /// store; no value is involved.
    #[error(
        "repository `{repo}` is gated: it is only served to an account that was given access, and \
         this program has no Hugging Face token to ask with. Store the credential \
         `huggingface-token` (Settings, Credentials) and start the download again."
    )]
    Gated { repo: String },
    /// No licence is recorded on the card. The download is refused, in words that say why.
    #[error(
        "repository `{repo}` records no licence on its card, so this program will not download it; \
         ask the author to state one, and choose a model whose licence is recorded"
    )]
    NoLicence { repo: String },
    /// The card states its licence as `other` and only links to it: the licence is somewhere, and
    /// there is no word for it, which is what a person reads before choosing a model. The link is
    /// not followed, and not quoted.
    #[error(
        "repository `{repo}` states its licence as `other` and links to it, and names no licence \
         on its card, so this program will not download it; ask the author to name the licence, \
         and choose a model whose licence is stated in words"
    )]
    LicenceLinkOnly { repo: String },
    /// The hub publishes no SHA-256 for the file, so there is nothing to verify the bytes against.
    #[error(
        "the hub publishes no SHA-256 for `{file}` of `{repo}`, so its bytes cannot be verified and \
         it is not downloaded"
    )]
    NoChecksum { repo: String, file: String },

    // ---- a model folder downloaded whole (`folder_plan`): every one refuses before a large byte
    /// The repository has a commit the page did not list: what was shown is not what would be
    /// downloaded.
    #[error(
        "`{repo}` has changed on the hub since it was listed; search again, then start the \
         download: nothing was downloaded"
    )]
    FolderRevisionMoved { repo: String },
    /// The listing names no commit, so no file can be asked at one and none can be checked.
    #[error(
        "the hub names no commit for `{repo}`, so its files cannot be checked: nothing was \
         downloaded"
    )]
    FolderNoCommit { repo: String },
    /// The folder lacks a file Edge0 needs.
    #[error("the folder `{repo}` lacks `{file}`, which Edge0 needs: nothing was downloaded")]
    FolderIncomplete { repo: String, file: String },
    /// The folder's `model.json` names a model the Edge0 this app sets up (the pinned list,
    /// `EDGE0_MODEL_NAMES`) does not run. The check is against that list, not against an Edge0 that
    /// may or may not be installed.
    #[error(
        "Edge0 as this app sets it up does not run the model `{name}` that `{repo}` states: \
         nothing was downloaded"
    )]
    FolderModelUnknown { repo: String, name: String },
    /// A file of the folder has no SHA-256 from the hub and cannot be held to its git object id
    /// either (a weights file, a file above the cap, a listing with no object id).
    #[error(
        "`{file}` of `{repo}` has no SHA-256 from the hub and cannot be checked another way, so it \
         is not downloaded: nothing was downloaded"
    )]
    FileUnverifiable { repo: String, file: String },
    /// The bytes of a file the hub keeps in git are not the file the listing describes: another
    /// git object id, or another length. `listed` and `found` say each in the same words.
    #[error(
        "`{file}` of `{repo}` did not arrive as the hub lists it (listed: {listed}; arrived: \
         {found}): nothing was written"
    )]
    GitObjectMismatch {
        repo: String,
        file: String,
        listed: String,
        found: String,
    },
    /// The disk that holds the models folder has less room than what is still to download and the
    /// margin a download leaves.
    #[error(
        "not enough disk space for `{repo}`: {} still to download, {} free: nothing was downloaded",
        human::bytes(*.need),
        human::bytes(*.free)
    )]
    FolderNoRoom { repo: String, need: u64, free: u64 },

    // ---- the shape of what a person asked for
    #[error("a search needs a word to search for")]
    QueryEmpty,
    #[error("a search query contains no control character")]
    QueryShape,
    #[error("a search query is at most {limit} characters long")]
    QueryTooLong { limit: usize },
    #[error("a SHA-256 digest is 64 hexadecimal digits")]
    DigestShape,
    /// The digest the hub publishes for this file is not the one the caller named. Nothing is
    /// asked for: the listing is read first, and the download starts only on the digest the hub
    /// itself states.
    #[error(
        "`{file}` of `{repo}` is published by the hub as SHA-256 {published}, and the caller named \
         {asked}: nothing was downloaded"
    )]
    DigestDisagreement {
        repo: String,
        file: String,
        published: String,
        asked: String,
    },

    // ---- the bytes
    #[error("`{file}` of `{repo}` is {bytes} bytes, above the {limit} byte safety limit")]
    TooLarge {
        repo: String,
        file: String,
        bytes: u64,
        limit: u64,
    },
    /// The size of the body does not agree with the size the hub published for the file.
    #[error(
        "the hub published {published} bytes for `{file}` and served {answered}; the transfer \
         stopped and the partial file was deleted"
    )]
    SizeDisagreement {
        file: String,
        published: u64,
        answered: u64,
    },
    /// The digest of what arrived is not the digest the hub published. The file is deleted before
    /// this is returned.
    #[error(
        "`{file}` arrived as SHA-256 {actual} and the hub published {expected}: the file was \
         deleted and nothing was written to the models folder"
    )]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },
    /// The connection ended before the body was complete, and the last rounds moved nothing. What
    /// arrived stays staged: the next download of the file continues from it.
    #[error(
        "the transfer of `{file}` ended early {attempts} times and was given up on; the bytes that \
         arrived are kept in staging, and starting the download again continues from them"
    )]
    Interrupted { file: String, attempts: usize },
    /// The disk that stages the file has less room than the rest of the file, the reserve and the
    /// bytes the **other** downloads of this service expect to write. Two files that each fit the
    /// disk do not both fit it.
    #[error(
        "`{file}` needs {} of free space in the staging folder: the {} still to come, {} kept \
         in reserve for everything else on that disk and {} of the downloads running now, and \
         {} is free; free some space, wait for the other downloads to end, and start the download \
         again",
        human::bytes(*.rest + *.reserve + *.pending),
        human::bytes(*.rest),
        human::bytes(*.reserve),
        human::bytes(*.pending),
        human::bytes(*.free)
    )]
    NotEnoughSpace {
        file: String,
        rest: u64,
        reserve: u64,
        pending: u64,
        free: u64,
    },
    /// The same file is being downloaded, by this service or by another one on the same folders.
    #[error(
        "`{file}` of `{repo}` is already being downloaded; wait for that download to end, or cancel \
         it, before starting another"
    )]
    AlreadyDownloading { repo: String, file: String },

    // ---- the door to the keyring and to the models folder
    /// The keyring **could not be asked** (locked, refused, no store). It is not read as "there is
    /// no token": a gated repository is reported as the store's refusal, in the store's words.
    #[error(
        "the credential `{name}` could not be read from the operating system's store: {detail}"
    )]
    CredentialUnreadable { name: String, detail: String },
    /// A name that would not stay inside the folder it is written to: refused before anything is
    /// asked for.
    #[error("`{name}` is not a name this client writes a path from: {detail}")]
    UnsafeName { name: String, detail: String },
    /// The models folder already holds that name. Refused **before** the hub is asked: a file the
    /// folder has is not fetched again, and nothing is staged for it.
    #[error(
        "the model file {} already exists; nothing was downloaded and nothing was overwritten",
        .path.display()
    )]
    TargetExists { path: PathBuf },
    #[error("the path {} already exists and does not hold the file with the requested checksum; nothing was overwritten", .path.display())]
    ExistingFileDiffers { path: PathBuf },
    /// The name was taken between the look at it and the move: the atomic guard of `publish_new`
    /// says so. The bytes that arrived and verified stay in staging, and the message says where.
    #[error(
        "the model file {} already exists; nothing was overwritten, and the verified download of \
         the same bytes is kept at {}",
        .path.display(),
        .staged.display()
    )]
    TargetTaken { path: PathBuf, staged: PathBuf },
    /// The full path of the model file is longer than this system opens a path: the bytes would
    /// arrive, verify, and the models folder could never take them. Refused before a byte is asked
    /// for. `chars` is what the system counts — UTF-16 code units on Windows.
    #[error(
        "the model file {} is {chars} characters, and Windows opens a path of at most {limit} of \
         them: nothing was downloaded; put the models folder higher in the filesystem, and start \
         the download again",
        .path.display()
    )]
    PathTooLong {
        path: PathBuf,
        chars: usize,
        limit: usize,
    },
    // ---- the row a download adds to the catalog (`register`)
    /// Every key from `key-2` to `key-9999` is taken too, so no key is free for the row. The file
    /// stays in the models folder; nothing was written to the catalog.
    #[error("no free model key was found for `{key}`: `{key}-2` to `{key}-9999` are all taken")]
    NoFreeKey { key: String },
    /// The key, as the daemon loads the catalogs, is another row than the download's: a row of the
    /// user catalog replaces the shared row of the same key as a whole. Refused before anything is
    /// written, because launching the key would run that other row and its file.
    #[error(
        "the model key `{key}` is another model's in the catalogs the daemon loads (a row of the \
         user catalog replaces a shared row of the same key as a whole), so it cannot name this \
         file"
    )]
    KeyIsAnotherRow { key: String },
    /// The bytes arrived and verified, and the models folder could not take them. They stay staged.
    #[error(
        "the verified model file could not be written to {}: {source}; it is kept at {}",
        .path.display(),
        .staged.display()
    )]
    PublishFailed {
        path: PathBuf,
        staged: PathBuf,
        source: io::Error,
    },
}

impl HfError {
    /// The body of a failed job that a refusal of a folder download carries beside its words: the
    /// code the window words it by, and the facts it fills the sentence with. `None` for every other
    /// error.
    pub(crate) fn folder_result(&self) -> Option<serde_json::Value> {
        use serde_json::json;
        Some(match self {
            Self::FolderRevisionMoved { .. } => json!({"error_code": "folder_revision_moved"}),
            Self::FolderNoCommit { .. } => json!({"error_code": "no_commit"}),
            Self::FolderIncomplete { file, .. } => {
                json!({"error_code": "incomplete", "file": file})
            }
            Self::FolderModelUnknown { name, .. } => {
                json!({"error_code": "folder_model_unknown", "name": name})
            }
            Self::FileUnverifiable { file, .. } => {
                json!({"error_code": "file_unverifiable", "file": file})
            }
            Self::GitObjectMismatch { file, .. } => {
                json!({"error_code": "git_object_mismatch", "file": file})
            }
            Self::FolderNoRoom { need, free, .. } => {
                json!({"error_code": "folder_no_room", "need": need, "free": free})
            }
            // The two refusals of a path this system cannot write: the one Windows-only door of
            // the plan (`MAX_PATH`) and a name that cannot become a path.
            Self::PathTooLong { chars, limit, .. } => {
                json!({"error_code": "path_too_long", "chars": chars, "limit": limit})
            }
            Self::UnsafeName { name, .. } => {
                json!({"error_code": "unsafe_name", "name": name})
            }
            _ => return None,
        })
    }
}
