//! Where newer versions of an engine come from.
//!
//! The Engines screen can offer a version newer than the one this release has tried, but
//! only the person's click installs it, and only while the setting is on. Naming a newer version
//! needs a list of releases and a plan with a pinned digest for each. Two feeds do that:
//!
//! - [`llama`] is the feed for llama.cpp: the build of the newest **stable** release, digest-pinned
//!   by what the release publishes, kept as one document under the product's data root;
//! - [`releases`] is the feed for the engines that publish release archives of their own (Basalt,
//!   NInfer and Strata): the newest release upstream offers, with the files it published and the
//!   digests it published for them.
//!
//! Both ask GitHub through one client (`github`), so the hosts, the caps and the hops are one home
//! and not two. A facts read opens the feeds **once** ([`ReleaseFeed::reads`) and answers every
//! build of that read from what it opened. [`FeedReads::available`] is whether the product has a
//! feed for this system at all — the rule of the install recipes, not the fact that a check has
//! already answered, which is what lets the window offer the switch on a machine that has never
//! checked — and [`FeedReads::newer`] is the offer, `None` while no document is there to read. No
//! network is read here, and nothing is installed by a feed: the plan it hands the window is the
//! recipe's own for the installed variant, and its download address is the recipe's, never one an
//! answer named.
//!
//! The documents are written by the service, on one background thread at a time, while the setting
//! is on (`ProductService::check_engine_releases`, `service::engines`): the service owns the
//! thread, the writing and the log line of a refusal. [`NoFeed`] is what a test hands in where it
//! wants no offer at all.

mod github;
mod llama;
mod releases;

#[cfg(test)]
mod llama_tests;
#[cfg(test)]
mod releases_tests;

pub(crate) use github::{GitHubApi, Target};
#[cfg(test)]
pub(crate) use llama::FeedAsset;
pub(crate) use llama::{
    CachedLlamaFeed, FeedDocument, check as check_releases, document_path, installed_variant,
    read_document,
};
pub(crate) use releases::{
    CachedReleasesFeed, ReleasesDocument, check as check_release_archives,
    document_path as archives_document_path, read_document as read_archives_document,
};

use super::NewerVersion;
use crate::backend_kind::BackendKind;
use crate::product::recipes;
use crate::product::types::{ProductPlatform, RuntimeRegistration};
use std::path::PathBuf;

/// Why a check of a release feed refused. Every variant is a refusal, never a fact the window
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
    /// The newest release of one engine could not be read; the others were answered.
    #[error("{detail}")]
    Release { detail: String },
    #[error("{tag} is not a stable release (draft {draft}, prerelease {prerelease})")]
    NotStable {
        tag: String,
        draft: bool,
        prerelease: bool,
    },
    #[error("the feed document {path}: {source}", path = path.display())]
    Store {
        path: PathBuf,
        #[source]
        source: crate::product::StorageError,
    },
    #[error("this process is a test build and asks GitHub nothing: hand the service its own check")]
    TestProcess,
    #[error("the client for the release feed could not be built: {source}")]
    Client {
        #[source]
        source: reqwest::Error,
    },
}

/// A source of versions newer than the ones this release has tried.
pub(crate) trait ReleaseFeed: Send + Sync {
    /// Open this feed for one facts read: what it reads is opened once here, and every build of
    /// that read is answered from that one answer.
    fn reads(&self) -> FeedReads<'_>;
}

/// The offers of one read: a version of `kind` newer than the one `installed` holds that no recipe
/// has tried, with the plan that installs it **over that registration** (the plan is filed under its
/// id), or `None` when there is none.
type Offers<'a> = Box<dyn Fn(BackendKind, &RuntimeRegistration) -> Option<NewerVersion> + 'a>;

/// What one facts read knows about newer versions: whether the feed exists for this system, the
/// engines it covers, and the offers it can name, all from the one thing the feed opened.
pub(crate) struct FeedReads<'a> {
    /// Whether this product has a source of newer versions for this system at all.
    pub(crate) available: bool,
    /// The engines this feed can name a newer version of; empty where it has none. An engine that
    /// is not named here has no source: the window must not say of it that nothing newer was found.
    sources: &'a [BackendKind],
    /// What this read can offer, named by the one thing the feed opened.
    newer: Offers<'a>,
}

impl FeedReads<'_> {
    /// What one read knows: whether the feed exists for this system, the engines it covers, and the
    /// offers it names.
    pub(crate) fn new<'a>(
        available: bool,
        sources: &'a [BackendKind],
        newer: impl Fn(BackendKind, &RuntimeRegistration) -> Option<NewerVersion> + 'a,
    ) -> FeedReads<'a> {
        FeedReads {
            available,
            sources,
            newer: Box::new(newer),
        }
    }

    /// Whether this read can name a newer version of `kind`: the feed covers that engine.
    pub(crate) fn covers(&self, kind: BackendKind) -> bool {
        self.sources.contains(&kind)
    }

    /// The offer for `installed`, from what this read opened.
    pub(crate) fn newer(
        &self,
        kind: BackendKind,
        installed: &RuntimeRegistration,
    ) -> Option<NewerVersion> {
        (self.newer)(kind, installed)
    }
}

/// The feeds of this product, opened once per facts read: llama.cpp's stable releases and the
/// release archives of the engines that publish them.
///
/// The two are opened together because a facts read asks both the same questions, and the engines
/// they cover are one list: the window says of an engine that no source looks up for it only when
/// neither feed knows it.
pub(crate) struct CachedFeeds {
    llama: CachedLlamaFeed,
    archives: CachedReleasesFeed,
    /// The engines the two feeds cover, in the order the kinds are listed.
    sources: Vec<BackendKind>,
}

impl CachedFeeds {
    /// The feeds of `paths`, offering the releases of `platform` on this host's architecture.
    pub(crate) fn new(
        paths: crate::product::paths::ProductPaths,
        platform: &ProductPlatform,
    ) -> Self {
        let llama = CachedLlamaFeed::new(paths.clone(), platform.clone());
        let archives = CachedReleasesFeed::new(paths, platform.clone());
        let mut sources = Vec::new();
        if recipes::llama_installable(platform, std::env::consts::ARCH) {
            sources.push(BackendKind::LlamaCpp);
        }
        for kind in archives.sources() {
            if !sources.contains(&kind) {
                sources.push(kind);
            }
        }
        Self {
            llama,
            archives,
            sources,
        }
    }
}

impl ReleaseFeed for CachedFeeds {
    fn reads(&self) -> FeedReads<'_> {
        let llama = self.llama.reads();
        let archives = self.archives.reads();
        let available = llama.available || archives.available;
        FeedReads::new(available, &self.sources, move |kind, installed| {
            llama
                .newer(kind, installed)
                .or_else(|| archives.newer(kind, installed))
        })
    }
}

/// The source that names nothing: what a test hands in when it wants no offer. The product's own
/// feed is [`llama`] and [`releases`], so this one exists only where a test says "nothing newer".
#[cfg(test)]
pub(crate) struct NoFeed;

#[cfg(test)]
impl ReleaseFeed for NoFeed {
    fn reads(&self) -> FeedReads<'_> {
        FeedReads::new(false, &[], |_, _| None)
    }
}
