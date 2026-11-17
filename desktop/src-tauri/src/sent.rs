//! What the page already holds: the digest of the last dashboard the shell sent to the window, so
//! a poll that answered the very document the page has is not sent again.
//!
//! The dashboard event is the one the poller sends on every answer, and its document is the size
//! of the catalog (178 KB for 70 models). The core tells each view's digest (`DashboardView::digest`:
//! a hash of the daemon's own answer, present only for an answer that states its own time, so a page
//! that counts from a document's clock never misses one). [`Sent::is_news`] says whether an event
//! goes out: a dashboard whose digest is the one sent last does not. Every other event, and a
//! dashboard with no digest, always goes out.
//!
//! The memory is the page's, not the shell's: [`Sent::forget`] empties it when a page reports that
//! it painted (`Shell::app_ready`). A page that was built after the last one went away has missed
//! whatever was sent before its listeners were attached, and a page that is told only changes would
//! then keep a stale document until something moved; forgetting makes the next poll send the document
//! whole. It is one atomic, like `told::Told`: no lock, and a racing `forget` costs at most one
//! document sent twice. Platform neutral. Start at [`Sent::is_news`].

use std::sync::atomic::{AtomicU64, Ordering};

use inference_brain::desktop::DesktopEvent;

/// The memory of nothing sent. A real digest of this value is kept as the next one up, so it is
/// held back like any other.
const NOTHING: u64 = 0;

/// The last dashboard digest the window was sent.
pub(crate) struct Sent(AtomicU64);

impl Sent {
    pub(crate) const fn new() -> Self {
        Self(AtomicU64::new(NOTHING))
    }

    /// Whether `event` is to be sent: it is not the dashboard sent last. The event that is sent is
    /// remembered; one that has no digest makes the next dashboard a new one.
    pub(crate) fn is_news(&self, event: &DesktopEvent) -> bool {
        let DesktopEvent::Dashboard(view) = event else {
            return true;
        };
        let Some(digest) = view.digest() else {
            self.forget();
            return true;
        };
        let digest = digest.max(NOTHING + 1);
        self.0.swap(digest, Ordering::SeqCst) != digest
    }

    /// The window holds nothing: the next dashboard is sent whatever it is.
    pub(crate) fn forget(&self) {
        self.0.store(NOTHING, Ordering::SeqCst);
    }
}
