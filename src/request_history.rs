//! The ledger of finished requests a speed figure of a long range reads: the last [`CAP`] requests of the
//! running launch, newest first, kept beside the short ring the daemon publishes with every poll.
//!
//! The control plane's observer feeds it from the `recent_requests` of the telemetry it has just
//! published, so the module reads no clock, socket or file: the requests arrive in the order the
//! engine reported them, and the newest end of the history names the moment from which a record is
//! new, so one record is stored once however often the same telemetry passes by. The history is
//! bounded by count and belongs to one launch (`PerLaunch`): a new model starts its own list, and a
//! stopped one has none.
//!
//! Start at [`RequestLedger::observe`]. The records are the daemon's own
//! [`RequestRecord`]s, served as `GET /telemetry/requests` (the control plane writes that body) for a
//! reader that works out a generation speed over a range longer than the last few requests. The
//! module is a leaf: it uses `performance` and `telemetry` only, so it sits in L0 with them.

use crate::performance::RequestRecord;
use crate::telemetry::PerLaunch;
use crate::units::Generation;
use serde_json::Value;
use std::collections::VecDeque;

/// Requests kept: the last hour of an agent's traffic at its usual pace, bounded by count so the
/// published document stays small whatever a person runs.
pub(crate) const CAP: usize = 240;

/// One finished request as the published telemetry writes it. A record that cannot name when it
/// ended, or that states its counts as junk, is left out: the history is evidence, not a guess.
fn record_of(record: &Value) -> Option<RequestRecord> {
    let ended_ms = record["ended_ms"].as_u64()?;
    let rate = |key: &str| {
        record
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .filter(|value| value.is_finite() && *value > 0.0)
    };
    Some(RequestRecord {
        request_id: record
            .get("request_id")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        ended_ms,
        prompt_tokens: record["prompt_tokens"].as_u64().unwrap_or(0),
        cached_tokens: record["cached_tokens"].as_u64().unwrap_or(0),
        output_tokens: record["output_tokens"].as_u64().unwrap_or(0),
        ttft_ms: record.get("ttft_ms").and_then(serde_json::Value::as_u64),
        prompt_ms: rate("prompt_ms"),
        decode_tps: rate("decode_tps"),
        duration_ms: record["duration_ms"].as_u64().unwrap_or(0),
        approximate: record["approximate"].as_bool().unwrap_or(false),
    })
}

/// The requests of a published telemetry's `recent_requests`, in the order it serves them.
fn records_of(telemetry: &Value) -> Vec<RequestRecord> {
    telemetry["recent_requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(record_of)
        .collect()
}

/// The last [`CAP`] finished requests of one launch, oldest first inside, served newest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct RequestLedger {
    generation: Option<Generation>,
    records: VecDeque<RequestRecord>,
    /// The newest `ended_ms` held: a record that ended before it is already known.
    newest_ms: Option<u64>,
}

/// The list belongs to one launch: another one's requests say nothing about it, and a stopped
/// model (`None`) keeps none.
impl PerLaunch for RequestLedger {
    fn generation(&self) -> Option<Generation> {
        self.generation
    }

    fn restart(generation: Option<Generation>) -> Self {
        Self {
            generation,
            ..Self::default()
        }
    }
}

impl RequestLedger {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds the requests the published `telemetry` names that ended after the newest one held,
    /// oldest first, and drops what no longer fits. Returns whether the history changed.
    ///
    /// The source is the daemon's own list, newest first, so the walk runs it backwards: the
    /// oldest new request is stored first and the newest ends up at the back of the queue, where
    /// `newest_ms` reads it from.
    pub(crate) fn observe(&mut self, generation: Option<Generation>, telemetry: &Value) -> bool {
        self.follow(generation);
        if generation.is_none() {
            return false;
        }
        let mut incoming = records_of(telemetry);
        incoming.reverse();
        let mut changed = false;
        for record in incoming {
            // two requests may end in the same millisecond: the second one is new as long as the
            // ledger does not hold it
            let fresh = self.newest_ms.is_none_or(|newest| {
                record.ended_ms > newest
                    || (record.ended_ms == newest && !self.records.contains(&record))
            });
            if !fresh {
                continue;
            }
            if self.records.len() == CAP {
                self.records.pop_front();
            }
            self.newest_ms = Some(record.ended_ms);
            self.records.push_back(record);
            changed = true;
        }
        changed
    }

    /// The requests, newest first: the order the daemon serves its lists in.
    pub(crate) fn newest_first(&self) -> Vec<RequestRecord> {
        self.records.iter().rev().cloned().collect()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    /// One finished request, as the daemon writes it.
    fn record(ended_ms: u64, decode_tps: f64) -> Value {
        json!({
            "ended_ms": ended_ms,
            "prompt_tokens": 320_000,
            "cached_tokens": 319_840,
            "output_tokens": 300,
            "ttft_ms": 160,
            "prompt_ms": 30.4,
            "decode_tps": decode_tps,
            "duration_ms": 1_800,
            "approximate": false,
        })
    }

    fn telemetry(records: &[Value]) -> Value {
        json!({"available": true, "recent_requests": records})
    }

    fn generation() -> Option<Generation> {
        Some(Generation::from(7))
    }

    #[test]
    fn a_record_is_kept_once_however_often_the_same_telemetry_passes_by() {
        let mut history = RequestLedger::new();
        let source = telemetry(&[record(200, 175.0), record(100, 150.0)]);
        assert!(history.observe(generation(), &source));
        assert!(
            !history.observe(generation(), &source),
            "the second reading adds nothing"
        );
        assert_eq!(history.newest_first().len(), 2);
        let served = history.newest_first();
        assert_eq!(
            (served[0].ended_ms, served[1].ended_ms),
            (200, 100),
            "newest first, as every list of the daemon is served"
        );
        assert_eq!(served[0].decode_tps, Some(175.0));
        assert_eq!(served[0].prompt_ms, Some(30.4));
        assert_eq!(served[0].prompt_tokens, 320_000);
    }

    #[test]
    fn two_requests_that_ended_together_are_both_kept_and_once() {
        let mut history = RequestLedger::new();
        history.observe(generation(), &telemetry(&[record(200, 175.0)]));
        let both = telemetry(&[record(200, 90.0), record(200, 175.0)]);
        assert!(history.observe(generation(), &both));
        assert!(!history.observe(generation(), &both));
        assert_eq!(history.newest_first().len(), 2);
    }

    #[test]
    fn a_record_older_than_the_newest_held_is_not_stored_again() {
        let mut history = RequestLedger::new();
        history.observe(generation(), &telemetry(&[record(200, 175.0)]));
        let later = telemetry(&[record(260, 180.0), record(200, 175.0), record(140, 160.0)]);
        assert!(history.observe(generation(), &later));
        assert_eq!(
            history
                .newest_first()
                .into_iter()
                .map(|record| record.ended_ms)
                .collect::<Vec<_>>(),
            vec![260, 200],
            "a request that ended before the newest one held adds nothing: the ring of last              requests is a window, and the history keeps what is new to it"
        );
    }

    #[test]
    fn the_history_is_bounded_and_drops_the_oldest() {
        let mut history = RequestLedger::new();
        // The daemon's list, newest first: the last request of the run stands first.
        let source = telemetry(
            &(0..(CAP as u64 + 40))
                .rev()
                .map(|index| record(index + 1, 100.0))
                .collect::<Vec<_>>(),
        );
        history.observe(generation(), &source);
        assert_eq!(history.newest_first().len(), CAP);
        assert_eq!(
            history.newest_first().first().map(|r| r.ended_ms),
            Some(CAP as u64 + 40)
        );
        assert_eq!(history.newest_first().last().map(|r| r.ended_ms), Some(41));
    }

    #[test]
    fn another_launch_starts_its_own_list_and_a_stopped_model_keeps_none() {
        let mut history = RequestLedger::new();
        history.observe(generation(), &telemetry(&[record(100, 175.0)]));
        let other = Some(Generation::from(8));
        assert!(
            history.observe(other, &telemetry(&[record(120, 90.0)])),
            "the other launch's own request is new to it"
        );
        let kept = history.newest_first();
        assert_eq!(kept.len(), 1, "the first launch's request is not kept");
        assert_eq!(kept[0].decode_tps, Some(90.0));
        assert!(
            !history.observe(None, &telemetry(&[record(130, 90.0)])),
            "a stopped model has no requests to keep"
        );
        assert!(history.newest_first().is_empty(), "no model, no requests");
    }

    #[test]
    fn a_record_that_names_no_end_or_junk_rates_is_left_out() {
        let mut history = RequestLedger::new();
        let mut no_end = record(100, 175.0);
        no_end["ended_ms"] = json!(null);
        let mut junk = record(200, 175.0);
        junk["decode_tps"] = json!(-1.0);
        junk["prompt_ms"] = json!(null);
        history.observe(
            generation(),
            &telemetry(&[record(300, 175.0), junk, no_end]),
        );
        let served = history.newest_first();
        assert_eq!(served.len(), 2, "the record without an end is not evidence");
        assert_eq!(
            served[1].decode_tps, None,
            "a rate that is not one reads as none"
        );
        assert_eq!(served[1].prompt_ms, None);
    }

    #[test]
    fn a_telemetry_without_requests_leaves_the_list_alone() {
        let mut history = RequestLedger::new();
        history.observe(generation(), &telemetry(&[record(100, 175.0)]));
        assert!(!history.observe(generation(), &json!({"available": false})));
        assert_eq!(history.newest_first().len(), 1);
    }
}
