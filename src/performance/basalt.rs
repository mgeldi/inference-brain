//! Basalt's request figures: the server's `/metrics` document (`docs/running.md`, "The stats
//! page", read from the 0.4.1 release and from a real server's answer).
//!
//! Basalt is a fork of Strata and keeps its three blocks, under field names of its own, so this is
//! a reader of its own and not Strata's:
//!
//! - `live` is what is happening: `state` (`idle`, and Strata's `reading` while a prompt is read
//!   and `generating` while it decodes), `queued`, the decode rate `tok_s`, the prefill rate
//!   `prefill_tok_s_mean`, and `slots` (`total`, `active`, `queue_depth`);
//! - `totals` are cumulative since the server started: `requests`, `prompt` tokens, `reused`,
//!   `written` (the tokens the engine generated), `prompt_ms` and `decode_ms`. The saved answer of a
//!   real server holds `reused` 0 only, so whether `prompt` counts the reused prefix in is read as
//!   Strata's `prompt_tokens` are: it does. **Only the token counts are read from `totals`**:
//!   `decode_ms` is not the time the engine's own decode rate stands on (a 600-token request that
//!   the engine states at 387.4 tokens/s reads 782 tokens/s from it) and `prompt_ms` is near zero
//!   for a long prompt, whose read runs on a side thread;
//! - `requests` is the engine's own account of its newest finished requests (`id`, `time` of the
//!   start, `duration_s`, `prompt_tokens`, `reused`, `output_tokens`, `prompt_ms`, `ttft_s`,
//!   `decode_tok_s`, `drafts_offered`, `drafts_accepted`), newest first.
//!
//! What each figure of a snapshot is read from:
//!
//! | Figure | Read from |
//! | --- | --- |
//! | `evaluated_prompt_tokens`, `cached_prompt_tokens`, `generated_tokens` | `totals` (`prompt` less `reused`, `reused`, `written`) |
//! | `decode_work_tokens`, `decode_seconds` | the records: `output_tokens`, and `output_tokens / decode_tok_s` of each |
//! | `prompt_seconds` | the records: `ttft_s` of each request that read a prompt anew, when they cover the tokens `totals` counts |
//! | `drafted_tokens`, `accepted_draft_tokens` | the records: `drafts_offered`, `drafts_accepted` |
//! | `averages.decode_tps`, `averages.prompt_tps` | the records: tokens over seconds, so each request weighs by its tokens |
//! | a request of `recent_requests` | its record: `ttft_ms` is `ttft_s`, and no `prompt_ms` is stated, so a reader falls back to the time to the first token and calls the speed approximate |
//!
//! The records are a bounded history, so the sums are kept across readings by [`BasaltLedger`],
//! which counts each record once (see its module). A single reading, with no session behind it,
//! is the ledger of that one answer.
//!
//! The same document carries the hardware, the engine's settings and the history of the stats
//! page, none of which a reading takes. The `/slots` document is not read: its rows repeat what
//! `live.slots` and `requests` already say.

use super::basalt_ledger::{BasaltAccounts, BasaltLedger};
use super::{
    PerformanceAverages, PerformanceCurrent, PerformanceError, PerformanceSnapshot,
    PerformanceTotals, RequestRecord, reading_count, reading_number, seconds_to_ms,
};
use crate::backend_kind::telemetry::BASALT_METRICS_SOURCE;
use serde_json::Value;

/// Build a snapshot from Basalt's `/metrics` JSON, with the times and drafts of the records of this
/// one answer (the ledger of a reading with no session behind it).
///
/// A body that is no JSON, or carries neither `live` nor `totals`, is an error of its own and no
/// empty reading: a server that answers `/metrics` with something else is not Basalt.
pub(crate) fn parse_basalt_metrics(body: &str) -> Result<PerformanceSnapshot, PerformanceError> {
    let root: Value = serde_json::from_str(body)
        .map_err(|error| PerformanceError::BasaltUnparsable(error.to_string()))?;
    let (live, totals_json) = (root.get("live"), root.get("totals"));
    if live.is_none() && totals_json.is_none() {
        return Err(PerformanceError::BasaltUnrecognised);
    }
    let recent_requests = root
        .get("requests")
        .and_then(Value::as_array)
        .map(|records| records.iter().filter_map(basalt_request_record).collect())
        .unwrap_or_default();
    let mut snapshot = PerformanceSnapshot {
        recent_requests,
        ..PerformanceSnapshot::reading(
            BASALT_METRICS_SOURCE,
            basalt_current(live),
            basalt_totals(totals_json),
            PerformanceAverages::default(),
        )
    };
    BasaltLedger::default().fill(BasaltAccounts::of(&root), &mut snapshot);
    Ok(snapshot)
}

/// The accounts of the records in a `/metrics` body, for the ledger a session keeps across
/// readings; `None` for a body that is no JSON.
pub(super) fn basalt_accounts(body: &str) -> Option<BasaltAccounts> {
    serde_json::from_str(body)
        .ok()
        .map(|root: Value| BasaltAccounts::of(&root))
}

/// The cumulative token counts: `prompt` counts the reused prefix too (`reused`), so the tokens
/// read anew are the difference. No time is read here (see the module), and the ledger fills in the
/// decode work, the times and the drafts.
fn basalt_totals(totals: Option<&Value>) -> PerformanceTotals {
    let prompt = reading_count(totals, "prompt");
    let reused = reading_count(totals, "reused");
    PerformanceTotals {
        evaluated_prompt_tokens: prompt.map(|prompt| prompt.saturating_sub(reused.unwrap_or(0))),
        cached_prompt_tokens: reused,
        generated_tokens: reading_count(totals, "written"),
        ..PerformanceTotals::default()
    }
}

/// What `live` says is happening. Between requests both rates are known to be zero; a state this
/// reader does not know (a load, an engine that sleeps) knows neither. How many requests run is
/// the engine's own count of busy slots when it states one.
fn basalt_current(live: Option<&Value>) -> PerformanceCurrent {
    let state = live.and_then(|l| l.get("state")).and_then(Value::as_str);
    let (phase, busy, prompt_tps, decode_tps) = match state {
        Some("reading") => (
            Some("prefill"),
            Some(1),
            reading_number(live, "prefill_tok_s_mean"),
            Some(0.0),
        ),
        Some("generating") => (
            Some("decode"),
            Some(1),
            Some(0.0),
            reading_number(live, "tok_s"),
        ),
        Some("idle") => (None, Some(0), Some(0.0), Some(0.0)),
        _ => (None, None, None, None),
    };
    let slots = live.and_then(|l| l.get("slots"));
    PerformanceCurrent {
        phase: phase.map(str::to_owned),
        processing_requests: reading_count(slots, "active").or(busy),
        queued_requests: reading_count(live, "queued")
            .or_else(|| reading_count(slots, "queue_depth")),
        prompt_tps,
        decode_tps,
    }
}

/// One of Basalt's request records; `None` when it lacks the start time, the duration or the token
/// counts (a record cut short says too little to show). Its `id` restarts with the server, so it
/// is no identity a record can be told apart by across launches and is not carried (the ledger
/// counts by it within one run).
///
/// The record's `prompt_ms` is not carried: for a long prompt it is near zero (the read runs on a
/// side thread) and a speed worked out from it is absurd. The time to the first token, which is what
/// a person waits for a prompt, is the one prompt time, and a record without it states none.
fn basalt_request_record(record: &Value) -> Option<RequestRecord> {
    let number = |key: &str| reading_number(Some(record), key);
    let started_s = number("time")?;
    let duration_s = number("duration_s")?;
    let prompt_tokens = record.get("prompt_tokens")?.as_u64()?;
    let output_tokens = record.get("output_tokens")?.as_u64()?;
    Some(RequestRecord {
        request_id: None,
        ended_ms: seconds_to_ms(started_s + duration_s),
        prompt_tokens,
        cached_tokens: record
            .get("reused")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(prompt_tokens),
        output_tokens,
        ttft_ms: number("ttft_s").map(seconds_to_ms),
        prompt_ms: None,
        decode_tps: number("decode_tok_s").filter(|_| output_tokens > 0),
        duration_ms: seconds_to_ms(duration_s),
        approximate: false,
    })
}
