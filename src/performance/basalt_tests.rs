//! Basalt's `/metrics` read as request figures. The fixture is the answer of a real 0.4.1 server
//! after one chat request on an idle model, with the hardware and the engine's settings left out
//! (they are not read): its `live`, `requests` and `totals` blocks are the server's own numbers.

use super::*;
use crate::backend_kind::telemetry::BASALT_METRICS_SOURCE;
use serde_json::json;

/// The server's answer after one request of 61 prompt tokens and 99 generated ones.
fn answer() -> serde_json::Value {
    json!({
        "live": {
            "state": "idle", "load": null, "queued": 0,
            "slots": {"total": 2, "active": 0, "queue_depth": 0},
            "queue": [], "prompt_tokens": null, "generated": null, "elapsed_s": null,
            "tok_s": null, "phase": null, "prefill_tok_s_mean": null
        },
        "requests": [{
            "id": "r_0001", "path": "/v1/chat/completions", "slot": 0,
            "time": 1795005258.1456141, "duration_s": 1.2, "finish": "stop",
            "prompt_tokens": 61, "reused": 0, "output_tokens": 99, "prompt_ms": 319.8,
            "decode_tok_s": 114.4, "hit_rate": 0.54, "pcie_share": 0.0, "ssd_share": null,
            "drafts_offered": 90, "drafts_accepted": 76, "ttft_s": 0.36, "draft_len": null
        }],
        "best": {},
        "totals": {
            "since": 1795005240, "requests": 1, "prompt": 61, "reused": 0, "written": 99,
            "prompt_ms": 319.8, "decode_ms": 865.4
        },
        "conversation": {}
    })
}

fn read(document: &serde_json::Value) -> PerformanceSnapshot {
    parse_basalt_metrics(&document.to_string()).expect("a Basalt answer is read")
}

/// What the totals and the request's record say: the prompt tokens read anew and the generated
/// tokens (from `totals`), the two times they took (the record's: the time to its first token for
/// the prompt, `output_tokens / decode_tok_s` for the decode) and the rates those make. The
/// draft counts of the record are the draft totals.
#[test]
fn the_totals_of_a_saved_answer_are_its_prompt_and_generated_tokens_and_times() {
    let snapshot = read(&answer());
    assert!(snapshot.available);
    assert_eq!(snapshot.source, BASALT_METRICS_SOURCE);
    let totals = &snapshot.totals;
    assert_eq!(totals.evaluated_prompt_tokens, Some(61));
    assert_eq!(totals.cached_prompt_tokens, Some(0));
    assert_eq!(totals.generated_tokens, Some(99));
    assert_eq!(totals.decode_work_tokens, Some(99));
    let (prompt_seconds, decode_seconds) = (totals.prompt_seconds, totals.decode_seconds);
    assert!((prompt_seconds.expect("a prompt time") - 0.36).abs() < 1e-9);
    assert!((decode_seconds.expect("a decode time") - 99.0 / 114.4).abs() < 1e-9);
    assert_eq!(totals.drafted_tokens, Some(90));
    assert_eq!(totals.accepted_draft_tokens, Some(76));
    let decode_tps = snapshot.averages.decode_tps.expect("a decode rate");
    assert!((decode_tps - 114.4).abs() < 1e-6, "{decode_tps}");
    let prompt_tps = snapshot.averages.prompt_tps.expect("a prompt rate");
    assert!((prompt_tps - 61.0 / 0.36).abs() < 1e-6, "{prompt_tps}");
}

/// A reused prefix is cached, not evaluated: the prompt rate counts the tokens read anew.
#[test]
fn a_reused_prefix_is_cached_and_not_evaluated() {
    let mut document = answer();
    document["totals"]["prompt"] = json!(1000);
    document["totals"]["reused"] = json!(940);
    let totals = read(&document).totals;
    assert_eq!(totals.evaluated_prompt_tokens, Some(60));
    assert_eq!(totals.cached_prompt_tokens, Some(940));
}

/// The engine's own record of the finished request: when it ended, what it read and wrote, the time
/// to its first token, and its decode rate.
#[test]
fn the_engines_own_record_of_a_finished_request_is_carried() {
    let snapshot = read(&answer());
    let [record] = snapshot.recent_requests.as_slice() else {
        panic!("one request: {:?}", snapshot.recent_requests);
    };
    assert_eq!(record.ended_ms, 1_795_005_259_346);
    assert_eq!(record.duration_ms, 1200);
    assert_eq!(
        (
            record.prompt_tokens,
            record.cached_tokens,
            record.output_tokens
        ),
        (61, 0, 99)
    );
    assert_eq!(
        record.ttft_ms,
        Some(360),
        "the engine's own time to first token"
    );
    assert_eq!(
        record.prompt_ms, None,
        "the engine's prompt time is near zero for a long prompt and is not carried"
    );
    assert_eq!(record.decode_tps, Some(114.4));
    assert!(!record.approximate);
    assert_eq!(record.request_id, None, "ids restart with the server");
}

/// A record without the time to its first token states no prompt time (the engine's `prompt_ms` is
/// not a time a prompt speed can be worked out from), and a record cut short (no duration, or no
/// token counts) is left out and the rest is kept.
#[test]
fn a_record_without_a_first_token_time_states_no_prompt_time_and_a_cut_short_one_is_left_out() {
    let mut document = answer();
    document["requests"][0]
        .as_object_mut()
        .expect("a record")
        .remove("ttft_s");
    document["requests"]
        .as_array_mut()
        .expect("records")
        .extend([
            json!({"time": 1795005300.0, "prompt_tokens": 5}),
            json!({"time": 1795005301.0, "duration_s": 0.5, "prompt_tokens": 5}),
        ]);
    let snapshot = read(&document);
    assert_eq!(snapshot.recent_requests.len(), 1);
    assert_eq!(snapshot.recent_requests[0].ttft_ms, None);
}

/// Between requests both rates are known to be zero and nothing runs; the slots are the engine's own
/// count.
#[test]
fn an_idle_server_says_idle_with_zero_rates() {
    let current = read(&answer()).current;
    assert_eq!(current.phase, None);
    assert_eq!(current.processing_requests, Some(0));
    assert_eq!(current.queued_requests, Some(0));
    assert_eq!(current.prompt_tps, Some(0.0));
    assert_eq!(current.decode_tps, Some(0.0));
}

/// A prompt being read and a reply being written, in the words Strata's server uses and Basalt keeps
/// (the saved answer holds only `idle`): the phase and the rate of that phase, and the busy slots
/// the engine counts.
#[test]
fn a_reading_and_a_generating_server_state_the_phase_and_its_rate() {
    let mut reading = answer();
    reading["live"] = json!({
        "state": "reading", "queued": 1, "slots": {"total": 2, "active": 2, "queue_depth": 1},
        "tok_s": null, "prefill_tok_s_mean": 219.2
    });
    let current = read(&reading).current;
    assert_eq!(current.phase.as_deref(), Some("prefill"));
    assert_eq!(current.processing_requests, Some(2));
    assert_eq!(current.queued_requests, Some(1));
    assert_eq!(current.prompt_tps, Some(219.2));
    assert_eq!(current.decode_tps, Some(0.0));

    let mut generating = answer();
    generating["live"] = json!({
        "state": "generating", "queued": 0, "slots": {"total": 2, "active": 1, "queue_depth": 0},
        "tok_s": 121.3, "prefill_tok_s_mean": 201.6
    });
    let current = read(&generating).current;
    assert_eq!(current.phase.as_deref(), Some("decode"));
    assert_eq!(current.processing_requests, Some(1));
    assert_eq!(current.decode_tps, Some(121.3));
    assert_eq!(current.prompt_tps, Some(0.0));
}

/// A state the reader does not know (a model loading, one asleep) claims no rate and no phase, and
/// a document that is no Basalt answer is an error of its own and no empty reading.
#[test]
fn an_unknown_state_knows_no_rate_and_a_foreign_document_is_an_error() {
    let mut loading = answer();
    loading["live"] = json!({"state": "loading", "load": {"percent": 8}});
    let current = read(&loading).current;
    assert_eq!(current.phase, None);
    assert_eq!(current.processing_requests, None);
    assert_eq!(current.decode_tps, None);

    let error = parse_basalt_metrics("not json").unwrap_err();
    assert_eq!(error.code(), "basalt_metrics_unparsable");
    let error = parse_basalt_metrics(r#"{"status": "ok"}"#).unwrap_err();
    assert_eq!(error.code(), "basalt_metrics_unrecognised");
}

fn identity() -> PerformanceSessionIdentity {
    PerformanceSessionIdentity {
        model: "model".into(),
        pid: Pid::from(42),
        port: Port::from(8081),
        lifecycle_generation: Generation::from(1),
        started_at: Instant::now(),
    }
}

/// A session of the strategy reads `/metrics`, and keeps each record once across readings, as the
/// server serves only its newest few with every one.
#[test]
fn a_basalt_session_polls_metrics_and_keeps_each_record_once() {
    let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::BasaltMetrics)
        .expect("Basalt has an endpoint to poll")
        .bind(identity());
    let record = |started: f64| {
        json!({
            "time": started, "duration_s": 0.1, "prompt_tokens": 26, "reused": 0,
            "output_tokens": 7, "prompt_ms": 223.3, "decode_tok_s": 153.8, "ttft_s": 0.2
        })
    };
    let mut apply = |records: serde_json::Value| {
        let mut document = answer();
        document["requests"] = records;
        let body = document.to_string();
        let observation = session.begin_observation().observe(|_, path| {
            assert_eq!(path, "/metrics");
            Ok(body.clone())
        });
        assert!(session.apply_observation(observation));
        session.snapshot(Instant::now())
    };
    let (a, b, c) = (
        record(1_790_926_100.0),
        record(1_790_926_200.0),
        record(1_790_926_300.0),
    );
    assert_eq!(apply(json!([b, a])).recent_requests.len(), 2);
    let second = apply(json!([c, b, a]));
    let ended: Vec<u64> = second.recent_requests.iter().map(|r| r.ended_ms).collect();
    assert_eq!(
        ended,
        [1_790_926_300_100, 1_790_926_200_100, 1_790_926_100_100]
    );
    assert_eq!(second.source, BASALT_METRICS_SOURCE);
}
