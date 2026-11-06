//! The steps `observe`, `flush` and `open_persistent` were split into.
use super::*;
use crate::testkit::TempDir;

const PROFILE_ID: &str = "11111111111111111111111111111111";

fn identity(model: &str, generation: u64) -> PerformanceSessionIdentity {
    PerformanceSessionIdentity {
        model: model.to_owned(),
        pid: Pid::from(10),
        port: crate::units::Port::from(8080),
        lifecycle_generation: Generation::from(generation),
        started_at: std::time::Instant::now(),
    }
}

fn active_history() -> ModelHistory {
    let history = ModelHistory::open(None);
    history
        .start_session(
            &identity("model", 1),
            ProfileDescriptor {
                id: PROFILE_ID.to_owned(),
                label: "profile".to_owned(),
            },
        )
        .unwrap();
    history
}

#[test]
fn a_tick_the_gate_turns_away_never_runs_the_update_or_moves_the_revision() {
    let history = active_history();
    let before = history.revision();
    let recorded = history
        .update_active(
            5,
            |_| Ok(false),
            |_| panic!("the update runs only for a tick that applies"),
        )
        .unwrap();
    assert!(!recorded);
    assert_eq!(history.revision(), before);
}

#[test]
fn the_gate_sees_the_stored_session_and_an_error_from_it_leaves_the_history_alone() {
    let history = active_history();
    let before = history.revision();
    let seen = history
        .update_active(
            5,
            |session| Ok(session.identity.lifecycle_generation == Generation::from(1)),
            |_| Ok(Applied::CursorsOnly),
        )
        .unwrap();
    assert!(!seen, "cursors alone record nothing");
    let error = history
        .update_active(
            5,
            |_| Err(HistoryError::Unavailable),
            |_| Ok(Applied::Recorded),
        )
        .unwrap_err();
    assert_eq!(error.code(), "history_unavailable");
    assert_eq!(history.revision(), before);
}

#[test]
fn without_an_active_session_the_gate_is_never_asked() {
    let history = ModelHistory::open(None);
    let recorded = history
        .update_active(
            5,
            |_| panic!("no session to look at"),
            |_| panic!("no session to update"),
        )
        .unwrap();
    assert!(!recorded);
}

#[test]
fn a_phase_adds_its_work_and_an_overflow_names_its_counter() {
    let (mut tokens, mut seconds) = (10_u64, 1.5_f64);
    add_work(
        &mut tokens,
        &mut seconds,
        Some((5, 0.5)),
        Counter::PromptTokens,
    )
    .unwrap();
    assert_eq!((tokens, seconds), (15, 2.0));
    add_work(&mut tokens, &mut seconds, None, Counter::PromptTokens).unwrap();
    assert_eq!((tokens, seconds), (15, 2.0), "no work adds nothing");
    let mut full = u64::MAX;
    let error = add_work(
        &mut full,
        &mut seconds,
        Some((1, 1.0)),
        Counter::DecodeTokens,
    )
    .unwrap_err();
    assert_eq!(error.code(), "history_counter_overflow");
    assert_eq!(error.to_string(), "decode token history overflow");
}

fn pending(permanent_error: Option<HistoryError>) -> PendingFlush {
    PendingFlush {
        document: StoredDocument {
            schema_version: DOCUMENT_VERSION,
            saved_at_ms: 0,
            profiles: Vec::new(),
        },
        revision: 1,
        permanent_error,
    }
}

#[test]
fn each_writer_mode_writes_or_refuses_in_its_own_way() {
    assert!(write_for_mode(&WriterMode::MemoryOnly, &pending(None)).is_none());
    let read_only = write_for_mode(&WriterMode::ReadOnly, &pending(None)).unwrap();
    assert_eq!(read_only.unwrap_err().code(), "history_writer_locked");
    let unavailable = write_for_mode(&WriterMode::Invalid, &pending(None)).unwrap();
    assert_eq!(unavailable.unwrap_err().code(), "history_unavailable");
    let remembered = HistoryError::StoredSeconds;
    let again = write_for_mode(&WriterMode::Invalid, &pending(Some(remembered.clone()))).unwrap();
    assert_eq!(
        again.unwrap_err(),
        remembered,
        "the error the history was already in"
    );
}

fn view() -> PersistenceView {
    PersistenceView {
        status: PersistenceStatus::Writable,
        path: None,
        last_saved_ms: None,
        dirty: false,
        error: None,
    }
}

#[test]
fn a_writer_lock_another_daemon_holds_makes_the_history_read_only() {
    let temp = TempDir::new("history-lock-contended");
    let lock_path = temp.path().join("model-speeds.lock");
    let open = || {
        crate::platform::fs::private_file(
            &lock_path,
            crate::platform::fs::PrivateOpen::OpenOrCreate,
        )
        .unwrap()
    };
    let (holder, contender) = (open(), open());
    crate::platform::fs::lock_exclusive(&holder).unwrap();
    // The error a second daemon gets: the operating system's own, carrying its code.
    let error = crate::platform::fs::lock_exclusive(&contender).unwrap_err();
    assert!(crate::platform::fs::lock_contended(&error), "{error:?}");

    let mut view = view();
    let mode = writer_mode_without_lock(&mut view, error, &lock_path);
    assert!(matches!(mode, WriterMode::ReadOnly));
    assert_eq!(view.status, PersistenceStatus::ReadOnly);
    assert_eq!(view.error.unwrap().code(), "history_writer_locked");
}

#[test]
fn any_other_lock_failure_makes_the_history_unusable() {
    let lock_path = Path::new("/state/model-speeds.lock");
    let mut view = view();
    let mode = writer_mode_without_lock(&mut view, std::io::Error::other("disk"), lock_path);
    assert!(matches!(mode, WriterMode::Invalid));
    assert_eq!(view.status, PersistenceStatus::Error);
    let error = view.error.unwrap();
    assert_eq!(error.code(), "history_io");
    assert!(
        error.to_string().contains("/state/model-speeds.lock"),
        "{error:?}"
    );
}

#[test]
fn a_history_that_cannot_be_opened_is_empty_in_the_error_state_and_never_written() {
    let error = HistoryError::PathHasNoParent;
    let (profiles, view, mode) = unusable(view(), error.clone());
    assert!(profiles.is_empty());
    assert!(matches!(mode, WriterMode::Invalid));
    assert_eq!(view.status, PersistenceStatus::Error);
    assert_eq!(view.error, Some(error));
}
