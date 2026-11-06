//! What a cache step did, as the words of the event log and of `startup.prompt_cache.state`.
//!
//! One vocabulary for the prompt cache (saved, restored, staged for a write, skipped, failed) and
//! the conversation archive (a context that was live, cold, retained). `Display` and the serialized
//! form are the lower-case word, which is what the status document and the events have always
//! carried.

use serde::Serialize;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CacheState {
    /// A state was written.
    Saved,
    /// A state was loaded back into the slot.
    Restored,
    /// A capture waits for its write to be published.
    Staged,
    /// There was nothing to do, or nothing that was safe to do.
    Skipped,
    /// The step failed; the detail says why. Never fatal to a switch.
    Failed,
    /// The context was already live in the slot.
    Live,
    /// No saved conversation matched: the context starts cold.
    Cold,
    /// The saved conversation was already durable and stays as it is.
    Retained,
}

impl CacheState {
    /// The word on the wire and in the events.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Restored => "restored",
            Self::Staged => "staged",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
            Self::Live => "live",
            Self::Cold => "cold",
            Self::Retained => "retained",
        }
    }
}

impl fmt::Display for CacheState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
