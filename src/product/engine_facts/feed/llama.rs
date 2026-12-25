//! A release feed for llama.cpp: the build of the newest **stable** release, digest-pinned.
//!
//! llama.cpp publishes a build every twenty minutes as a GitHub *prerelease* named `bNNNNN`, and
//! now and then a *stable* release `vX.Y.Z` whose only file, `nightly-tag.txt`, names the build it
//! stands for. This feed offers **that** build — the newest stable release's, never every nightly —
//! because it is the version upstream calls ready, and because the build's own assets carry the
//! SHA-256 digests the plan pins.
//!
//! Three requests, and nothing else is ever asked ([`check']): `/releases/latest`, the URL of the
//! tag file that answer names (HTTPS, GitHub's hosts, at most three hops), and
//! `/releases/tags/<build>`. Each answer is capped, each refusal is a typed [`FeedError`] that
//! names a host and a kind and never a body, and no credential travels: `Accept` and the
//! product's `User-Agent` are the only headers. The rules are the Hugging Face client's
//! (`service::hf`): the same blocking `reqwest` over rustls, the same judge-every-hop-first shape.
//! The client that carries them is [`super::github`], the one every feed of this product asks
//! GitHub through.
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
use super::github::{AssetJson, GitHubApi, ReleaseJson, Target, sha256_hex};
use super::{FeedError, FeedReads, NewerVersion, ReleaseFeed};
use crate::backend_kind::BackendKind;
use crate::clock;
use crate::platform::fs::open_regular_within;
use crate::product::paths::ProductPaths;
use crate::product::recipes::{self, LlamaFile, LlamaVenue, Variant};
use crate::product::types::{BuildKind, ProductPlatform, RuntimeRegistration};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The repository llama.cpp publishes in.
const REPOSITORY: &str = "ggml-org/llama.cpp";
/// The file a stable release carries, holding the build it stands for.
const TAG_FILE: &str = "nightly-tag.txt";
/// The longest build text: `b` and up to seven digits, with room for what the file wraps it in.
const MAX_TAG_BYTES: u64 = 64;
/// The most bytes of the feed document this feed reads.
const MAX_DOCUMENT_BYTES: u64 = 1024 * 1024;
/// The build numbers this feed compares are `b` and at most this many digits.
const MAX_BUILD_DIGITS: usize = 7;
/// The name of the document under `ProductPaths::feeds`.
const DOCUMENT_FILE: &str = "llama-cpp.json";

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

// --- the parse, tested against fixtures of the API's shape ---------------------------------------------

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
            detail: "the tag file does not name one build (at most {MAX_TAG_BYTES} bytes)"
                .to_owned(),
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

// --- the requests: three of them, every hop judged first ----------------------------------------------

/// The one API question that names the newest stable release.
fn latest_path() -> String {
    format!("/repos/{REPOSITORY}/releases/latest")
}

/// The API question that lists one build's files.
fn build_path(build: &str) -> String {
    format!("/repos/{REPOSITORY}/releases/tags/{build}")
}

/// The requests of one check, in order: the newest stable release, the build its tag file names,
/// and that build's digest-pinned files. `previous` is what the last check wrote: a build it
/// already pinned is not asked for a second time, because the release that carries its files is the
/// same one and the digests in the document came from it. A check that finds nothing new is then
/// one API request and one file, which is what lets every click on an engine ask for a check.
///
/// # Errors
///
/// Any [`FeedError]: a host the feed does not speak to, a status that is not an answer, an answer
/// past a cap, and a shape that is not the feed's.
pub(crate) fn check(
    client: &GitHubApi,
    previous: Option<&FeedDocument>,
) -> Result<FeedDocument, FeedError> {
    let latest = parse_latest(&client.json(&latest_path())?)?;
    let tag_url = GitHubApi::absolute(&latest.tag_url)?;
    let build = parse_build_text(&client.get(
        &tag_url,
        Target::Release,
        Target::ReleaseHop,
        MAX_TAG_BYTES,
    )?)?;
    let assets = match previous.filter(|found| found.build == build) {
        Some(found) => BuildAssets {
            build: found.build.clone(),
            assets: found.assets.clone(),
        },
        None => parse_build(&client.json(&build_path(&build))?, &build)?,
    };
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
        // The feed covers llama.cpp, and only where the product can install it at all: an engine it
        // does not cover has no source, and the window says so instead of claiming that a check
        // found nothing newer.
        let sources: &[BackendKind] = if available {
            &[BackendKind::LlamaCpp]
        } else {
            &[]
        };
        FeedReads::new(available, sources, move |kind, installed| {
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
    let companion =
        match recipes::llama_companion_name(&venue.platform, variant, &found.build, &file.name) {
            Some(name) => Some(release_file(found, &name)?),
            None => None,
        };
    let plan = recipes::llama_plan(venue, variant, &found.build, &file, companion.as_ref()).ok()?;
    Some(NewerVersion {
        version: found.build.clone(),
        plan,
    })
}

/// The file `name` of the release, or the one that differs from it only in the minor version of its
/// toolkit: upstream moves from `cuda-13.4` to `cuda-13.5` between two builds, and a build of the
/// same major version runs on the same drivers.
fn release_file(found: &FeedDocument, name: &str) -> Option<LlamaFile> {
    let asset = found
        .assets
        .iter()
        .filter_map(|asset| Some((toolkit_distance(name, &asset.name)?, asset)))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, asset)| asset)?;
    Some(LlamaFile {
        name: asset.name.clone(),
        sha256: asset.sha256.clone(),
        bytes: asset.size,
    })
}

/// How far the toolkit versions of two file names are apart: 0 for the same name, the difference of
/// the minor versions for `…-cuda-13.5-…` and `…-cuda-13.6-…`, `None` for any other two files.
fn toolkit_distance(wanted: &str, name: &str) -> Option<u32> {
    let (wanted, name): (Vec<_>, Vec<_>) = (wanted.split('-').collect(), name.split('-').collect());
    let version = |part: &str| {
        let (major, minor) = part.split_once('.')?;
        Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?))
    };
    if wanted.len() != name.len() {
        return None;
    }
    wanted.iter().zip(&name).try_fold(0, |distance, (a, b)| {
        if a == b {
            return Some(distance);
        }
        let ((major, one), (other_major, other)) = (version(a)?, version(b)?);
        (major == other_major).then_some(distance + one.abs_diff(other))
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
pub(crate) fn installed_variant(installed: &RuntimeRegistration) -> Option<Variant> {
    let build = compute::installed(installed.runtime_dir.as_ref()?);
    build
        .variant
        .or((build.kind == BuildKind::Cpu).then_some(Variant::Cpu))
}
