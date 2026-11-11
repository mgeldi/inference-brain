//! A release feed for llama.cpp: the build of the newest **stable** release, digest-pinned.
//!
//! llama.cpp publishes a build every twenty minutes as a GitHub *prerelease* named `bNNNNN`, and
//! now and then a *stable* release `vX.Y.Z` whose only file, `nightly-tag.txt`, names the build it
//! stands for. This feed offers **that** build — the newest stable release's, never every nightly —
//! because it is the version upstream calls ready, and because the build's own assets carry the
//! SHA-256 digests the plan pins.
//!
//! Three requests, and nothing else is ever asked ([`check`]): `/releases/latest`, the URL of the
//! tag file that answer names (HTTPS, GitHub's hosts, at most three hops), and
//! `/releases/tags/<build>`. Each answer is capped, each refusal is a typed [`FeedError`] that
//! names a host and a kind and never a body, and no credential travels: `Accept` and the
//! product's `User-Agent` are the only headers. The rules are the Hugging Face client's
//! (`service::hf`): the same blocking `reqwest` over rustls, the same judge-every-hop-first shape.
//!
//! What a check answers goes to `<data root>/feeds/llama-cpp.json`: the service writes it
//! atomically, private to the user ([`document_path`] says where, [`read_document`] reads it back).
//! [`CachedLlamaFeed`] reads **that file** and nothing else, once per facts read
//! ([`CachedLlamaFeed::reads`]), so a facts read never touches the network. What it answers is two
//! separate rules: the feed **exists** where the install recipes write llama.cpp release files
//! ([`recipes::llama_installable`], the product's rule, independent of any document), and the offer
//! is a comparison of build numbers over the document — `None` while no document is there. An offer
//! needs the document's build greater than the installed registration's version **and** greater than
//! the recipe's pin, and the document to pin a file for the **variant of the installed build**, read
//! from its folder the way `engine_facts::compute` reads it.
//!
//! The plan is the recipe's own ([`recipes::llama_plan`]): the release, the file's name and its
//! digest from the document, and its **download address built by [`recipes::llama_url`]**, never
//! taken from the address an answer named — a document that points elsewhere cannot move an install
//! (the address in the document is a record of what the release published). Its label is the
//! recipe's shape, `llama.cpp <variant> (<build>)`: that the build is not one this release tested is
//! said by the facts' verification, which the window words, and is never baked into a stored name.
//! Nothing here installs anything: the window's click does.
//!
//! Start at [`CachedLlamaFeed::reads`] for what one facts read knows, [`check`] for the round trip
//! and [`read_document`] for the file. The module owns no lock and holds none; the service owns the
//! thread that asks (one at a time) and writes what the answer is.

use super::super::compute;
use super::{FeedReads, NewerVersion, ReleaseFeed};
use crate::backend_kind::BackendKind;
use crate::clock;
use crate::http_lite::is_loopback_host;
use crate::platform::fs::open_regular_within;
use crate::product::StorageError;
use crate::product::paths::ProductPaths;
use crate::product::recipes::{self, LlamaFile, LlamaVenue, Variant};
use crate::product::types::{BuildKind, ProductPlatform, RuntimeRegistration};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The host the two API questions go to.
const API_HOST: &str = "api.github.com";
/// The host a release file is served from.
const RELEASE_HOST: &str = "github.com";
/// The two hosts a release file redirects to, and the only hosts a hop may reach.
const ASSET_HOPS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
/// The repository llama.cpp publishes in.
const REPOSITORY: &str = "ggml-org/llama.cpp";
/// Where the two API questions are asked.
const API_BASE: &str = "https://api.github.com";
/// The file a stable release carries, holding the build it stands for.
const TAG_FILE: &str = "nightly-tag.txt";
/// The most bytes of a JSON answer this client reads.
const MAX_JSON_BYTES: u64 = 4 * 1024 * 1024;
/// The longest build text: `b` and up to seven digits, with room for what the file wraps it in.
const MAX_TAG_BYTES: u64 = 64;
/// The most bytes of the feed document this feed reads.
const MAX_DOCUMENT_BYTES: u64 = 1024 * 1024;
/// How long a request may stall: the client's request timeout, which the blocking client applies
/// to the connect and to **each** read of a body (the rule `service::hf` states). It bounds a
/// connection that stops answering; a host that keeps answering slowly is bounded by the cap on the
/// bytes, and the three requests of a check together have no deadline of their own.
const STALL_DEADLINE: Duration = Duration::from_secs(20);
/// How many hops one request may follow, every one of them judged first.
const MAX_HOPS: usize = 3;
/// The build numbers this feed compares are `b` and at most this many digits.
const MAX_BUILD_DIGITS: usize = 7;
/// The name of the document under `ProductPaths::feeds`.
const DOCUMENT_FILE: &str = "llama-cpp.json";
/// The header GitHub asks of an API client.
const ACCEPT: &str = "application/vnd.github+json";
/// What this client calls itself at GitHub: the product and its version.
const USER_AGENT: &str = concat!("inference-brain/", env!("CARGO_PKG_VERSION"));

/// Why a check of the release feed refused. Every variant is a refusal, never a fact the window
/// reads: the words name a host, a status or the shape that was not there, and no body.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FeedError {
    #[error("the request to {host} failed: {detail}")]
    Unreachable { host: String, detail: String },
    #[error("{host} answered {status}, which is not a release to read")]
    Status { status: u16, host: String },
    #[error("the answer from {host} is past the {limit} byte cap")]
    AnswerTooLarge { host: String, limit: u64 },
    #[error("refused {target}: the feed asks GitHub over HTTPS and its own hosts only")]
    OffEndpoint { target: String },
    #[error("refused the hop to {target}: a release file is followed only to GitHub's asset hosts")]
    RedirectOffEndpoint { target: String },
    #[error("a redirect chain past {limit} hops")]
    TooManyHops { limit: usize },
    #[error("the answer is not what the feed reads: {detail}")]
    Malformed { detail: String },
    #[error("{tag} is not a stable release (draft {draft}, prerelease {prerelease})")]
    NotStable {
        tag: String,
        draft: bool,
        prerelease: bool,
    },
    #[error("the feed document {}: {source}", path.display())]
    Store {
        path: PathBuf,
        #[source]
        source: StorageError,
    },
    #[error("this process is a test build and asks GitHub nothing: hand the service its own check")]
    TestProcess,
    #[error("the client for the release feed could not be built: {source}")]
    Client {
        #[source]
        source: reqwest::Error,
    },
}

/// One file of a build, pinned by the digest the release publishes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FeedAsset {
    /// The name the release carries it under, `llama-b12100-bin-ubuntu-cuda-13.4-x64.tar.gz`.
    pub(crate) name: String,
    /// The SHA-256 of its bytes, lowercase hex, as the release's `digest` states it.
    pub(crate) sha256: String,
    /// The size the release states; `None` when its answer states none, which the plan leaves
    /// unstated rather than calling it zero bytes.
    pub(crate) size: Option<u64>,
    /// Where the release said the file is served from (`browser_download_url`). A **record** of
    /// that answer: a plan's address is built by [`recipes::llama_url`] from the build and this
    /// name, so no document — one a check wrote, one somebody wrote — can point an install at a
    /// host of its own.
    pub(crate) url: String,
}

/// What one check answered: the newest stable release, the build it stands for, and that build's
/// digest-pinned files. Kept as the document the feed reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FeedDocument {
    /// The moment the check ended, in Unix milliseconds: the age the service judges.
    pub(crate) checked_ms: u64,
    /// The stable release, as its tag names it (`v0.9.0`).
    pub(crate) stable_version: String,
    /// The build that release stands for (`b12100`).
    pub(crate) build: String,
    /// The files of that build that carry a SHA-256 digest.
    pub(crate) assets: Vec<FeedAsset>,
}

/// The newest stable release, and where the file naming its build is.
pub(crate) struct StableRelease {
    /// The release, as its tag names it.
    pub(crate) version: String,
    /// The URL of its `nightly-tag.txt`.
    pub(crate) tag_url: String,
}

/// The digest-pinned files of one build.
pub(crate) struct BuildAssets {
    /// The build the answer is about, as the caller named it.
    pub(crate) build: String,
    /// Its files, the ones a SHA-256 digest pins.
    pub(crate) assets: Vec<FeedAsset>,
}

/// One release answer of the API, in the shape GitHub writes it.
#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

/// One asset of a release answer. GitHub leaves `digest` out for a file it publishes none for.
#[derive(Deserialize)]
struct AssetJson {
    name: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    browser_download_url: String,
}

// --- the parse, tested against fixtures of the API's shape --------------------------------------------

/// The newest stable release in `/releases/latest`: `draft` and `prerelease` both false and a tag
/// that reads as a version (`v…`), with the URL of the tag file that names its build.
///
/// # Errors
///
/// [`FeedError::Malformed`] for an answer that is not JSON, names no tag file, or tags a version
/// that is not one; [`FeedError::NotStable`] for a draft or a prerelease.
pub(crate) fn parse_latest(text: &[u8]) -> Result<StableRelease, FeedError> {
    let release = read_release(text)?;
    if release.draft || release.prerelease || !release.tag_name.starts_with('v') {
        return Err(FeedError::NotStable {
            tag: release.tag_name,
            draft: release.draft,
            prerelease: release.prerelease,
        });
    }
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == TAG_FILE)
        .ok_or_else(|| FeedError::Malformed {
            detail: format!("the release carries no `{TAG_FILE}`"),
        })?;
    if asset.browser_download_url.is_empty() {
        return Err(FeedError::Malformed {
            detail: format!("`{TAG_FILE}` names no download URL"),
        });
    }
    Ok(StableRelease {
        version: release.tag_name,
        tag_url: asset.browser_download_url.clone(),
    })
}

/// The build a stable release stands for, from the text of its tag file: trimmed, at most
/// [`MAX_TAG_BYTES`], and `b` with one to seven digits.
///
/// # Errors
///
/// [`FeedError::Malformed`] for anything that is not one build number.
pub(crate) fn parse_build_text(text: &[u8]) -> Result<String, FeedError> {
    let too_long = u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_TAG_BYTES;
    let words = std::str::from_utf8(text).unwrap_or_default();
    let trimmed = words.trim();
    let digits = trimmed.strip_prefix('b').unwrap_or_default();
    let shape = trimmed.len() as u64 <= MAX_TAG_BYTES
        && !digits.is_empty()
        && digits.len() <= MAX_BUILD_DIGITS
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    if too_long || !shape {
        return Err(FeedError::Malformed {
            detail: format!("the tag file does not name one build (at most {MAX_TAG_BYTES} bytes)"),
        });
    }
    Ok(trimmed.to_owned())
}

/// The digest-pinned files of `<build>`, from `/releases/tags/<build>`. An asset with no digest,
/// or with a digest that is not `sha256:` and 64 hex characters, is left out: nothing pins it.
///
/// The answer's own `tag_name` must be the build that was asked for, or the files in it are not
/// that build's.
///
/// # Errors
///
/// [`FeedError::Malformed`] for an answer that is not JSON, names another build, or names a build
/// that is not a build number.
pub(crate) fn parse_build(text: &[u8], build: &str) -> Result<BuildAssets, FeedError> {
    let release = read_release(text)?;
    if release.tag_name != build || build_number(build).is_none() {
        return Err(FeedError::Malformed {
            detail: format!(
                "the build answer is for {}, not for the build {build} that was asked for",
                release.tag_name
            ),
        });
    }
    Ok(BuildAssets {
        build: build.to_owned(),
        assets: release.assets.iter().filter_map(pinned_asset).collect(),
    })
}

/// One API answer as the release it describes.
fn read_release(text: &[u8]) -> Result<ReleaseJson, FeedError> {
    serde_json::from_slice(text).map_err(|source| FeedError::Malformed {
        detail: format!(
            "{:?} at line {} column {}",
            source.classify(),
            source.line(),
            source.column()
        ),
    })
}

/// The asset of a build that a SHA-256 digest pins: its name, the digest, the size it states (a
/// stated zero is no size) and the address the release named, kept as the record it is.
fn pinned_asset(asset: &AssetJson) -> Option<FeedAsset> {
    let sha256 = asset.digest.as_deref().and_then(sha256_hex)?;
    if asset.name.is_empty() {
        return None;
    }
    Some(FeedAsset {
        name: asset.name.clone(),
        sha256,
        size: asset.size.filter(|bytes| *bytes > 0),
        url: asset.browser_download_url.clone(),
    })
}

/// The lowercase hex of a `sha256:<64 hex>` digest; `None` for any other shape.
fn sha256_hex(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

// --- the client: three requests, every hop judged first ------------------------------------------------

/// Which of the feed's own hosts the rule judges a URL against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The API: [`API_HOST`].
    Api,
    /// A release file: [`RELEASE_HOST`].
    Release,
    /// A hop of a release file: one of [`ASSET_HOPS`].
    ReleaseHop,
}

/// Where the feed asks: the base the two API paths are joined to, and which hosts a request built
/// on it may reach.
#[derive(Clone, Debug)]
struct Endpoint {
    base: String,
    /// The loopback endpoint a **test** builds: the only one plain HTTP answers, and the only one
    /// whose host is not GitHub's. Every production endpoint is GitHub over HTTPS.
    loopback: bool,
}

/// The feed's client: the endpoint, and the blocking `reqwest` client that follows no redirect by
/// itself — [`LlamaReleases::get`] takes each hop in hand and judges it before a byte goes there.
pub(crate) struct LlamaReleases {
    endpoint: Endpoint,
    client: reqwest::blocking::Client,
}

impl LlamaReleases {
    /// The client of this product build: GitHub, over HTTPS, `Accept` and the product's
    /// `User-Agent` as its only headers, and no token and no cookie.
    pub(crate) fn github() -> Result<Self, FeedError> {
        Self::built(Endpoint {
            base: API_BASE.to_owned(),
            loopback: false,
        })
    }

    /// The same client pointed at the loopback server a test stands on `port`. Only a test builds
    /// this, and its guard answers the loopback only: plain HTTP with a port, and no other host.
    #[cfg(test)]
    pub(crate) fn loopback(port: u16) -> Self {
        Self::built(Endpoint {
            base: format!("http://127.0.0.1:{port}"),
            loopback: true,
        })
        .expect("a client over the loopback builds")
    }

    /// A client on `base` judged by the **production** rule: a test shows that a plain-HTTP or a
    /// foreign address is refused before a request leaves.
    #[cfg(test)]
    pub(crate) fn guarded(base: &str) -> Self {
        Self::built(Endpoint {
            base: base.to_owned(),
            loopback: false,
        })
        .expect("a guarded test client builds")
    }

    /// The client, with the two headers every request carries, no redirect policy (the guard takes
    /// each hop), and [`STALL_DEADLINE`] as its request timeout.
    fn built(endpoint: Endpoint) -> Result<Self, FeedError> {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static(ACCEPT),
        );
        let client = reqwest::blocking::Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .connect_timeout(STALL_DEADLINE)
            .timeout(STALL_DEADLINE)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|source| FeedError::Client { source })?;
        Ok(Self { endpoint, client })
    }

    /// The URL of `path` on this endpoint.
    fn url(&self, path: &str) -> Result<reqwest::Url, FeedError> {
        let joined = format!("{}{}", self.endpoint.base.trim_end_matches('/'), path);
        reqwest::Url::parse(&joined).map_err(|_| FeedError::Malformed {
            detail: format!("{path} is not a path the feed can ask for"),
        })
    }

    /// An absolute URL, parsed for [`allows`](Self::allows) to judge.
    pub(crate) fn absolute(url: &str) -> Result<reqwest::Url, FeedError> {
        reqwest::Url::parse(url).map_err(|_| FeedError::Malformed {
            detail: "a download URL is not a URL this client can read".to_owned(),
        })
    }

    /// The API's answer for `path`, capped at [`MAX_JSON_BYTES`].
    fn json(&self, url: &reqwest::Url) -> Result<Vec<u8>, FeedError> {
        self.get(url, Target::Api, Target::Api, MAX_JSON_BYTES)
    }

    /// One request, its hops followed at most [`MAX_HOPS`] times and every one judged **before** it
    /// is asked, and the body of the success answer as at most `cap` plus one bytes: the answer
    /// that arrives past the cap is refused, not truncated.
    fn get(
        &self,
        url: &reqwest::Url,
        first: Target,
        hop: Target,
        cap: u64,
    ) -> Result<Vec<u8>, FeedError> {
        let mut url = url.clone();
        let mut target = first;
        for _ in 0..=MAX_HOPS {
            self.guard(&url, target)?;
            let answer = self.attempt(&url)?;
            let status = answer.status();
            if status.is_success() {
                return read_body(answer, &url, cap);
            }
            if !status.is_redirection() {
                return Err(FeedError::Status {
                    status: status.as_u16(),
                    host: host_of(&url),
                });
            }
            url = self.hop(&answer, &url, hop)?;
            target = hop;
        }
        Err(FeedError::TooManyHops { limit: MAX_HOPS })
    }

    /// One request, one answer: the status is the caller's to judge.
    fn attempt(&self, url: &reqwest::Url) -> Result<reqwest::blocking::Response, FeedError> {
        self.client
            .get(url.clone())
            .send()
            .map_err(|source| FeedError::Unreachable {
                host: host_of(url),
                detail: kind_of(&source),
            })
    }

    /// Where a hop points, judged as `target` before anything is asked of it: the hub sent the
    /// client somewhere the feed does not speak to, and no request goes there.
    fn hop(
        &self,
        answer: &reqwest::blocking::Response,
        from: &reqwest::Url,
        target: Target,
    ) -> Result<reqwest::Url, FeedError> {
        let location = answer
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(FeedError::Malformed {
                detail: "a redirect carries no Location".to_owned(),
            })?;
        let next = from.join(location).map_err(|_| FeedError::Malformed {
            detail: "the Location of a redirect is not a URL this client can read".to_owned(),
        })?;
        if self.allows(&next, target) {
            return Ok(next);
        }
        Err(FeedError::RedirectOffEndpoint {
            target: named(&next),
        })
    }

    /// The rule a URL passes before a byte is sent to it.
    fn guard(&self, url: &reqwest::Url, target: Target) -> Result<(), FeedError> {
        if self.allows(url, target) {
            return Ok(());
        }
        Err(FeedError::OffEndpoint { target: named(url) })
    }

    /// Whether this endpoint may be asked at `url`: the scheme, the port, the authority and the
    /// host the endpoint is allowed to use, and nothing else. Pure, and unit-tested as a matrix of
    /// URL × [`Target`]: the hosts are the whole of what the feed promises, and a rule widened to
    /// `ends_with("github.com")` admits `evilgithub.com`.
    pub(crate) fn allows(&self, url: &reqwest::Url, target: Target) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if self.endpoint.loopback {
            // Plain HTTP only ever answers the loopback a test stands, never the real endpoint.
            return url.scheme() == "http" && url.port().is_some() && is_loopback_host(&host);
        }
        if url.scheme() != "https" {
            return false;
        }
        // The https default port is the same authority as no port; any other is not this host's.
        if url.port().is_some_and(|port| port != 443) {
            return false;
        }
        match target {
            Target::Api => host == API_HOST,
            Target::Release => host == RELEASE_HOST,
            Target::ReleaseHop => ASSET_HOPS.contains(&host.as_str()),
        }
    }
}

/// The body of an answer, at most `cap` bytes: one more byte than that arrives means the answer
/// is not an answer, and it is refused.
fn read_body(
    answer: reqwest::blocking::Response,
    url: &reqwest::Url,
    cap: u64,
) -> Result<Vec<u8>, FeedError> {
    let mut answer = answer;
    let mut body = Vec::new();
    (&mut answer)
        .take(cap.saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|source| FeedError::Unreachable {
            host: host_of(url),
            detail: format!("reading the answer: {}", source.kind()),
        })?;
    if u64::try_from(body.len()).unwrap_or(u64::MAX) > cap {
        return Err(FeedError::AnswerTooLarge {
            host: host_of(url),
            limit: cap,
        });
    }
    Ok(body)
}

/// The host a URL names, for a refusal that says where it could not go.
fn host_of(url: &reqwest::Url) -> String {
    url.host_str().unwrap_or(API_HOST).to_owned()
}

/// What a refusal names: the host and the path of a URL, never its query (the query of a signed
/// asset URL is an access grant) and never a user info part.
fn named(url: &reqwest::Url) -> String {
    let host = url.host_str().unwrap_or("the host");
    if url.path().is_empty() || url.path() == "/" {
        return host.to_owned();
    }
    format!("{host}{}", url.path())
}

/// What kind of failure a request error is, in words that name no URL: the text `reqwest` prints
/// carries it, and a signed asset URL is an access grant.
fn kind_of(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!(
            "it stopped answering within {} seconds",
            STALL_DEADLINE.as_secs()
        );
    }
    if error.is_connect() {
        return "the connection was refused".to_owned();
    }
    if error.is_decode() {
        return "the answer did not decode".to_owned();
    }
    "the transfer ended early".to_owned()
}

/// The one API question that names the newest stable release.
fn latest_path() -> String {
    format!("/repos/{REPOSITORY}/releases/latest")
}

/// The API question that lists one build's files.
fn build_path(build: &str) -> String {
    format!("/repos/{REPOSITORY}/releases/tags/{build}")
}

/// The three requests, in order: the newest stable release, the build its tag file names, and that
/// build's digest-pinned files.
///
/// # Errors
///
/// Any [`FeedError`]: a host the feed does not speak to, a status that is not an answer, an answer
/// past a cap, and a shape that is not the feed's.
pub(crate) fn check(client: &LlamaReleases) -> Result<FeedDocument, FeedError> {
    let latest = parse_latest(&client.json(&client.url(&latest_path())?)?)?;
    let tag_url = LlamaReleases::absolute(&latest.tag_url)?;
    let build = parse_build_text(&client.get(
        &tag_url,
        Target::Release,
        Target::ReleaseHop,
        MAX_TAG_BYTES,
    )?)?;
    let assets = parse_build(&client.json(&client.url(&build_path(&build))?)?, &build)?;
    Ok(FeedDocument {
        checked_ms: clock::unix_ms(),
        stable_version: latest.version,
        build: assets.build,
        assets: assets.assets,
    })
}

/// The document of the last check, written atomically and private to the user.
pub(crate) fn document_path(paths: &ProductPaths) -> PathBuf {
    paths.feeds.join(DOCUMENT_FILE)
}

/// The document of the last check: `None` when there is none, when the path is not a regular file
/// of at most [`MAX_DOCUMENT_BYTES`], when its bytes are not the feed's shape, and when it names no
/// build.
///
/// The document is an edge, so it is judged on the way in and not trusted for being a file: the
/// build must read as one and only an asset whose `sha256` is 64 lowercase hex characters stays.
/// An asset's `url` is not judged, because no plan is built from it ([`FeedAsset::url`]).
pub(crate) fn read_document(path: &Path) -> Option<FeedDocument> {
    let file = open_regular_within(path, MAX_DOCUMENT_BYTES).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_DOCUMENT_BYTES).read_to_end(&mut bytes).ok()?;
    let mut found: FeedDocument = serde_json::from_slice(&bytes).ok()?;
    // A build the feed cannot name is no document: the offer compares build numbers, and a text
    // that is not one number proves nothing about which build this stands for.
    build_number(&found.build)?;
    found.assets.retain(|asset| {
        !asset.name.is_empty() && asset.sha256.len() == 64 && hex_lower(&asset.sha256)
    });
    Some(found)
}

/// Whether every character of `text` is a lowercase hex digit.
fn hex_lower(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

// --- the feed the facts read: opened once per read, and no network --------------------------------------

/// The product's feed of newer llama.cpp builds: what the last check wrote under the data root.
///
/// [`ReleaseFeed::reads`] answers the two questions of one facts read: `available` is the
/// **product's** rule — llama.cpp is installable on this platform and architecture, so the switch
/// has something behind it on every machine the recipes serve, whether or not a check has answered
/// yet — and the offer comes from [`read_document`], opened **once** for every build that read
/// answers. No network is read on this path, and a plan's download address is the recipe's own
/// ([`recipes::llama_url`], through [`recipes::llama_plan`]), never a URL the document holds.
pub(crate) struct CachedLlamaFeed {
    paths: ProductPaths,
    venue: LlamaVenue,
}

impl CachedLlamaFeed {
    /// The feed of `paths`, offering the files of `platform`'s builds on this host's architecture.
    pub(crate) fn new(paths: ProductPaths, platform: ProductPlatform) -> Self {
        Self {
            paths,
            venue: LlamaVenue {
                platform,
                architecture: std::env::consts::ARCH.to_owned(),
            },
        }
    }
}

impl ReleaseFeed for CachedLlamaFeed {
    fn reads(&self) -> FeedReads<'_> {
        let available = recipes::llama_installable(&self.venue.platform, &self.venue.architecture);
        let found = read_document(&document_path(&self.paths));
        let venue = &self.venue;
        FeedReads::new(available, move |kind, installed| {
            (kind == BackendKind::LlamaCpp)
                .then(|| {
                    found
                        .as_ref()
                        .and_then(|found| offer(venue, found, installed))
                })
                .flatten()
        })
    }
}

/// The offer of `found` over a llama.cpp build the product installed: its build, when it is greater
/// than the installed registration's version **and** greater than the recipe's pin, and when the
/// document pins a file for the variant of the installed build. The plan is the recipe's own for
/// that variant with the release, the file's name, its digest and its stated size from the document.
///
/// Nothing here installs: the plan goes to the window, and the person's click installs it.
fn offer(
    venue: &LlamaVenue,
    found: &FeedDocument,
    installed: &RuntimeRegistration,
) -> Option<NewerVersion> {
    let newest = build_number(&found.build)?;
    let pin = build_number(recipes::tested_version(
        BackendKind::LlamaCpp,
        &venue.platform,
    )?)?;
    let at = build_number(&installed.version)?;
    if newest <= at || newest <= pin {
        return None;
    }
    let variant = installed_variant(installed)?;
    let name = recipes::llama_asset_name(&venue.platform, variant, &found.build)?;
    let file = release_file(found, &name)?;
    let companion = match recipes::llama_companion_name(&venue.platform, variant) {
        Some(name) => Some(release_file(found, name)?),
        None => None,
    };
    let plan = recipes::llama_plan(venue, variant, &found.build, &file, companion.as_ref()).ok()?;
    Some(NewerVersion {
        version: found.build.clone(),
        plan,
    })
}

fn release_file(found: &FeedDocument, name: &str) -> Option<LlamaFile> {
    let asset = found.assets.iter().find(|asset| asset.name == name)?;
    Some(LlamaFile {
        name: asset.name.clone(),
        sha256: asset.sha256.clone(),
        bytes: asset.size,
    })
}

/// The number a llama.cpp build name carries: `b11960` is 11960. A version that is not one — a
/// date, a `0.3.2`, a name somebody typed — is no offer, never a guess.
fn build_number(text: &str) -> Option<u64> {
    let digits = text.strip_prefix('b')?;
    (digits.len() <= MAX_BUILD_DIGITS
        && !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit()))
    .then(|| digits.parse::<u64>().ok())
    .flatten()
}

/// Which build of llama.cpp `installed` holds, read from its folder the way
/// `engine_facts::compute` reads it: the name of the folder and the backend library in it. A GPU
/// build whose folder names no variant is not offered, because which file to fetch would be a
/// guess; the processor build needs no name of its own (`InstallPlan::folder`).
fn installed_variant(installed: &RuntimeRegistration) -> Option<Variant> {
    let build = compute::installed(installed.runtime_dir.as_ref()?);
    build
        .variant
        .or((build.kind == BuildKind::Cpu).then_some(Variant::Cpu))
}
