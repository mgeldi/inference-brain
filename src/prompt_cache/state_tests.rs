//! The eight words of a cache step, spelled out: `startup.prompt_cache.state` and the cache
//! events carry them, and serde and `as_str` each spell them, so each is checked.
use super::CacheState;

#[test]
fn every_state_has_the_word_the_status_and_the_events_have_always_carried() {
    for (state, word) in [
        (CacheState::Saved, "saved"),
        (CacheState::Restored, "restored"),
        (CacheState::Staged, "staged"),
        (CacheState::Skipped, "skipped"),
        (CacheState::Failed, "failed"),
        (CacheState::Live, "live"),
        (CacheState::Cold, "cold"),
        (CacheState::Retained, "retained"),
    ] {
        assert_eq!(state.as_str(), word);
        assert_eq!(state.to_string(), word);
        assert_eq!(serde_json::to_value(state).unwrap(), word, "serde");
    }
}
