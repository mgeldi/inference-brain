//! A start the engine refused: the line it prints (Basalt's, measured on a card the sessions did not
//! fit) becomes the reason of the start, in the snapshot the status document serves and in the
//! transition. Nothing is started; the lines are fixtures.

use super::*;
use crate::protocol::status::StartupState;

const REFUSAL: &str = "[server] error: qwen35: 4 session(s) of 65536 cells need 11931 MiB, 13677 MiB are free; lower --max-context or --parallel";
const REASON: &str = "qwen35: 4 session(s) of 65536 cells need 11931 MiB, 13677 MiB are free; lower --max-context or --parallel";

fn attached(backend: BackendKind) -> (StartupProgress, TransitionHandle) {
    let transition: TransitionHandle = Arc::new(Mutex::new(TransitionSnapshot {
        generation: 3,
        phase: TransitionPhase::Loading,
        ..TransitionSnapshot::default()
    }));
    let mut progress = StartupProgress::new_for_backend(backend);
    progress.attach_transition(Arc::clone(&transition));
    (progress, transition)
}

/// The measured refusal ends the start as failed, with the engine's text as the reason, in the
/// snapshot and in the transition the status document serves.
#[test]
fn the_engines_refusal_is_the_reason_of_the_start_that_failed() {
    let (mut progress, transition) = attached(BackendKind::Basalt);
    assert_eq!(
        progress.observe_line("[server] loading cuda0 18.4 / 18.4 GiB"),
        None
    );
    assert_eq!(progress.observe_refusal("[server] loading cuda0"), None);
    assert_eq!(progress.snapshot().last_error, None);

    assert_eq!(progress.observe_refusal(REFUSAL).as_deref(), Some(REASON));
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.state, StartupState::Failed);
    assert_eq!(snapshot.last_error.as_deref(), Some(REASON));
    assert!(!snapshot.deadline_exceeded, "a refusal is no late start");
    assert_eq!(progress.refusal(), Some(REASON));
    let transition = transition.lock_recover();
    assert_eq!(transition.phase, TransitionPhase::Failed);
    assert_eq!(transition.error.as_deref(), Some(REASON));
}

/// The first refusal is the cause: a later line of the same shape does not replace it, and an exit
/// (the launch cancelled) keeps the reason in the snapshot.
#[test]
fn the_first_refusal_stands_and_the_exit_keeps_it() {
    let (mut progress, _transition) = attached(BackendKind::Basalt);
    assert!(progress.observe_refusal(REFUSAL).is_some());
    assert_eq!(
        progress.observe_refusal("[server] error: the engine ended"),
        None
    );
    progress.cancel();
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.state, StartupState::Cancelled);
    assert_eq!(snapshot.last_error.as_deref(), Some(REASON));
}

/// After the model is ready the same line is no refusal of a start; a cancelled launch reads
/// nothing either.
#[test]
fn a_line_after_ready_or_after_a_cancel_is_no_refusal() {
    let (mut ready, _) = attached(BackendKind::Basalt);
    let readiness = BackendKind::Basalt.spec().readiness.http().unwrap();
    ready.observe_http_ready(readiness);
    assert_eq!(ready.observe_refusal(REFUSAL), None);
    assert_eq!(ready.snapshot().last_error, None);

    let (mut cancelled, _) = attached(BackendKind::Basalt);
    cancelled.cancel();
    assert_eq!(cancelled.observe_refusal(REFUSAL), None);
}

/// An engine that declares no refusal line reads none, whatever its output says.
#[test]
fn an_engine_without_a_refusal_line_reads_none() {
    for kind in BackendKind::ALL {
        if kind == BackendKind::Basalt {
            continue;
        }
        let (mut progress, transition) = attached(kind);
        assert_eq!(progress.observe_refusal(REFUSAL), None, "{}", kind.as_str());
        assert_eq!(progress.snapshot().last_error, None, "{}", kind.as_str());
        assert_eq!(
            transition.lock_recover().phase,
            TransitionPhase::Loading,
            "{}",
            kind.as_str()
        );
    }
}

/// A line of the refusal's shape that the engine survives (it goes on to serve) leaves no error
/// behind once the model is ready: the snapshot says ready and carries no `last_error`.
#[test]
fn a_refusal_line_before_a_ready_start_leaves_no_error_after_it() {
    let (mut progress, transition) = attached(BackendKind::Basalt);
    assert!(progress.observe_refusal(REFUSAL).is_some());
    let readiness = BackendKind::Basalt.spec().readiness.http().unwrap();
    progress.observe_http_ready(readiness);
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.state, StartupState::Ready);
    assert_eq!(snapshot.last_error, None);
    let transition = transition.lock_recover();
    assert_eq!(transition.phase, TransitionPhase::Ready);
    assert_eq!(transition.error, None);
}
