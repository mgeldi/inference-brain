//! The log watcher reads a refusal line of the engine as the reason of the start: through the
//! watcher a launch's output goes by, so the measured line ends in the launch's `startup.last_error`
//! and in an error event of the model, and a line that is no refusal changes neither. The reader is
//! a buffer; no process is started.

use super::*;
use crate::backend_kind::BackendKind;
use crate::protocol::status::StartupState;
use crate::readiness::StartupProgress;
use crate::telemetry::EventLog;
use std::io::Cursor;

const REASON: &str = "qwen35: 2 session(s) of 131072 cells need 11182 MiB, 13679 MiB are free; lower --max-context or --parallel";

fn watcher(kind: BackendKind) -> LogWatcherContext {
    LogWatcherContext {
        stream: LogStream::Stderr,
        role: LogRole::Model,
        pid: None,
        raw_logs: Arc::new(Mutex::new(RawLogStore::new(100))),
        reporter: LaunchReporter {
            model: "qwen38-27b".into(),
            progress: Arc::new(Mutex::new(StartupProgress::new_for_backend(kind))),
            events: Arc::new(Mutex::new(EventLog::new(16))),
            terminal_output: false,
        },
        restore: None,
    }
}

/// The events of the launch as the document the control API serves them.
fn events(context: &LogWatcherContext) -> Vec<serde_json::Value> {
    let json = context.reporter.events.lock_recover().json();
    let document: serde_json::Value = serde_json::from_str(&json).expect("the event log is JSON");
    document["events"].as_array().cloned().unwrap_or_default()
}

#[test]
fn the_engines_refusal_line_becomes_the_start_error_and_an_error_event() {
    let context = watcher(BackendKind::Basalt);
    let output = format!("[server] loading cuda0 14.0 / 16.0 GiB\n[server] error: {REASON}\n");
    watch_lines(Cursor::new(output), &context);

    let snapshot = context.reporter.progress.lock_recover().snapshot();
    assert_eq!(snapshot.state, StartupState::Failed);
    assert_eq!(snapshot.last_error.as_deref(), Some(REASON));
    let events = events(&context);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["kind"], "model_start_refused");
    assert_eq!(events[0]["severity"], "error");
    assert_eq!(events[0]["model"], "qwen38-27b");
    assert_eq!(
        events[0]["message"],
        format!("the engine refused the start: {REASON}")
    );
}

/// Windows' code page writes "ü" as one byte, which is not UTF-8: the lines behind it still count.
#[test]
fn a_line_that_is_not_utf8_does_not_end_the_watch() {
    let context = watcher(BackendKind::Basalt);
    let mut output = b"Datei f\xfcr Modell\r\n".to_vec();
    output.extend_from_slice(format!("[server] error: {REASON}\r\n").as_bytes());
    watch_lines(Cursor::new(output), &context);

    let snapshot = context.reporter.progress.lock_recover().snapshot();
    assert_eq!(snapshot.last_error.as_deref(), Some(REASON));
}

#[test]
fn ordinary_lines_and_other_engines_state_no_refusal() {
    let context = watcher(BackendKind::Basalt);
    watch_lines(
        Cursor::new("[server] ready http://127.0.0.1:18123/v1 openai+anthropic\n"),
        &context,
    );
    assert_eq!(
        context
            .reporter
            .progress
            .lock_recover()
            .snapshot()
            .last_error,
        None
    );
    assert!(
        events(&context)
            .iter()
            .all(|event| event["kind"] != "model_start_refused")
    );

    let strata = watcher(BackendKind::Strata);
    watch_lines(Cursor::new(format!("[server] error: {REASON}\n")), &strata);
    assert_eq!(
        strata
            .reporter
            .progress
            .lock_recover()
            .snapshot()
            .last_error,
        None
    );
    assert!(events(&strata).is_empty());
}
