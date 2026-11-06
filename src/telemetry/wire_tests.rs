//! `GET /events` and `GET /requests` are typed: the text of `EventsDto` and `RequestsDto` equals,
//! byte for byte, what the `json!` builders they replaced wrote. The oracle below is those
//! builders, kept as they were.
use super::*;
use serde_json::json;

/// One event as `json!` wrote it before `EventDto`.
fn old_event_value(stored: &StoredEvent) -> serde_json::Value {
    json!({
        "id": stored.id,
        "timestamp_ms": stored.timestamp_ms,
        "kind": stored.event.kind.as_str(),
        "severity": stored.event.severity.as_str(),
        "message": stored.event.message,
        "model": stored.event.model,
        "pid": stored.event.pid,
        "duration_ms": stored.event.duration_ms.map(crate::clock::saturating_ms),
    })
}

/// The `/events` body as `json!` wrote it before `EventsDto`.
fn old_events_json(log: &EventLog) -> String {
    let events = log.events.iter().map(old_event_value).collect::<Vec<_>>();
    json!({ "events": events }).to_string()
}

/// The `/requests` body as `json!` wrote it before `RequestsDto`.
fn old_requests_json(history: &RequestHistory) -> String {
    let requests = history
        .requests
        .iter()
        .map(|request| {
            json!({
                "id": request.id,
                "timestamp_ms": request.timestamp_ms,
                "method": request.method,
                "path": request.path,
                "status": request.status,
                "duration_ms": crate::clock::saturating_ms(request.duration_ms),
            })
        })
        .collect::<Vec<_>>();
    json!({ "requests": requests }).to_string()
}

/// The stream line of one event as `json!` wrote it.
fn old_stream_line(stored: &StoredEvent) -> String {
    format!(
        "{}\n",
        json!({"type": "event", "event": old_event_value(stored)})
    )
}

/// A record with nothing but its kind, severity and message set.
fn bare(kind: EventKind, severity: EventSeverity, message: &str) -> EventRecord {
    EventRecord {
        kind,
        severity,
        message: message.into(),
        model: None,
        pid: None,
        duration_ms: None,
        preflight_facts: None,
    }
}

#[test]
fn an_empty_event_log_matches_the_old_text() {
    let log = EventLog::new(4);
    assert_eq!(log.json(), old_events_json(&log));
    assert_eq!(log.json(), r#"{"events":[]}"#);
}

#[test]
fn events_with_and_without_a_model_a_pid_and_a_duration_match_the_old_text() {
    let mut log = EventLog::new(8);
    log.record(EventRecord {
        model: Some("qwen".into()),
        pid: Some(Pid::from(2)),
        duration_ms: Some(20),
        ..bare(EventKind::BackendReady, EventSeverity::Info, "main loop")
    });
    log.record(bare(
        EventKind::ModelExitedUnexpected,
        EventSeverity::Error,
        "bad \"exit\"\n\u{0}\u{7}\u{1f} caf\u{e9} \u{1f980}",
    ));
    log.record(EventRecord {
        model: Some("model \"x\"".into()),
        duration_ms: Some(u128::MAX),
        ..bare(EventKind::StartupMarker, EventSeverity::Warn, "")
    });
    let json = log.json();
    assert_eq!(json, old_events_json(&log));
    assert!(json.contains(r#""duration_ms":18446744073709551615"#));
    assert!(json.contains(r#""model":null,"pid":null,"duration_ms":null"#));
}

#[test]
fn every_kind_and_severity_matches_the_old_text() {
    let severities = [
        EventSeverity::Info,
        EventSeverity::Warn,
        EventSeverity::Error,
    ];
    let mut log = EventLog::new(EventKind::ALL.len());
    for (index, kind) in EventKind::ALL.iter().enumerate() {
        log.record(bare(*kind, severities[index % severities.len()], "m"));
    }
    assert_eq!(log.json(), old_events_json(&log));
}

#[test]
fn a_log_that_dropped_its_oldest_events_matches_the_old_text() {
    let mut log = EventLog::new(2);
    for number in 0..5_u32 {
        log.record(EventRecord {
            pid: Some(Pid::from(number)),
            duration_ms: Some(u128::from(number)),
            ..bare(
                EventKind::Started,
                EventSeverity::Info,
                &format!("event {number}"),
            )
        });
    }
    let json = log.json();
    assert_eq!(json, old_events_json(&log));
    assert!(json.contains(r#""id":4"#) && !json.contains(r#""id":3"#));
}

#[test]
fn a_stream_line_matches_the_old_text() {
    let mut log = EventLog::new(2);
    let lines = log.subscribe();
    log.record(EventRecord {
        model: Some("qwen".into()),
        pid: Some(Pid::from(42)),
        ..bare(
            EventKind::ModelStarted,
            EventSeverity::Info,
            "started \"now\"",
        )
    });
    let line = lines.recv_timeout(crate::testkit::PATIENCE).unwrap();
    let stored = log.events.back().unwrap();
    assert_eq!(line, old_stream_line(stored));
}

#[test]
fn an_empty_request_history_matches_the_old_text() {
    let history = RequestHistory::new(4);
    assert_eq!(history.json(), old_requests_json(&history));
    assert_eq!(history.json(), r#"{"requests":[]}"#);
}

#[test]
fn recorded_requests_match_the_old_text() {
    let mut history = RequestHistory::new(8);
    history.record("POST", "/switch", 200, 37);
    history.record("GET", "/models?x=\"y\"", 404, 0);
    history.record("GET", "/caf\u{e9}\n", 500, u128::MAX);
    history.record("", "", 0, 1);
    assert_eq!(history.json(), old_requests_json(&history));
    assert!(
        history
            .json()
            .contains(r#""duration_ms":18446744073709551615"#)
    );
}

#[test]
fn a_history_that_dropped_its_oldest_requests_matches_the_old_text() {
    let mut history = RequestHistory::new(2);
    for number in 0..5 {
        history.record("GET", "/status", 200, number);
    }
    assert_eq!(history.json(), old_requests_json(&history));
}
