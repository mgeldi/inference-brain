//! The body of `GET /stats`: what the daemon recorded of the speed and the electricity of every
//! model it has run, with the health of the file that holds it.
//!
//! The supervisor builds it from the model history and caches it without `generated_at_ms`,
//! which every read stamps anew, so a cached copy never looks fresh.
use super::history::{ModelProfileHistoryDto, PerformanceHistoryDto, PersistenceDto};
use serde::Serialize;

/// The `stats` component of the published snapshot.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct StatsDto {
    pub schema_version: u32,
    pub persistence: PersistenceDto,
    /// One view per catalog model.
    pub models: Vec<PerformanceHistoryDto>,
    /// Every profile there are figures for, in the order the history keeps them.
    pub profiles: Vec<ModelProfileHistoryDto>,
    pub generated_at_ms: u64,
}

impl StatsDto {
    /// The version of this document's layout.
    pub(crate) const SCHEMA_VERSION: u32 = 1;

    pub(crate) fn new(
        persistence: PersistenceDto,
        models: Vec<PerformanceHistoryDto>,
        profiles: Vec<ModelProfileHistoryDto>,
        generated_at_ms: u64,
    ) -> Self {
        Self {
            schema_version: Self::SCHEMA_VERSION,
            persistence,
            models,
            profiles,
            generated_at_ms,
        }
    }

    /// The statistics of a daemon that has published none: no model, no profile, a history file
    /// it has not opened.
    pub(crate) fn empty() -> Self {
        Self::new(PersistenceDto::memory_only(), Vec::new(), Vec::new(), 0)
    }
}
