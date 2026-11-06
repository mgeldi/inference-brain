//! The identity of one request, as far as the tests of other modules may see it: the length of
//! the digest chain, the bytes of a kept prompt text, one digest of the chain, and the bytes the
//! identity itself is made of. Test builds only, and beside the type on purpose: the module that
//! owns `RequestContext` keeps the size it was given, and these four reads are probes, not
//! behaviour.

use super::*;

impl RequestContext {
    /// The length of the digest chain this context built, for the test that pins the counted
    /// charge against what the identity really is.
    pub(crate) fn chain_len(&self) -> usize {
        self.prefixes.len()
    }
    /// The bytes of the string prompt this context keeps whole, when it keeps one.
    pub(crate) fn kept_text(&self) -> usize {
        self.text.as_ref().map_or(0, |text| text.len())
    }
    /// One digest of the chain this context built, for the test that prices the chain's items
    /// against the constant the model spends on one.
    pub(crate) fn a_digest_of_the_chain(&self) -> &str {
        self.prefixes
            .first()
            .map(String::as_str)
            .unwrap_or_default()
    }
    /// The bytes of the identity this context **is**: its digests, its kept text and its own
    /// words. The test that pins a clone of a live context copying no part of it (R-M3-56)
    /// measures against this; it is a `ConversationCache` test, so the read is gated with them.
    #[cfg(unix)]
    pub(crate) fn identity_bytes(&self) -> usize {
        self.prefixes
            .iter()
            .map(|digest| digest.len() + size_of::<String>())
            .sum::<usize>()
            + self
                .text
                .as_ref()
                .map_or(0, |text| text.len() + size_of::<String>())
            + size_of::<Self>()
    }
}
