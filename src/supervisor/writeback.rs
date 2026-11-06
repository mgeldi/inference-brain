//! The note a Strata build leaves when its staged capture is declined, and how often it is said.
//!
//! A Strata checkout whose serializer revision the staging is not qualified for keeps the
//! conversation memory **synchronous**: the faster asynchronous save is not used with that build.
//! That is a fact about the engine build and not a fault of the person's, and it is the same fact
//! on every start of the build — so it is an information event, and the supervisor says it **once
//! per engine build per run** (`tell` answers whether this call is the first for that build). The
//! launch goes on with the synchronous save, which is what the staging decided; nothing here
//! changes that. The staging's own sentence
//! ([`crate::prompt_cache::StagingError::SerializerRevision`]) keeps its words for the logs.
//!
//! Start at [`WritebackNotes::tell`]. The state belongs to one run of the supervisor. The set is
//! behind one `Mutex`, read through `LockExt` (style rule 2): the launch pipeline reports what it
//! decided, and the guard is taken for one `insert` and is gone before any event is recorded. The
//! staged capture this notes is the Unix path, so the module is Unix's.

use crate::sync::LockExt;
use std::collections::HashSet;
use std::sync::Mutex;

/// The words of the note, as the daemon writes it. The window says them in its own language beside
/// the kind of this event (`home.recent.memorySync` of both catalogs).
pub(crate) const SYNCHRONOUS_SAVE_WORDS: &str = "This Strata build saves the conversation memory \
    synchronously (the faster way is not qualified for it).";

/// The engine builds this run has told about, by the program of the launch that was declined.
#[derive(Debug, Default)]
pub(crate) struct WritebackNotes {
    told: Mutex<HashSet<String>>,
}

impl WritebackNotes {
    /// True when `build` is told by this call and false when this run told it before, so the second,
    /// third and tenth start of a model on the same build say nothing. A catalog reload keeps the
    /// set: the build of the launch has not changed by it.
    pub(crate) fn tell(&self, build: &str) -> bool {
        self.told.lock_recover().insert(build.to_owned())
    }
}
