//! The Hugging Face GGUF client: the hub calls the product service makes on a person's behalf
//! — search, the files of a repository with quant, size, licence and the checksum
//! the hub publishes, and a download that reports progress, can be cancelled and resumes a
//! connection that dropped.
//!
//! Only three things are called from outside `service`: `search_models` and `download_model` (the
//! two `ProductAction`s) and `download_model`'s helper `RepoFiles::list`, which both of them
//! consult; the plan of a model folder (`folder_plan::plan`) is the service's own, made in the job
//! of the folder setup (`service::folder_setup`) and followed by the setup chain, which downloads
//! each file through `download_model`. Start at `search::search_models` and
//! `download::download_model`; the plumbing every hub
//! call shares — where a request may go, the token door, the redirect rule, the words of a refusal
//! — is here, in `Hub`.
//!
//! # The guard, which no call steps round
//!
//! The hub answers a `resolve` request with a **302 to a signed CDN URL**: the query of that URL is
//! an access policy, a signature and an expiry. The client therefore does not let `reqwest` follow
//! redirects. `Hub::get` takes each hop in hand and judges it against [`Endpoint::allows`] — HTTPS
//! and a Hugging Face host, and nothing else — before a byte is sent there. A hop to any other host
//! ends the call with [`HfError::RedirectOffEndpoint`] and sends **no request** to it.
//!
//! The token is the credential `huggingface-token` (AD-3: read in Rust, never in the window). It is
//! read from the keyring the service was opened with, sent only as `Authorization: Bearer` to the
//! hub's **own origin** (`https://huggingface.co`), and kept in [`HfToken`], which prints nothing of
//! it and zeroes it on drop. A hop to any other host — the CDN a `resolve` is redirected to
//! included — is asked without it: the signed URL carries its own authorisation, and a token that
//! can write must not be handed to an edge server. It
//! reaches no error text, no log line and no job message: a refusal names the **host, the status
//! and the hub's own words**, and the words pass through [`Hub::error_words`], which replaces the
//! token value wherever it turns up (a hub that echoes a request header, for instance). An
//! [`HfError`] keeps no `reqwest` and no `serde_json` cause for the same reason: the text of both
//! carries URLs.
//!
//! A keyring that **could not be asked** (locked, refused, absent store) is not read as "there is
//! no token": [`read_token`] tells the store's refusal from its own "no such item". A public search
//! or download goes ahead without a token either way, and says in a note that the store could not
//! be read; a repository the hub reports as gated is refused with the store's own words, never with
//! "store a token" when one is stored and unreadable.
//!
//! No lock of the service is held here: a call never holds the service's `operation_lock`, and the
//! network is not under any lock. The registry of running downloads (`claim::Downloads`) is locked
//! for one insert or one remove, and the exclusive lock of a download is on its staged file, not on
//! a mutex. The caller's job handle reports progress and is polled for cancellation: between two
//! hops, between two reads of an answer, between two chunks of a body and while a file is checked.

use crate::credentials::{CredentialError, Keyring};
use crate::http_lite::is_loopback_host;
use crate::product::Cancelled;
use crate::product::jobs::JobHandle;
use serde::de::DeserializeOwned;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

// The parts of the client are visible to `service`, which calls them by name; the error type is
// re-exported for `product`, the way the other module errors of the product are.
mod answer;
mod claim;
pub(super) mod discard;
pub(super) mod download;
mod error;
pub(super) mod files;
mod folder_disk;
pub(super) mod folder_plan;
mod git_blob;
mod model_folder;
pub(super) mod projector;
mod publish;
mod register;
pub(super) mod search;
mod splits;
mod text;
mod transfer;

pub(super) use claim::Downloads;
/// The free space a download leaves on its disk, which the pair recommendation keeps too.
pub(crate) use download::{
    SPACE_MARGIN_BYTES, is_folder_file, is_repo_path, model_target, staged_part,
    verify_reviewed_shards,
};
pub use error::HfError;
pub(super) use register::write_numbered;

/// The credential the optional Hugging Face token lives in. The window stores it through the
/// product's own credential action; only this module reads its value, and the Settings screen asks
/// the store only whether it is there (`desktop::credentials`).
pub(crate) const TOKEN_CREDENTIAL: &str = "huggingface-token";

/// The hub's API host, and the short host its CDN signs a download URL on. Every subdomain of
/// either is the hub's own (`cdn-lfs.huggingface.co`, `us.aws.cdn.hf.co`, `cas-bridge.xethub.hf.co`
/// …), and a name that merely *ends* with one of them is not: the test is on a dot boundary.
const HUB_HOSTS: [&str; 2] = ["huggingface.co", "hf.co"];

/// Where the hub's API is: the only base a production call is built on.
const HUB_BASE: &str = "https://huggingface.co";

/// How many repositories one search lists, each with its files: the window shows a page, and every
/// repository listed is one more request for its files.
const MAX_SEARCH_REPOS: usize = 12;

/// The budget of one API answer: a repository's listing, in bytes. It guards against an answer that
/// is not an answer, and it is not a limit on what the hub publishes.
const MAX_PAGE_BYTES: u64 = 8 * 1024 * 1024;

/// The largest model file this client writes, checked against the size the hub publishes and again
/// against every byte that arrives.
pub(super) const MAX_MODEL_BYTES: u64 = 200 * 1024 * 1024 * 1024;

/// How long a connection may take to open.
const CONNECT_DEADLINE: Duration = Duration::from_secs(20);

/// The pause before the second round of a transfer on the hub; each further round doubles it.
const RETRY_PAUSE: Duration = Duration::from_secs(2);

/// How long a whole API answer may take to arrive, beyond the stall deadline of each read.
const ANSWER_DEADLINE: Duration = Duration::from_secs(120);

/// How long one read of a body may stall. The blocking client applies the request timeout to
/// **each** read of the body, so this bounds a connection that stops answering and not a download
/// that answers slowly.
const STALL_DEADLINE: Duration = Duration::from_secs(60);

/// How many hops one request may follow, every one of them judged.
const MAX_REDIRECTS: usize = 5;

/// The most bytes of a refusal's body this client reads for its words.
const MAX_ERROR_WORDS_BYTES: usize = 4096;

/// The most characters of those words a message carries.
const MAX_ERROR_WORDS_CHARS: usize = 200;

/// The client's name at the hub, with this crate's version.
const USER_AGENT: &str = concat!("InferenceBrain/", env!("CARGO_PKG_VERSION"));

/// How many files of one repository a search lists. The fit and a download read all of them.
pub(super) const MAX_LISTED_FILES: usize = 200;

/// The longest search query this client sends, in bytes.
pub(super) const MAX_QUERY_BYTES: usize = 128;

/// Where the hub is, and which hosts a request built on it may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    /// The base every path is joined to: a scheme, a host, and no path.
    base: String,
    /// Whether this is the loopback endpoint a **test** builds: the only one plain HTTP answers, and
    /// the only one whose host is not the hub's. Every production endpoint is the hub, over HTTPS.
    loopback: bool,
    /// The pause before the second round of a transfer; each further round doubles it.
    retry_pause: Duration,
    /// The free space a **test** states instead of asking the filesystem.
    #[cfg(test)]
    free_bytes: Option<u64>,
}

impl Endpoint {
    /// The hub: HTTPS, and the Hugging Face hosts only.
    pub(super) fn hub() -> Self {
        Self {
            base: HUB_BASE.to_owned(),
            loopback: false,
            retry_pause: RETRY_PAUSE,
            #[cfg(test)]
            free_bytes: None,
        }
    }

    /// A hub standing on the loopback at `port`. Only a test builds this, and only the loopback
    /// answers it: it is how a test reads the guard and drives a transfer without the network, the
    /// way `product::archive`'s download tests call `download` with a loopback URL. Gated with the
    /// Unix tests, the only ones that stand a hub.
    #[cfg(all(test, unix))]
    pub(super) fn loopback(port: u16) -> Self {
        Self {
            base: format!("http://127.0.0.1:{port}"),
            loopback: true,
            retry_pause: Duration::ZERO,
            free_bytes: None,
        }
    }

    /// An endpoint on any `base`, with the **production** rule of the guard: a test builds a host
    /// here to show that the guard stops it, which is the same proof `archive`'s download test
    /// makes by calling `install` with a plain-HTTP plan (gated with the Unix tests).
    #[cfg(all(test, unix))]
    pub(super) fn for_test(base: &str) -> Self {
        Self {
            base: base.to_owned(),
            loopback: false,
            retry_pause: Duration::ZERO,
            free_bytes: None,
        }
    }

    /// This endpoint, with the free space a test states: the filesystem is not asked.
    #[cfg(all(test, unix))]
    pub(super) fn with_free_bytes(mut self, bytes: u64) -> Self {
        self.free_bytes = Some(bytes);
        self
    }

    /// Whether the token may travel to `url`: only its origin (scheme, host and port) is the hub's
    /// own. Every other host gets the request without it.
    fn carries_token(&self, url: &reqwest::Url) -> bool {
        reqwest::Url::parse(&self.base).is_ok_and(|base| base.origin() == url.origin())
    }

    /// How much room the filesystem holding `folder` has left.
    fn free_space(&self, folder: &Path) -> std::io::Result<u64> {
        #[cfg(test)]
        if let Some(bytes) = self.free_bytes {
            return Ok(bytes);
        }
        crate::platform::fs::free_bytes(folder)
    }

    /// The URL of `path` on this endpoint; `path` starts with `/`.
    fn url(&self, path: &str) -> Result<reqwest::Url, HfError> {
        let joined = format!("{}{}", self.base.trim_end_matches('/'), path);
        reqwest::Url::parse(&joined).map_err(|_| HfError::OffEndpoint {
            target: self.host_of(),
        })
    }

    /// Where a `Location` of a response sent from `from` points. An unparseable target is named as
    /// the shape it has (a path, a scheme), never by its bytes: a signed URL is an access grant.
    fn resolve(&self, from: &reqwest::Url, location: &str) -> Result<reqwest::Url, HfError> {
        from.join(location)
            .map_err(|_| HfError::RedirectOffEndpoint {
                target: if location.contains("://") {
                    "a redirect to another scheme".to_owned()
                } else {
                    "a redirect this client cannot read".to_owned()
                },
            })
    }

    /// Whether a request to `url` may be made: the scheme and the host are the ones this endpoint
    /// is allowed to use. A URL that carries user info is refused, and so is a port that is not the
    /// loopback test's: an endpoint's authority is its host.
    fn allows(&self, url: &reqwest::Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        match (self.loopback, url.scheme()) {
            // Every production request goes to the hub, over HTTPS, with no port and no authority.
            (false, "https") => url.port().is_none() && on_a_hub_host(&host),
            // Plain HTTP only ever answers the loopback hub a test stands, never the real one.
            (true, "http") => url.port().is_some() && is_loopback_host(&host),
            // A test hub's own redirect is HTTPS-shaped: it, too, stays on the loopback.
            (true, "https") => is_loopback_host(&host),
            (true, _) | (false, _) => false,
        }
    }

    /// What a refusal names: the host and the path of a URL, never its query (the query of a signed
    /// CDN URL is an access grant) and never a user info part.
    fn target(&self, url: &reqwest::Url) -> String {
        let host = url.host_str().unwrap_or("the hub");
        if url.path().is_empty() || url.path() == "/" {
            return host.to_owned();
        }
        format!("{host}{}", url.path())
    }

    /// The host of a URL, for a message that names where a call could not go.
    fn host_of(&self) -> String {
        reqwest::Url::parse(&self.base)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "the hub".to_owned())
    }

    /// The hub's own path for one repository's information and files.
    fn info_path(repo: &str) -> String {
        format!("/api/models/{repo}")
    }

    /// The hub's own path for one search.
    fn search_path() -> &'static str {
        "/api/models"
    }

    /// The hub's own path for the bytes of one file at one revision: the commit the listing named,
    /// so that a commit that lands between the listing and the bytes cannot change the file.
    fn resolve_path(repo: &str, revision: &str, file: &str) -> String {
        format!("/{repo}/resolve/{revision}/{file}")
    }
}

/// Whether `host` (lowercase, no trailing dot) is the hub's host or a subdomain of it.
fn on_a_hub_host(host: &str) -> bool {
    HUB_HOSTS
        .into_iter()
        .any(|apex| host == apex || host.ends_with(&format!(".{apex}")))
}

/// The token, kept so that nothing prints it. `Debug` is a redaction; dropping it overwrites the
/// bytes this type owns. The copy `reqwest` puts into the request's header map is not this type's,
/// and cannot be zeroed from here.
#[derive(PartialEq, Eq)]
pub(super) struct HfToken {
    value: String,
}

impl std::fmt::Debug for HfToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HfToken")
            .field("value", &"[redacted]")
            .finish()
    }
}

impl Drop for HfToken {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.value).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl HfToken {
    /// A token a test holds, so that the canary of a test is a token in every type's own sense.
    #[cfg(test)]
    fn for_test(value: &str) -> Self {
        Self {
            value: value.to_owned(),
        }
    }

    /// The value, for the one place that uses it: the header of a request to the hub's origin.
    fn secret(&self) -> &str {
        &self.value
    }
}

/// `text` with `token` replaced by a marker, for any words that came from the hub. A token shorter
/// than eight characters is not redacted: at that length a marker replaces ordinary words.
fn redact_text(text: &str, token: Option<&str>) -> String {
    match token.filter(|value| value.len() >= 8) {
        Some(token) => text.replace(token, "[token]"),
        None => text.to_owned(),
    }
}

/// The hub's token, read from the keyring a service was opened with.
///
/// `Ok(None)` is the store's own "there is no such credential". A store that **could not be asked**
/// is [`HfError::CredentialUnreadable`], never an empty answer: a locked keyring must not read as a
/// public world, and the refusal says what to do about it.
fn read_token(keyring: &Keyring) -> Result<Option<HfToken>, HfError> {
    let source = keyring.start();
    match source.read(TOKEN_CREDENTIAL) {
        Ok(value) => Ok(Some(HfToken { value })),
        Err(CredentialError::Missing { .. }) => Ok(None),
        Err(source) => Err(HfError::CredentialUnreadable {
            name: TOKEN_CREDENTIAL.to_owned(),
            detail: source.to_string(),
        }),
    }
}

/// One hub: the endpoint, the HTTP client, and the token the requests carry.
pub(super) struct Hub {
    endpoint: Endpoint,
    client: reqwest::blocking::Client,
    token: Option<HfToken>,
    /// Why the keyring could not be asked, in the store's words, when it could not. The hub is then
    /// asked without a token.
    unreadable: Option<String>,
    /// The job whose cancellation every hop and every read of an answer honours.
    job: Option<JobHandle>,
}

impl Hub {
    /// The hub the service's settings point at, with the token its keyring holds. A keyring that
    /// cannot be asked leaves the hub without a token and says why ([`Hub::token_note`]).
    pub(super) fn open(keyring: &Keyring, endpoint: &Endpoint) -> Result<Self, HfError> {
        let (token, unreadable) = match read_token(keyring) {
            Ok(token) => (token, None),
            Err(HfError::CredentialUnreadable { detail, .. }) => (None, Some(detail)),
            Err(other) => return Err(other),
        };
        Ok(Self {
            endpoint: endpoint.clone(),
            client: client()?,
            token,
            unreadable,
            job: None,
        })
    }

    /// This hub, stopping at the next hop or read once `job` is cancelled.
    pub(super) fn for_job(mut self, job: &JobHandle) -> Self {
        self.job = Some(job.clone());
        self
    }

    /// Whether the job this hub works for was cancelled.
    pub(super) fn cancelled(&self) -> bool {
        self.job.as_ref().is_some_and(JobHandle::is_cancelled)
    }

    /// The note a keyring that could not be read leaves on a call that went ahead without a token.
    pub(super) fn token_note(&self) -> Option<String> {
        self.unreadable.as_ref().map(|detail| {
            format!(
                "the credential `{TOKEN_CREDENTIAL}` could not be read from the operating \
                 system's store ({detail}), so the hub was asked without it"
            )
        })
    }

    /// The refusal of a gated repository: a token to store, or the store's own words when a token
    /// is stored and could not be read.
    pub(super) fn gated(&self, repo: String) -> HfError {
        match &self.unreadable {
            Some(detail) => HfError::CredentialUnreadable {
                name: TOKEN_CREDENTIAL.to_owned(),
                detail: detail.clone(),
            },
            None => HfError::Gated { repo },
        }
    }

    /// Where this hub is: the endpoint every path and every guard decision is taken from.
    fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Whether this hub asks with a token. A gated repository and an unauthenticated request are
    /// the two facts a refusal names together.
    fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// Every hub answer as a typed value: `path` plus `query`, guard-checked, hops judged,
    /// deserialized into `T`.
    pub(super) fn json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, HfError> {
        let url = self.endpoint.url(path)?;
        let body = asked_again(
            API_ATTEMPTS,
            self.endpoint.retry_pause,
            || self.cancelled(),
            || {
                let response = self.get(&url, query, None)?;
                self.read_answer(&url, response)
            },
        )?;
        serde_json::from_slice(&body).map_err(|error| HfError::Malformed {
            detail: format!(
                "{:?} at line {} column {}",
                error.classify(),
                error.line(),
                error.column()
            ),
        })
    }

    /// The answer to a request for a body this client streams: `url`, judged, followed through its
    /// hops, with a `Range` when the caller resumes. The body stays unread.
    pub(super) fn open_stream(
        &self,
        url: &reqwest::Url,
        range: Option<u64>,
    ) -> Result<reqwest::blocking::Response, HfError> {
        self.get(url, &[], range)
    }

    /// The whole body of a small file at `url`, at most `limit` bytes of it, asked again when the
    /// connection fails before an answer (as a listing is). The caller says what a longer body
    /// means: [`HfError::AnswerTooLarge`] is the only answer to one.
    pub(super) fn body_within(&self, url: &reqwest::Url, limit: u64) -> Result<Vec<u8>, HfError> {
        asked_again(
            API_ATTEMPTS,
            self.endpoint.retry_pause,
            || self.cancelled(),
            || {
                let response = self.get(url, &[], None)?;
                self.read_limited(url, response, limit)
            },
        )
    }

    /// The request, and every hop of it, until a success answer.
    fn get(
        &self,
        url: &reqwest::Url,
        query: &[(&str, String)],
        range: Option<u64>,
    ) -> Result<reqwest::blocking::Response, HfError> {
        let mut url = url.clone();
        // The query belongs to the URL this client built; a hop carries its own authority in it.
        let mut query = query;
        for _ in 0..=MAX_REDIRECTS {
            if self.cancelled() {
                return Err(HfError::Cancelled(Cancelled));
            }
            self.guard(&url)?;
            match self.attempt(&url, query, range) {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) if response.status().is_redirection() => {
                    url = self.next_hop(&response)?;
                    query = &[];
                }
                Ok(response) => return Err(self.refusal(response)),
                Err(source) => return Err(self.reach_failure(&url, &source)),
            }
        }
        Err(HfError::TooManyRedirects {
            limit: MAX_REDIRECTS,
        })
    }

    /// One request, one answer: the status is not judged here.
    fn attempt(
        &self,
        url: &reqwest::Url,
        query: &[(&str, String)],
        range: Option<u64>,
    ) -> Result<reqwest::blocking::Response, reqwest::Error> {
        let mut request = self.client.get(url.clone());
        if !query.is_empty() {
            request = request.query(query);
        }
        if let Some(from) = range {
            request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        // The token goes to the hub's own origin and to no other host, a CDN hop included. The
        // header is marked sensitive, so that no log of the request prints it.
        if let Some(token) = self
            .token
            .as_ref()
            .filter(|_| self.endpoint.carries_token(url))
        {
            request = request.bearer_auth(token.secret());
        }
        request.send()
    }

    /// The rule every URL passes before a byte is sent.
    fn guard(&self, url: &reqwest::Url) -> Result<(), HfError> {
        if self.endpoint.allows(url) {
            return Ok(());
        }
        Err(HfError::OffEndpoint {
            target: self.endpoint.target(url),
        })
    }

    /// Where a hop goes, judged before it is asked.
    fn next_hop(&self, response: &reqwest::blocking::Response) -> Result<reqwest::Url, HfError> {
        let location =
            response
                .headers()
                .get(reqwest::header::LOCATION)
                .ok_or(HfError::Malformed {
                    detail: format!(
                        "a {} answer carries no Location",
                        response.status().as_u16()
                    ),
                })?;
        let location = location.to_str().map_err(|_| HfError::Malformed {
            detail: "the Location of a redirect is not text".to_owned(),
        })?;
        let next = self.endpoint.resolve(response.url(), location)?;
        // A hop the guard refuses is named as the hop it is: the hub sent the client somewhere it
        // does not speak to, and nothing was asked of that host.
        self.guard(&next)
            .map_err(|_| HfError::RedirectOffEndpoint {
                target: self.endpoint.target(&next),
            })?;
        Ok(next)
    }

    /// A non-success answer as the refusal it is: a gated repository named on its own when the
    /// request went out with no token, everything else the status with the hub's words.
    fn refusal(&self, mut response: reqwest::blocking::Response) -> HfError {
        let status = response.status().as_u16();
        let target = self.endpoint.target(response.url());
        let gated = gated_answer(status, &response) && self.token.is_none();
        let words = self.error_words(&mut response);
        if gated {
            return self.gated(repo_of(&target));
        }
        HfError::Status {
            status,
            target,
            words,
        }
    }

    /// A request that did not complete, in words that name the host and the kind of failure. The
    /// `reqwest` text is **not** kept: it prints the URL, and a signed CDN URL is an access grant.
    fn reach_failure(&self, url: &reqwest::Url, source: &reqwest::Error) -> HfError {
        HfError::Unreachable {
            host: url.host_str().unwrap_or("the hub").to_owned(),
            detail: request_kind(source),
        }
    }

    /// The hub's explanation of a refusal: the `X-Error-Message` it sent, else the first line of
    /// its body, in one line, shortened, and with this client's token replaced.
    fn error_words(&self, response: &mut reqwest::blocking::Response) -> String {
        let said = response
            .headers()
            .get("x-error-message")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .unwrap_or_else(|| first_line(response));
        let one_line = text::plain_text(&said, MAX_ERROR_WORDS_CHARS);
        redact_text(&one_line, self.token.as_ref().map(HfToken::secret))
    }

    /// The body of an API answer, within [`MAX_PAGE_BYTES`] and [`ANSWER_DEADLINE`].
    fn read_answer(
        &self,
        url: &reqwest::Url,
        response: reqwest::blocking::Response,
    ) -> Result<Vec<u8>, HfError> {
        self.read_limited(url, response, MAX_PAGE_BYTES)
    }

    /// The body of an answer, within `limit` bytes and [`ANSWER_DEADLINE`].
    fn read_limited(
        &self,
        url: &reqwest::Url,
        response: reqwest::blocking::Response,
        limit: u64,
    ) -> Result<Vec<u8>, HfError> {
        let unreachable = |detail: String| HfError::Unreachable {
            host: url.host_str().unwrap_or("the hub").to_owned(),
            detail,
        };
        let started = std::time::Instant::now();
        let expired = || started.elapsed() > ANSWER_DEADLINE;
        answer::read_answer(response, limit, expired, || self.cancelled()).map_err(|stopped| {
            match stopped {
                answer::Stopped::TooLarge => HfError::AnswerTooLarge { limit },
                answer::Stopped::Cancelled => HfError::Cancelled(Cancelled),
                answer::Stopped::TooSlow => unreachable(format!(
                    "the answer did not end within {} seconds",
                    ANSWER_DEADLINE.as_secs()
                )),
                answer::Stopped::Failed(kind) => unreachable(format!("reading the answer: {kind}")),
            }
        })
    }
}

/// How many times one API question (a repository's listing, a search) is asked when the
/// connection fails before an answer. A download of a model folder asks for the listing once per
/// file, and one failed TLS handshake behind a VPN ended a 105 GB setup at 38 GB.
const API_ATTEMPTS: u32 = 4;

/// `ask`, asked again after a pause that grows by `pause` each time while it fails to reach the
/// hub, up to `attempts` times in all and never once `cancelled`. Any other answer — a success, a
/// refusal of the hub, a malformed answer — is the answer.
fn asked_again<T>(
    attempts: u32,
    pause: Duration,
    cancelled: impl Fn() -> bool,
    mut ask: impl FnMut() -> Result<T, HfError>,
) -> Result<T, HfError> {
    let mut tried = 1;
    loop {
        match ask() {
            Err(HfError::Unreachable { .. }) if tried < attempts && !cancelled() => {
                std::thread::sleep(pause.saturating_mul(tried));
                tried += 1;
            }
            answer => return answer,
        }
    }
}

/// The client: no automatic redirects (the guard takes each hop), a connect deadline, and a
/// per-read stall deadline.
fn client() -> Result<reqwest::blocking::Client, HfError> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_DEADLINE)
        .timeout(STALL_DEADLINE)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|source| HfError::Unreachable {
            host: Endpoint::hub().host_of(),
            detail: request_kind(&source),
        })
}

/// Whether an answer says "this repository is gated": the hub's `X-Error-Code: GatedRepo`, on a
/// 401 or a 403.
fn gated_answer(status: u16, response: &reqwest::blocking::Response) -> bool {
    matches!(status, 401 | 403)
        && response
            .headers()
            .get("x-error-code")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|code| code.eq_ignore_ascii_case("GatedRepo"))
}

/// The repository a hub path names: `huggingface.co/api/models/owner/name` and
/// `huggingface.co/owner/name/resolve/main/file.gguf` both name `owner/name`.
fn repo_of(target: &str) -> String {
    let parts = target.split('/').skip(1).collect::<Vec<_>>();
    match parts.first().copied() {
        Some("api") => parts
            .get(2..4)
            .map(|pair| pair.join("/"))
            .unwrap_or(target.to_owned()),
        Some(owner) => parts
            .get(..2)
            .map(|pair| pair.join("/"))
            .unwrap_or_else(|| owner.to_owned()),
        None => target.to_owned(),
    }
}

/// The first line of a body, at most [`MAX_ERROR_WORDS_BYTES`] of it.
fn first_line(response: &mut reqwest::blocking::Response) -> String {
    let mut reader = response.take(MAX_ERROR_WORDS_BYTES as u64);
    let mut head = [0u8; MAX_ERROR_WORDS_BYTES];
    let read = reader.read(&mut head).unwrap_or(0);
    String::from_utf8_lossy(&head[..read])
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// What kind of failure a request error is, in this client's words: a read that stalled, a
/// connection that was refused, an answer that did not decode. The URL is not part of the answer.
fn request_kind(error: &reqwest::Error) -> String {
    if error.is_connect() {
        return crate::product::fetch::reach_of(error).to_string();
    }
    if error.is_timeout() {
        return format!(
            "it stopped answering within {} seconds",
            STALL_DEADLINE.as_secs()
        );
    }
    if error.is_builder() {
        return "the request could not be built".to_owned();
    }
    if error.is_decode() {
        return "the answer did not decode".to_owned();
    }
    "the transfer ended early".to_owned()
}

#[cfg(all(test, unix))]
mod add_guard_tests;
#[cfg(all(test, unix))]
mod add_tests;
#[cfg(all(test, unix))]
mod archive_source_tests;
/// The tests of this client stand a hub on the loopback and a credential table in the keyring's
/// place. Both are the Unix half of `testkit`, so the group runs on Unix; what the Windows target
/// proves is that the client itself compiles there (`cargo clippy --target x86_64-pc-windows-gnu
/// --all-targets`).
#[cfg(test)]
mod asked_again_tests;
#[cfg(all(test, unix))]
mod discard_tests;
#[cfg(all(test, unix))]
mod download_tests;
#[cfg(all(test, unix))]
mod fake_hub_tests;
#[cfg(all(test, unix))]
mod files_tests;
#[cfg(test)]
mod fit_reserve_tests;
#[cfg(test)]
mod folder_disk_tests;
#[cfg(all(test, unix))]
mod folder_plan_hub_tests;
#[cfg(test)]
mod folder_plan_tests;
#[cfg(test)]
mod folder_reader_tests;
#[cfg(all(test, unix))]
mod folder_setup_tests;
#[cfg(test)]
mod folder_synthetic_tests;
#[cfg(all(test, unix))]
mod found_tests;
#[cfg(test)]
mod git_blob_tests;
#[cfg(all(test, unix))]
mod hub_tests;
#[cfg(all(test, unix))]
mod listing_tests;
#[cfg(test)]
mod logic_tests;
#[cfg(all(test, unix))]
mod model_folder_search_tests;
#[cfg(all(test, unix))]
mod model_folder_search_wire_tests;
#[cfg(test)]
mod model_folder_tests;
#[cfg(test)]
mod model_folder_wire_tests;
#[cfg(all(test, unix))]
mod register_thinking_tests;
#[cfg(all(test, unix))]
mod search_tests;
#[cfg(test)]
mod splits_tests;
#[cfg(all(test, unix))]
mod transfer_tests;
#[cfg(all(test, unix))]
mod vision_hub_tests;
