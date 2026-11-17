//! What the page already holds: the last dashboard the shell sent to the window and the revision of
//! the model list it sent with it, so a poll that answered the very document the page has is not
//! sent again, and a document whose list the page holds is sent without it.
//!
//! The dashboard event is the one the poller sends on every answer, and its document is the size
//! of the catalog (178 KB for 70 models, 229 KB for 150). Two rules keep that off the wire:
//!
//! - The core tells each view's digest (`DashboardView::digest`: a hash of the daemon's own answer,
//!   present only for an answer that states its own time, so a page that counts from a document's
//!   clock never misses one). [`Sent::route`] says [`Sending::Nothing`] for a dashboard whose digest
//!   is the one sent last.
//! - 98 % of the document is the model list, which moves only when the daemon's `models_revision`
//!   does (a live daemon's document differs at every poll in eight small leaves and nothing else).
//!   A dashboard whose revision is the one whose list was sent last is [`Sending::WithoutList`]:
//!   the page keeps the list it has. A dashboard with no revision (a daemon that keeps none) always
//!   goes with its list.
//!
//! Every other event, and a dashboard with no digest, always goes out.
//!
//! The memory is the page's, not the shell's: [`Sent::forget`] empties it when a page reports that
//! it painted (`Shell::app_ready`). A page that was built after the last one went away has missed
//! whatever was sent before its listeners were attached, and a page that is told only changes would
//! then keep a stale document until something moved; forgetting makes the next poll send the document
//! whole, list included, to every page there is (the toolkit's `emit` reaches all of them, so a
//! second page's report gives the first one a second whole document, which it holds already). The
//! page has its own safety net: a document without a list, for a revision it holds none for, is
//! answered by a read of the whole document by command (`desktop/ui/src/api/dashboardList.ts`), so
//! a racing `forget`, a listener attached late or an event the page could not read costs one read,
//! never a list that stays stale. The memory is two atomics, like `told::Told`: no lock. Platform
//! neutral. Start at [`Sent::route`].

use std::sync::atomic::{AtomicU64, Ordering};

use inference_brain::desktop::{DesktopEvent, Listing};

/// The memory of nothing sent. A real digest or revision is kept as the next one up, so it is
/// held back like any other.
const NOTHING: u64 = 0;

/// What the shell does with one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sending {
    /// The page holds this very document: nothing goes out.
    Nothing,
    /// The event goes out as it stands.
    Whole,
    /// A dashboard goes out without its model list: the page holds the list of its revision.
    WithoutList,
}

impl Sending {
    /// How a dashboard that goes out is written: with or without its list.
    pub(crate) const fn listing(self) -> Listing {
        match self {
            Self::WithoutList => Listing::Held,
            Self::Nothing | Self::Whole => Listing::Whole,
        }
    }
}

/// The last dashboard digest the window was sent, and the revision of the last model list.
pub(crate) struct Sent {
    digest: AtomicU64,
    revision: AtomicU64,
}

impl Sent {
    pub(crate) const fn new() -> Self {
        Self {
            digest: AtomicU64::new(NOTHING),
            revision: AtomicU64::new(NOTHING),
        }
    }

    /// What is to be done with `event`. What goes out is remembered: a dashboard that is sent
    /// whole puts its revision in the memory, one with no digest makes the next dashboard a new
    /// one, and one with no revision makes the next one carry its list.
    pub(crate) fn route(&self, event: &DesktopEvent) -> Sending {
        let DesktopEvent::Dashboard(view) = event else {
            return Sending::Whole;
        };
        match view.digest() {
            None => self.digest.store(NOTHING, Ordering::SeqCst),
            Some(digest) => {
                let digest = digest.max(NOTHING + 1);
                if self.digest.swap(digest, Ordering::SeqCst) == digest {
                    return Sending::Nothing;
                }
            }
        }
        self.list_of(event.models_revision())
    }

    /// Whether a dashboard of this revision carries its list.
    fn list_of(&self, revision: Option<u64>) -> Sending {
        let Some(revision) = revision else {
            self.revision.store(NOTHING, Ordering::SeqCst);
            return Sending::Whole;
        };
        let revision = revision.saturating_add(1);
        if self.revision.swap(revision, Ordering::SeqCst) == revision {
            Sending::WithoutList
        } else {
            Sending::Whole
        }
    }

    /// The window holds nothing: the next dashboard is sent whatever it is, list included.
    pub(crate) fn forget(&self) {
        self.digest.store(NOTHING, Ordering::SeqCst);
        self.revision.store(NOTHING, Ordering::SeqCst);
    }
}
