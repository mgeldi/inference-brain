//! The parts of the tray model: the card's reading and the list of models.
use super::*;
use serde_json::json;

/// The status line of an idle daemon over the reading `gpu`.
fn line_with(gpu: Option<&Value>) -> String {
    StatusLine::Daemon {
        model: None,
        label: StatusLabel::Idle,
        memory: memory_use(gpu),
    }
    .english()
}

#[test]
fn the_card_reads_as_used_over_total_in_gigabytes() {
    let gpu = json!({"available": true, "memory_used_mib": 2048, "memory_total_mib": 32768});
    assert_eq!(
        memory_use(Some(&gpu)),
        Some(MemoryUse {
            used_mib: 2048,
            total_mib: 32768
        })
    );
    assert_eq!(line_with(Some(&gpu)), "no model · idle · 2.0 / 32.0 GB");
}

#[test]
fn a_card_that_is_not_read_has_no_reading() {
    assert_eq!(line_with(None), "no model · idle");
    assert_eq!(
        line_with(Some(&json!({"available": false}))),
        "no model · idle"
    );
    assert_eq!(
        line_with(Some(&json!({"available": true, "memory_used_mib": 1}))),
        "no model · idle",
        "a figure missing"
    );
}

fn models() -> ModelsDto {
    serde_json::from_value(json!({"models": [
        {"key": "ready", "available": true},
        {"key": "missing", "available": false},
        {"key": "loaded-but-gone", "available": false},
    ]}))
    .expect("a model list")
}

#[test]
fn the_list_has_the_models_that_can_start_and_the_loaded_one() {
    let entries = model_entries(Some(&models()), Some("loaded-but-gone"));
    assert_eq!(
        entries,
        [
            ("ready".to_string(), false),
            ("loaded-but-gone".to_string(), true)
        ]
    );
}

#[test]
fn no_list_and_no_loaded_model_leave_nothing_to_choose() {
    assert!(model_entries(None, Some("anything")).is_empty());
    let entries = model_entries(Some(&models()), None);
    assert_eq!(entries, [("ready".to_string(), false)]);
}
