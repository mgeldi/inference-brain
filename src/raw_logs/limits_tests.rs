//! The helpers the snapshot, the persistence and the directory walk were split into.
use super::*;
use crate::testkit::TempDir;

fn line(timestamp_ms: u64, text: &str) -> RawLogLine {
    RawLogLine {
        timestamp_ms,
        role: LogRole::Model,
        stream: LogStream::Stderr,
        model: "m".into(),
        pid: None,
        text: text.into(),
    }
}

#[test]
fn the_budget_keeps_the_newest_lines_of_each_tab_and_counts_them() {
    let (old, new, other) = (line(1, "old"), line(2, "new"), line(3, "other"));
    // Newest first, as `newest_first` hands them over: tab 1 holds `other`, tab 0 the pair.
    let candidates = vec![(1, 0, &other), (0, 1, &new), (0, 0, &old)];
    let (kept, retained) = keep_within_budget(candidates, 0);
    assert_eq!(retained, 3);
    assert_eq!(kept.len(), TABS.len());
    assert_eq!(kept[0].len(), 2);
    assert_eq!(kept[0][0].text, "new", "newest first while filling");
    assert_eq!(kept[1][0].text, "other");
    assert!(kept[2].is_empty() && kept[3].is_empty());
}

#[test]
fn a_spent_budget_stops_at_the_first_line_that_does_not_fit() {
    let (a, b) = (line(2, "newer"), line(1, "older"));
    let one_line = to_json(&raw_line_dto(&a)).len() + 1;
    let (kept, retained) = keep_within_budget(
        vec![(0, 1, &a), (0, 0, &b)],
        MAX_LOG_SNAPSHOT_BYTES - one_line,
    );
    assert_eq!(retained, 1);
    assert_eq!(kept[0].len(), 1);
    assert_eq!(kept[0][0].text, "newer");
    let (none, retained) = keep_within_budget(vec![(0, 0, &a)], MAX_LOG_SNAPSHOT_BYTES);
    assert_eq!(retained, 0);
    assert!(none.iter().all(Vec::is_empty));
}

#[cfg(unix)]
#[test]
fn the_existing_prefix_of_a_path_is_canonicalized_and_the_rest_listed_from_the_deepest() {
    let temp = TempDir::new("canonical-prefix");
    let base = temp.path().canonicalize().unwrap();
    let wanted = base.join("a").join("b");
    let (canonical, missing) = canonical_prefix(&wanted).unwrap();
    assert_eq!(canonical, base);
    assert_eq!(missing, [OsStr::new("b"), OsStr::new("a")]);
    let (whole, none) = canonical_prefix(&base).unwrap();
    assert_eq!(whole, base);
    assert!(none.is_empty());
}

#[cfg(unix)]
#[test]
fn a_bare_name_walks_up_to_the_current_directory() {
    assert_eq!(parent_or_current(Path::new("name")), Path::new("."));
    assert_eq!(parent_or_current(Path::new("a/name")), Path::new("a"));
    assert_eq!(parent_or_current(Path::new("/name")), Path::new("/"));
}

#[test]
fn the_source_of_a_line_decides_its_stream_and_its_pid() {
    let mut store = RawLogStore::new(2);
    let source = |stream| LogSource {
        role: LogRole::Approval,
        stream,
        model: "m".into(),
        pid: Some(Pid::from(9)),
    };
    store.record(source(LogStream::Stdout), "out");
    store.record(source(LogStream::Stderr), "err");
    let snapshot = store.snapshot().json();
    let value: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let streams = value["streams"].as_array().unwrap();
    let approval_stdout = streams
        .iter()
        .find(|s| s["role"] == "approval" && s["stream"] == "stdout")
        .unwrap();
    assert_eq!(approval_stdout["lines"][0]["text"], "out");
    assert_eq!(approval_stdout["lines"][0]["pid"], 9);
    let model_stdout = streams
        .iter()
        .find(|s| s["role"] == "model" && s["stream"] == "stdout")
        .unwrap();
    assert!(model_stdout["lines"].as_array().unwrap().is_empty());
}
