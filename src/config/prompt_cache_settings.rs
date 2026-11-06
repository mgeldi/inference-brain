//! The prompt-cache policy as the supervisor and `prompt_cache` read it: whether the cache is on,
//! where it lives, how long a save or restore may take, and how many entries and bytes it may
//! hold. `Config::prompt_cache_settings` builds it from the catalog's settings; whether a given
//! model uses the cache is `Config::prompt_cache_enabled`, which also needs a backend that can save
//! slot state.

use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PromptCacheSettings {
    pub enabled: bool,
    pub dir: PathBuf,
    pub timeout: Duration,
    pub max_entries: usize,
    pub max_bytes: u64,
}
