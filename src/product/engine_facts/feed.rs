//! Where newer versions of an engine come from.
//!
//! The Engines screen can offer a version newer than the one this release has tried (D-047), but
//! only the person's click installs it, and only while the setting is on. Naming a newer version
//! needs a list of releases and a plan with a pinned digest for each. [`llama`] is that feed for
//! llama.cpp: the build of the newest **stable** release, digest-pinned by what the release
//! publishes, kept as one document under the product's data root.
//!
//! A facts read opens a feed **once** ([`ReleaseFeed::reads`]) and answers every build of that read
//! from what it opened. [`FeedReads::available`] is whether the product has a feed for this system
//! at all — the rule of the install recipes, not the fact that a check has already answered, which
//! is what lets the window offer the switch on a machine that has never checked — and
//! [`FeedReads::newer`] is the offer, `None` while no document is there to read. No network is read
//! here, and nothing is installed by a feed: the plan it hands the window is the recipe's own for
//! the installed variant, and its download address is the recipe's, never one an answer named.
//!
//! The document is written by the service, on one background thread at a time, while the setting
//! is on (`ProductService::check_engine_releases`, `service::engines`): the service owns the
//! thread, the writing and the log line of a refusal. [`NoFeed`] is what a test hands in where it
//! wants no offer at all.

mod llama;

#[cfg(test)]
mod llama_tests;

#[cfg(test)]
pub(crate) use llama::FeedAsset;
pub(crate) use llama::{
    CachedLlamaFeed, FeedDocument, FeedError, LlamaReleases, check as check_releases,
    document_path, read_document,
};

use super::NewerVersion;
use crate::backend_kind::BackendKind;
use crate::product::types::RuntimeRegistration;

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

/// What one facts read knows about newer versions: whether the feed exists for this system, and
/// the offers it can name, all from the one thing the feed opened.
pub(crate) struct FeedReads<'a> {
    /// Whether this product has a source of newer versions for this system at all.
    pub(crate) available: bool,
    /// What this read can offer, named by the one thing the feed opened.
    newer: Offers<'a>,
}

impl FeedReads<'_> {
    /// What one read knows: whether the feed exists for this system, and the offers it names.
    pub(crate) fn new<'a>(
        available: bool,
        newer: impl Fn(BackendKind, &RuntimeRegistration) -> Option<NewerVersion> + 'a,
    ) -> FeedReads<'a> {
        FeedReads {
            available,
            newer: Box::new(newer),
        }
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

/// The source that names nothing: what a test hands in when it wants no offer. The product's own
/// feed is [`llama`], so this one exists only where a test says "nothing newer".
#[cfg(test)]
pub(crate) struct NoFeed;

#[cfg(test)]
impl ReleaseFeed for NoFeed {
    fn reads(&self) -> FeedReads<'_> {
        FeedReads::new(false, |_, _| None)
    }
}
