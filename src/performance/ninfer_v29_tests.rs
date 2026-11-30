//! NInfer request-log schema 29. The engine declares the schemas the performance session
//! reads (`EngineSpec::telemetry_schemas`, a union of the numbers the engine lines wrote); this
//! module pins that 29 is among them, that it reads the counters the other schemas do, and that
//! the numbers in between that were never checked (22, 26 and 28) stay refused.
//!
//! `tests/fixtures/telemetry/ninfer-v29.jsonl` is synthetic: no real schema 29 capture exists.
//! It is `ninfer-v25.jsonl` with the schema bumped and the differences the ninfer-all line has in
//! the fields the collector reads: no `request_scheduling` event, and no `scheduler.paused`.
//! Replace it with a sanitized capture when the owner supplies one.

use super::tests::TestNinferLog;
use super::*;

fn records_of(text: &str) -> Vec<serde_json::Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn v29() -> Vec<serde_json::Value> {
    records_of(include_str!(
        "../../tests/fixtures/telemetry/ninfer-v29.jsonl"
    ))
}

fn v25() -> Vec<serde_json::Value> {
    records_of(include_str!(
        "../../tests/fixtures/telemetry/ninfer-v25.jsonl"
    ))
}

/// What a collector makes of `records` written to a fresh log in one go.
fn snapshot_of(records: &[serde_json::Value]) -> PerformanceSnapshot {
    let log = TestNinferLog::new();
    log.append_records(records);
    NinferLogCollector::new(log.path()).poll().unwrap()
}

/// `records` with every record claiming `version`.
fn at_version(mut records: Vec<serde_json::Value>, version: u64) -> Vec<serde_json::Value> {
    for record in &mut records {
        record["schema_version"] = serde_json::json!(version);
    }
    records
}

#[test]
fn ninfer_v29_log_is_accepted_and_reads_the_v25_counters() {
    let records = v29();
    let log = TestNinferLog::new();
    log.append_records(&records[..3]);
    let mut collector = NinferLogCollector::new(log.path());
    let active = collector.poll().unwrap();
    assert!(active.available, "{:?}", active.error);
    assert!(!active.stale, "{:?}", active.error);
    assert_eq!(active.error, None);
    assert_eq!(active.current.phase.as_deref(), Some("decode"));
    assert_eq!(active.current.decode_tps, Some(50.0));

    log.append_records(&records[3..]);
    let finished = collector.poll().unwrap();
    assert!(finished.available, "{:?}", finished.error);
    assert!(!finished.stale, "{:?}", finished.error);
    assert_eq!(finished.totals.evaluated_prompt_tokens, Some(200));
    assert_eq!(finished.totals.cached_prompt_tokens, Some(20));
    assert_eq!(finished.totals.generated_tokens, Some(101));
    assert_eq!(finished.averages.decode_tps, Some(50.0));
    assert_eq!(finished.finished_requests, Some(1));
    assert_eq!(finished.current.phase.as_deref(), Some("idle"));

    // The same request written under schema 25 reads the same counters.
    let before = snapshot_of(&v25());
    assert_eq!(finished.totals, before.totals);
    assert_eq!(finished.averages, before.averages);
}

/// The error of a log whose schema is none of the declared ones.
fn refusal() -> Option<PerformanceError> {
    Some(PerformanceError::InvalidNinferRecord(
        "schema_version is not one of 20, 21, 23, 24, 25, 27, 29 or 33".to_owned(),
    ))
}

#[test]
fn schemas_22_26_and_28_stay_rejected() {
    for version in [22, 26, 28] {
        let snapshot = snapshot_of(&at_version(v29(), version));
        assert!(
            !snapshot.available,
            "unreviewed schema {version} was accepted"
        );
        assert_eq!(snapshot.error, refusal(), "schema {version}");
    }
}

/// The upstream line writes 29 too, with the `request_scheduling` events and `scheduler.paused`
/// the ninfer-all line leaves out: the v25 log under 29 reads what it read under 25.
#[test]
fn the_upstream_line_shape_at_schema_29_reads_the_same_counters() {
    let at_29 = snapshot_of(&at_version(v25(), 29));
    let at_25 = snapshot_of(&v25());
    assert!(at_29.available, "{:?}", at_29.error);
    assert_eq!(at_29.error, None);
    assert_eq!(at_29.totals, at_25.totals);
    assert_eq!(at_29.averages, at_25.averages);
    assert_eq!(at_29.finished_requests, Some(1));
}

#[test]
fn upstream_schema_33_retains_the_request_and_throughput_counters() {
    let current = snapshot_of(&at_version(v25(), 33));
    let previous = snapshot_of(&v25());
    assert!(current.available, "{:?}", current.error);
    assert_eq!(current.totals, previous.totals);
    assert_eq!(current.finished_requests, Some(1));
}

#[test]
fn a_missing_scheduler_paused_reads_as_not_paused() {
    let mut records = v29();
    records.truncate(3);
    assert!(records[2]["scheduler"].get("paused").is_none());
    records[2]["scheduler"]["waiting"] = serde_json::json!(2);
    let unreported = snapshot_of(&records);
    assert!(unreported.available, "{:?}", unreported.error);
    assert_eq!(unreported.current.processing_requests, Some(1));
    assert_eq!(unreported.current.queued_requests, Some(2));

    // The same record that does report paused requests counts them as waiting.
    records[2]["scheduler"]["paused"] = serde_json::json!(3);
    assert_eq!(snapshot_of(&records).current.queued_requests, Some(5));
}

#[test]
fn the_refusal_text_lists_the_spec_schemas() {
    // Every schema the engine declares is read, and the refusal names exactly those.
    let declared = BackendKind::NInfer.spec().telemetry_schemas;
    for &version in declared {
        let snapshot = snapshot_of(&at_version(v29(), version));
        assert!(snapshot.available, "schema {version}: {:?}", snapshot.error);
    }
    assert_eq!(snapshot_of(&at_version(v29(), 28)).error, refusal());
}

#[test]
fn schemas_are_named_in_words_for_any_list() {
    assert_eq!(schemas_in_words(&[]), "");
    assert_eq!(schemas_in_words(&[29]), "29");
    assert_eq!(schemas_in_words(&[27, 29]), "27 or 29");
    assert_eq!(schemas_in_words(&[20, 21, 29]), "20, 21 or 29");
}
