//! The rows of a log stream: how many lines fit, and where a line keeps its time.
use super::*;

fn line(timestamp_ms: Option<u64>, text: &str) -> LogLine {
    LogLine {
        timestamp_ms,
        text: text.to_string(),
    }
}

#[test]
fn a_wrapped_line_has_its_time_on_its_first_row_only() {
    let lines = [line(Some(1_000), "old"), line(Some(2_000), "aaa bbb ccc")];
    let when = derive::time_of_day(2_000, 5_000);

    let shown = newest_rows(&lines, (3, 10), 5_000);

    // Newest row first: the callers reverse it.
    let rows: Vec<(&Option<String>, &str)> =
        shown.iter().map(|(t, row)| (t, row.as_str())).collect();
    assert_eq!(
        rows,
        [
            (&None, "ccc"),
            (&None, "bbb"),
            (&Some(when), "aaa"),
            (&Some(derive::time_of_day(1_000, 5_000)), "old"),
        ]
    );
}

#[test]
fn only_as_many_rows_as_there_is_room_for_are_taken_from_the_newest_end() {
    let lines = [line(None, "one"), line(None, "two"), line(None, "three")];

    let shown = newest_rows(&lines, (20, 2), 0);

    let rows: Vec<&str> = shown.iter().map(|(_, row)| row.as_str()).collect();
    assert_eq!(rows, ["three", "two"]);
}

#[test]
fn a_line_without_a_time_has_an_empty_one() {
    let shown = newest_rows(&[line(None, "x")], (5, 5), 0);
    assert_eq!(shown, [(Some(String::new()), "x".to_string())]);
}

#[test]
fn an_empty_stream_has_no_rows() {
    assert!(newest_rows(&[], (5, 5), 0).is_empty());
}
