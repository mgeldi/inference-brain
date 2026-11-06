//! The events of a switch-time cache: a cache that is off by design (not configured, or the launch
//! states several slots) says nothing at every switch, and every other skip is still recorded.

use super::*;
use crate::prompt_cache::{PromptCacheOutcome, SEVERAL_SLOTS};
use crate::telemetry::EventKind;

fn skipped(detail: &str) -> PromptCacheOutcome {
    PromptCacheOutcome {
        state: CacheState::Skipped,
        bytes: 0,
        duration_ms: 0,
        detail: Some(detail.to_owned()),
    }
}

#[test]
fn a_cache_that_is_off_by_design_records_no_event_and_the_other_skips_do() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Supervisor::new(config, None);
    for detail in ["disabled", SEVERAL_SLOTS] {
        let outcome = skipped(detail);
        supervisor.record_prompt_cache_event(EventKind::PromptCacheSaved, "quiet", &outcome);
    }
    for detail in ["no saved state", "missing metadata"] {
        let outcome = skipped(detail);
        supervisor.record_prompt_cache_event(EventKind::PromptCacheSaved, "heard", &outcome);
    }
    let log = supervisor.event_log().lock_recover().json();
    assert!(!log.contains("quiet"), "{log}");
    assert_eq!(log.matches("heard state=skipped").count(), 2, "{log}");
}
