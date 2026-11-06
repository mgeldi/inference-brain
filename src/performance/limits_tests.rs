//! The helpers the snapshot builders, the NInfer record handlers and the observation
//! application were split into.
use super::*;
use serde_json::json;

#[test]
fn the_scheduler_phase_is_the_most_advanced_work_in_flight() {
    // (decode_ready, prefilling, processing, queued)
    assert_eq!(throughput_phase(1, 1, 1, 1), "decode");
    assert_eq!(throughput_phase(0, 1, 1, 1), "prefill");
    assert_eq!(throughput_phase(0, 0, 1, 1), "processing");
    assert_eq!(throughput_phase(0, 0, 0, 1), "queued");
    assert_eq!(throughput_phase(0, 0, 0, 0), "idle");
}

#[test]
fn averages_follow_from_the_totals_and_stay_unknown_without_their_inputs() {
    let totals = PerformanceTotals {
        evaluated_prompt_tokens: Some(300),
        cached_prompt_tokens: Some(100),
        prompt_seconds: Some(3.0),
        decode_work_tokens: Some(50),
        decode_seconds: Some(2.0),
        drafted_tokens: Some(10),
        accepted_draft_tokens: Some(5),
        ..PerformanceTotals::default()
    };
    let averages = PerformanceAverages::of(&totals);
    assert_eq!(averages.prompt_tps, Some(100.0));
    assert_eq!(averages.decode_tps, Some(25.0));
    assert_eq!(averages.cache_reuse_ratio, Some(0.25));
    assert_eq!(averages.mtp_acceptance_ratio, Some(0.5));

    let nothing = PerformanceAverages::of(&PerformanceTotals::default());
    assert_eq!(nothing, PerformanceAverages::default());
    let no_seconds = PerformanceTotals {
        decode_work_tokens: Some(50),
        decode_seconds: Some(0.0),
        ..PerformanceTotals::default()
    };
    assert_eq!(PerformanceAverages::of(&no_seconds).decode_tps, None);
}

#[test]
fn a_reading_is_fresh_and_available_and_carries_no_identity_or_requests() {
    let snapshot = PerformanceSnapshot::reading(
        "source",
        PerformanceCurrent::default(),
        PerformanceTotals::default(),
        PerformanceAverages::default(),
    );
    assert!(snapshot.available && !snapshot.stale);
    assert_eq!(snapshot.source, "source");
    assert!(snapshot.model.is_none() && snapshot.pid.is_none() && snapshot.error.is_none());
    assert!(snapshot.recent_requests.is_empty() && snapshot.energy_requests.is_empty());
    assert_eq!(snapshot.finished_requests, None);
}

#[test]
fn a_reading_number_is_finite_and_not_negative_and_a_count_is_an_unsigned_integer() {
    let object = json!({"ok": 1.5, "negative": -1.0, "text": "2", "count": 7, "fraction": 7.5});
    let object = Some(&object);
    assert_eq!(reading_number(object, "ok"), Some(1.5));
    assert_eq!(reading_number(object, "count"), Some(7.0));
    assert_eq!(reading_number(object, "negative"), None);
    assert_eq!(reading_number(object, "text"), None);
    assert_eq!(reading_number(object, "absent"), None);
    assert_eq!(reading_number(None, "ok"), None);
    assert_eq!(reading_count(object, "count"), Some(7));
    assert_eq!(reading_count(object, "fraction"), None);
    assert_eq!(reading_count(None, "count"), None);
}

fn done_record(prompt: u64, completion: u64) -> serde_json::Value {
    json!({
        "result": {
            "prompt_tokens": prompt,
            "completion_tokens": completion,
            "computed_prefill_tokens": 10,
            "prefix_cache_hit_tokens": 4,
        },
        "timings_seconds": {"prefill": 1.0, "decode": 2.0, "ttft": 0.5},
        "speculative": {"drafted_tokens": 6, "accepted_tokens": 3, "backend": "  mtp "},
    })
}

#[test]
fn a_request_done_record_reads_its_counters_timings_and_draft_backend() {
    let done = RequestDone::parse(&done_record(14, 8)).unwrap();
    assert_eq!(done.prompt_tokens, 14);
    assert_eq!(done.completion_tokens, 8);
    assert_eq!(done.context_tokens, 22);
    assert_eq!(
        done.decode_work_tokens, 7,
        "all but the first token took a decode step"
    );
    assert_eq!(done.evaluated_prompt_tokens, 10);
    assert_eq!(done.cached_prompt_tokens, 4);
    assert_eq!((done.drafted_tokens, done.accepted_draft_tokens), (6, 3));
    assert_eq!(done.draft_backend.as_deref(), Some("mtp"));
    assert_eq!(done.timings.ttft_seconds, Some(0.5));
    assert_eq!(done.timings.total_seconds, None);
}

#[test]
fn a_request_done_record_that_overflows_or_lacks_a_field_is_refused() {
    let error = RequestDone::parse(&done_record(u64::MAX, 1)).err().unwrap();
    assert!(error.to_string().contains("overflow"), "{error:?}");
    let mut record = done_record(1, 1);
    record["result"]
        .as_object_mut()
        .unwrap()
        .remove("prompt_tokens");
    assert!(RequestDone::parse(&record).is_err());
    assert_eq!(
        RequestDone::parse(&done_record(1, 0))
            .unwrap()
            .decode_work_tokens,
        0
    );
}
