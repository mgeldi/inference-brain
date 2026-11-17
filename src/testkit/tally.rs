//! A count per name, for the test that pins how many times a piece of code did a costly thing.
//!
//! A catalog text is parsed in several places (the edit engine, the loader), and a test that
//! asserts "once per call" cannot read a count off the code under test, so the code notes each
//! parse here (test builds only) under the name of the text, and the test reads the count of its
//! own text back. The name of a text is its first line ([`first_line`]): a test writes a comment
//! there that no other test uses, and a text made from it (an edit of it) keeps the name. That
//! keeps tests that run in parallel, in one process, out of each other's counts. Start at
//! [`Tally`].

use crate::sync::LockExt;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// How many times each name was noted. A `static` of the code that counts.
pub(crate) struct Tally {
    counts: Mutex<BTreeMap<String, usize>>,
}

impl Tally {
    pub(crate) const fn new() -> Self {
        Self {
            counts: Mutex::new(BTreeMap::new()),
        }
    }

    /// One more for `name`.
    pub(crate) fn note(&self, name: &str) {
        let mut counts = self.counts.lock_recover();
        let count = counts.entry(name.to_owned()).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// How many times `name` was noted.
    pub(crate) fn count(&self, name: &str) -> usize {
        self.counts.lock_recover().get(name).copied().unwrap_or(0)
    }
}

/// The name of a text: its first line.
pub(crate) fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}
