//! The words of the event log are a wire vocabulary: unique, snake case, and read back by the
//! same `FromStr` that clients use.
use super::events::{EventKind, EventSeverity};
use std::collections::HashSet;

#[test]
fn every_kind_is_a_unique_snake_case_word_that_reads_back() {
    let mut seen = HashSet::new();
    for kind in EventKind::ALL {
        let word = kind.as_str();
        assert!(
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
            "{word}"
        );
        assert!(seen.insert(word), "{word} is listed twice");
        assert_eq!(word.parse::<EventKind>(), Ok(*kind), "{word}");
        assert_eq!(kind.to_string(), word);
    }
}

/// Every kind, spelled out: a typo in the table fails here, since the macro's round trip would
/// only agree with itself. The order is the order of the table.
const WORDS: [&str; 100] = [
    "started",
    "default_started",
    "last_model_started",
    "switched",
    "restarted",
    "mode_changed",
    "recovered",
    "fallback_started",
    "fallback_after_failure",
    "fallback_started_after_unexpected_exit",
    "context_probe_restored",
    "hibernation_wake",
    "pre_start_hook",
    "pre_start_hook_failed",
    "preflight_warning",
    "oom_score_adj_failed",
    "backend_scoped",
    "backend_scope_unavailable",
    "draft_layers_unavailable",
    "initialized",
    "shutdown_requested",
    "shutdown",
    "context_probe_started",
    "model_started",
    "model_stopped",
    "model_unloaded",
    "model_hibernated",
    "model_exited_unexpected",
    "model_stayed_stopped_after_unexpected_exit",
    "fallback_recovery_backoff",
    "switch_failed_fallback",
    "model_start_refused",
    "fallback_started_after_stop",
    "fallback_after_unexpected_exit_failed",
    "daemon_started_idle",
    "shutdown_stop_failed",
    "backend_shutdown",
    "startup_marker",
    "backend_ready",
    "backend_unavailable",
    "readiness_timeout",
    "approval_started",
    "approval_restarted",
    "approval_stopped",
    "approval_stop_failed",
    "approval_start_failed",
    "approval_exited_unexpected",
    "gpu_lease_acquired",
    "gpu_lease_released",
    "gpu_lease_revoked",
    "gpu_memory_released",
    "gpu_memory_release_timeout",
    "gpu_memory_release_unknown",
    "lease_holder_gone",
    "lease_resumed",
    "lease_resume_cancelled",
    "lease_resume_failed",
    "lease_resume_gave_up",
    "prompt_cache_saved",
    "prompt_cache_staged",
    "prompt_cache_restored",
    "prompt_cache_unavailable",
    "prompt_cache_writeback_unavailable",
    "prompt_cache_release_unconfirmed",
    "prompt_cache_release_reconfirmed",
    "conversation_prepared",
    "conversation_captured",
    "conversation_capture_unrecorded",
    "conversation_legacy_import",
    "hibernation_blocked",
    "hibernation_policy_moved",
    "model_telemetry_unavailable",
    "model_history_unavailable",
    "crash_log_written",
    "crash_log_write_failed",
    "crash_bundle_staging_swept",
    "crash_bundle_sweep_failed",
    "host_performance_lost",
    "host_performance_restored",
    "last_model_write_failed",
    "last_model_remove_failed",
    "energy_clock_ahead",
    "energy_history_damaged",
    "energy_file_ahead",
    "lifecycle_worker_panic",
    "gateway_listener_respawned",
    "gateway_accept_error",
    "gateway_connection_refused",
    "gateway_client_disconnected",
    "gateway_body_budget_full",
    "gateway_loading_paused",
    "gateway_request_routed",
    "gateway_slots_admitted",
    "gateway_switched",
    "gateway_switch_failed",
    "gateway_auth_rejected",
    "gateway_host_forbidden",
    "gateway_image_refused",
    "gateway_token_unavailable",
    "gateway_token_keyring",
];

#[test]
fn every_kind_has_the_word_the_events_have_always_carried() {
    let words: Vec<&str> = EventKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(words, WORDS);
    for (kind, word) in EventKind::ALL.iter().zip(WORDS) {
        assert_eq!(kind.to_string(), word);
        assert_eq!(word.parse::<EventKind>(), Ok(*kind), "{word}");
    }
}

#[test]
fn a_word_this_build_does_not_know_is_not_a_kind() {
    assert!("model_exploded".parse::<EventKind>().is_err());
    assert!("".parse::<EventKind>().is_err());
    assert!("Model_Stopped".parse::<EventKind>().is_err());
}

#[test]
fn the_words_clients_have_always_matched_on_are_unchanged() {
    for (kind, word) in [
        (EventKind::ModelExitedUnexpected, "model_exited_unexpected"),
        (EventKind::BackendUnavailable, "backend_unavailable"),
        (EventKind::LeaseResumeGaveUp, "lease_resume_gave_up"),
        (EventKind::ModelStopped, "model_stopped"),
        (EventKind::ModelStarted, "model_started"),
        (EventKind::PromptCacheRestored, "prompt_cache_restored"),
        (EventKind::PreStartHookFailed, "pre_start_hook_failed"),
        (EventKind::LifecycleWorkerPanic, "lifecycle_worker_panic"),
    ] {
        assert_eq!(kind.as_str(), word);
    }
}

#[test]
fn a_severity_is_one_of_three_words() {
    for (severity, word) in [
        (EventSeverity::Info, "info"),
        (EventSeverity::Warn, "warn"),
        (EventSeverity::Error, "error"),
    ] {
        assert_eq!(severity.as_str(), word);
        assert_eq!(severity.to_string(), word);
        assert_eq!(word.parse::<EventSeverity>(), Ok(severity));
    }
    // Older daemons and other writers say "warning" for a warning.
    assert_eq!("warning".parse::<EventSeverity>(), Ok(EventSeverity::Warn));
    assert!("fatal".parse::<EventSeverity>().is_err());
}
