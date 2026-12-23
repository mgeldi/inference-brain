//! A release feed for the engines that publish release archives of their own: the newest
//! release upstream offers, pinned by the digest the release published, installable on the
//! person's click.
//!
//! Seven engines publish what this feed reads, and each publishes it in its own way:
//!
//! - **Basalt** (`jesdga95/basalt`) names the archive of a build after its version
//!   (`basalt-v0.7.2-windows-x64.zip`) and publishes its SHA-256;
//! - **NInfer** (`natpate/ninfer-windows`) does the same
//!   (`ninfer-windows-0.9.1-win64-cuda131.zip`);
//! - **Strata** (`Niko1221/Strata`) publishes a feed of its own beside its archives
//!   (`strata-feed.json`): it names the Control bundle and the engine package of every platform
//!   and build, with their digests and sizes, and the engine package of a release may live in an
//!   older release than the Control beside it;
//! - **PolyStrata**, **Edge0**, and the Windows builds of **vLLM** and **FreeToken**: see
//!   [`more_sources`].
//!
//! What a check answers goes to `<data root>/feeds/releases.json`: the service writes it
//! atomically, private to the user ([`document_path`] says where, [`read_document`] reads it
//! back). [`CachedReleasesFeed`] reads **that file** and nothing else, once per facts read
//! ([`CachedReleasesFeed::reads`]), so a facts read never touches the network.
//!
//! An offer is a version **newer than the installed one and newer than the recipe's pin**, with
//! the plan the engine's own recipe builds for the files the release published ([`offer`]). The
//! plan's download address is the **recipe's**: the document names the file and the release that
//! carries it, and the recipe builds the address from them, so no document — one a check wrote,
//! one somebody wrote — can point an install at a host of its own. What the card of the PC must
//! be is not asked again here: an offer exists only for an engine that is installed on this PC,
//! and the install that is being replaced met the rule.
//!
//! An engine whose releases cannot be read keeps what the last check read of it, the others are
//! answered, and the refusal is said. When none can be read, the document that is there stays, with
//! the time of the check that wrote it.
//!
//! Start at [`CachedReleasesFeed::reads`] for what one facts read knows, [`check`] for the round
//! trip and [`read_document`] for the file.

mod more_sources;

use super::github::{AssetJson, GitHubApi, ReleaseJson, Target, sha256_hex};
use super::{FeedError, FeedReads, NewerVersion, ReleaseFeed};
use crate::backend_kind::BackendKind;
use crate::clock;
use crate::platform::fs::open_regular_within;
use crate::product::paths::ProductPaths;
use crate::product::recipes;
use crate::product::types::{InstallPlan, ProductPlatform, ReleaseFile, RuntimeRegistration};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most bytes of the feed document this feed reads.
const MAX_DOCUMENT_BYTES: u64 = 1024 * 1024;
/// The most bytes of an upstream feed (Strata's `strata-feed.json`) this feed reads.
const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;
/// The name of the document under `ProductPaths::feeds`.
const DOCUMENT_FILE: &str = "releases.json";
/// How many releases of a repository a check reads: the newest ones are the ones a version is
/// taken from.
const RELEASES_PER_PAGE: u32 = 10;
/// The name of the feed Strata publishes beside its archives.
const STRATA_FEED: &str = "strata-feed.json";
/// The backend the engine packages of Strata are built for, the one this product installs.
const STRATA_BACKEND: &str = "cuda";
/// The record a Control bundle carries beside its files, which states what it is and its version.
const BUNDLE_RECORD: &str = "BUNDLE.json";
/// The most bytes of that record this feed reads.
const MAX_BUNDLE_BYTES: u64 = 256 * 1024;

/// One build of an engine: its version and the file of the release that carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReleaseBuild {
    /// The version of the engine this build is.
    pub(crate) version: String,
    /// The file of the release.
    pub(crate) file: ReleaseFile,
    /// The further files this build is installed from (PolyStrata's source, the wheels beside a
    /// Python engine's own).
    #[serde(default)]
    pub(crate) extras: Vec<ReleaseFile>,
}

/// What one engine's newest release offers: the release it came from and the files of every build
/// this platform runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EngineRelease {
    /// The release the files came from.
    pub(crate) tag: String,
    /// The engine's own archives, by the build they are for: `cuda13` for the CUDA 13 build of
    /// Strata, and an empty name for an engine with one build.
    pub(crate) engines: BTreeMap<String, ReleaseBuild>,
    /// The control bundle, for an engine that has one beside its engine.
    pub(crate) control: Option<ReleaseFile>,
    /// The version of that control bundle, when the engine's own feed states one.
    #[serde(default)]
    pub(crate) control_version: Option<String>,
}

/// What one check answered: the newest release of every engine the feed covers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReleasesDocument {
    /// The moment the check ended, in Unix milliseconds: the age the service judges.
    pub(crate) checked_ms: u64,
    /// One entry per engine, by `BackendKind::as_str`.
    pub(crate) engines: BTreeMap<String, EngineRelease>,
    /// The words of the refusal when the release of an engine could not be read: the other engines
    /// are answered all the same, and that engine keeps what the last check read. Said by the
    /// service, never stored.
    #[serde(skip)]
    pub(crate) refused: Option<String>,
}

/// How a release of one engine is read into the files a plan needs: the client it may ask, the
/// platform it is read for, and the releases the API answered.
type Reader =
    fn(&GitHubApi, &ProductPlatform, &[ReleaseJson]) -> Result<Option<EngineRelease>, FeedError>;

/// One engine the feed reads: where its releases live and how a release of it is read.
struct Source {
    /// The engine.
    kind: BackendKind,
    /// The repository it publishes its releases in.
    repository: &'static str,
    /// The platforms its releases serve: a platform it does not serve is never asked for.
    platforms: &'static [ProductPlatform],
    /// How a release of this engine is read into the files a plan needs.
    reader: Reader,
}

/// The engines the feed reads, in the order it reads them.
const SOURCES: [Source; 7] = [
    Source {
        kind: BackendKind::Basalt,
        repository: "jesdga95/basalt",
        platforms: &[ProductPlatform::Windows, ProductPlatform::Linux],
        reader: basalt,
    },
    Source {
        kind: BackendKind::NInfer,
        repository: "natpate/ninfer-windows",
        platforms: &[ProductPlatform::Windows],
        reader: ninfer,
    },
    Source {
        kind: BackendKind::Strata,
        repository: "Niko1221/Strata",
        platforms: &[ProductPlatform::Windows, ProductPlatform::Linux],
        reader: strata,
    },
    Source {
        kind: BackendKind::PolyStrata,
        repository: "simplexai-labs/PolyStrata",
        platforms: &[ProductPlatform::Windows, ProductPlatform::Linux],
        reader: more_sources::polystrata,
    },
    Source {
        kind: BackendKind::Edge0,
        repository: "Edge0-AI/Edge0",
        platforms: &[ProductPlatform::Windows],
        reader: more_sources::edge0,
    },
    Source {
        kind: BackendKind::Vllm,
        repository: "aivrar/vllm-windows-build",
        platforms: &[ProductPlatform::Windows],
        reader: more_sources::vllm,
    },
    Source {
        kind: BackendKind::FreeToken,
        repository: more_sources::FREETOKEN_REPOSITORY,
        platforms: &[ProductPlatform::Windows],
        reader: more_sources::freetoken,
    },
];

/// The engines this feed can name a newer version of on `platform`: the ones whose releases
/// carry what the product installs.
pub(crate) fn sources_for(platform: &ProductPlatform) -> Vec<BackendKind> {
    (SOURCES.iter())
        .filter(|source| source.platforms.contains(platform))
        .map(|source| source.kind)
        .collect()
}

/// The newest release of every engine of `wanted` the feed covers, with the files its plan needs;
/// one that is not wanted keeps what is known of it. `previous` is
/// what the last check wrote: an engine whose newest release is still the one the document was read
/// from is not read again, so a check that finds nothing new asks GitHub for the release lists and
/// for nothing else.
///
/// # Errors
///
/// The first [`FeedError`] when no engine could be read. One that cannot be read is no error of the
/// check: it is [`ReleasesDocument::refused`], and the other engines are answered.
pub(crate) fn check(
    client: &GitHubApi,
    platform: &ProductPlatform,
    wanted: impl Fn(BackendKind) -> bool,
    previous: Option<&ReleasesDocument>,
) -> Result<ReleasesDocument, FeedError> {
    let mut engines = BTreeMap::new();
    let mut refused: Vec<(BackendKind, FeedError)> = Vec::new();
    let mut asked = 0;
    for source in &SOURCES {
        if !source.platforms.contains(platform) {
            continue;
        }
        let last = previous.and_then(|found| found.engines.get(source.kind.as_str()));
        let found = if wanted(source.kind) {
            asked += 1;
            read_source(client, platform, source, last).unwrap_or_else(|error| {
                refused.push((source.kind, error));
                last.cloned()
            })
        } else {
            last.cloned()
        };
        if let Some(found) = found {
            engines.insert(source.kind.as_str().to_owned(), found);
        }
    }
    let nobody_answered = refused.len() == asked;
    let first = refused.into_iter().next();
    match first {
        // Nothing was looked up: the document that is there keeps its time.
        Some((_, error)) if nobody_answered => Err(error),
        first => Ok(ReleasesDocument {
            checked_ms: clock::unix_ms(),
            engines,
            refused: first.map(|(kind, error)| format!("{}: {error}", kind.as_str())),
        }),
    }
}

/// The newest release of one engine: `last` again when its newest release is still that one.
fn read_source(
    client: &GitHubApi,
    platform: &ProductPlatform,
    source: &Source,
    last: Option<&EngineRelease>,
) -> Result<Option<EngineRelease>, FeedError> {
    let releases = client.releases_of(source.repository, RELEASES_PER_PAGE)?;
    let newest = newest(&releases).map(|(_, release)| release.tag_name.as_str());
    // A release whose files are replaced in place says nothing by its tag.
    let same = |entry: &&EngineRelease| {
        newest == Some(entry.tag.as_str()) && entry.tag != more_sources::FREETOKEN_TAG
    };
    match last.filter(same) {
        Some(entry) => Ok(Some(entry.clone())),
        None => (source.reader)(client, platform, &releases),
    }
}

// --- the readers, one per engine --------------------------------------------------------------------

/// The newest release of Basalt, with the archive of the build this platform runs.
///
/// # Errors
///
/// A [`FeedError::Malformed`] for a release whose archive the release does not carry.
pub(super) fn basalt(
    _client: &GitHubApi,
    platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    let Some((version, release)) = newest(releases) else {
        return Ok(None);
    };
    let name = match platform {
        ProductPlatform::Windows => format!("basalt-v{version}-windows-x64.zip"),
        ProductPlatform::Linux => format!("basalt-v{version}-linux-x64.tar.gz"),
        ProductPlatform::Other => return Ok(None),
    };
    let Some(file) = pinned(&release.assets, &name, &release.tag_name) else {
        return Ok(None);
    };
    Ok(Some(EngineRelease {
        tag: release.tag_name.clone(),
        engines: BTreeMap::from([(
            String::new(),
            ReleaseBuild {
                version,
                file,
                extras: Vec::new(),
            },
        )]),
        control: None,
        control_version: None,
    }))
}

/// The newest release of NInfer, with the archive of the build this platform runs. The repository
/// publishes the Windows build only, so nothing is read on Linux.
///
/// # Errors
///
/// A [`FeedError::Malformed`] for a release whose archive the release does not carry.
pub(super) fn ninfer(
    _client: &GitHubApi,
    platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    if *platform != ProductPlatform::Windows {
        return Ok(None);
    }
    let Some((version, release)) = newest(releases) else {
        return Ok(None);
    };
    let name = format!("ninfer-windows-{version}-win64-cuda131.zip");
    let Some(file) = pinned(&release.assets, &name, &release.tag_name) else {
        return Ok(None);
    };
    Ok(Some(EngineRelease {
        tag: release.tag_name.clone(),
        engines: BTreeMap::from([(
            String::new(),
            ReleaseBuild {
                version,
                file,
                extras: Vec::new(),
            },
        )]),
        control: None,
        control_version: None,
    }))
}

/// The newest release of Strata, with the Control bundle and the engine package of every CUDA
/// build this platform runs, read from the feed the release publishes beside its archives.
///
/// The engine package of a release may live in an **older** release than the Control beside it,
/// which is what upstream's own feed names; the digest of such a file is read from the release
/// that carries it, and the feed's own digest must agree with it.
///
/// # Errors
///
/// A [`FeedError::Malformed`] for a feed that is not the shape this reads, and a
/// [`FeedError::Status`] for a release that cannot be read.
pub(super) fn strata(
    client: &GitHubApi,
    platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    let Some((_version, release)) = newest(releases) else {
        return Ok(None);
    };
    let Some(asset) = release
        .assets
        .iter()
        .find(|asset| asset.name == STRATA_FEED)
    else {
        return Ok(None);
    };
    let url = GitHubApi::absolute(&asset.browser_download_url)?;
    let bytes = client.get(&url, Target::Release, Target::ReleaseHop, MAX_FEED_BYTES)?;
    let feed: StrataFeed =
        serde_json::from_slice(&bytes).map_err(|source| FeedError::Malformed {
            detail: format!(
                "the feed of Strata is not the shape this reads: {:?} at line {} column {}",
                source.classify(),
                source.line(),
                source.column()
            ),
        })?;
    let control = control_of(&feed, release, platform)?;
    let engines = engines_of(client, &feed, platform, release)?;
    Ok(Some(EngineRelease {
        tag: release.tag_name.clone(),
        engines,
        control,
        // The version of the Control bundle, when the feed states one that reads as a version.
        control_version: feed
            .control
            .version
            .filter(|version| plain_version(version)),
    }))
}

/// The Control bundle of `platform`, taken from the release that carries it: the feed names the
/// file and its digest, and the release must publish the same digest for it.
///
/// # Errors
///
/// A [`FeedError::Malformed`] for a file the release does not carry or a digest the two do not
/// agree on.
fn control_of(
    feed: &StrataFeed,
    release: &ReleaseJson,
    platform: &ProductPlatform,
) -> Result<Option<ReleaseFile>, FeedError> {
    let Some(wanted) = platform_name(platform) else {
        return Ok(None);
    };
    let Some(package) = feed
        .control
        .packages
        .iter()
        .find(|package| package.platform == wanted)
    else {
        return Ok(None);
    };
    let Some(file) = pinned(&release.assets, &package.url, &release.tag_name) else {
        return Err(FeedError::Malformed {
            detail: format!("the release carries no {} of its own feed", package.url),
        });
    };
    if file.sha256 != package.sha256 {
        return Err(FeedError::Malformed {
            detail: format!(
                "the feed of Strata states another digest for {} than the release publishes",
                package.url
            ),
        });
    }
    Ok(Some(file))
}

/// The engine packages of `platform`, by the build they are for: the CUDA builds only, the
/// ones this product installs. A package named by its file alone is in `release`, the one the feed came
/// with; one named by its whole address may live in an older release, which is read for the digest
/// that release publishes.
///
/// # Errors
///
/// A [`FeedError::Malformed`] for a package that names no file or no release, and a
/// [`FeedError::Status`] for a release that cannot be read.
fn engines_of(
    client: &GitHubApi,
    feed: &StrataFeed,
    platform: &ProductPlatform,
    release: &ReleaseJson,
) -> Result<BTreeMap<String, ReleaseBuild>, FeedError> {
    let Some(wanted) = platform_name(platform) else {
        return Ok(BTreeMap::new());
    };
    let mut cache = BTreeMap::from([(release.tag_name.clone(), release.clone())]);
    let mut builds = BTreeMap::new();
    for package in &feed.engine.packages {
        if package.platform != wanted || package.backend != STRATA_BACKEND {
            continue;
        }
        let (tag, name) = file_of_release(&package.url, &release.tag_name)?;
        let release = match cache.get(&tag) {
            Some(release) => release.clone(),
            None => {
                let release = client.release_by_tag(STRATA_REPOSITORY, &tag)?;
                cache.insert(tag.clone(), release.clone());
                release
            }
        };
        let Some(file) = pinned(&release.assets, &name, &release.tag_name) else {
            return Err(FeedError::Malformed {
                detail: format!("the release {tag} carries no {name}"),
            });
        };
        if file.sha256 != package.sha256 {
            return Err(FeedError::Malformed {
                detail: format!(
                    "the feed of Strata states another digest for {name} than the release publishes"
                ),
            });
        }
        builds.insert(
            package.variant.clone(),
            ReleaseBuild {
                version: package.version.clone(),
                file,
                extras: Vec::new(),
            },
        );
    }
    Ok(builds)
}

/// The repository Strata publishes in.
const STRATA_REPOSITORY: &str = "Niko1221/Strata";

/// The name of the platform in the packages of Strata's feed.
fn platform_name(platform: &ProductPlatform) -> Option<&'static str> {
    match platform {
        ProductPlatform::Windows => Some("windows-x86_64"),
        ProductPlatform::Linux => Some("linux-x86_64"),
        ProductPlatform::Other => None,
    }
}

/// The release and the file a package of Strata's feed names: the last two parts of its address, or
/// the file alone for a package of the release `own` that carries the feed.
fn file_of_release(url: &str, own: &str) -> Result<(String, String), FeedError> {
    let (address, name) = url.rsplit_once('/').unwrap_or((own, url));
    let tag = address.rsplit('/').next().unwrap_or_default();
    if name.is_empty() || tag.is_empty() {
        return Err(FeedError::Malformed {
            detail: format!("{url} names no file of a release"),
        });
    }
    Ok((tag.to_owned(), name.to_owned()))
}

/// The newest release of the list by the version its tag names: GitHub lists the releases by the
/// day they were made, and a version line that was patched after another release came out is the
/// newer one.
fn newest(releases: &[ReleaseJson]) -> Option<(String, &ReleaseJson)> {
    let mut best: Option<(String, &ReleaseJson)> = None;
    for release in releases {
        let Some(version) = tag_version(&release.tag_name) else {
            continue;
        };
        let better = match &best {
            None => true,
            Some((current, _)) => newer(&version, current),
        };
        if better {
            best = Some((version, release));
        }
    }
    best
}

/// The version a tag names: `v0.7.2` is `0.7.2`, and a tag that names no version is none.
fn tag_version(tag: &str) -> Option<String> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    (!version.is_empty()).then(|| version.to_owned())
}

/// The file of a release that a SHA-256 digest pins: its name, the release that carries it, the
/// digest and the size the release states. `None` when the release carries no such file or no
/// digest for it: nothing pins it, so nothing installs it.
fn pinned(assets: &[AssetJson], name: &str, tag: &str) -> Option<ReleaseFile> {
    let asset = assets.iter().find(|asset| asset.name == name)?;
    let sha256 = sha256_hex(asset.digest.as_deref()?)?;
    Some(ReleaseFile {
        name: name.to_owned(),
        tag: tag.to_owned(),
        sha256,
        bytes: asset.size.filter(|bytes| *bytes > 0),
    })
}

/// Whether `left` names a newer version than `right`: part by part, the number first and the
/// text after it when the numbers are equal. A text that is no version at all never wins against
/// one that is.
pub(super) fn newer(left: &str, right: &str) -> bool {
    let mut left = left.split('.').map(part);
    let mut right = right.split('.').map(part);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return false,
            (Some(part), None) => return part > (0, ""),
            (None, Some(_)) => return false,
            (Some(one), Some(other)) => {
                if one != other {
                    return one > other;
                }
            }
        }
    }
}

/// Whether the offered version is worth an update from `other`: a newer one, or another commit of
/// the same version. What follows a `+` names a commit and has no order, and the release that
/// carries such a build (FreeToken's) carries the newest one only.
fn ahead(offered: &str, other: &str) -> bool {
    match (offered.split_once('+'), other.split_once('+')) {
        (Some((left, commit)), Some((right, had))) if left == right => commit != had,
        _ => newer(offered, other),
    }
}

/// One part of a version: the number it starts with, and the text after it.
fn part(text: &str) -> (u64, &str) {
    let digits = text.len()
        - text
            .trim_start_matches(|byte: char| byte.is_ascii_digit())
            .len();
    let (head, tail) = text.split_at(digits);
    (head.parse::<u64>().unwrap_or(0), tail)
}

// --- the document ------------------------------------------------------------------------------------

/// The document of the last check, written atomically and private to the user.
pub(crate) fn document_path(paths: &ProductPaths) -> PathBuf {
    paths.feeds.join(DOCUMENT_FILE)
}

/// The document of the last check: `None` when there is none, when the path is not a regular file
/// of at most [`MAX_DOCUMENT_BYTES`], and when its bytes are not the feed's shape.
///
/// The document is an edge, so it is judged on the way in: a file whose digest is no SHA-256 pins
/// nothing, a version that is no version names no release, and a name or a tag that carries a
/// path could point an install at another place than the release it names. An engine whose files
/// are not all of that kind is left out of the document.
pub(crate) fn read_document(path: &Path) -> Option<ReleasesDocument> {
    let file = open_regular_within(path, MAX_DOCUMENT_BYTES).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_DOCUMENT_BYTES).read_to_end(&mut bytes).ok()?;
    let mut found: ReleasesDocument = serde_json::from_slice(&bytes).ok()?;
    found.engines.retain(|_, release| {
        release.engines.values().all(|build| {
            pinned_digest(&build.file.sha256)
                && plain_version(&build.version)
                && plain_name(&build.file.name)
                && plain_name(&build.file.tag)
                && (build.extras.iter()).all(|file| {
                    pinned_digest(&file.sha256) && plain_name(&file.name) && plain_name(&file.tag)
                })
        }) && release.control.as_ref().is_none_or(|control| {
            pinned_digest(&control.sha256) && plain_name(&control.name) && plain_name(&control.tag)
        }) && release
            .control_version
            .as_ref()
            .is_none_or(|version| plain_version(version))
    });
    Some(found)
}

/// Whether a text names a version: every part of it starts with a number.
fn plain_version(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            part.chars()
                .next()
                .is_some_and(|byte| byte.is_ascii_digit())
        })
}

/// Whether a text is a name of a file or a tag of a release: no path in it, so that the address
/// the recipe builds from it stays the address of that release.
fn plain_name(text: &str) -> bool {
    !text.is_empty() && !text.contains('/') && !text.contains('\\') && !text.contains("..")
}

/// Whether a digest is one SHA-256: 64 lowercase hex characters.
fn pinned_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

// --- the feed the facts read: opened once per read, and no network -------------------------------------

/// The product's feed of the newer releases of the engines that publish archives: what the last
/// check wrote under the data root.
///
/// [`ReleaseFeed::reads`] answers the two questions of one facts read: `available` is whether
/// this platform has an engine whose releases the product can install, and the offer comes from
/// [`read_document`], opened **once** for every build that read answers. No network is read on
/// this path, and a plan's download address is the recipe's own, never a URL the document holds.
pub(crate) struct CachedReleasesFeed {
    paths: ProductPaths,
    platform: ProductPlatform,
    sources: Vec<BackendKind>,
}

impl CachedReleasesFeed {
    /// The feed of `paths`, offering the releases of `platform`.
    pub(crate) fn new(paths: ProductPaths, platform: ProductPlatform) -> Self {
        let sources = sources_for(&platform);
        Self {
            paths,
            platform,
            sources,
        }
    }

    /// The engines this feed can name a newer version of.
    pub(crate) fn sources(&self) -> Vec<BackendKind> {
        self.sources.clone()
    }
}

impl ReleaseFeed for CachedReleasesFeed {
    fn reads(&self) -> FeedReads<'_> {
        let found = read_document(&document_path(&self.paths));
        let platform = &self.platform;
        FeedReads::new(
            !self.sources.is_empty(),
            &self.sources,
            move |kind, installed| {
                found
                    .as_ref()
                    .and_then(|found| offer(platform, kind, found, installed))
            },
        )
    }
}

/// The offer of one engine: a version newer than the installed one **and** newer than the
/// recipe's pin, with the plan the engine's own recipe builds for the files the release
/// published — or, for an engine whose newest release pairs a newer Control with the engine
/// package of an older release, that Control ([`control_offer`]).
///
/// Nothing here installs: the plan goes to the window, and the person's click installs it.
fn offer(
    platform: &ProductPlatform,
    kind: BackendKind,
    found: &ReleasesDocument,
    installed: &RuntimeRegistration,
) -> Option<NewerVersion> {
    let release = found.engines.get(kind.as_str())?;
    let build = installed_build(installed)?;
    let offered = release.engines.get(&build)?;
    let pin = recipes::tested_version(kind, platform)?;
    if ahead(&offered.version, &installed.version) && ahead(&offered.version, pin) {
        let plan = plan_of(platform, kind, release, &build, offered)?;
        return Some(NewerVersion {
            version: offered.version.clone(),
            plan,
        });
    }
    control_offer(platform, kind, release, installed)
}

/// The offer of a newer Control beside an engine that did not move: upstream's newest release pairs
/// its Control bundle with the engine package of an older release, and that pair is the newest
/// Strata there is. It is offered only where the engine installed is the one the document names and
/// the Control installed is read from its own bundle record and is older than both the one the feed
/// names and the one this release pins. The plan then installs that Control beside the engine
/// package the document already holds.
fn control_offer(
    platform: &ProductPlatform,
    kind: BackendKind,
    release: &EngineRelease,
    installed: &RuntimeRegistration,
) -> Option<NewerVersion> {
    let build = installed_build(installed)?;
    let offered = release.engines.get(&build)?;
    if offered.version != installed.version {
        return None;
    }
    let newest = release.control_version.as_deref()?;
    let pin = recipes::tested_control_version(kind, platform)?;
    let at = installed_control_version(installed.runtime_dir.as_ref()?)?;
    if !newer(newest, &at) || !newer(newest, pin) {
        return None;
    }
    let plan = plan_of(platform, kind, release, &build, offered)?;
    Some(NewerVersion {
        version: format!("Control {newest}"),
        plan,
    })
}

/// The version of the Control bundle installed in `dir`, from the record the bundle carries
/// (`BUNDLE.json`): `None` when there is none, when it is not a Control bundle, and when it states
/// no version. Nothing is started and no program is asked.
fn installed_control_version(dir: &Path) -> Option<String> {
    let file = open_regular_within(&dir.join(BUNDLE_RECORD), MAX_BUNDLE_BYTES).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_BUNDLE_BYTES).read_to_end(&mut bytes).ok()?;
    let record: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if record.get("component")?.as_str()? != "strata-control" {
        return None;
    }
    let version = record.get("version")?.as_str()?;
    plain_version(version).then(|| version.to_owned())
}

/// The build of the installed runtime, as the folder of the install names it: `0.1.84-cuda13` is
/// the CUDA 13 build, and an engine with one build names none.
fn installed_build(installed: &RuntimeRegistration) -> Option<String> {
    let dir = installed.runtime_dir.as_ref()?;
    let name = dir.file_name()?.to_str()?;
    // A version may hold a dash of its own (PolyStrata's `0.2.20-poly.17`).
    if name == installed.version {
        return Some(String::new());
    }
    match name.split_once('-') {
        Some((_, build)) => Some(build.to_owned()),
        None => Some(String::new()),
    }
}

/// The plan of one engine's release: the engine's own recipe, with the files the release
/// published.
fn plan_of(
    platform: &ProductPlatform,
    kind: BackendKind,
    release: &EngineRelease,
    build: &str,
    offered: &ReleaseBuild,
) -> Option<InstallPlan> {
    match kind {
        BackendKind::Basalt => {
            recipes::basalt_release_plan(platform, &offered.version, &offered.file).ok()
        }
        BackendKind::NInfer => recipes::ninfer_release_plan(&offered.version, &offered.file).ok(),
        BackendKind::Strata => {
            let control = release.control.as_ref()?;
            let variant = recipes::StrataVariant::from_key(build)?;
            recipes::strata_release_plan(
                platform,
                &offered.version,
                control,
                &offered.file,
                variant,
            )
            .ok()
        }
        BackendKind::PolyStrata => recipes::polystrata_release_plan(
            platform,
            &offered.version,
            &offered.file,
            offered.extras.first()?,
        ),
        BackendKind::Edge0 => Some(recipes::edge0_release_plan(&offered.version, &offered.file)),
        BackendKind::Vllm | BackendKind::FreeToken => recipes::windows_python::release_plan(
            kind,
            &offered.version,
            std::iter::once(&offered.file).chain(&offered.extras),
        ),
        BackendKind::LlamaCpp => None,
    }
}

// --- the feed Strata publishes ------------------------------------------------------------------------

/// The feed Strata publishes beside its archives, in the shape it writes it.
#[derive(Debug, Deserialize)]
struct StrataFeed {
    /// The Control bundle of every platform.
    #[serde(default)]
    control: StrataControl,
    /// The engine packages of every platform and build.
    #[serde(default)]
    engine: StrataEngines,
}

/// The Control bundles of Strata's feed.
#[derive(Debug, Default, Deserialize)]
struct StrataControl {
    /// The version of the bundles the feed names.
    #[serde(default)]
    version: Option<String>,
    /// The bundles, one per platform.
    #[serde(default)]
    packages: Vec<StrataControlPackage>,
}

/// One Control bundle of Strata's feed.
#[derive(Debug, Deserialize)]
struct StrataControlPackage {
    /// The platform the bundle is for (`linux-x86_64`).
    platform: String,
    /// The name the release carries the bundle under.
    url: String,
    /// The SHA-256 the feed states for it.
    sha256: String,
}

/// The engine packages of Strata's feed.
#[derive(Debug, Default, Deserialize)]
struct StrataEngines {
    /// The packages, one per platform and build.
    #[serde(default)]
    packages: Vec<StrataEnginePackage>,
}

/// One engine package of Strata's feed.
#[derive(Debug, Deserialize)]
struct StrataEnginePackage {
    /// The version of the engine.
    version: String,
    /// The platform the package is for.
    platform: String,
    /// The backend the package is built for (`cuda`).
    backend: String,
    /// The build the package is for (`cuda13`).
    #[serde(default)]
    variant: String,
    /// Where the package is served from.
    url: String,
    /// The SHA-256 the feed states for it.
    sha256: String,
}
