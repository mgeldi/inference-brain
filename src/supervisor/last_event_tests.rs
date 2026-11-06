//! The `last_event` of `/status`: a kind word, with the reason after a colon when there is one.
use super::events::LastEvent;
use crate::telemetry::EventKind;

#[test]
fn a_last_event_is_its_kind_word_with_an_optional_reason() {
    assert_eq!(
        LastEvent::of(EventKind::Initialized).to_string(),
        "initialized"
    );
    assert_eq!(
        LastEvent::because(EventKind::SwitchFailedFallback, "port busy").to_string(),
        "switch_failed_fallback: port busy"
    );
    assert_eq!(
        LastEvent::because(
            EventKind::ModelExitedUnexpected,
            format!("status={} pid={}", "exit status: 1", 42),
        )
        .to_string(),
        "model_exited_unexpected: status=exit status: 1 pid=42"
    );
}

#[test]
fn the_words_the_supervisor_has_always_reported_are_unchanged() {
    for (kind, word) in [
        (EventKind::Initialized, "initialized"),
        (EventKind::ShutdownRequested, "shutdown_requested"),
        (EventKind::Shutdown, "shutdown"),
        (EventKind::ContextProbeStarted, "context_probe_started"),
        (EventKind::SwitchFailedFallback, "switch_failed_fallback"),
        (
            EventKind::FallbackStartedAfterStop,
            "fallback_started_after_stop",
        ),
        (EventKind::DaemonStartedIdle, "daemon_started_idle"),
        (EventKind::ModelUnloaded, "model_unloaded"),
        (EventKind::ModelHibernated, "model_hibernated"),
        (EventKind::GpuLeaseAcquired, "gpu_lease_acquired"),
        (EventKind::LeaseResumeGaveUp, "lease_resume_gave_up"),
        (
            EventKind::FallbackRecoveryBackoff,
            "fallback_recovery_backoff",
        ),
        (
            EventKind::ModelStayedStoppedAfterUnexpectedExit,
            "model_stayed_stopped_after_unexpected_exit",
        ),
    ] {
        assert_eq!(LastEvent::of(kind).to_string(), word);
    }
}
