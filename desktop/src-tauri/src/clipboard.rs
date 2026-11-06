//! The clipboard of the token door, and the time the token stays on it.
//!
//! `token_copy` puts the gateway token on the clipboard from Rust, and the webview never sees it
//! (AD-3). The reveal shows it for thirty seconds and then forgets it, so the clipboard does the
//! same: [`HOLD`] after the copy, if the clipboard still holds the value, it is emptied. "Still the
//! value" is a comparison of fingerprints; the shell keeps no copy of the token to compare with,
//! only a hash of it, which cannot be turned back into it. A clipboard that holds something else
//! by then — the owner copied a line of text — is left alone.
//!
//! [`Pasteboard`] is the toolkit's clipboard as this module needs it; the production one is
//! [`crate::doors::AppBoard`], a test hands one that records. The expiry is driven by the shell's
//! watch ([`TokenClipboard::expire`], once a second): no thread of its own.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use inference_brain::desktop::{DesktopError, SecretSink};
use inference_brain::product::Cause;

use crate::commands::ShellError;

/// How long the token stays on the clipboard: the bound of the reveal.
pub(crate) const HOLD: Duration = Duration::from_secs(30);

/// A hash of `text`, for "is this still what I put there". Not a secret and not reversible.
pub(crate) fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The clipboard of the desktop, as the token door uses it.
pub(crate) trait Pasteboard: Send + Sync {
    /// Puts `text` on the clipboard.
    fn put(&self, text: &str) -> Result<(), ShellError>;
    /// Whether the clipboard now holds text with this fingerprint. `false` when it cannot be read:
    /// what cannot be seen is not cleared.
    fn holds(&self, print: u64) -> bool;
    /// Empties the clipboard.
    fn clear(&self) -> Result<(), ShellError>;
}

/// The door the shell holds: it is the [`SecretSink`] of `token_copy`, and it forgets.
pub(crate) trait TokenClipboard: SecretSink {
    /// Called by the watch once a second: empties the clipboard when the token has been on it for
    /// [`HOLD`] and is still the only thing on it.
    fn expire(&self, now: Instant);
}

/// The clipboard door over a [`Pasteboard`].
pub(crate) struct Clipboard<P: Pasteboard> {
    board: P,
    /// The moment the clock of `due` counts from.
    origin: Instant,
    /// The fingerprint of the token that was put there last.
    print: AtomicU64,
    /// Milliseconds after `origin` at which it expires, plus one; zero is "nothing to forget".
    due: AtomicU64,
}

impl<P: Pasteboard> Clipboard<P> {
    /// A door over `board`, with nothing on it yet.
    pub(crate) fn new(board: P) -> Self {
        Self {
            board,
            origin: Instant::now(),
            print: AtomicU64::new(0),
            due: AtomicU64::new(0),
        }
    }

    fn millis_since_origin(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.origin).as_millis()).unwrap_or(u64::MAX)
    }
}

impl<P: Pasteboard> SecretSink for Clipboard<P> {
    fn write(&self, secret: &str) -> Result<(), DesktopError> {
        self.board
            .put(secret)
            .map_err(|error| DesktopError::Token {
                source: Cause::message(error.to_string()),
            })?;
        self.print.store(fingerprint(secret), Ordering::SeqCst);
        let due = self.millis_since_origin(Instant::now()) + millis(HOLD) + 1;
        self.due.store(due, Ordering::SeqCst);
        Ok(())
    }
}

impl<P: Pasteboard> TokenClipboard for Clipboard<P> {
    fn expire(&self, now: Instant) {
        let due = self.due.load(Ordering::SeqCst);
        if due == 0 || self.millis_since_origin(now) + 1 < due {
            return;
        }
        // one look per copy: whoever swaps the deadline out is the one that clears
        if self.due.swap(0, Ordering::SeqCst) == 0 {
            return;
        }
        if self.board.holds(self.print.load(Ordering::SeqCst))
            && let Err(error) = self.board.clear()
        {
            say!("inference-brain: the clipboard was not emptied: {error}");
        }
    }
}

fn millis(span: Duration) -> u64 {
    u64::try_from(span.as_millis()).unwrap_or(u64::MAX)
}
