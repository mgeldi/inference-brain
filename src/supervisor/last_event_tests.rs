//! The `last_event` of `/status`: a kind word, with the reason after a colon when there is one;
//! and the `status=` words of a child that ended.
use super::events::LastEvent;
use super::stop::termination_status;
use crate::platform::process::Termination;
use crate::telemetry::{EventKind, EventSeverity};
use std::process::ExitStatus;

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

/// A child the supervisor ended (a stop, or the teardown of a server whose engine is gone) is
/// worded as one that exited by itself (`status.to_string()` of the reap), never as the `Debug`
/// of its `ExitStatus`.
#[test]
fn a_terminated_child_has_the_status_words_of_a_reaped_one() {
    let status = exit_status(1);
    let (words, severity) = termination_status(Termination::Exited(status));
    assert_eq!(words, status.to_string());
    assert!(!words.contains("ExitStatus"), "{words}");
    assert_eq!(severity, EventSeverity::Info);
    let (words, severity) = termination_status(Termination::Reaping {
        reason: "kill timed out".into(),
    });
    assert_eq!(
        words,
        "unreaped (kill timed out); background reaper owns it"
    );
    assert_eq!(severity, EventSeverity::Warn);
}

fn exit_status(code: i32) -> ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(code << 8)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(code.cast_unsigned())
    }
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
