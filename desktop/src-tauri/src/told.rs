//! Says a line once for as long as it stays the same.
//!
//! The Engines facts carry, for the log, why the catalog does not load as the daemon loads it. The
//! window asks for the facts whenever the page opens and again on "Check again", so a log line per
//! read would flood the log while the catalog stays as it is. [`Told`] remembers (as a hash, in an
//! atomic: the shell takes no lock) the line it last let through: the same line again is held back,
//! a different one is let through, and none at all forgets, so that the line comes back when the
//! trouble does.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// What was last said, as a hash; `NOTHING` before anything was.
pub(crate) struct Told(AtomicU64);

/// The hash of no line. A line that hashes to it is let through once and held back after, and not
/// held back at all: the odds are those of a 64-bit collision.
const NOTHING: u64 = 0;

impl Told {
    pub(crate) const fn new() -> Self {
        Self(AtomicU64::new(NOTHING))
    }

    /// Whether `line` is to be said now: it is one, and it is not the one said last.
    pub(crate) fn fresh(&self, line: Option<&str>) -> bool {
        let now = line.map_or(NOTHING, |line| {
            let mut hasher = DefaultHasher::new();
            line.hash(&mut hasher);
            hasher.finish().max(NOTHING + 1)
        });
        let before = self.0.swap(now, Ordering::SeqCst);
        now != NOTHING && now != before
    }
}
