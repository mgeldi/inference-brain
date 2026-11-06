//! The page the window was on, kept by the core so that a window built again opens on it.
//!
//! The shell destroys the webview when the window is closed (the hidden state is the tray, and a
//! webview is hundreds of megabytes) and builds a new one when it is shown. The page is a hash
//! route (`index.html#/models/aster`), so the one fact a new window needs to come back to where
//! the old one was is that fragment. The shell reads it from the address of the window before it
//! destroys it and hands it back to the builder; this module is the cell between the two, and the
//! check that what comes back is a route and nothing else: the fragment ends up in an address the
//! webview loads, so it is short and made of the characters of a path and a query only.
//!
//! Everything else a new window needs it asks for the way every window does — the preferences, the
//! newest dashboard and the product state by command, and the connection by the shell's replay
//! ([`DesktopCore::connection_known`](super::DesktopCore::connection_known)).

use crate::sync::LockExt;
use std::sync::Mutex;

/// The longest route kept. The longest route of the app is a model key under `/models/`.
const LONGEST: usize = 160;

/// The route a window may be sent back to: a fragment that starts with one `/` and holds only the
/// characters of a path and a query. Anything else is no route, and the window opens on the start.
pub(crate) fn clean(fragment: &str) -> Option<String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "/-_.~%:@+=&?".contains(c);
    let shaped = fragment.starts_with('/') && !fragment.starts_with("//");
    (shaped && fragment.len() <= LONGEST && fragment.chars().all(allowed))
        .then(|| fragment.to_owned())
}

/// The route of the window that was closed last.
#[derive(Debug, Default)]
pub(crate) struct RouteMemory {
    slot: Mutex<Option<String>>,
}

impl RouteMemory {
    /// Keeps `fragment` when it is a route, and forgets the old one when it is not: a window that
    /// closed on a page the shell cannot vouch for comes back on the start.
    pub(crate) fn remember(&self, fragment: Option<&str>) {
        *self.slot.lock_recover() = fragment.and_then(clean);
    }

    /// The route to open on, if the last window closed on one.
    pub(crate) fn recall(&self) -> Option<String> {
        self.slot.lock_recover().clone()
    }
}
