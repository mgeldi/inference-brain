//! The words of the probe documents: a case's status, a running probe's, and a finished run's.
use super::status::{ActiveStatus, CaseStatus, RunStatus};

#[test]
fn a_case_status_is_the_word_the_results_have_always_carried() {
    for (status, word) in [
        (CaseStatus::Ok, "ok"),
        (CaseStatus::LoadFailed, "load_failed"),
        (CaseStatus::SpawnFailed, "spawn_failed"),
        (CaseStatus::CommandFailed, "command_failed"),
        (CaseStatus::RequestFailed, "request_failed"),
        (CaseStatus::InvalidContext, "invalid_context"),
    ] {
        assert_eq!(status.as_str(), word);
        assert_eq!(status.to_string(), word);
        assert_eq!(serde_json::to_value(status).unwrap(), word);
        assert_eq!(status.is_ok(), word == "ok");
    }
}

#[test]
fn a_running_probe_is_one_of_four_words() {
    for (status, word) in [
        (ActiveStatus::Queued, "queued"),
        (ActiveStatus::Estimating, "estimating"),
        (ActiveStatus::Running, "running"),
        (ActiveStatus::Cancelling, "cancelling"),
    ] {
        assert_eq!(serde_json::to_value(status).unwrap(), word);
    }
}

#[test]
fn a_run_ends_with_its_word_its_reason_and_what_the_lifecycle_step_could_not_do() {
    assert_eq!(RunStatus::completed().to_string(), "completed");
    assert_eq!(RunStatus::cancelled().to_string(), "cancelled");
    assert_eq!(RunStatus::failed().to_string(), "failed");
    assert_eq!(
        RunStatus::failed_because("unknown model: alpha").to_string(),
        "failed: unknown model: alpha"
    );

    let mut restored = RunStatus::failed_because("boom");
    restored.lifecycle_failed("restore", "daemon is shutting down");
    assert_eq!(
        restored.to_string(),
        "failed: boom; restore failed: daemon is shutting down"
    );
    assert_eq!(
        serde_json::to_value(&restored).unwrap(),
        restored.to_string()
    );
}

#[test]
fn only_a_run_that_completed_cleanly_can_be_applied() {
    assert!(RunStatus::completed().is_completed());
    assert!(!RunStatus::cancelled().is_completed());
    assert!(!RunStatus::failed().is_completed());
    let mut released = RunStatus::completed();
    released.lifecycle_failed("release", "stale lease");
    // The text still begins with "completed", but the primary was not put back.
    assert_eq!(
        released.to_string(),
        "completed; release failed: stale lease"
    );
    assert!(!released.is_completed());
}
