//! The GitHub client every release feed of this product uses: the API over HTTPS, with the
//! product's own headers and no credential, every hop judged before it is asked, and every answer
//! capped.
//!
//! One home for the rules that are the same wherever a feed asks GitHub: the hosts it may reach
//! (`api.github.com` for the API, `github.com` for a file, `codeload.github.com` for the source of a tag, and the two hosts a file is served
//! from), the caps (4 MiB for a JSON answer, 20 s per request), the three hops at most, and the
//! refusals that name a host, a status or a shape and keep no body. llama.cpp's feed
//! (`super::llama`) and the feeds of the engines that publish release archives
//! (`super::releases`) both ask through this client, so the rules are one home and not two.
//!
//! Start at [`GitHubApi::github`] for the client and [`GitHubApi::releases_of`] for the one
//! question the release feeds ask.

use super::FeedError;
use crate::http_lite::is_loopback_host;
use serde::Deserialize;
use std::io::Read;
use std::time::Duration;

/// The host the API questions go to.
const API_HOST: &str = "api.github.com";
/// The host a release file is served from.
const RELEASE_HOST: &str = "github.com";
/// The host the source of a tag is served from.
const SOURCE_HOST: &str = "codeload.github.com";
/// The two hosts a release file redirects to, and the only hosts a hop may reach.
const ASSET_HOPS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
/// Where the API questions are asked.
const API_BASE: &str = "https://api.github.com";
/// The most bytes of a JSON answer this client reads.
const MAX_JSON_BYTES: u64 = 4 * 1024 * 1024;
/// How long a request may stall: the client's request timeout, which the blocking client applies
/// to the connect and to **each** read of a body. It bounds a connection that stops answering; a
/// host that keeps answering slowly is bounded by the cap on the bytes.
const STALL_DEADLINE: Duration = Duration::from_secs(20);
/// How many hops one request may follow, every one of them judged first.
const MAX_HOPS: usize = 3;
/// The header GitHub asks of an API client.
const ACCEPT: &str = "application/vnd.github+json";
/// What this client calls itself at GitHub: the product and its version.
const USER_AGENT: &str = concat!("inference-brain/", env!("CARGO_PKG_VERSION"));

/// Which of the client's own hosts the rule judges a URL against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The API: [`API_HOST`].
    Api,
    /// A release file: [`RELEASE_HOST`].
    Release,
    /// A hop of a release file: one of [`ASSET_HOPS`].
    ReleaseHop,
    /// The source archive of a tag: [`SOURCE_HOST`].
    Source,
}

/// One release of a repository, in the shape GitHub's API writes it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ReleaseJson {
    /// The tag the release is named by (`v0.7.2`).
    pub(crate) tag_name: String,
    /// A release that is not published yet.
    #[serde(default)]
    pub(crate) draft: bool,
    /// A release that is not the stable one.
    #[serde(default)]
    pub(crate) prerelease: bool,
    /// The files the release carries.
    #[serde(default)]
    pub(crate) assets: Vec<AssetJson>,
}

/// One file of a release. GitHub leaves `digest` out for a file it publishes none for.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AssetJson {
    /// The name the file is carried under.
    pub(crate) name: String,
    /// The digest the release publishes for it (`sha256:…`).
    #[serde(default)]
    pub(crate) digest: Option<String>,
    /// The size the release states.
    #[serde(default)]
    pub(crate) size: Option<u64>,
    /// Where the release says the file is served from.
    #[serde(default)]
    pub(crate) browser_download_url: String,
}

/// Where the client asks: the base the API paths are joined to, and which hosts a request built on
/// it may reach.
#[derive(Clone, Debug)]
struct Endpoint {
    base: String,
    /// The loopback endpoint a **test** builds: the only one plain HTTP answers, and the only one
    /// whose host is not GitHub's. Every production endpoint is GitHub over HTTPS.
    loopback: bool,
}

/// The client every feed of this product asks GitHub through: the endpoint, and the blocking
/// `reqwest` client that follows no redirect by itself — [`GitHubApi::get`] takes each hop in
/// hand and judges it before a byte goes there.
pub(crate) struct GitHubApi {
    endpoint: Endpoint,
    client: reqwest::blocking::Client,
}

impl GitHubApi {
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
    pub(crate) fn url(&self, path: &str) -> Result<reqwest::Url, FeedError> {
        let joined = format!("{}{}", self.endpoint.base.trim_end_matches('/'), path);
        reqwest::Url::parse(&joined).map_err(|_| FeedError::Malformed {
            detail: format!("{path} is not a path the feed can ask for"),
        })
    }

    /// The URL of `path` on the host the files and the pages of releases are on.
    pub(crate) fn release_url(&self, path: &str) -> Result<reqwest::Url, FeedError> {
        if self.endpoint.loopback {
            return self.url(path);
        }
        Self::absolute(&format!("https://{RELEASE_HOST}{path}"))
    }

    /// Where the release page `url` redirects to, on the same host. Nothing is read there: the
    /// address itself is the answer (the page of the newest release names its tag).
    pub(crate) fn redirect_of(&self, url: &reqwest::Url) -> Result<reqwest::Url, FeedError> {
        self.guard(url, Target::Release)?;
        let answer = self.attempt(url)?;
        if !answer.status().is_redirection() {
            return Err(FeedError::Status {
                status: answer.status().as_u16(),
                host: host_of(url),
            });
        }
        self.hop(&answer, url, Target::Release)
    }

    /// An absolute URL, parsed for [`allows`](Self::allows) to judge.
    pub(crate) fn absolute(url: &str) -> Result<reqwest::Url, FeedError> {
        reqwest::Url::parse(url).map_err(|_| FeedError::Malformed {
            detail: "a download URL is not a URL this client can read".to_owned(),
        })
    }

    /// The API's answer for `path`, capped at [`MAX_JSON_BYTES`].
    pub(crate) fn json(&self, path: &str) -> Result<Vec<u8>, FeedError> {
        let url = self.url(path)?;
        self.get(&url, Target::Api, Target::Api, MAX_JSON_BYTES)
    }

    /// The releases of `repository`, newest first as GitHub lists them: the drafts and the
    /// prereleases are left out, because neither is a version a person may install. At most
    /// `per_page` of them are read: the newest ones are the ones a version is taken from.
    pub(crate) fn releases_of(
        &self,
        repository: &str,
        per_page: u32,
    ) -> Result<Vec<ReleaseJson>, FeedError> {
        let path = format!("/repos/{repository}/releases?per_page={per_page}");
        let answer = self.json(&path)?;
        let releases: Vec<ReleaseJson> =
            serde_json::from_slice(&answer).map_err(|source| FeedError::Malformed {
                detail: format!(
                    "{:?} at line {} column {}",
                    source.classify(),
                    source.line(),
                    source.column()
                ),
            })?;
        Ok(releases
            .into_iter()
            .filter(|release| !release.draft && !release.prerelease)
            .collect())
    }

    /// One release of `repository`, the one its tag names: the file of a release that an
    /// answer of another release points at is read from here, so that the digest is the one the
    /// release itself publishes.
    pub(crate) fn release_by_tag(
        &self,
        repository: &str,
        tag: &str,
    ) -> Result<ReleaseJson, FeedError> {
        let path = format!("/repos/{repository}/releases/tags/{tag}");
        let answer = self.json(&path)?;
        serde_json::from_slice(&answer).map_err(|source| FeedError::Malformed {
            detail: format!(
                "{:?} at line {} column {}",
                source.classify(),
                source.line(),
                source.column()
            ),
        })
    }

    /// One request, its hops followed at most [`MAX_HOPS`] times and every one judged **before** it
    /// is asked, and the body of the success answer as at most `cap` plus one bytes: the answer
    /// that arrives past the cap is refused, not truncated.
    pub(crate) fn get(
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
    /// URL × [`Target`: the hosts are the whole of what the feed promises, and a rule widened to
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
            Target::Source => host == SOURCE_HOST,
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

/// The lowercase hex of a `sha256:<64 hex>` digest; `None` for any other shape.
pub(crate) fn sha256_hex(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}
