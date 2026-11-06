//! The pieces the function-limit refactor pulled out of the readiness watchers: the reporter
//! the three watchers share, the restore report, and the deadline of a log-governed launch.
use super::*;
use crate::prompt_cache::{CacheState, PromptCacheOutcome};
use crate::telemetry::{EventKind, EventSeverity};

fn reporter(terminal_output: bool) -> LaunchReporter {
    LaunchReporter {
        model: "qwen".to_string(),
        progress: Arc::new(Mutex::new(StartupProgress::new())),
        events: Arc::new(Mutex::new(EventLog::new(8))),
        terminal_output,
    }
}

fn events(reporter: &LaunchReporter) -> Vec<serde_json::Value> {
    let json: serde_json::Value =
        serde_json::from_str(&reporter.events.lock_recover().json()).unwrap();
    json["events"].as_array().unwrap().clone()
}

#[test]
fn launch_reporter_stages_an_announcement_is_an_event_about_the_launch_model() {
    let reporter = reporter(false);

    reporter.announce(
        EventKind::StartupMarker,
        EventSeverity::Info,
        "startup_marker=ready".to_string(),
    );

    let events = events(&reporter);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["kind"], "startup_marker");
    assert_eq!(events[0]["severity"], "info");
    assert_eq!(events[0]["message"], "startup_marker=ready");
    assert_eq!(events[0]["model"], "qwen");
    assert!(events[0]["duration_ms"].is_null());
}

#[test]
fn launch_reporter_stages_a_record_carries_its_duration() {
    let reporter = reporter(false);

    reporter.record(
        EventKind::ReadinessTimeout,
        EventSeverity::Error,
        "late".to_string(),
        Some(1_500),
    );

    let events = events(&reporter);
    assert_eq!(events[0]["kind"], "readiness_timeout");
    assert_eq!(events[0]["duration_ms"], 1_500);
}

#[test]
fn launch_reporter_stages_a_finished_restore_is_reported_by_how_it_ended() {
    let reporter = reporter(false);
    let outcome = |state, detail: Option<&str>| PromptCacheOutcome {
        state,
        bytes: 4_096,
        duration_ms: 12,
        detail: detail.map(str::to_owned),
    };

    report_cache_restore(&reporter, &outcome(CacheState::Restored, None));
    report_cache_restore(&reporter, &outcome(CacheState::Failed, Some("refused")));
    // A cache that is switched off has nothing to report.
    report_cache_restore(&reporter, &outcome(CacheState::Skipped, Some("disabled")));
    report_cache_restore(
        &reporter,
        &outcome(CacheState::Skipped, Some("no saved state")),
    );

    let events = events(&reporter);
    let kinds: Vec<_> = events
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["prompt_cache_restored"; 3]);
    assert_eq!(events[0]["severity"], "info");
    assert_eq!(
        events[0]["message"],
        "qwen state=restored bytes=4096 elapsed_ms=12"
    );
    assert_eq!(events[1]["severity"], "warn");
    assert_eq!(
        events[1]["message"],
        "qwen state=failed bytes=4096 elapsed_ms=12 detail=refused"
    );
    assert_eq!(events[0]["duration_ms"], 12);
}

#[test]
fn log_watch_stages_the_deadline_is_recorded_once_and_the_launch_stays_pending() {
    let progress = Arc::new(Mutex::new(StartupProgress::new_for_backend(
        BackendKind::NInfer,
    )));
    let events = Arc::new(Mutex::new(EventLog::new(8)));
    let watcher = spawn_log_readiness_watcher(
        Duration::from_millis(1),
        "qwen".to_string(),
        Arc::clone(&progress),
        Arc::clone(&events),
    );

    crate::testkit::wait_until(
        "the deadline to be recorded",
        crate::testkit::PATIENCE,
        || progress.lock_recover().snapshot().deadline_exceeded,
    );
    // Another few turns of the watcher's 100 ms pause must not record it again.
    std::thread::sleep(Duration::from_millis(250)); // negative assertion: bounded observation window
    watcher.cancel();
    watcher.join();

    let json: serde_json::Value = serde_json::from_str(&events.lock_recover().json()).unwrap();
    let timeouts = json["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "readiness_timeout")
        .count();
    assert_eq!(timeouts, 1);
}

#[test]
fn log_watch_stages_a_ready_launch_has_nothing_left_to_watch() {
    let progress = Arc::new(Mutex::new(StartupProgress::new()));
    progress
        .lock_recover()
        .observe_line(llama_markers().slots_idle)
        .unwrap();
    let events = Arc::new(Mutex::new(EventLog::new(8)));
    let watcher = spawn_log_readiness_watcher(
        Duration::from_millis(1),
        "qwen".to_string(),
        Arc::clone(&progress),
        Arc::clone(&events),
    );

    // The thread ends by itself once the marker was seen: joining returns without a cancel.
    watcher.join();

    assert!(!progress.lock_recover().snapshot().deadline_exceeded);
    assert!(!events.lock_recover().json().contains("readiness_timeout"));
}
