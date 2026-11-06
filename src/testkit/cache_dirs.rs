//! The prompt-cache directories of a test config, on every platform: a test that builds a launch
//! must not reach the product defaults under `/tmp/inference-brain-<uid>/` (Windows: below
//! `%LOCALAPPDATA%`). `backend` re-exports the function for the callers that name it there.

use super::TempDir;
use crate::config::Config;

/// Moves the two directories the prompt cache uses into `temp` (`prompt-cache/` and
/// `cache-staging/`, created on use).
///
/// A config parsed from a catalog that does not name them gets the product defaults, which are
/// fixed per-user paths (`/tmp/inference-brain-<uid>/slot-cache` and `.../cache-staging` on Unix)
/// that a running app of the same user uses too: a test that launches a model with such a config
/// makes the supervisor create and write files there. Every test config
/// that can reach a launch goes through this function or `config_with_fake_server`.
pub(crate) fn isolate_cache_dirs(config: &mut Config, temp: &TempDir) {
    config.settings.prompt_cache_dir = temp.join("prompt-cache");
    config.settings.prompt_cache_stage_dir = temp.join("cache-staging");
}
