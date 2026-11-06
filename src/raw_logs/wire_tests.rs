//! `GET /logs` is typed: the text of `LogsDto` equals, byte for byte, what the `json!` builders it
//! replaced wrote, and so do the lines persisted to disk. The oracle below is those builders,
//! kept as they were, including the byte budget that decides which lines the document keeps.
use super::*;
use serde_json::{Value, json};

/// One line as `json!` wrote it before `LogLineDto`.
fn old_line_value(line: &RawLogLine) -> Value {
    json!({
        "timestamp_ms": line.timestamp_ms,
        "role": line.role.as_str(),
        "stream": line.stream.as_str(),
        "model": line.model,
        "pid": line.pid,
        "text": line.text,
    })
}

fn old_persistence_json(snapshot: &RawLogSnapshot) -> Value {
    match &snapshot.persistence {
        Some(status) => json!({
            "status": if status.error.is_some() { "error" } else { "ok" },
            "error": status.error,
            "failed_writes": status.failed_writes,
        }),
        None => json!({ "status": "disabled", "error": null, "failed_writes": 0 }),
    }
}

fn old_keep_within_budget(
    candidates: Vec<(usize, usize, &RawLogLine)>,
    mut bytes: usize,
) -> (Vec<Vec<Value>>, usize) {
    let mut retained = 0;
    let mut kept: Vec<Vec<Value>> = vec![Vec::new(); TABS.len()];
    for (tab, _, line) in candidates {
        let value = old_line_value(line);
        let added = value.to_string().len() + 1; // includes an array separator
        if added > MAX_LOG_SNAPSHOT_BYTES.saturating_sub(bytes) {
            break;
        }
        if let Some(lines) = kept.get_mut(tab) {
            lines.push(value);
        }
        bytes += added;
        retained += 1;
    }
    (kept, retained)
}

/// The `/logs` body as `json!` wrote it before `LogsDto`.
fn old_json(snapshot: &RawLogSnapshot) -> String {
    let candidates = snapshot.newest_first();
    let total = candidates.len();
    let streams = TABS
        .iter()
        .map(|&(role, stream)| {
            json!({
                "role": role.as_str(), "stream": stream.as_str(), "lines": [],
            })
        })
        .collect::<Vec<_>>();
    let mut result = json!({
        "streams": streams, "persistence": old_persistence_json(snapshot),
        "truncated": false, "dropped_lines": total,
    });
    let (kept, retained) = old_keep_within_budget(candidates, result.to_string().len());
    if let Some(streams) = result["streams"].as_array_mut() {
        for (stream, mut lines) in streams.iter_mut().zip(kept) {
            lines.reverse();
            stream["lines"] = Value::Array(lines);
        }
    }
    result["truncated"] = (retained < total).into();
    result["dropped_lines"] = (total - retained).into();
    result.to_string()
}

fn line(role: LogRole, stream: LogStream, timestamp_ms: u64, text: &str) -> RawLogLine {
    RawLogLine {
        timestamp_ms,
        role,
        stream,
        model: "m".into(),
        pid: None,
        text: text.into(),
    }
}

fn empty() -> RawLogSnapshot {
    RawLogSnapshot {
        model_stdout: Vec::new(),
        model_stderr: Vec::new(),
        approval_stdout: Vec::new(),
        approval_stderr: Vec::new(),
        persistence: None,
    }
}

/// Lines in every stream, with and without a pid, with text that needs escaping.
fn varied() -> RawLogSnapshot {
    let mut snapshot = empty();
    snapshot.model_stderr = vec![
        line(LogRole::Model, LogStream::Stderr, 10, "first \"quoted\""),
        RawLogLine {
            pid: Some(Pid::from(4242)),
            model: "qwen \u{e9}".into(),
            ..line(
                LogRole::Model,
                LogStream::Stderr,
                30,
                "tab\there\nnewline \u{1f}",
            )
        },
    ];
    snapshot.model_stdout = vec![line(LogRole::Model, LogStream::Stdout, 20, "")];
    snapshot.approval_stderr = vec![
        line(
            LogRole::Approval,
            LogStream::Stderr,
            30,
            "same time as another",
        ),
        line(
            LogRole::Approval,
            LogStream::Stderr,
            31,
            "\u{1f980} unicode",
        ),
    ];
    snapshot.approval_stdout = vec![RawLogLine {
        pid: Some(Pid::from(1)),
        ..line(LogRole::Approval, LogStream::Stdout, 5, "oldest")
    }];
    snapshot
}

fn persistence(error: Option<&str>, failed_writes: u64) -> Option<RawLogPersistenceStatus> {
    Some(RawLogPersistenceStatus {
        error: error.map(Into::into),
        failed_writes,
    })
}

#[test]
fn an_empty_snapshot_matches_the_old_text() {
    let snapshot = empty();
    assert_eq!(snapshot.json(), old_json(&snapshot));
    assert_eq!(
        snapshot.json(),
        concat!(
            r#"{"streams":[{"role":"model","stream":"stderr","lines":[]},"#,
            r#"{"role":"model","stream":"stdout","lines":[]},"#,
            r#"{"role":"approval","stream":"stderr","lines":[]},"#,
            r#"{"role":"approval","stream":"stdout","lines":[]}],"#,
            r#""persistence":{"status":"disabled","error":null,"failed_writes":0},"#,
            r#""truncated":false,"dropped_lines":0}"#,
        )
    );
}

#[test]
fn lines_of_every_stream_match_the_old_text() {
    let snapshot = varied();
    assert_eq!(snapshot.json(), old_json(&snapshot));
}

#[test]
fn every_persistence_state_matches_the_old_text() {
    for status in [
        None,
        persistence(None, 0),
        persistence(None, 3),
        persistence(Some("disk \"full\"\n"), 7),
        persistence(Some(""), u64::MAX),
    ] {
        let snapshot = RawLogSnapshot {
            persistence: status,
            ..varied()
        };
        assert_eq!(
            snapshot.json(),
            old_json(&snapshot),
            "{:?}",
            snapshot.persistence
        );
    }
}

#[test]
fn a_store_snapshot_matches_the_old_text() {
    let mut store = RawLogStore::new(2);
    for number in 0..5_u32 {
        store.record(
            LogSource {
                role: if number % 2 == 0 {
                    LogRole::Model
                } else {
                    LogRole::Approval
                },
                stream: LogStream::Stderr,
                model: "m".into(),
                pid: (number % 3 == 0).then(|| Pid::from(number)),
            },
            &format!("line {number}"),
        );
    }
    let snapshot = store.snapshot();
    assert_eq!(snapshot.json(), old_json(&snapshot));
}

/// Five lines of 1 MiB do not fit the document's budget: the oldest are dropped and said so.
#[test]
fn a_snapshot_over_the_budget_matches_the_old_text() {
    let big = "x".repeat(1024 * 1024);
    let mut snapshot = varied();
    for stamp in 0..5 {
        snapshot
            .model_stderr
            .push(line(LogRole::Model, LogStream::Stderr, 100 + stamp, &big));
    }
    let text = snapshot.json();
    assert_eq!(text, old_json(&snapshot));
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["truncated"], true);
    assert!(parsed["dropped_lines"].as_u64().unwrap() > 0);
}

/// One line whose size is moved a byte at a time across the budget: the line is kept up to
/// exactly the length the old arithmetic allowed and dropped one byte after.
#[test]
fn the_byte_the_budget_stops_at_is_the_old_one() {
    let with_text = |text: &str| RawLogSnapshot {
        model_stderr: vec![line(LogRole::Model, LogStream::Stderr, 1, text)],
        ..empty()
    };
    let overhead = old_line_value(&line(LogRole::Model, LogStream::Stderr, 1, ""))
        .to_string()
        .len();
    // The document that keeps the empty line is the skeleton the budget starts from, plus that line.
    let skeleton = old_json(&with_text("")).len() - overhead;
    let longest_kept = MAX_LOG_SNAPSHOT_BYTES - skeleton - overhead - 1;
    for length in longest_kept - 2..=longest_kept + 2 {
        let snapshot = with_text(&"x".repeat(length));
        let text = snapshot.json();
        assert_eq!(text, old_json(&snapshot), "text of {length} bytes");
        let kept = text.contains(r#""truncated":false"#);
        assert_eq!(kept, length <= longest_kept, "text of {length} bytes");
    }
}

#[test]
fn a_persisted_line_matches_the_old_text() {
    for line in [
        line(LogRole::Model, LogStream::Stdout, 0, ""),
        RawLogLine {
            pid: Some(Pid::from(u32::MAX)),
            model: "caf\u{e9} \"m\"".into(),
            ..line(LogRole::Approval, LogStream::Stderr, u64::MAX, "a\\b\u{7}")
        },
    ] {
        assert_eq!(
            crate::protocol::to_json(&raw_line_dto(&line)),
            old_line_value(&line).to_string()
        );
    }
}
