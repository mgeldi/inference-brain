//! The pure pieces the function-limit refactor pulled out of the supervisor: the event a
//! pre-start hook becomes, which paths generate text, and how long a model has run.
use super::hibernation::{is_generation_path, is_stateful_request};
use super::recovery::uptime_ms;
use super::start::pre_start_hook_event;
use crate::pre_start_hook::{HookOutcome, HookReport};
use crate::telemetry::{EventKind, EventSeverity};
use std::time::{Duration, Instant};

fn report(outcome: HookOutcome) -> HookReport {
    HookReport {
        name: "tenant".to_string(),
        outcome,
        elapsed: Duration::from_millis(40),
    }
}

#[test]
fn start_stages_a_hook_that_released_the_gpu_is_info() {
    let (kind, severity, message) = pre_start_hook_event(
        &report(HookOutcome::Released { status: 204 }),
        "qwen",
        "switch",
    );

    assert_eq!(
        (kind, severity),
        (EventKind::PreStartHook, EventSeverity::Info)
    );
    assert_eq!(message, "tenant: HTTP 204 before starting qwen (switch)");
}

#[test]
fn start_stages_a_tenant_that_is_not_running_is_info_and_a_failed_hook_is_a_warning() {
    let (kind, severity, message) =
        pre_start_hook_event(&report(HookOutcome::NotRunning), "qwen", "wake");
    assert_eq!(
        (kind, severity),
        (EventKind::PreStartHook, EventSeverity::Info)
    );
    assert_eq!(
        message,
        "tenant: not running (connection refused) before starting qwen (wake)"
    );

    let failed = HookOutcome::Failed("no answer within 5000 ms".to_string());
    let (kind, severity, message) = pre_start_hook_event(&report(failed), "qwen", "wake");
    assert_eq!(
        (kind, severity),
        (EventKind::PreStartHookFailed, EventSeverity::Warn)
    );
    assert_eq!(
        message,
        "tenant: no answer within 5000 ms; starting qwen anyway (wake)"
    );
}

#[test]
fn hibernation_stages_only_generation_endpoints_have_a_prompt_identity() {
    for path in [
        "/completion",
        "/v1/completions",
        "/v1/chat/completions",
        "/v1/messages",
        "/v1/responses",
    ] {
        assert!(is_generation_path(path), "{path}");
    }
    for path in [
        "/tokenize",
        "/v1/models",
        "/v1/embeddings",
        "/completion/x",
        "",
    ] {
        assert!(!is_generation_path(path), "{path}");
    }
}

#[test]
fn hibernation_stages_a_request_that_continues_a_stored_response_is_stateful() {
    assert!(is_stateful_request(br#"{"previous_response_id":"r1"}"#));
    assert!(is_stateful_request(br#"{"previous_response_id":null}"#));
    assert!(!is_stateful_request(br#"{"model":"m"}"#));
    assert!(!is_stateful_request(b"not json"));
}

#[test]
fn recovery_stages_a_model_that_never_started_ran_for_no_time() {
    assert_eq!(uptime_ms(None), 0);
    let started = Instant::now();
    std::thread::sleep(Duration::from_millis(30));
    assert!(uptime_ms(Some(started)) >= 30);
}
