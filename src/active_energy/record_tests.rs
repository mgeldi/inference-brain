//! How a finished request's record becomes a window, on both paths that read one.
use super::*;
use serde_json::json;

#[test]
fn a_record_has_the_same_window_wherever_it_is_read() {
    let records = [
        json!({"ended_ms": 10_000, "duration_ms": 2_500}),
        json!({"ended_ms": 10_000, "duration_ms": 10_000}),
        json!({"ended_ms": 10_000, "duration_ms": 10_001}),
        json!({"ended_ms": 10_000, "duration_ms": 0}),
        json!({"ended_ms": 10_000}),
        json!({"duration_ms": 500}),
        json!({"ended_ms": "10000", "duration_ms": 500}),
        json!({"ended_ms": 10_000, "duration_ms": -5}),
        json!({}),
        Value::Null,
    ];
    for record in records {
        let listed = Window::from_records(&json!([record.clone()]));
        let evidence = RequestEvidence::from_record(&record, true);
        assert_eq!(
            listed.first().copied(),
            evidence.window,
            "reading {record} as a list entry and as evidence"
        );
        assert!(listed.len() <= 1);
    }
    assert_eq!(
        Window::from_records(&json!([
            {"ended_ms": 10_000, "duration_ms": 2_500},
            {"ended_ms": 10_000},
            {"ended_ms": 30_000, "duration_ms": 1_000},
        ])),
        vec![
            Window {
                start_ms: 7_500,
                end_ms: 10_000
            },
            Window {
                start_ms: 29_000,
                end_ms: 30_000
            },
        ],
        "a record without a window is skipped, not an end of the list"
    );
    assert_eq!(Window::from_records(&json!({"ended_ms": 1})), Vec::new());
}
