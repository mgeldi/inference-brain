//! Basalt's average speeds and draft counts, worked out from the engine's per-request records and
//! not from `totals.decode_ms` / `totals.prompt_ms`.
//!
//! Two sets of figures from real 0.4.1 servers are the fixtures. The first is one 600-token request
//! on the 27B pack: its `totals` say 782 tokens/s (600 tokens in 766.7 ms) while the record of the
//! same request, and the engine's console line, say 387.4. The second is four requests of 700 tokens
//! on the Flash-Next pack, with prompts of 950 to 217,259 tokens, whose `prompt_ms` is near zero
//! because the read runs on a side thread. The figures of the records are the servers' own; the
//! request numbers, start times, the `since` of the server, the second record of the first set (a
//! copy of the first with 60 of its 61 prompt tokens reused) and the totals of the second set are
//! written here to make a document of them.

use super::*;
use crate::backend_kind::telemetry::BASALT_METRICS_SOURCE;
use serde_json::{Value, json};

const SINCE: u64 = 1_795_018_100;

/// One request record of a real server: `tokens` are the prompt and the output tokens, `times` the
/// duration, the time to the first token and the engine's decode rate.
fn record(id: &str, tokens: (u64, u64), times: (f64, f64, f64)) -> Value {
    let (prompt, output) = tokens;
    let (duration, ttft, rate) = times;
    json!({
        "id": id, "path": "/v1/chat/completions", "slot": 0, "time": 1_795_018_156.857,
        "duration_s": duration, "finish": "length", "prompt_tokens": prompt, "reused": 0,
        "output_tokens": output, "prompt_ms": 0.4, "decode_tok_s": rate, "hit_rate": null,
        "pcie_share": null, "ssd_share": null, "ttft_s": ttft, "draft_len": null
    })
}

/// The 27B's first request, as the server recorded it.
fn first_request() -> Value {
    json!({
        "id": "r_0001", "path": "/v1/chat/completions", "slot": 0, "time": 1_795_018_156.8569052,
        "duration_s": 2.2, "finish": "length", "prompt_tokens": 61, "reused": 0,
        "output_tokens": 600, "prompt_ms": 35.8, "decode_tok_s": 387.4, "hit_rate": null,
        "pcie_share": null, "ssd_share": null, "drafts_offered": 370, "drafts_accepted": 242,
        "ttft_s": 0.03, "draft_len": null
    })
}

/// The same request asked again: 60 of its 61 prompt tokens are in the cache.
fn repeated_request() -> Value {
    let mut again = first_request();
    again["id"] = json!("r_0002");
    again["time"] = json!(1_795_018_160.0);
    again["reused"] = json!(60);
    again
}

/// The server's answer with the `totals` of a real one after the first request.
fn after_one() -> Value {
    json!({
        "live": {"state": "idle", "queued": 0, "slots": {"total": 2, "active": 0, "queue_depth": 0}},
        "requests": [first_request()],
        "totals": {"since": SINCE, "requests": 1, "prompt": 61, "reused": 0, "written": 600,
                   "prompt_ms": 35.8, "decode_ms": 766.7}
    })
}

/// The answer after the same request twice: `totals` as the real server stated them.
fn after_two() -> Value {
    let mut document = after_one();
    document["requests"] = json!([repeated_request(), first_request()]);
    document["totals"] = json!({
        "since": SINCE, "requests": 2, "prompt": 122, "reused": 60, "written": 1200,
        "prompt_ms": 65.4, "decode_ms": 1528.9
    });
    document
}

/// The Flash-Next pack's four requests, newest first: (prompt, output, duration, ttft, engine rate).
const FLASH_NEXT: [(u64, u64, f64, f64, f64); 4] = [
    (217_259, 700, 19.1, 14.64, 189.7),
    (111_510, 700, 14.7, 10.51, 224.6),
    (950, 700, 4.2, 0.61, 235.2),
    (17_546, 700, 5.4, 1.97, 236.1),
];

fn flash_next() -> Value {
    let records: Vec<Value> = FLASH_NEXT
        .iter()
        .enumerate()
        .map(|(index, (prompt, output, duration, ttft, rate))| {
            let id = format!("r_{:04}", FLASH_NEXT.len() - index);
            record(&id, (*prompt, *output), (*duration, *ttft, *rate))
        })
        .collect();
    json!({
        "live": {"state": "idle", "queued": 0, "slots": {"total": 2, "active": 0, "queue_depth": 0}},
        "requests": records,
        "totals": {"since": SINCE, "requests": 4, "prompt": 347_265, "reused": 0, "written": 2800,
                   "prompt_ms": 12.0, "decode_ms": 9100.0}
    })
}

fn read(document: &Value) -> PerformanceSnapshot {
    parse_basalt_metrics(&document.to_string()).expect("a Basalt answer is read")
}

fn close(value: Option<f64>, expected: f64, tolerance: f64) {
    let value = value.expect("a figure");
    assert!(
        (value - expected).abs() <= tolerance,
        "{value} is not {expected} within {tolerance}"
    );
}

/// The 600-token request: the average decode rate is the engine's 387.4 and not the 782 that
/// `totals.decode_ms` would give, the time is the record's, and the drafts are read.
#[test]
fn the_decode_rate_of_a_request_is_the_engines_own_and_not_the_totals() {
    let snapshot = read(&after_one());
    close(snapshot.averages.decode_tps, 387.4, 0.01);
    assert!(snapshot.averages.decode_tps < Some(400.0));
    let totals = &snapshot.totals;
    assert_eq!(totals.generated_tokens, Some(600));
    assert_eq!(totals.decode_work_tokens, Some(600));
    close(totals.decode_seconds, 600.0 / 387.4, 1e-9);
    assert_eq!(totals.drafted_tokens, Some(370));
    assert_eq!(totals.accepted_draft_tokens, Some(242));
    close(snapshot.averages.mtp_acceptance_ratio, 242.0 / 370.0, 1e-9);
}

/// The prompt time is the time to the first token (0.03 s for the 61 tokens), not the 35.8 ms the
/// engine's `prompt_ms` states, and the record of the request carries the first token's time and
/// no prompt time of the engine's own.
#[test]
fn the_prompt_time_is_the_time_to_the_first_token() {
    let snapshot = read(&after_one());
    close(snapshot.totals.prompt_seconds, 0.03, 1e-9);
    close(snapshot.averages.prompt_tps, 61.0 / 0.03, 1e-6);
    let [record] = snapshot.recent_requests.as_slice() else {
        panic!("one request: {:?}", snapshot.recent_requests);
    };
    assert_eq!(record.ttft_ms, Some(30));
    assert_eq!(record.prompt_ms, None);
    assert_eq!(record.decode_tps, Some(387.4));
    assert_eq!(snapshot.source, BASALT_METRICS_SOURCE);
}

/// Four requests of 700 tokens: the decode rate is the tokens over the time they took
/// (2800 tokens over the four `700 / rate` times, 219.6), within a hair of the mean of the four
/// rates weighted by their tokens (221.4); the prompt rate is the tokens read over the times to the
/// first tokens, 12,523 tokens/s, where `prompt_ms` (12 ms for 347,265 tokens) says millions.
#[test]
fn four_long_requests_average_over_their_tokens_and_their_first_token_times() {
    let snapshot = read(&flash_next());
    let seconds: f64 = FLASH_NEXT
        .iter()
        .map(|(_, o, _, _, rate)| *o as f64 / rate)
        .sum();
    close(snapshot.averages.decode_tps, 2800.0 / seconds, 1e-6);
    close(snapshot.averages.decode_tps, 219.65, 0.01);
    let weighted_mean = FLASH_NEXT
        .iter()
        .map(|(_, _, _, _, rate)| rate)
        .sum::<f64>()
        / 4.0;
    close(weighted_mean.into(), 221.4, 0.01);
    let figure = snapshot.averages.decode_tps.expect("a decode rate");
    assert!(
        (figure - weighted_mean).abs() / weighted_mean < 0.01,
        "{figure} is not within 1 % of {weighted_mean}"
    );
    close(snapshot.averages.prompt_tps, 347_265.0 / 27.73, 1e-6);
    assert!(snapshot.averages.prompt_tps < Some(20_000.0));
    for record in &snapshot.recent_requests {
        assert_eq!(record.prompt_ms, None, "no absurd prompt time is carried");
        assert!(record.ttft_ms.is_some());
    }
    assert_eq!(
        snapshot.totals.drafted_tokens, None,
        "these records carry no drafts"
    );
    assert_eq!(snapshot.totals.accepted_draft_tokens, None);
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

/// A session of the Basalt strategy, and the snapshot each answer it is given leaves.
struct Polled(PerformanceSession);

impl Polled {
    fn new() -> Self {
        let prepared = PreparedPerformanceSession::polled(TelemetryStrategy::BasaltMetrics)
            .expect("Basalt has an endpoint to poll");
        Self(prepared.bind(identity()))
    }

    fn read(&mut self, document: &Value) -> PerformanceSnapshot {
        let body = document.to_string();
        let observation = self.0.begin_observation().observe(|_, _| Ok(body.clone()));
        assert!(self.0.apply_observation(observation));
        self.0.snapshot(Instant::now())
    }
}

fn answer_with(records: Vec<Value>, totals: Value) -> Value {
    let mut document = after_one();
    document["requests"] = Value::Array(records);
    document["totals"] = totals;
    document
}

/// Each record is counted once however many readings show it, and a record the bounded history
/// has dropped stays counted: the sums grow by the new records alone.
#[test]
fn a_session_counts_each_record_once_across_readings() {
    let mut session = Polled::new();
    let one = session.read(&after_one());
    close(one.totals.decode_seconds, 600.0 / 387.4, 1e-9);

    let two = session.read(&after_two());
    close(two.totals.decode_seconds, 1200.0 / 387.4, 1e-9);
    assert_eq!(two.totals.decode_work_tokens, Some(1200));
    assert_eq!(two.totals.drafted_tokens, Some(740));
    close(two.totals.prompt_seconds, 0.06, 1e-9);
    assert_eq!(two.totals.evaluated_prompt_tokens, Some(62));

    let again = session.read(&after_two());
    assert_eq!(again.totals, two.totals, "the same answer adds nothing");
    close(again.averages.decode_tps, 387.4, 0.01);

    let mut dropped = after_two();
    dropped["requests"] = json!([repeated_request()]);
    let later = session.read(&dropped);
    assert_eq!(
        later.totals, two.totals,
        "a record that left the history stays counted"
    );
}

/// A reading that arrives late, with a record the session has not seen, counts it, and the sums
/// do not depend on the order the readings came in.
#[test]
fn a_late_reading_counts_what_it_adds_and_the_order_changes_nothing() {
    let mut forward = Polled::new();
    forward.read(&after_one());
    let in_order = forward.read(&after_two());

    let mut backward = Polled::new();
    backward.read(&after_two());
    let late = backward.read(&after_one());
    assert_eq!(
        late.totals.decode_work_tokens,
        in_order.totals.decode_work_tokens
    );
    assert_eq!(late.totals.decode_seconds, in_order.totals.decode_seconds);
    assert_eq!(late.totals.drafted_tokens, in_order.totals.drafted_tokens);
}

/// A session that joined a server which had served requests before it started to read states the
/// time of the requests it saw, with the tokens of those requests; the time of the prompts, which
/// pairs with the tokens the server counted for all of them, is not stated, and the average prompt
/// rate is still the one of the requests seen.
#[test]
fn a_session_that_joined_late_states_no_time_for_tokens_it_did_not_see() {
    let totals = json!({"since": SINCE, "requests": 5, "prompt": 360, "reused": 60,
                        "written": 3000, "prompt_ms": 1.0, "decode_ms": 4000.0});
    let mut session = Polled::new();
    let snapshot = session.read(&answer_with(
        vec![repeated_request(), first_request()],
        totals,
    ));
    assert_eq!(snapshot.totals.generated_tokens, Some(3000));
    assert_eq!(snapshot.totals.decode_work_tokens, Some(1200));
    close(snapshot.totals.decode_seconds, 1200.0 / 387.4, 1e-9);
    assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(300));
    assert_eq!(snapshot.totals.prompt_seconds, None);
    close(snapshot.averages.prompt_tps, 62.0 / 0.06, 1e-6);
    close(snapshot.averages.decode_tps, 387.4, 0.01);
}

/// A server that started again numbers its requests from `r_0001` again and says so in `since`:
/// the ledger starts again, so the new request is counted and the old sums are not carried over.
#[test]
fn a_server_that_started_again_starts_the_ledger_again() {
    let mut session = Polled::new();
    session.read(&after_two());
    let mut restarted = after_one();
    restarted["totals"]["since"] = json!(SINCE + 600);
    let snapshot = session.read(&restarted);
    assert_eq!(snapshot.totals.decode_work_tokens, Some(600));
    close(snapshot.totals.decode_seconds, 600.0 / 387.4, 1e-9);
    assert_eq!(snapshot.totals.drafted_tokens, Some(370));
}

/// A request that wrote nothing has no decode rate and one that never produced a first token has
/// no time to it: neither adds time, and the pair the totals state stays honest.
#[test]
fn a_request_without_a_rate_or_a_first_token_adds_no_time() {
    let mut cut = record("r_0002", (50, 0), (0.5, 0.3, 0.0));
    cut["decode_tok_s"] = Value::Null;
    cut["ttft_s"] = Value::Null;
    let totals = json!({"since": SINCE, "requests": 2, "prompt": 111, "reused": 0,
                        "written": 600, "prompt_ms": 36.0, "decode_ms": 767.0});
    let snapshot = read(&answer_with(vec![cut, first_request()], totals));
    assert_eq!(snapshot.totals.decode_work_tokens, Some(600));
    close(snapshot.totals.decode_seconds, 600.0 / 387.4, 1e-9);
    assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(111));
    assert_eq!(
        snapshot.totals.prompt_seconds, None,
        "50 tokens were read and no time to a first token states how long"
    );
    close(snapshot.averages.prompt_tps, 61.0 / 0.03, 1e-6);
}

/// Draft counts are stated only when the record states both and the accepted ones do not outnumber
/// the offered ones.
#[test]
fn draft_counts_that_do_not_add_up_are_not_stated() {
    let mut odd = first_request();
    odd["drafts_accepted"] = json!(400);
    let snapshot = read(&answer_with(vec![odd], after_one()["totals"].clone()));
    assert_eq!(snapshot.totals.drafted_tokens, None);
    assert_eq!(snapshot.totals.accepted_draft_tokens, None);
    assert_eq!(snapshot.averages.mtp_acceptance_ratio, None);

    let mut nulls = first_request();
    nulls["drafts_offered"] = Value::Null;
    nulls["drafts_accepted"] = Value::Null;
    let snapshot = read(&answer_with(vec![nulls], after_one()["totals"].clone()));
    assert_eq!(snapshot.totals.drafted_tokens, None);
}

/// A record whose id is no request number cannot be told apart from another, so it adds nothing
/// to the sums; it is still shown among the recent requests.
#[test]
fn a_record_without_a_request_number_is_shown_and_not_summed() {
    let mut nameless = first_request();
    nameless["id"] = json!("first");
    let snapshot = read(&answer_with(vec![nameless], after_one()["totals"].clone()));
    assert_eq!(snapshot.recent_requests.len(), 1);
    assert_eq!(snapshot.totals.decode_work_tokens, Some(0));
    assert_eq!(snapshot.averages.decode_tps, None);
}
