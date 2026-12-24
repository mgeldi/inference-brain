//! Throughput and request timing of the running model, normalised from what each backend reports
//! into one `PerformanceSnapshot`: live rates, totals, averages, finished requests and the records
//! the energy accounting uses. The `/telemetry` document, `model_history` and `electricity` read
//! it.
//!
//! Sources: llama.cpp's `/metrics`, FreeToken's `/v1/stats`, Strata's `/metrics` (`parse_*`) and,
//! for NInfer, its JSONL request log, which `NinferLogCollector` follows from a byte offset within
//! a read budget per poll, checks is still the same file, and empties at `NINFER_LOG_CAP_BYTES`. A
//! log schema outside the engine's `telemetry_schemas` is refused, so a changed wire contract is
//! not priced wrongly.
//!
//! A `PerformanceSession` belongs to one model process. The supervisor builds a
//! `PerformanceObservationRequest` under its lock, `observe` does the slow work after the lock is
//! released, and `apply_observation` takes the result back by ticket: a result for another process
//! is dropped, and a slow success never replaces a newer reading. Start at `PerformanceSession`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::TelemetryStrategy;
use crate::clock::saturating_ms;
use crate::telemetry::IdRanges;
use crate::units::{Generation, Pid, Port, f64_to_u64_saturating};
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod basalt;
mod basalt_ledger;
mod error;
use basalt::basalt_accounts;
pub(crate) use basalt::parse_basalt_metrics;
use basalt_ledger::{BasaltAccounts, BasaltLedger};
pub(crate) use error::PerformanceError;

const LLAMA_METRIC_PREFIX: &str = "llamacpp:";
// The source words are the backend kinds' declaration (`backend_kind::telemetry`).
pub(crate) use crate::backend_kind::telemetry::{
    FREETOKEN_STATS_SOURCE, LLAMA_METRICS_SOURCE, NINFER_REQUEST_LOG_SOURCE, STRATA_METRICS_SOURCE,
};
pub(crate) const UNSUPPORTED_SOURCE: &str = "unsupported";

/// The `source` word of the telemetry document for a backend's strategy.
const fn source_name(strategy: TelemetryStrategy) -> &'static str {
    match strategy.source() {
        Some(source) => source,
        None => UNSUPPORTED_SOURCE,
    }
}
// One poll never reads more than this in total, including verification of the
// already-consumed tail and newly appended request-log bytes.
const NINFER_POLL_READ_BUDGET_BYTES: usize = 1024 * 1024;
const NINFER_TAIL_GUARD_BYTES: usize = 64;
const NINFER_SERVER_IDENTITY_GUARD_MAX_BYTES: usize = 256;
const NINFER_MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;
/// NInfer appends to its request log and never rotates it, and at two throughput records a
/// second a busy hour is about 20 MB. Once the collector has read this much of it, it
/// empties the file (see `NinferLogCollector::compact_log`).
const NINFER_LOG_CAP_BYTES: u64 = 64 * 1024 * 1024;
/// A log this many times past the cap is emptied even while a request is in flight, so a
/// server that is never idle cannot grow it without bound.
const NINFER_LOG_HARD_CAP_FACTOR: u64 = 4;
/// How long one poll of a backend endpoint is shared (see `PerformanceSession::cache_window`).
const BACKEND_CACHE_WINDOW: Duration = Duration::from_millis(400);
/// How often a backend that is asked over HTTP is polled while it works on a request.
pub(crate) const HTTP_BUSY_POLL_INTERVAL: Duration = Duration::from_millis(500);
const NINFER_LOG_CACHE_WINDOW: Duration = Duration::from_millis(200);
/// How often a collector reads NInfer's request log while it is busy, and while it is not.
const NINFER_BUSY_POLL_INTERVAL: Duration = Duration::from_millis(250);
const NINFER_IDLE_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How many finished requests `recent_requests` keeps.
const RECENT_REQUESTS_CAP: usize = 32;
/// A bounded electricity handoff, larger than the display ring. Dropped records remain
/// visible through the cumulative terminal count, including zero-output failures.
const ENERGY_REQUESTS_CAP: usize = 256;
/// The span a live NInfer rate covers. The server writes a throughput record
/// every `--log-stats-interval-ms`; a rate over one short interval jumps with
/// every speculative round, so the last second's worth of records is averaged.
const LIVE_RATE_WINDOW_SECONDS: f64 = 1.0;
/// An interval a hair short of the window still fills it, so two half-second
/// records that measured 0.499 s and 0.5 s do not hold on to a third.
const LIVE_RATE_WINDOW_SLACK_SECONDS: f64 = 0.05;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PerformanceTotals {
    pub evaluated_prompt_tokens: Option<u64>,
    pub cached_prompt_tokens: Option<u64>,
    pub generated_tokens: Option<u64>,
    /// Tokens accounted for by decode_seconds. NInfer emits its first token
    /// during prefill, so this can differ from generated_tokens.
    pub decode_work_tokens: Option<u64>,
    pub prompt_seconds: Option<f64>,
    pub decode_seconds: Option<f64>,
    pub context_peak_tokens: Option<u64>,
    pub drafted_tokens: Option<u64>,
    pub accepted_draft_tokens: Option<u64>,
    /// Speculative backend that produced the draft counters, as reported by the
    /// runtime (`mtp`, `dflash`, `dflash2`). `None` when no backend reported one.
    pub draft_backend: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PerformanceAverages {
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
    pub cache_reuse_ratio: Option<f64>,
    pub mtp_acceptance_ratio: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PerformanceCurrent {
    pub phase: Option<String>,
    pub processing_requests: Option<u64>,
    pub queued_requests: Option<u64>,
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
}

/// One finished request, as the TUI's RECENT section shows it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct RequestRecord {
    /// Stable backend identity when one is available; used to deduplicate electricity evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Unix milliseconds at which the request was seen to end.
    pub ended_ms: u64,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    /// Time to the first output token. Absent when the backend cannot tell.
    pub ttft_ms: Option<u64>,
    /// The time the engine itself spent reading this request's prompt, in milliseconds: the
    /// tokens that were not already in its cache. Absent when the engine reports no prompt-read
    /// time of its own, in which case a reader falls back to `ttft_ms` and calls the speed it
    /// works out from it approximate. Served to a tenth of a millisecond.
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::units::serialize_tenths"
    )]
    pub prompt_ms: Option<f64>,
    /// Served to a tenth of a token per second: 32 records go out with every poll.
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub decode_tps: Option<f64>,
    pub duration_ms: u64,
    /// True when the numbers are inferred from sampled state instead of being
    /// the backend's own account of this one request.
    pub approximate: bool,
}

/// The last `RECENT_REQUESTS_CAP` finished requests, oldest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecentRequests(VecDeque<RequestRecord>);

#[derive(Clone, Debug, Default)]
struct EnergyRequests {
    records: VecDeque<RequestRecord>,
    finished: u64,
}

impl EnergyRequests {
    fn push(&mut self, record: RequestRecord) {
        self.finished = self.finished.saturating_add(1);
        if self.records.len() == ENERGY_REQUESTS_CAP {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    fn newest_first(&self) -> Vec<RequestRecord> {
        self.records.iter().rev().cloned().collect()
    }
}

impl RecentRequests {
    /// Drops the oldest record once the ring is full.
    pub(crate) fn push(&mut self, record: RequestRecord) {
        if self.0.len() == RECENT_REQUESTS_CAP {
            self.0.pop_front();
        }
        self.0.push_back(record);
    }

    /// The order `recent_requests` is served in.
    pub(crate) fn newest_first(&self) -> Vec<RequestRecord> {
        self.0.iter().rev().cloned().collect()
    }

    /// Takes the records of a backend that serves its own last few with every reading
    /// (`incoming`, newest first): the ones not held yet and not older than the newest held
    /// one are added, oldest first, so a record seen in several readings is kept once.
    fn merge_newest_first(&mut self, incoming: Vec<RequestRecord>) {
        let newest_held = self.0.back().map(|record| record.ended_ms);
        for record in incoming.into_iter().rev() {
            let fresh = newest_held.is_none_or(|newest| record.ended_ms >= newest);
            if fresh && !self.0.contains(&record) {
                self.push(record);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PerformanceSessionIdentity {
    pub model: String,
    pub pid: Pid,
    pub port: Port,
    pub lifecycle_generation: Generation,
    pub started_at: Instant,
}

/// What a session reads its telemetry from. The strategies a backend declares
/// ([`TelemetryStrategy`]) are the one list of sources; this adds what a session holds for them.
#[derive(Clone, Debug)]
enum PerformanceSessionSource {
    /// A backend endpoint polled over HTTP: llama.cpp's `/metrics`, FreeToken's `/v1/stats`
    /// (JSON), Strata's or Basalt's `/metrics` (live rates, totals and its own record of each
    /// finished request). The strategy says which and how to read it.
    Polled(TelemetryStrategy),
    NinferRequestLog(Box<NinferLogCollector>),
    Unavailable {
        source: String,
        error: PerformanceError,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedPerformanceSession {
    source: PerformanceSessionSource,
}

impl PreparedPerformanceSession {
    /// A session that polls the endpoint `strategy` names, or `None` for a strategy that has
    /// none (the request log has a collector of its own, an unsupported backend has nothing).
    /// The caller knows the backend and says why, so a strategy that cannot be polled is never
    /// turned into a session here.
    pub(crate) fn polled(strategy: TelemetryStrategy) -> Option<Self> {
        match strategy {
            TelemetryStrategy::LlamaCppMetrics
            | TelemetryStrategy::FreeTokenStats
            | TelemetryStrategy::StrataMetrics
            | TelemetryStrategy::BasaltMetrics => Some(Self {
                source: PerformanceSessionSource::Polled(strategy),
            }),
            TelemetryStrategy::NinferRequestLog | TelemetryStrategy::Unavailable(_) => None,
        }
    }

    pub(crate) fn ninfer_request_log(path: impl Into<PathBuf>) -> Self {
        Self {
            source: PerformanceSessionSource::NinferRequestLog(Box::new(NinferLogCollector::new(
                path,
            ))),
        }
    }

    pub(crate) fn unavailable(source: impl Into<String>, error: PerformanceError) -> Self {
        Self {
            source: PerformanceSessionSource::Unavailable {
                source: source.into(),
                error,
            },
        }
    }

    pub(crate) fn bind(self, identity: PerformanceSessionIdentity) -> PerformanceSession {
        PerformanceSession {
            identity,
            source: self.source,
            next_observation_ticket: 1,
            latest_attempt_ticket: None,
            latest_success_ticket: None,
            latest_failure: None,
            last_snapshot: None,
            cached_poll_started_at: None,
            cached_poll_in_flight: None,
            freetoken_requests: FreeTokenRequests::default(),
            strata_requests: RecentRequests::default(),
            basalt_ledger: BasaltLedger::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PerformanceSession {
    identity: PerformanceSessionIdentity,
    source: PerformanceSessionSource,
    next_observation_ticket: u64,
    latest_attempt_ticket: Option<u64>,
    latest_success_ticket: Option<u64>,
    latest_failure: Option<(u64, PerformanceError)>,
    last_snapshot: Option<PerformanceSnapshot>,
    cached_poll_started_at: Option<Instant>,
    cached_poll_in_flight: Option<(u64, Instant)>,
    freetoken_requests: FreeTokenRequests,
    /// Strata serves its last dozen requests with every reading; this ring keeps the ones
    /// seen across readings, up to the RECENT cap.
    strata_requests: RecentRequests,
    /// The times and drafts Basalt's request records add up to, each record counted once across
    /// readings.
    basalt_ledger: BasaltLedger,
}

/// One observation of a session, made of copies so that it can run without the supervisor lock:
/// which process, which attempt, and the source as it was when the attempt began.
#[derive(Clone, Debug)]
pub(crate) struct PerformanceObservationRequest {
    identity: PerformanceSessionIdentity,
    ticket: u64,
    source: PerformanceSessionSource,
}

#[derive(Clone, Debug)]
pub(crate) struct PerformanceObservation {
    identity: PerformanceSessionIdentity,
    ticket: u64,
    result: Result<PerformanceSnapshot, PerformanceError>,
    polled_ninfer_collector: Option<Box<NinferLogCollector>>,
    freetoken_completions: Option<FreeTokenCompletions>,
    basalt_accounts: Option<BasaltAccounts>,
}

#[derive(Clone, Debug)]
pub(crate) enum PerformanceObservationStart {
    Observe(PerformanceObservationRequest),
    Ready(Box<PerformanceSnapshot>),
}

impl PerformanceObservationRequest {
    /// The NInfer request-log follower this request carries, for the tests that drive one by
    /// hand.
    #[cfg(test)]
    pub(crate) fn into_ninfer_collector(self) -> Option<Box<NinferLogCollector>> {
        match self.source {
            PerformanceSessionSource::NinferRequestLog(collector) => Some(collector),
            _ => None,
        }
    }

    /// Performs only backend-local observation work. Callers intentionally
    /// construct this immutable request while holding the supervisor lock and
    /// run this method after releasing it.
    pub(crate) fn observe<F>(self, fetch_backend_body: F) -> PerformanceObservation
    where
        F: FnOnce(Port, &'static str) -> Result<String, PerformanceError>,
    {
        let Self {
            identity,
            ticket,
            source,
        } = self;
        match source {
            PerformanceSessionSource::Polled(strategy) => {
                observe_polled(strategy, identity, ticket, fetch_backend_body)
            }
            PerformanceSessionSource::NinferRequestLog(mut collector) => {
                let result = collector.poll();
                PerformanceObservation {
                    polled_ninfer_collector: Some(collector),
                    ..PerformanceObservation::of(identity, ticket, result)
                }
            }
            PerformanceSessionSource::Unavailable { error, .. } => {
                PerformanceObservation::of(identity, ticket, Err(error))
            }
        }
    }
}

/// The reading of a backend endpoint: its body, parsed the way `strategy` says.
fn observe_polled<F>(
    strategy: TelemetryStrategy,
    identity: PerformanceSessionIdentity,
    ticket: u64,
    fetch_backend_body: F,
) -> PerformanceObservation
where
    F: FnOnce(Port, &'static str) -> Result<String, PerformanceError>,
{
    match strategy {
        TelemetryStrategy::FreeTokenStats => {
            let body = fetch_backend_body(identity.port, "/v1/stats");
            let freetoken_completions = body.as_deref().ok().and_then(freetoken_completions);
            let result = body.and_then(|body| parse_freetoken_stats(&body));
            PerformanceObservation {
                freetoken_completions,
                ..PerformanceObservation::of(identity, ticket, result)
            }
        }
        TelemetryStrategy::StrataMetrics => {
            let result = fetch_backend_body(identity.port, "/metrics")
                .and_then(|body| parse_strata_metrics(&body));
            PerformanceObservation::of(identity, ticket, result)
        }
        TelemetryStrategy::BasaltMetrics => {
            let body = fetch_backend_body(identity.port, "/metrics");
            let basalt_accounts = body.as_deref().ok().and_then(basalt_accounts);
            let result = body.and_then(|body| parse_basalt_metrics(&body));
            PerformanceObservation {
                basalt_accounts,
                ..PerformanceObservation::of(identity, ticket, result)
            }
        }
        TelemetryStrategy::LlamaCppMetrics => {
            let result = fetch_backend_body(identity.port, "/metrics")
                .and_then(|metrics| parse_llama_metrics(&metrics));
            PerformanceObservation::of(identity, ticket, result)
        }
        // `polled` never builds these, so a source that holds one is refused, not read as llama.cpp.
        TelemetryStrategy::NinferRequestLog | TelemetryStrategy::Unavailable(_) => {
            let refusal = PerformanceError::UnsupportedBackend {
                backend: source_name(strategy),
            };
            PerformanceObservation::of(identity, ticket, Err(refusal))
        }
    }
}

impl PerformanceObservation {
    /// An observation that hands no collector back and carries no completions.
    fn of(
        identity: PerformanceSessionIdentity,
        ticket: u64,
        result: Result<PerformanceSnapshot, PerformanceError>,
    ) -> Self {
        Self {
            identity,
            ticket,
            result,
            polled_ninfer_collector: None,
            freetoken_completions: None,
            basalt_accounts: None,
        }
    }
}

impl PerformanceSession {
    pub(crate) fn identity(&self) -> &PerformanceSessionIdentity {
        &self.identity
    }

    pub(crate) fn source(&self) -> &str {
        match &self.source {
            PerformanceSessionSource::Polled(strategy) => source_name(*strategy),
            PerformanceSessionSource::NinferRequestLog(_) => NINFER_REQUEST_LOG_SOURCE,
            PerformanceSessionSource::Unavailable { source, .. } => source,
        }
    }

    pub(crate) fn has_pending_log_bytes(&self) -> bool {
        match &self.source {
            PerformanceSessionSource::NinferRequestLog(collector) => collector
                .path
                .metadata()
                .is_ok_and(|metadata| metadata.len() > collector.offset),
            _ => false,
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn ninfer_log_path(&self) -> Option<&std::path::Path> {
        match &self.source {
            PerformanceSessionSource::NinferRequestLog(collector) => Some(collector.path()),
            _ => None,
        }
    }

    pub(crate) fn unavailable_error(&self) -> Option<&PerformanceError> {
        match &self.source {
            PerformanceSessionSource::Unavailable { error, .. } => Some(error),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn observation_request(&self) -> PerformanceObservationRequest {
        self.observation_request_with_ticket(0)
    }

    pub(crate) fn begin_observation(&mut self) -> PerformanceObservationRequest {
        let ticket = self.next_observation_ticket;
        self.next_observation_ticket = self.next_observation_ticket.saturating_add(1);
        self.observation_request_with_ticket(ticket)
    }

    /// How long a poll's result is shared before another may start. A backend
    /// endpoint is the backend's work, so it is asked at most once a second;
    /// NInfer's request log is a file the daemon reads itself, which a live
    /// view may do several times a second.
    pub(crate) fn cache_window(&self) -> Duration {
        match self.source {
            PerformanceSessionSource::NinferRequestLog(_) => NINFER_LOG_CACHE_WINDOW,
            _ => BACKEND_CACHE_WINDOW,
        }
    }

    /// Share one bounded observation between background collection and UI
    /// clients. A lost caller expires after the backend deadline, so it cannot
    /// permanently stop automatic collection.
    pub(crate) fn begin_cached_observation(
        &mut self,
        now: Instant,
        minimum_interval: Duration,
    ) -> PerformanceObservationStart {
        let in_flight = self.cached_poll_in_flight.is_some_and(|(_, started)| {
            now.saturating_duration_since(started) < Duration::from_secs(5)
        });
        let recent = self
            .cached_poll_started_at
            .is_some_and(|started| now.saturating_duration_since(started) < minimum_interval);
        if in_flight || recent {
            return PerformanceObservationStart::Ready(Box::new(self.snapshot(now)));
        }
        self.cached_poll_started_at = Some(now);
        self.cached_poll_in_flight = Some((self.next_observation_ticket, now));
        PerformanceObservationStart::Observe(self.begin_observation())
    }

    fn observation_request_with_ticket(&self, ticket: u64) -> PerformanceObservationRequest {
        PerformanceObservationRequest {
            identity: self.identity.clone(),
            ticket,
            source: self.source.clone(),
        }
    }

    /// Applies observations only to the matching process identity. Failures
    /// follow attempt order, while a slow success may still refresh the valid
    /// cache beneath a newer failure. Successful snapshots remain monotonic,
    /// and NInfer retains its collector-revision CAS in addition to tickets.
    pub(crate) fn apply_observation(&mut self, observation: PerformanceObservation) -> bool {
        let PerformanceObservation {
            identity,
            ticket,
            result,
            polled_ninfer_collector,
            freetoken_completions,
            basalt_accounts,
        } = observation;
        if self.identity != identity {
            return false;
        }
        if self
            .cached_poll_in_flight
            .is_some_and(|(pending, _)| pending == ticket)
        {
            self.cached_poll_in_flight = None;
        }

        match result {
            Ok(mut snapshot) => {
                // The ledger counts each record once, whatever the order the readings arrive in.
                if let Some(accounts) = basalt_accounts {
                    self.basalt_ledger.fill(accounts, &mut snapshot);
                }
                self.apply_success(
                    snapshot,
                    ticket,
                    polled_ninfer_collector,
                    freetoken_completions,
                )
            }
            Err(error) => self.apply_failure(error, ticket),
        }
    }

    /// A successful reading, unless a later one or a failure of the same attempt got here first.
    fn apply_success(
        &mut self,
        mut snapshot: PerformanceSnapshot,
        ticket: u64,
        polled_ninfer_collector: Option<Box<NinferLogCollector>>,
        freetoken_completions: Option<FreeTokenCompletions>,
    ) -> bool {
        if self
            .latest_success_ticket
            .is_some_and(|applied| ticket <= applied)
            || self
                .latest_failure
                .as_ref()
                .is_some_and(|(failed, _)| ticket == *failed)
        {
            return false;
        }
        if let Some(candidate) = polled_ninfer_collector
            && !self.adopt_polled_collector(candidate)
        {
            return false;
        }

        self.latest_success_ticket = Some(ticket);
        if self
            .latest_attempt_ticket
            .is_none_or(|latest| ticket > latest)
        {
            self.latest_attempt_ticket = Some(ticket);
        }
        if !snapshot.available {
            snapshot.stale = false;
        }
        self.merge_recent_requests(&mut snapshot, freetoken_completions);
        let observed_at = Instant::now();
        snapshot = snapshot.with_identity(&self.identity, observed_at);
        self.last_snapshot = Some(self.after_newer_failure(snapshot, ticket, observed_at));
        true
    }

    /// Takes over the NInfer collector a poll advanced, if the session's own has not moved on
    /// meanwhile (the collector-revision check). False for a session of another source.
    fn adopt_polled_collector(&mut self, candidate: Box<NinferLogCollector>) -> bool {
        let PerformanceSessionSource::NinferRequestLog(current) = &mut self.source else {
            return false;
        };
        if !current.can_apply_polled_clone(&candidate) {
            return false;
        }
        *current = candidate;
        current.compact_log(NINFER_LOG_CAP_BYTES);
        true
    }

    /// FreeToken and Strata report only part of their recent requests with each reading; the
    /// session keeps the ones seen across readings and publishes those.
    fn merge_recent_requests(
        &mut self,
        snapshot: &mut PerformanceSnapshot,
        freetoken_completions: Option<FreeTokenCompletions>,
    ) {
        if matches!(
            self.source,
            PerformanceSessionSource::Polled(TelemetryStrategy::FreeTokenStats)
        ) {
            if let Some(completions) = freetoken_completions {
                self.freetoken_requests.observe(
                    completions,
                    &snapshot.totals,
                    crate::clock::unix_ms(),
                );
            }
            snapshot.recent_requests = self.freetoken_requests.recent.newest_first();
        }
        if matches!(
            self.source,
            PerformanceSessionSource::Polled(
                TelemetryStrategy::StrataMetrics | TelemetryStrategy::BasaltMetrics
            )
        ) {
            self.strata_requests
                .merge_newest_first(std::mem::take(&mut snapshot.recent_requests));
            snapshot.recent_requests = self.strata_requests.newest_first();
        }
    }

    /// A success that arrives after a newer attempt already failed is stale: the failure
    /// stands, over the reading when there is one and over a placeholder when there is not.
    fn after_newer_failure(
        &self,
        mut snapshot: PerformanceSnapshot,
        ticket: u64,
        observed_at: Instant,
    ) -> PerformanceSnapshot {
        let Some((_, error)) = self
            .latest_failure
            .as_ref()
            .filter(|(failed, _)| *failed > ticket)
        else {
            return snapshot;
        };
        if snapshot.available {
            snapshot.stale = true;
            snapshot.error = Some(error.clone());
            snapshot
        } else {
            PerformanceSnapshot::unavailable(self.source(), error.clone())
                .with_identity(&self.identity, observed_at)
        }
    }

    /// A failed attempt, unless a later one already decided.
    fn apply_failure(&mut self, error: PerformanceError, ticket: u64) -> bool {
        if self
            .latest_attempt_ticket
            .is_some_and(|applied| ticket <= applied)
        {
            return false;
        }
        self.latest_attempt_ticket = Some(ticket);
        self.latest_failure = Some((ticket, error.clone()));
        self.last_snapshot = Some(self.snapshot_after_error(error));
        true
    }

    pub(crate) fn snapshot(&self, observed_at: Instant) -> PerformanceSnapshot {
        self.last_snapshot
            .clone()
            .unwrap_or_else(|| self.initial_snapshot())
            .with_identity(&self.identity, observed_at)
    }

    fn initial_snapshot(&self) -> PerformanceSnapshot {
        match &self.source {
            PerformanceSessionSource::Unavailable { source, error } => {
                PerformanceSnapshot::unavailable(source, error.clone())
            }
            _ => PerformanceSnapshot::unavailable(self.source(), PerformanceError::NotObserved),
        }
    }

    fn snapshot_after_error(&self, error: PerformanceError) -> PerformanceSnapshot {
        if let Some(snapshot) = self
            .last_snapshot
            .as_ref()
            .filter(|snapshot| snapshot.available)
        {
            let mut stale = snapshot.clone();
            stale.stale = true;
            stale.error = Some(error);
            return stale;
        }
        PerformanceSnapshot::unavailable(self.source(), error)
            .with_identity(&self.identity, Instant::now())
    }

    #[cfg(test)]
    pub(crate) fn apply_polled_ninfer_collector(
        &mut self,
        identity: &PerformanceSessionIdentity,
        candidate: Box<NinferLogCollector>,
    ) -> bool {
        if &self.identity != identity {
            return false;
        }
        let PerformanceSessionSource::NinferRequestLog(current) = &mut self.source else {
            return false;
        };
        if !current.can_apply_polled_clone(&candidate) {
            return false;
        }
        *current = candidate;
        current.compact_log(NINFER_LOG_CAP_BYTES);
        true
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct PerformanceSnapshot {
    pub available: bool,
    pub stale: bool,
    pub source: String,
    pub model: Option<String>,
    pub pid: Option<Pid>,
    pub lifecycle_generation: Option<Generation>,
    pub uptime_ms: Option<u64>,
    pub current: PerformanceCurrent,
    pub totals: PerformanceTotals,
    pub averages: PerformanceAverages,
    /// Finished requests, newest first. Absent until one has finished.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_requests: Vec<RequestRecord>,
    /// Electricity evidence may include failed or untimed requests absent from RECENT.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub energy_requests: Vec<RequestRecord>,
    /// All terminal requests, even if their bounded electricity records have aged out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_requests: Option<u64>,
    pub error: Option<PerformanceError>,
}

impl PerformanceSnapshot {
    /// How long a collector waits before it polls again. NInfer's request log is
    /// a local file, so while a request is in flight it is read every quarter
    /// second to keep the live speed live, and an idle one often enough to see
    /// the next request start. Any other backend is asked over HTTP: at `base`,
    /// and more often while it works on a request.
    pub(crate) fn next_poll_interval(&self, base: Duration) -> Duration {
        let busy = self
            .current
            .processing_requests
            .is_some_and(|count| count > 0)
            || self.current.queued_requests.is_some_and(|count| count > 0);
        match (self.source == NINFER_REQUEST_LOG_SOURCE, busy) {
            (true, true) => NINFER_BUSY_POLL_INTERVAL,
            (true, false) => base.min(NINFER_IDLE_POLL_INTERVAL),
            (false, true) => base.min(HTTP_BUSY_POLL_INTERVAL),
            (false, false) => base,
        }
    }

    pub(crate) fn stopped() -> Self {
        Self::unavailable("stopped", PerformanceError::NotRunning)
    }

    fn unavailable(source: impl Into<String>, error: PerformanceError) -> Self {
        Self {
            available: false,
            stale: false,
            source: source.into(),
            model: None,
            pid: None,
            lifecycle_generation: None,
            uptime_ms: None,
            current: PerformanceCurrent::default(),
            totals: PerformanceTotals::default(),
            averages: PerformanceAverages::default(),
            recent_requests: Vec::new(),
            energy_requests: Vec::new(),
            finished_requests: None,
            error: Some(error),
        }
    }

    fn with_identity(
        mut self,
        identity: &PerformanceSessionIdentity,
        observed_at: Instant,
    ) -> Self {
        self.model = Some(identity.model.clone());
        self.pid = Some(identity.pid);
        self.lifecycle_generation = Some(identity.lifecycle_generation);
        self.uptime_ms = Some(saturating_ms(
            observed_at
                .saturating_duration_since(identity.started_at)
                .as_millis(),
        ));
        self
    }

    fn llama_metrics(mut totals: PerformanceTotals, current: PerformanceCurrent) -> Self {
        totals.decode_work_tokens = totals.generated_tokens;
        let averages = PerformanceAverages::of(&totals);
        Self::reading(LLAMA_METRICS_SOURCE, current, totals, averages)
    }

    /// A fresh reading of `source`: available, not stale, with no request lists, no error and
    /// no process identity. The session adds the identity when it takes the reading over.
    fn reading(
        source: &str,
        current: PerformanceCurrent,
        totals: PerformanceTotals,
        averages: PerformanceAverages,
    ) -> Self {
        Self {
            available: true,
            stale: false,
            source: source.to_owned(),
            model: None,
            pid: None,
            lifecycle_generation: None,
            uptime_ms: None,
            current,
            totals,
            averages,
            recent_requests: Vec::new(),
            energy_requests: Vec::new(),
            finished_requests: None,
            error: None,
        }
    }
}

impl PerformanceAverages {
    /// The rates and ratios `totals` imply. A rate needs the work and the seconds it took, the
    /// reuse ratio both prompt counts, and the acceptance ratio the drafted tokens.
    fn of(totals: &PerformanceTotals) -> Self {
        Self {
            prompt_tps: finite_rate(totals.evaluated_prompt_tokens, totals.prompt_seconds),
            decode_tps: finite_rate(totals.decode_work_tokens, totals.decode_seconds),
            cache_reuse_ratio: cache_reuse_ratio(
                totals.cached_prompt_tokens,
                totals.evaluated_prompt_tokens,
            ),
            mtp_acceptance_ratio: bounded_ratio(
                totals.accepted_draft_tokens,
                totals.drafted_tokens.map(u128::from),
            ),
        }
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NinferFileIdentity {
    device: u64,
    inode: u64,
}

#[cfg(unix)]
impl NinferFileIdentity {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

/// What a `request_done` record of the NInfer request log says about the request it ends.
struct RequestDone {
    prompt_tokens: u64,
    completion_tokens: u64,
    evaluated_prompt_tokens: u64,
    cached_prompt_tokens: u64,
    drafted_tokens: u64,
    accepted_draft_tokens: u64,
    /// The request's prompt plus completion tokens.
    context_tokens: u64,
    /// The completion tokens that took a decode step: all but the first.
    decode_work_tokens: u64,
    draft_backend: Option<String>,
    timings: NinferRequestTimings,
}

impl RequestDone {
    fn parse(record: &serde_json::Value) -> Result<Self, PerformanceError> {
        let result = json_object(record, "result")?;
        let timings = json_object(record, "timings_seconds")?;
        let speculative = json_object(record, "speculative")?;
        let prompt_tokens = json_u64(result, "prompt_tokens")?;
        let completion_tokens = json_u64(result, "completion_tokens")?;
        let evaluated_prompt_tokens = json_u64(result, "computed_prefill_tokens")?;
        let cached_prompt_tokens = json_u64(result, "prefix_cache_hit_tokens")?;
        let prefill_seconds = json_nonnegative_f64(timings, "prefill")?;
        let decode_seconds = json_nonnegative_f64(timings, "decode")?;
        let drafted_tokens = json_u64(speculative, "drafted_tokens")?;
        let accepted_draft_tokens = json_u64(speculative, "accepted_tokens")?;
        let draft_backend = speculative
            .get("backend")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|backend| !backend.is_empty())
            .map(str::to_owned);
        let context_tokens = prompt_tokens
            .checked_add(completion_tokens)
            .ok_or_else(|| {
                PerformanceError::invalid_ninfer_record(
                    "prompt plus completion tokens overflow u64",
                )
            })?;
        Ok(Self {
            prompt_tokens,
            completion_tokens,
            evaluated_prompt_tokens,
            cached_prompt_tokens,
            drafted_tokens,
            accepted_draft_tokens,
            context_tokens,
            decode_work_tokens: completion_tokens.saturating_sub(1),
            draft_backend,
            timings: NinferRequestTimings {
                prefill_seconds,
                decode_seconds,
                ttft_seconds: nonnegative_number(timings, "ttft"),
                total_seconds: nonnegative_number(timings, "total"),
            },
        })
    }
}

struct NinferPollReader<'a> {
    file: &'a mut File,
    remaining: usize,
    bytes_read: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NinferByteGuard {
    offset: u64,
    bytes: Vec<u8>,
}

impl<'a> NinferPollReader<'a> {
    fn new(file: &'a mut File) -> Self {
        Self {
            file,
            remaining: NINFER_POLL_READ_BUDGET_BYTES,
            bytes_read: 0,
        }
    }

    fn bytes_read(&self) -> usize {
        self.bytes_read
    }
}

impl Read for NinferPollReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let allowed = self.remaining.min(buffer.len());
        if allowed == 0 {
            return Ok(0);
        }
        let read = self.file.read(&mut buffer[..allowed])?;
        self.remaining -= read;
        self.bytes_read += read;
        Ok(read)
    }
}

impl Seek for NinferPollReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(position)
    }
}

fn ninfer_guard_matches(
    reader: &mut NinferPollReader<'_>,
    offset: u64,
    expected: &[u8],
) -> std::io::Result<bool> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut observed = vec![0; expected.len()];
    reader.read_exact(&mut observed)?;
    Ok(observed == expected)
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
struct NinferPollIo {
    verification_bytes: usize,
    appended_bytes: usize,
}

#[cfg(test)]
impl NinferPollIo {
    fn total_bytes(self) -> usize {
        self.verification_bytes + self.appended_bytes
    }
}

/// The most recent throughput intervals of one kind of work, as (rate, seconds
/// covered), enough of them to span [`LIVE_RATE_WINDOW_SECONDS`]. Its rate is the
/// tokens of those intervals over their time, so a long interval is its own rate
/// and several short ones are smoothed.
#[derive(Clone, Debug, Default)]
struct RateWindow {
    intervals: VecDeque<(f64, f64)>,
}

impl RateWindow {
    /// Takes the latest interval in and returns the windowed rate. A record
    /// that does not say how long it covered stands alone.
    fn push(&mut self, rate: f64, seconds: Option<f64>) -> f64 {
        let Some(seconds) = seconds.filter(|seconds| *seconds > 0.0) else {
            self.intervals.clear();
            self.intervals.push_back((rate, 0.0));
            return rate;
        };
        if self
            .intervals
            .back()
            .is_some_and(|(_, covered)| *covered == 0.0)
        {
            self.intervals.clear();
        }
        self.intervals.push_back((rate, seconds));
        let mut total: f64 = self.intervals.iter().map(|(_, covered)| covered).sum();
        while let Some((_, oldest)) = self.intervals.front().copied() {
            if self.intervals.len() > 1
                && total - oldest >= LIVE_RATE_WINDOW_SECONDS - LIVE_RATE_WINDOW_SLACK_SECONDS
            {
                self.intervals.pop_front();
                total -= oldest;
            } else {
                break;
            }
        }
        match self.intervals.len() {
            1 => rate,
            _ => {
                self.intervals
                    .iter()
                    .map(|(rate, covered)| rate * covered)
                    .sum::<f64>()
                    / total
            }
        }
    }

    fn clear(&mut self) {
        self.intervals.clear();
    }
}

#[derive(Clone, Debug, Default)]
struct NinferAggregate {
    totals: PerformanceTotals,
    decode_work_tokens: Option<u64>,
    current: PerformanceCurrent,
    /// Requests that started and have not finished, with the log timestamp of
    /// their start when the record carried one.
    active_request_ids: BTreeMap<u64, Option<u64>>,
    // NInfer allocates monotonically increasing IDs to both started and synchronously rejected
    // measurement requests; the set keeps contiguous spans so lifetime validation does not
    // retain one allocation per request.
    seen_request_ids: IdRanges,
    recent: RecentRequests,
    energy_recent: EnergyRequests,
    integrity_error: Option<PerformanceError>,
    /// Throughput intervals while prompts are read, and while tokens are decoded.
    prefill_rate: RateWindow,
    decode_rate: RateWindow,
}

#[derive(Clone, Debug)]
pub(crate) struct NinferLogCollector {
    path: PathBuf,
    offset: u64,
    tail_guard: Vec<u8>,
    server_identity_guard: Option<NinferByteGuard>,
    #[cfg(unix)]
    file_identity: Option<NinferFileIdentity>,
    pending: Vec<u8>,
    server_instance_id: Option<String>,
    aggregate: NinferAggregate,
    discarding_oversized_record: bool,
    revision: u64,
    poll_base_revision: Option<u64>,
    #[cfg(test)]
    last_poll_io: NinferPollIo,
}

impl NinferLogCollector {
    pub(crate) fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            offset: 0,
            tail_guard: Vec::new(),
            server_identity_guard: None,
            #[cfg(unix)]
            file_identity: None,
            pending: Vec::new(),
            server_instance_id: None,
            aggregate: NinferAggregate::default(),
            discarding_oversized_record: false,
            revision: 0,
            poll_base_revision: None,
            #[cfg(test)]
            last_poll_io: NinferPollIo::default(),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Monotonically increases after every successful poll of this collector.
    #[cfg(test)]
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Revision from which the most recent successful poll was derived.
    #[cfg(test)]
    pub(crate) fn poll_base_revision(&self) -> Option<u64> {
        self.poll_base_revision
    }

    /// Returns true only when `candidate` is one successful poll derived
    /// directly from this collector's current revision. A supervisor can poll
    /// a clone outside its lock and use this check before replacing its stored
    /// collector, rejecting late results from concurrent clones.
    pub(crate) fn can_apply_polled_clone(&self, candidate: &Self) -> bool {
        let Some(expected_revision) = self.revision.checked_add(1) else {
            return false;
        };
        self.path == candidate.path
            && candidate.poll_base_revision == Some(self.revision)
            && candidate.revision == expected_revision
    }

    /// Incrementally consumes at most one MiB from the log per poll. Small
    /// server-identity and tail guards are verified inside that same budget
    /// before appended bytes are read, detecting truncate-and-rewrite without
    /// reparsing old records.
    pub(crate) fn poll(&mut self) -> Result<PerformanceSnapshot, PerformanceError> {
        let base_revision = self.revision;
        let next_revision = base_revision
            .checked_add(1)
            .ok_or_else(PerformanceError::ninfer_revision_exhausted)?;
        let mut file = File::open(&self.path)
            .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?;
        let metadata = file
            .metadata()
            .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?;
        let file_len = metadata.len();
        #[cfg(unix)]
        let current_file_identity = NinferFileIdentity::from_metadata(&metadata);
        #[cfg(unix)]
        let file_identity_changed = self
            .file_identity
            .is_some_and(|identity| identity != current_file_identity);
        #[cfg(not(unix))]
        let file_identity_changed = false;

        if file_len < self.offset || file_identity_changed {
            self.reset();
        }
        #[cfg(unix)]
        {
            self.file_identity = Some(current_file_identity);
        }

        let mut reader = NinferPollReader::new(&mut file);
        if self.verify_guards(&mut reader)? {
            #[cfg(unix)]
            {
                self.file_identity = Some(current_file_identity);
            }
        }
        let (appended, appended_start_offset) = self.read_appended(&mut reader)?;

        let mut poll_diagnostic = None;
        self.consume_appended(appended, appended_start_offset, &mut poll_diagnostic);
        if let Some(error) = poll_diagnostic {
            self.record_integrity_error(error);
        }

        let snapshot = self.snapshot();
        self.poll_base_revision = Some(base_revision);
        self.revision = next_revision;
        Ok(snapshot)
    }

    /// Checks that the file still holds the server and the bytes this collector has read:
    /// the small identity guard from the start and the tail guard before the offset. A mismatch
    /// means the file was truncated and rewritten, so reading starts over; returns whether it did.
    fn verify_guards(
        &mut self,
        reader: &mut NinferPollReader<'_>,
    ) -> Result<bool, PerformanceError> {
        let server_identity_mismatch = match &self.server_identity_guard {
            Some(guard) => !ninfer_guard_matches(reader, guard.offset, &guard.bytes)
                .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?,
            None => false,
        };
        if server_identity_mismatch {
            self.reset();
            return Ok(true);
        }
        if self.tail_guard.is_empty() {
            return Ok(false);
        }
        let guard_start = self.offset - self.tail_guard.len() as u64;
        let tail_matches = ninfer_guard_matches(reader, guard_start, &self.tail_guard)
            .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?;
        if !tail_matches {
            self.reset();
        }
        Ok(!tail_matches)
    }

    /// Reads what was appended past the offset, within the poll's byte budget, and moves the
    /// offset and the tail guard to the new end. Returns the bytes and where they start.
    fn read_appended(
        &mut self,
        reader: &mut NinferPollReader<'_>,
    ) -> Result<(Vec<u8>, u64), PerformanceError> {
        #[cfg(test)]
        let verification_bytes = reader.bytes_read();

        let appended_start_offset = self.offset;
        reader
            .seek(SeekFrom::Start(self.offset))
            .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?;
        let mut appended = Vec::with_capacity(64 * 1024);
        reader
            .read_to_end(&mut appended)
            .map_err(|error| PerformanceError::ninfer_log_io(&self.path, &error))?;
        debug_assert!(reader.bytes_read() <= NINFER_POLL_READ_BUDGET_BYTES);
        #[cfg(test)]
        {
            self.last_poll_io = NinferPollIo {
                verification_bytes,
                appended_bytes: reader.bytes_read() - verification_bytes,
            };
        }
        self.extend_tail_guard(&appended);
        self.offset = self.offset.saturating_add(appended.len() as u64);
        Ok((appended, appended_start_offset))
    }

    /// Empties the request log once it has been read past `cap` bytes, and carries on reading
    /// it from its start. NInfer opens the file for append, so its next record lands at the new
    /// end; what was counted stays counted, and the `server_start` record that named the server
    /// is not read again (the instance id is kept, its guard is dropped with the bytes).
    ///
    /// Only the collector the supervisor stores calls this (a polled clone can be rejected, and
    /// a rejected clone must not have cut the file). It cuts only a file this collector has
    /// read to its very end, so no record is lost but one written in the instant between the
    /// check and the cut. While a request is in flight that request's end would go missing in
    /// that instant, so the cut waits for an idle moment until the log is
    /// [`NINFER_LOG_HARD_CAP_FACTOR`] times past `cap`. Returns whether the file was emptied.
    fn compact_log(&mut self, cap: u64) -> bool {
        if self.offset < cap || !self.pending.is_empty() || self.discarding_oversized_record {
            return false;
        }
        let in_flight = !self.aggregate.active_request_ids.is_empty();
        if in_flight && self.offset < cap.saturating_mul(NINFER_LOG_HARD_CAP_FACTOR) {
            return false;
        }
        if !self.truncate_read_log() {
            return false;
        }
        self.offset = 0;
        self.tail_guard.clear();
        self.server_identity_guard = None;
        true
    }

    /// Truncates the file this collector has been reading, if it is still that file and has
    /// not grown since the last poll.
    #[cfg(unix)]
    fn truncate_read_log(&self) -> bool {
        use std::os::unix::fs::MetadataExt;

        let Some(identity) = self.file_identity else {
            return false;
        };
        let Ok(file) = crate::platform::fs::open_write_nofollow(&self.path) else {
            return false;
        };
        let Ok(metadata) = file.metadata() else {
            return false;
        };
        metadata.is_file()
            && metadata.nlink() == 1
            && NinferFileIdentity::from_metadata(&metadata) == identity
            && metadata.len() == self.offset
            && file.set_len(0).is_ok()
    }

    #[cfg(not(unix))]
    fn truncate_read_log(&self) -> bool {
        false
    }

    fn reset(&mut self) {
        self.offset = 0;
        self.tail_guard.clear();
        self.server_identity_guard = None;
        #[cfg(unix)]
        {
            self.file_identity = None;
        }
        self.pending.clear();
        self.server_instance_id = None;
        self.aggregate = NinferAggregate::default();
        self.discarding_oversized_record = false;
    }

    fn extend_tail_guard(&mut self, appended: &[u8]) {
        if appended.len() >= NINFER_TAIL_GUARD_BYTES {
            self.tail_guard.clear();
            self.tail_guard
                .extend_from_slice(&appended[appended.len() - NINFER_TAIL_GUARD_BYTES..]);
            return;
        }

        let retained_old_bytes = NINFER_TAIL_GUARD_BYTES - appended.len();
        let discard = self.tail_guard.len().saturating_sub(retained_old_bytes);
        self.tail_guard.drain(..discard);
        self.tail_guard.extend_from_slice(appended);
    }

    fn record_integrity_error(&mut self, error: PerformanceError) {
        if self.aggregate.integrity_error.is_none() {
            self.aggregate.integrity_error = Some(error);
        }
    }

    fn consume_appended(
        &mut self,
        mut appended: Vec<u8>,
        mut appended_start_offset: u64,
        poll_diagnostic: &mut Option<PerformanceError>,
    ) {
        if self.discarding_oversized_record {
            let Some(newline) = appended.iter().position(|byte| *byte == b'\n') else {
                return;
            };
            appended.drain(..=newline);
            appended_start_offset = appended_start_offset.saturating_add((newline + 1) as u64);
            self.discarding_oversized_record = false;
        }

        let pending_bytes = self.pending.len() as u64;
        let records_start_offset = appended_start_offset.saturating_sub(pending_bytes);
        let mut records = std::mem::take(&mut self.pending);
        records.extend_from_slice(&appended);
        let Some(last_newline) = records.iter().rposition(|byte| *byte == b'\n') else {
            self.retain_pending_or_discard(records, poll_diagnostic);
            return;
        };

        self.pending = records.split_off(last_newline + 1);
        records.truncate(last_newline);
        let mut relative_line_offset = 0_u64;
        for raw_line in records.split(|byte| *byte == b'\n') {
            let line_start_offset = records_start_offset.saturating_add(relative_line_offset);
            relative_line_offset = relative_line_offset.saturating_add(raw_line.len() as u64 + 1);
            let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
            if line.is_empty() {
                continue;
            }
            if line.len() > NINFER_MAX_RECORD_BYTES {
                *poll_diagnostic = Some(PerformanceError::invalid_ninfer_record(format!(
                    "record exceeds {NINFER_MAX_RECORD_BYTES} bytes"
                )));
                continue;
            }
            match self.consume_record(line, line_start_offset) {
                Ok(()) => {}
                Err(error) => *poll_diagnostic = Some(error),
            }
        }

        if self.pending.len() > NINFER_MAX_RECORD_BYTES {
            self.pending.clear();
            self.discarding_oversized_record = true;
            *poll_diagnostic = Some(PerformanceError::invalid_ninfer_record(format!(
                "record exceeds {NINFER_MAX_RECORD_BYTES} bytes"
            )));
        }
    }

    fn retain_pending_or_discard(
        &mut self,
        records: Vec<u8>,
        poll_diagnostic: &mut Option<PerformanceError>,
    ) {
        if records.len() <= NINFER_MAX_RECORD_BYTES {
            self.pending = records;
            return;
        }

        self.discarding_oversized_record = true;
        *poll_diagnostic = Some(PerformanceError::invalid_ninfer_record(format!(
            "record exceeds {NINFER_MAX_RECORD_BYTES} bytes"
        )));
    }

    fn consume_record(
        &mut self,
        line: &[u8],
        line_start_offset: u64,
    ) -> Result<(), PerformanceError> {
        let record: serde_json::Value =
            serde_json::from_slice(line).map_err(PerformanceError::invalid_ninfer_record)?;
        validate_ninfer_log_identity(&record)?;

        let server_instance_id = json_str(&record, "server_instance_id")?;
        let event = json_str(&record, "event")?;
        if self.server_instance_id.is_none() {
            if event != "server_start" {
                return Ok(());
            }
            self.server_identity_guard = Some(ninfer_server_identity_guard(
                line,
                line_start_offset,
                server_instance_id,
            )?);
            self.server_instance_id = Some(server_instance_id.to_owned());
            self.aggregate.current.processing_requests = Some(0);
            self.aggregate.current.phase = Some("idle".to_owned());
            return Ok(());
        }
        if self.server_instance_id.as_deref() != Some(server_instance_id) {
            return Ok(());
        }

        match event {
            "server_start" => {}
            "request_rejected" => self.apply_request_rejected(&record)?,
            "request_start" => self.apply_request_start(&record)?,
            "request_done" => self.apply_request_done(&record)?,
            "request_error" => self.apply_request_terminal(&record)?,
            "throughput" => self.apply_throughput(&record)?,
            _ => {}
        }
        Ok(())
    }

    fn apply_request_start(&mut self, record: &serde_json::Value) -> Result<(), PerformanceError> {
        let request_id = request_id(record)?;
        if !self.aggregate.seen_request_ids.insert(request_id) {
            return Err(PerformanceError::invalid_ninfer_record(format!(
                "duplicate request_start for request {request_id}"
            )));
        }
        self.aggregate
            .active_request_ids
            .insert(request_id, timestamp_unix_ms(record));
        self.refresh_request_state();
        Ok(())
    }

    fn apply_request_rejected(
        &mut self,
        record: &serde_json::Value,
    ) -> Result<(), PerformanceError> {
        let request_id = request_id(record)?;
        if !self.aggregate.seen_request_ids.insert(request_id) {
            return Err(PerformanceError::invalid_ninfer_record(format!(
                "duplicate lifecycle record for request {request_id}"
            )));
        }
        Ok(())
    }

    fn apply_request_terminal(
        &mut self,
        record: &serde_json::Value,
    ) -> Result<(), PerformanceError> {
        let request_id = request_id(record)?;
        self.validate_request_terminal(request_id)?;
        let started_ms = self
            .aggregate
            .active_request_ids
            .remove(&request_id)
            .flatten();
        let ended_ms = timestamp_unix_ms(record);
        self.aggregate.energy_recent.push(RequestRecord {
            request_id: Some(format!(
                "{}:{request_id}",
                self.server_instance_id.as_deref().unwrap_or("")
            )),
            ended_ms: ended_ms.unwrap_or(0),
            prompt_tokens: 0,
            cached_tokens: 0,
            output_tokens: 0,
            ttft_ms: None,
            prompt_ms: None,
            decode_tps: None,
            duration_ms: started_ms
                .zip(ended_ms)
                .and_then(|(start, end)| end.checked_sub(start))
                .unwrap_or(0),
            approximate: false,
        });
        self.refresh_request_state();
        Ok(())
    }

    fn apply_request_done(&mut self, record: &serde_json::Value) -> Result<(), PerformanceError> {
        let request_id = request_id(record)?;
        self.validate_request_terminal(request_id)?;
        let done = RequestDone::parse(record)?;
        self.add_request_to_totals(&done)?;
        let started_ms = self
            .aggregate
            .active_request_ids
            .remove(&request_id)
            .flatten();
        let ended_ms = timestamp_unix_ms(record);
        let mut finished = ninfer_request_record(
            ended_ms.unwrap_or(0),
            started_ms,
            (
                done.prompt_tokens,
                done.cached_prompt_tokens,
                done.completion_tokens,
            ),
            done.timings,
        );
        finished.request_id = Some(format!(
            "{}:{request_id}",
            self.server_instance_id.as_deref().unwrap_or("")
        ));
        if ended_ms.is_none() {
            finished.duration_ms = 0;
        }
        self.aggregate.energy_recent.push(finished.clone());
        if ended_ms.is_some() {
            self.aggregate.recent.push(finished);
        }
        self.refresh_request_state();
        Ok(())
    }

    /// Adds a finished request to the running totals. Every sum is checked before any total
    /// changes, so a request that overflows one counter leaves them all as they were.
    fn add_request_to_totals(&mut self, done: &RequestDone) -> Result<(), PerformanceError> {
        let totals = &self.aggregate.totals;
        let next_evaluated = checked_counter_sum(
            totals.evaluated_prompt_tokens,
            done.evaluated_prompt_tokens,
            "computed_prefill_tokens",
        )?;
        let next_cached = checked_counter_sum(
            totals.cached_prompt_tokens,
            done.cached_prompt_tokens,
            "prefix_cache_hit_tokens",
        )?;
        let next_generated = checked_counter_sum(
            totals.generated_tokens,
            done.completion_tokens,
            "completion_tokens",
        )?;
        let next_prompt_seconds = checked_seconds_sum(
            totals.prompt_seconds,
            done.timings.prefill_seconds,
            "timings_seconds.prefill",
        )?;
        let next_decode_seconds = checked_seconds_sum(
            totals.decode_seconds,
            done.timings.decode_seconds,
            "timings_seconds.decode",
        )?;
        let next_drafted = checked_counter_sum(
            totals.drafted_tokens,
            done.drafted_tokens,
            "speculative.drafted_tokens",
        )?;
        let next_accepted = checked_counter_sum(
            totals.accepted_draft_tokens,
            done.accepted_draft_tokens,
            "speculative.accepted_tokens",
        )?;
        let next_decode_work = checked_counter_sum(
            self.aggregate.decode_work_tokens,
            done.decode_work_tokens,
            "decode work tokens",
        )?;

        let totals = &mut self.aggregate.totals;
        totals.evaluated_prompt_tokens = Some(next_evaluated);
        totals.cached_prompt_tokens = Some(next_cached);
        totals.generated_tokens = Some(next_generated);
        totals.prompt_seconds = Some(next_prompt_seconds);
        totals.decode_seconds = Some(next_decode_seconds);
        totals.context_peak_tokens = Some(
            totals
                .context_peak_tokens
                .unwrap_or(0)
                .max(done.context_tokens),
        );
        totals.drafted_tokens = Some(next_drafted);
        totals.accepted_draft_tokens = Some(next_accepted);
        if let Some(backend) = &done.draft_backend {
            totals.draft_backend = Some(backend.clone());
        }
        self.aggregate.decode_work_tokens = Some(next_decode_work);
        Ok(())
    }

    fn validate_request_terminal(&self, request_id: u64) -> Result<(), PerformanceError> {
        if !self.aggregate.seen_request_ids.contains(request_id) {
            return Err(PerformanceError::invalid_ninfer_record(format!(
                "terminal record precedes request_start for request {request_id}"
            )));
        }
        if !self.aggregate.active_request_ids.contains_key(&request_id) {
            return Err(PerformanceError::invalid_ninfer_record(format!(
                "duplicate terminal record for request {request_id}"
            )));
        }
        Ok(())
    }

    fn apply_throughput(&mut self, record: &serde_json::Value) -> Result<(), PerformanceError> {
        let scheduler = json_object(record, "scheduler")?;
        let rates = json_object(record, "throughput_tokens_per_second")?;
        let running = json_u64(scheduler, "running")?;
        let prefilling = json_u64(scheduler, "prefilling")?;
        let decode_ready = json_u64(scheduler, "decode_ready")?;
        let waiting = json_u64(scheduler, "waiting")?;
        let optional_count = |field| {
            scheduler
                .contains_key(field)
                .then(|| json_u64(scheduler, field))
                .transpose()
                .map(|count| count.unwrap_or(0))
        };
        // Materialization happens before a resident lane is bound. Replay,
        // capture and terminal work are resident subsets already in `running`.
        let processing = checked_counter_sum(
            Some(running),
            optional_count("materializing")?,
            "scheduler running plus materializing",
        )?;
        // Paused requests wait for recovery resources outside the ingress FIFO.
        let queued = checked_counter_sum(
            Some(waiting),
            optional_count("paused")?,
            "scheduler waiting plus paused",
        )?;
        let prompt_tps = json_nonnegative_f64(rates, "prefill")?;
        let decode_tps = json_nonnegative_f64(rates, "decode")?;

        self.aggregate.current.processing_requests = Some(processing);
        self.aggregate.current.queued_requests = Some(queued);
        // Rates cover a recent interval and can outlive the request that produced
        // them. Scheduler counts are the current activity authority.
        let seconds = record
            .get("interval_seconds")
            .and_then(serde_json::Value::as_f64)
            .filter(|seconds| seconds.is_finite());
        let windowed = |window: &mut RateWindow, working: bool, rate: f64| {
            if working {
                Some(window.push(rate, seconds))
            } else {
                window.clear();
                None
            }
        };
        self.aggregate.current.prompt_tps =
            windowed(&mut self.aggregate.prefill_rate, prefilling > 0, prompt_tps);
        self.aggregate.current.decode_tps = windowed(
            &mut self.aggregate.decode_rate,
            decode_ready > 0,
            decode_tps,
        );
        self.aggregate.current.phase =
            Some(throughput_phase(decode_ready, prefilling, processing, queued).to_owned());
        Ok(())
    }

    fn refresh_request_state(&mut self) {
        self.aggregate.current.processing_requests =
            Some(self.aggregate.active_request_ids.len() as u64);
        self.aggregate.current.queued_requests = None;
        self.aggregate.current.prompt_tps = None;
        self.aggregate.current.decode_tps = None;
        if self.aggregate.active_request_ids.is_empty() {
            // The next request's second starts with its own intervals.
            self.aggregate.prefill_rate.clear();
            self.aggregate.decode_rate.clear();
        }
        self.aggregate.current.phase = current_phase(&self.aggregate.current).map(str::to_owned);
    }

    fn snapshot(&self) -> PerformanceSnapshot {
        let available = self.server_instance_id.is_some();
        let stale = self.aggregate.integrity_error.is_some();
        let error = self
            .aggregate
            .integrity_error
            .clone()
            .or_else(|| (!available).then(PerformanceError::waiting_for_ninfer_server_start));
        let mut totals = self.aggregate.totals.clone();
        totals.decode_work_tokens = self.aggregate.decode_work_tokens;
        let averages = PerformanceAverages::of(&totals);
        PerformanceSnapshot {
            available,
            stale,
            recent_requests: self.aggregate.recent.newest_first(),
            energy_requests: self.aggregate.energy_recent.newest_first(),
            finished_requests: Some(self.aggregate.energy_recent.finished),
            error,
            ..PerformanceSnapshot::reading(
                NINFER_REQUEST_LOG_SOURCE,
                self.aggregate.current.clone(),
                totals,
                averages,
            )
        }
    }
}

fn validate_ninfer_log_identity(record: &serde_json::Value) -> Result<(), PerformanceError> {
    if record
        .get("artifact_type")
        .and_then(serde_json::Value::as_str)
        != Some("ninfer_serve_request_log")
    {
        return Err(PerformanceError::invalid_ninfer_record(
            "artifact_type is not ninfer_serve_request_log",
        ));
    }
    // Schema 21 (NInfer v3) renamed only server_start/context_cost model-identity
    // fields, none of which the collector reads. The versions that are read are the engine's
    // declaration (`backend_kind/capabilities.rs` records what is known of each).
    let supported = BackendKind::NInfer.spec().telemetry_schemas;
    let schema_version = record
        .get("schema_version")
        .and_then(serde_json::Value::as_u64);
    if !schema_version.is_some_and(|version| supported.contains(&version)) {
        return Err(PerformanceError::invalid_ninfer_record(format!(
            "schema_version is not one of {}",
            schemas_in_words(supported)
        )));
    }
    Ok(())
}

/// The schema versions as the refusal names them: `20, 21 or 29`.
fn schemas_in_words(schemas: &[u64]) -> String {
    let words: Vec<String> = schemas.iter().map(u64::to_string).collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        Some((only, _)) => only.clone(),
        None => String::new(),
    }
}

fn ninfer_server_identity_guard(
    line: &[u8],
    line_start_offset: u64,
    server_instance_id: &str,
) -> Result<NinferByteGuard, PerformanceError> {
    const FIELD: &[u8] = br#""server_instance_id""#;

    let encoded =
        serde_json::to_vec(server_instance_id).map_err(PerformanceError::invalid_ninfer_record)?;
    if encoded.len() > NINFER_SERVER_IDENTITY_GUARD_MAX_BYTES {
        return Err(PerformanceError::invalid_ninfer_record(format!(
            "server_instance_id encoding exceeds {NINFER_SERVER_IDENTITY_GUARD_MAX_BYTES} bytes"
        )));
    }

    let mut search_start = 0;
    while search_start + FIELD.len() <= line.len() {
        let Some(relative_key_start) = line[search_start..]
            .windows(FIELD.len())
            .position(|window| window == FIELD)
        else {
            break;
        };
        let key_start = search_start + relative_key_start;
        let mut value_start = key_start + FIELD.len();
        while line.get(value_start).is_some_and(u8::is_ascii_whitespace) {
            value_start += 1;
        }
        if line.get(value_start) != Some(&b':') {
            search_start = key_start + 1;
            continue;
        }
        value_start += 1;
        while line.get(value_start).is_some_and(u8::is_ascii_whitespace) {
            value_start += 1;
        }
        if line.get(value_start..value_start + encoded.len()) == Some(encoded.as_slice()) {
            let relative_offset = u64::try_from(value_start).map_err(|_| {
                PerformanceError::invalid_ninfer_record(
                    "server_instance_id byte offset does not fit u64",
                )
            })?;
            let offset = line_start_offset
                .checked_add(relative_offset)
                .ok_or_else(|| {
                    PerformanceError::invalid_ninfer_record(
                        "server_instance_id byte offset overflow",
                    )
                })?;
            return Ok(NinferByteGuard {
                offset,
                bytes: encoded,
            });
        }
        search_start = key_start + 1;
    }

    Err(PerformanceError::invalid_ninfer_record(
        "server_start server_instance_id byte range was not found",
    ))
}

fn json_object<'a>(
    value: &'a serde_json::Value,
    field: &str,
) -> Result<&'a serde_json::Map<String, serde_json::Value>, PerformanceError> {
    value
        .get(field)
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| PerformanceError::invalid_ninfer_record(format!("{field} is not an object")))
}

fn json_str<'a>(value: &'a serde_json::Value, field: &str) -> Result<&'a str, PerformanceError> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            PerformanceError::invalid_ninfer_record(format!("{field} is not a non-empty string"))
        })
}

fn json_u64(
    value: &serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Result<u64, PerformanceError> {
    value
        .get(field)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            PerformanceError::invalid_ninfer_record(format!("{field} is not an unsigned integer"))
        })
}

fn json_nonnegative_f64(
    value: &serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Result<f64, PerformanceError> {
    let number = value
        .get(field)
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| {
            PerformanceError::invalid_ninfer_record(format!("{field} is not numeric"))
        })?;
    if !number.is_finite() || number < 0.0 {
        return Err(PerformanceError::invalid_ninfer_record(format!(
            "{field} is negative or non-finite"
        )));
    }
    Ok(number)
}

fn request_id(record: &serde_json::Value) -> Result<u64, PerformanceError> {
    json_u64(json_object(record, "request")?, "request_id")
}

/// The `timestamp_unix_ms` every log record carries. Only the ring of finished
/// requests reads it, so a record without one costs the ring an entry and
/// leaves the totals alone.
fn timestamp_unix_ms(record: &serde_json::Value) -> Option<u64> {
    record
        .get("timestamp_unix_ms")
        .and_then(serde_json::Value::as_u64)
}

fn seconds_to_ms(seconds: f64) -> u64 {
    f64_to_u64_saturating((seconds * 1000.0).round())
}

/// The timings of one `request_done`. `ttft` and `total` are newer log fields.
#[derive(Clone, Copy)]
struct NinferRequestTimings {
    prefill_seconds: f64,
    decode_seconds: f64,
    ttft_seconds: Option<f64>,
    total_seconds: Option<f64>,
}

/// NInfer reports each request's own token counts and timings, so its record
/// is exact. `tokens` is (prompt, cached, completion). The first token is
/// emitted at the end of prefill, hence `completion_tokens - 1` tokens are
/// decode work. The first-token time is the log's `ttft` (queueing and
/// preparation included) and falls back to the prefill time; a request that
/// produced no token has none. Without a start timestamp the duration is the
/// log's `total`, else prefill plus decode.
fn ninfer_request_record(
    ended_ms: u64,
    started_ms: Option<u64>,
    tokens: (u64, u64, u64),
    timings: NinferRequestTimings,
) -> RequestRecord {
    let (prompt_tokens, cached_tokens, completion_tokens) = tokens;
    let decode_tps = (completion_tokens > 1 && timings.decode_seconds > 0.0)
        .then(|| (completion_tokens - 1) as f64 / timings.decode_seconds)
        .filter(|rate| rate.is_finite());
    let duration_ms = started_ms
        .and_then(|started| ended_ms.checked_sub(started))
        .unwrap_or_else(|| {
            seconds_to_ms(
                timings
                    .total_seconds
                    .unwrap_or(timings.prefill_seconds + timings.decode_seconds),
            )
        });
    RequestRecord {
        request_id: None,
        ended_ms,
        prompt_tokens,
        cached_tokens,
        output_tokens: completion_tokens,
        ttft_ms: (completion_tokens > 0)
            .then(|| seconds_to_ms(timings.ttft_seconds.unwrap_or(timings.prefill_seconds))),
        prompt_ms: (timings.prefill_seconds > 0.0).then_some(timings.prefill_seconds * 1000.0),
        decode_tps,
        duration_ms,
        approximate: false,
    }
}

fn checked_counter_sum(
    current: Option<u64>,
    increment: u64,
    field: &str,
) -> Result<u64, PerformanceError> {
    current
        .unwrap_or(0)
        .checked_add(increment)
        .ok_or_else(|| PerformanceError::invalid_ninfer_record(format!("{field} overflows u64")))
}

fn checked_seconds_sum(
    current: Option<f64>,
    increment: f64,
    field: &str,
) -> Result<f64, PerformanceError> {
    let result = current.unwrap_or(0.0) + increment;
    if !result.is_finite() {
        return Err(PerformanceError::invalid_ninfer_record(format!(
            "{field} total is not finite"
        )));
    }
    Ok(result)
}

#[derive(Clone, Copy)]
enum SupportedLlamaMetric {
    EvaluatedPromptTokens,
    CachedPromptTokens,
    PromptSeconds,
    GeneratedTokens,
    DecodeSeconds,
    ContextPeakTokens,
    DraftedTokens,
    AcceptedDraftTokens,
    CurrentPromptTps,
    CurrentDecodeTps,
    ProcessingRequests,
    QueuedRequests,
}

impl SupportedLlamaMetric {
    fn from_name(name: &str) -> Option<Self> {
        let name = name.strip_prefix(LLAMA_METRIC_PREFIX)?;
        match name {
            "prompt_tokens_total" => Some(Self::EvaluatedPromptTokens),
            "prompt_tokens_cached_total" => Some(Self::CachedPromptTokens),
            "prompt_seconds_total" => Some(Self::PromptSeconds),
            "tokens_predicted_total" => Some(Self::GeneratedTokens),
            "tokens_predicted_seconds_total" => Some(Self::DecodeSeconds),
            "n_tokens_max" => Some(Self::ContextPeakTokens),
            "spec_decode_num_draft_tokens_total" => Some(Self::DraftedTokens),
            "spec_decode_num_accepted_tokens_total" => Some(Self::AcceptedDraftTokens),
            "prompt_tokens_seconds" => Some(Self::CurrentPromptTps),
            "predicted_tokens_seconds" => Some(Self::CurrentDecodeTps),
            "requests_processing" => Some(Self::ProcessingRequests),
            "requests_deferred" => Some(Self::QueuedRequests),
            _ => None,
        }
    }
}

/// The request counters of one `/v1/stats` reading that `PerformanceTotals`
/// does not carry.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FreeTokenCompletions {
    completed: u64,
    /// FreeToken's running mean over every completed request, not this one's.
    ttft_mean_ms: Option<f64>,
}

/// A second read of the same small body `parse_freetoken_stats` gets.
fn freetoken_completions(body: &str) -> Option<FreeTokenCompletions> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let requests = root.get("requests")?;
    Some(FreeTokenCompletions {
        completed: requests.get("completed")?.as_u64()?,
        ttft_mean_ms: requests
            .get("ttft_mean_ms")
            .and_then(serde_json::Value::as_f64),
    })
}

/// The counters a record is measured from.
#[derive(Clone, Debug)]
struct FreeTokenMark {
    completed: u64,
    totals: PerformanceTotals,
}

/// FreeToken reports cumulative counters only, so a finished request shows up
/// as a rise of `requests.completed`. Its other counters grow while a request
/// runs (per output token, at the first output) and `completed` only moves at
/// the end, so the baseline stays put until `completed` changes: a record
/// covers everything since then, however many readings that took, and spreads
/// it evenly over the requests completed.
#[derive(Clone, Debug, Default)]
struct FreeTokenRequests {
    baseline: Option<FreeTokenMark>,
    recent: RecentRequests,
}

impl FreeTokenRequests {
    fn observe(
        &mut self,
        completions: FreeTokenCompletions,
        totals: &PerformanceTotals,
        ended_ms: u64,
    ) {
        let mark = FreeTokenMark {
            completed: completions.completed,
            totals: totals.clone(),
        };
        let Some(baseline) = &self.baseline else {
            self.baseline = Some(mark);
            return;
        };
        if completions.completed == baseline.completed
            && !counters_went_backwards(&baseline.totals, totals)
        {
            return;
        }
        if let Some(record) = freetoken_request_record(baseline, completions, totals, ended_ms) {
            self.recent.push(record);
        }
        self.baseline = Some(mark);
    }
}

/// A restarted statistics counter: what was measured before it is void.
fn counters_went_backwards(before: &PerformanceTotals, now: &PerformanceTotals) -> bool {
    let tokens =
        |now: Option<u64>, before: Option<u64>| now.zip(before).is_some_and(|(n, b)| n < b);
    let seconds =
        |now: Option<f64>, before: Option<f64>| now.zip(before).is_some_and(|(n, b)| n < b);
    tokens(now.evaluated_prompt_tokens, before.evaluated_prompt_tokens)
        || tokens(now.cached_prompt_tokens, before.cached_prompt_tokens)
        || tokens(now.generated_tokens, before.generated_tokens)
        || tokens(now.decode_work_tokens, before.decode_work_tokens)
        || seconds(now.prompt_seconds, before.prompt_seconds)
        || seconds(now.decode_seconds, before.decode_seconds)
}

/// `None` when nothing completed since `previous`, when a counter went
/// backwards, or when the build reports no timing: `duration_ms` cannot be
/// left blank and a made-up zero would read as an instant request.
fn freetoken_request_record(
    previous: &FreeTokenMark,
    completions: FreeTokenCompletions,
    totals: &PerformanceTotals,
    ended_ms: u64,
) -> Option<RequestRecord> {
    let requests = completions
        .completed
        .checked_sub(previous.completed)
        .filter(|requests| *requests > 0)?;
    let before = &previous.totals;
    let tokens = |now: Option<u64>, then: Option<u64>| now?.checked_sub(then?);
    let seconds = |now: Option<f64>, then: Option<f64>| {
        Some(now? - then?).filter(|delta| delta.is_finite() && *delta >= 0.0)
    };
    let per_request = |total: u64| total.saturating_add(requests / 2) / requests;

    let cached = tokens(totals.cached_prompt_tokens, before.cached_prompt_tokens).unwrap_or(0);
    let prompt = tokens(
        totals.evaluated_prompt_tokens,
        before.evaluated_prompt_tokens,
    )?
    .saturating_add(cached);
    let output = tokens(totals.generated_tokens, before.generated_tokens)?;
    let decode_seconds = seconds(totals.decode_seconds, before.decode_seconds)?;
    let prefill_seconds = seconds(totals.prompt_seconds, before.prompt_seconds).unwrap_or(0.0);
    Some(RequestRecord {
        request_id: None,
        ended_ms,
        prompt_tokens: per_request(prompt),
        cached_tokens: per_request(cached),
        output_tokens: per_request(output),
        ttft_ms: completions
            .ttft_mean_ms
            .filter(|ms| ms.is_finite() && *ms >= 0.0)
            .map(|ms| f64_to_u64_saturating(ms.round())),
        prompt_ms: (prefill_seconds > 0.0).then(|| prefill_seconds * 1000.0 / requests as f64),
        decode_tps: finite_rate(
            tokens(totals.decode_work_tokens, before.decode_work_tokens),
            Some(decode_seconds),
        ),
        duration_ms: seconds_to_ms((decode_seconds + prefill_seconds) / requests as f64),
        approximate: true,
    })
}

/// Build a snapshot from FreeToken's `/v1/stats` JSON.
///
/// FreeToken reports live rates directly (`throughput.prefill_tps` / `decode_tps`) and
/// cumulative token counts (`requests.prompt_tokens_total` / `completion_tokens_total`).
/// The local patches add cumulative timing and matching work counters. Prompt
/// timing is usable only with `prefill_tokens_total`: the original timing patch
/// updates admitted tokens before their timing completes, so pairing them can
/// permanently overstate history when a poll crosses requests. Older builds
/// retain their live rates and token counts without inventing prompt averages.
pub(crate) fn parse_freetoken_stats(body: &str) -> Result<PerformanceSnapshot, PerformanceError> {
    let root: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| PerformanceError::FreetokenUnparsable(error.to_string()))?;
    let throughput = root.get("throughput");
    let requests = root.get("requests");
    if throughput.is_none() && requests.is_none() {
        return Err(PerformanceError::FreetokenUnrecognised);
    }
    let rate = |key: &str| reading_number(throughput, key);
    let count = |key: &str| reading_count(requests, key);
    let seconds = |key: &str| reading_number(requests, key);
    let prefill_tokens = count("prefill_tokens_total");
    let cached_prompt_tokens = if prefill_tokens.is_some() {
        count("prefill_cached_tokens_total")
    } else {
        count("cached_prompt_tokens_total")
    };
    let totals = PerformanceTotals {
        // Patch 0002 completes work and timing together. Older builds expose
        // admitted counts only, which are still useful without a timing ratio.
        evaluated_prompt_tokens: prefill_tokens.or_else(|| {
            count("prompt_tokens_total")
                .map(|prompt| prompt.saturating_sub(cached_prompt_tokens.unwrap_or(0)))
        }),
        cached_prompt_tokens,
        generated_tokens: count("completion_tokens_total"),
        decode_work_tokens: count("decode_tokens_total"),
        prompt_seconds: prefill_tokens.and_then(|_| seconds("prefill_seconds_total")),
        decode_seconds: seconds("decode_seconds_total"),
        ..PerformanceTotals::default()
    };
    let averages = PerformanceAverages::of(&totals);
    let current = PerformanceCurrent {
        phase: None,
        processing_requests: count("active"),
        queued_requests: None,
        prompt_tps: rate("prefill_tps"),
        decode_tps: rate("decode_tps"),
    };
    Ok(PerformanceSnapshot::reading(
        FREETOKEN_STATS_SOURCE,
        current,
        totals,
        averages,
    ))
}

/// The non-negative finite number at `key` of a reading's JSON `object`, when there is one.
pub(crate) fn reading_number(object: Option<&serde_json::Value>, key: &str) -> Option<f64> {
    object
        .and_then(serde_json::Value::as_object)
        .and_then(|object| nonnegative_number(object, key))
}

/// The non-negative finite number at `key` of a JSON object, when there is one: the one reader of
/// such a field, for a reading of an endpoint and for a record of a log alike.
fn nonnegative_number(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<f64> {
    object
        .get(key)
        .and_then(serde_json::Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
}

/// The unsigned integer at `key` of a reading's JSON `object`, when there is one.
fn reading_count(object: Option<&serde_json::Value>, key: &str) -> Option<u64> {
    object
        .and_then(|object| object.get(key))
        .and_then(serde_json::Value::as_u64)
}

/// Build a snapshot from Strata's `/metrics` JSON.
///
/// `live.state` is `reading` (prefill), `generating` (decode), `idle` or `unloaded`; while
/// reading `live.prefill_tok_s_mean` is the prefill rate over the newly read tokens, while
/// generating `live.tok_s` is the decode rate over a short window. `totals` are cumulative
/// since the server started: `prompt_tokens` counts the reused prefix too (`reused`), and
/// `prompt_ms` times only the tokens read anew. Every finished request has its own record in
/// `requests` (newest first, the last dozen): `time` is when it started and `duration_s` how
/// long it took, so these are the backend's own account, not inferred.
pub(crate) fn parse_strata_metrics(body: &str) -> Result<PerformanceSnapshot, PerformanceError> {
    let root: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| PerformanceError::StrataUnparsable(error.to_string()))?;
    let (live, totals_json) = (root.get("live"), root.get("totals"));
    if live.is_none() && totals_json.is_none() {
        return Err(PerformanceError::StrataUnrecognised);
    }
    let prompt = reading_count(totals_json, "prompt_tokens");
    let reused = reading_count(totals_json, "reused");
    let output = reading_count(totals_json, "output_tokens");
    let totals = PerformanceTotals {
        evaluated_prompt_tokens: prompt.map(|prompt| prompt.saturating_sub(reused.unwrap_or(0))),
        cached_prompt_tokens: reused,
        generated_tokens: output,
        decode_work_tokens: output,
        prompt_seconds: reading_number(totals_json, "prompt_ms").map(|ms| ms / 1000.0),
        decode_seconds: reading_number(totals_json, "decode_ms").map(|ms| ms / 1000.0),
        ..PerformanceTotals::default()
    };
    let averages = PerformanceAverages::of(&totals);
    let recent_requests = root
        .get("requests")
        .and_then(serde_json::Value::as_array)
        .map(|records| records.iter().filter_map(strata_request_record).collect())
        .unwrap_or_default();
    Ok(PerformanceSnapshot {
        recent_requests,
        ..PerformanceSnapshot::reading(
            STRATA_METRICS_SOURCE,
            strata_current(live),
            totals,
            averages,
        )
    })
}

/// What Strata's `live` object says is happening. Between requests both rates are known to be
/// zero; an unloaded engine knows neither.
fn strata_current(live: Option<&serde_json::Value>) -> PerformanceCurrent {
    let state = live
        .and_then(|l| l.get("state"))
        .and_then(serde_json::Value::as_str);
    let (phase, processing, prompt_tps, decode_tps) = match state {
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
    PerformanceCurrent {
        phase: phase.map(str::to_owned),
        processing_requests: processing,
        queued_requests: reading_count(live, "queued"),
        prompt_tps,
        decode_tps,
    }
}

/// One of Strata's request records; `None` when it lacks the start time, the duration or the
/// token counts (a record cut short by a crash says too little to show).
fn strata_request_record(record: &serde_json::Value) -> Option<RequestRecord> {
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
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            .min(prompt_tokens),
        output_tokens,
        // The prompt is read before the first token comes.
        ttft_ms: number("prompt_ms").map(|ms| f64_to_u64_saturating(ms.round())),
        prompt_ms: number("prompt_ms"),
        decode_tps: number("decode_tok_s").filter(|_| output_tokens > 0),
        duration_ms: seconds_to_ms(duration_s),
        approximate: false,
    })
}

pub(crate) fn parse_llama_metrics(metrics: &str) -> Result<PerformanceSnapshot, PerformanceError> {
    let mut totals = PerformanceTotals::default();
    let mut current = PerformanceCurrent::default();
    let mut recognized_sample = false;

    for line in metrics.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut fields = line.split_ascii_whitespace();
        let Some(name) = fields.next() else {
            continue;
        };
        let Some(metric) = SupportedLlamaMetric::from_name(name) else {
            continue;
        };
        let raw_value = fields
            .next()
            .ok_or_else(|| PerformanceError::invalid_llama_metric(name, "missing numeric value"))?;
        let value = parse_finite_nonnegative(name, raw_value)?;
        recognized_sample = true;

        match metric {
            SupportedLlamaMetric::EvaluatedPromptTokens => {
                totals.evaluated_prompt_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::CachedPromptTokens => {
                totals.cached_prompt_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::GeneratedTokens => {
                totals.generated_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::ContextPeakTokens => {
                totals.context_peak_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::DraftedTokens => {
                totals.drafted_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::AcceptedDraftTokens => {
                totals.accepted_draft_tokens = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::ProcessingRequests => {
                current.processing_requests = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::QueuedRequests => {
                current.queued_requests = Some(metric_integer(name, value)?);
            }
            SupportedLlamaMetric::PromptSeconds => totals.prompt_seconds = Some(value),
            SupportedLlamaMetric::DecodeSeconds => totals.decode_seconds = Some(value),
            // llama.cpp documents these as average throughputs. They persist
            // while idle and cannot describe the current request's phase or
            // speed. Live rates come from /slots deltas in the TUI.
            SupportedLlamaMetric::CurrentPromptTps | SupportedLlamaMetric::CurrentDecodeTps => {}
        }
    }

    if !recognized_sample {
        return Err(PerformanceError::missing_llama_metrics());
    }

    current.phase = current_phase(&current).map(str::to_owned);
    Ok(PerformanceSnapshot::llama_metrics(totals, current))
}

fn parse_finite_nonnegative(metric: &str, raw: &str) -> Result<f64, PerformanceError> {
    let value = raw
        .parse::<f64>()
        .map_err(|_| PerformanceError::invalid_llama_metric(metric, "value is not numeric"))?;
    if !value.is_finite() {
        return Err(PerformanceError::invalid_llama_metric(
            metric,
            "value is not finite",
        ));
    }
    if value < 0.0 {
        return Err(PerformanceError::invalid_llama_metric(
            metric,
            "value is negative",
        ));
    }
    Ok(value)
}

fn metric_integer(metric: &str, value: f64) -> Result<u64, PerformanceError> {
    if value.fract() != 0.0 || value >= u64::MAX as f64 {
        return Err(PerformanceError::invalid_llama_metric(
            metric,
            "value is not an unsigned integer",
        ));
    }
    Ok(f64_to_u64_saturating(value))
}

/// Tokens per second, if both are known and the seconds are a positive span.
pub(crate) fn finite_rate(tokens: Option<u64>, seconds: Option<f64>) -> Option<f64> {
    let tokens = tokens? as f64;
    let seconds = seconds?;
    if seconds <= 0.0 {
        return None;
    }
    let rate = tokens / seconds;
    rate.is_finite().then_some(rate)
}

fn cache_reuse_ratio(cached: Option<u64>, evaluated: Option<u64>) -> Option<f64> {
    let cached = cached?;
    let denominator = u128::from(cached) + u128::from(evaluated?);
    bounded_ratio(Some(cached), Some(denominator))
}

fn bounded_ratio(numerator: Option<u64>, denominator: Option<u128>) -> Option<f64> {
    let numerator = u128::from(numerator?);
    let denominator = denominator?;
    if denominator == 0 || numerator > denominator {
        return None;
    }
    let ratio = numerator as f64 / denominator as f64;
    (ratio.is_finite() && (0.0..=1.0).contains(&ratio)).then_some(ratio)
}

/// The phase a scheduler's counts describe: the most advanced work in flight, else `idle`.
fn throughput_phase(
    decode_ready: u64,
    prefilling: u64,
    processing: u64,
    queued: u64,
) -> &'static str {
    if decode_ready > 0 {
        "decode"
    } else if prefilling > 0 {
        "prefill"
    } else if processing > 0 {
        "processing"
    } else if queued > 0 {
        "queued"
    } else {
        "idle"
    }
}

fn current_phase(current: &PerformanceCurrent) -> Option<&'static str> {
    if current.processing_requests.is_some_and(|count| count > 0) {
        Some("processing")
    } else if current.queued_requests.is_some_and(|count| count > 0) {
        Some("queued")
    } else if current.processing_requests == Some(0) {
        Some("idle")
    } else {
        None
    }
}

#[cfg(test)]
mod basalt_figures_tests;
#[cfg(test)]
mod basalt_tests;
#[cfg(test)]
mod error_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod ninfer_schema_tests;
#[cfg(test)]
mod ninfer_v29_tests;
#[cfg(test)]
mod polled_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[test]
    fn history_retains_exact_backend_decode_work_numerators() {
        let llama = parse_llama_metrics(
            "llamacpp:tokens_predicted_total 5\nllamacpp:tokens_predicted_seconds_total 2\n",
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&llama).unwrap()["totals"]["decode_work_tokens"],
            5
        );

        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("history"),
            ninfer_request_start("history", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 12,
                prefix_cache_hit_tokens: 2,
                prefill_seconds: 1.0,
                decode_seconds: 2.0,
                drafted_tokens: 4,
                accepted_tokens: 3,
                ..NinferRequest::short("history", 1)
            }),
        ]);
        let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();
        assert_eq!(snapshot.totals.generated_tokens, Some(5));
        assert_eq!(
            serde_json::to_value(&snapshot).unwrap()["totals"]["decode_work_tokens"],
            4
        );
        assert_eq!(snapshot.averages.decode_tps, Some(2.0));
    }

    #[test]
    fn cached_observations_coalesce_pollers_and_retry_after_interval() {
        let now = Instant::now();
        let interval = Duration::from_secs(1);
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "cached".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(1),
                started_at: now,
            });
        let PerformanceObservationStart::Observe(request) =
            session.begin_cached_observation(now, interval)
        else {
            panic!("first poll");
        };
        assert!(
            matches!(
                session.begin_cached_observation(now + interval, interval),
                PerformanceObservationStart::Ready(_)
            ),
            "in-flight I/O must be shared"
        );
        let result = request.observe(|_, _| Ok("llamacpp:tokens_predicted_total 10\n".to_string()));
        assert!(session.apply_observation(result));
        let PerformanceObservationStart::Ready(snapshot) =
            session.begin_cached_observation(now + Duration::from_millis(500), interval)
        else {
            panic!("cached poll within interval");
        };
        assert_eq!(snapshot.totals.generated_tokens, Some(10));
        assert!(matches!(
            session.begin_cached_observation(now + interval, interval),
            PerformanceObservationStart::Observe(_)
        ));
    }

    #[test]
    fn a_local_request_log_is_polled_more_often_than_a_backend_endpoint() {
        let now = Instant::now();
        let log = TestNinferLog::new();
        let mut ninfer = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: "ninfer".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(1),
                started_at: now,
            },
        );
        let mut llama = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama".into(),
                pid: Pid::from(43),
                port: Port::from(8082),
                lifecycle_generation: Generation::from(1),
                started_at: now,
            });
        // A file read costs the backend nothing; a metrics request is its work.
        assert_eq!(ninfer.cache_window(), Duration::from_millis(200));
        assert_eq!(llama.cache_window(), Duration::from_millis(400));

        for (session, polls_again) in [(&mut ninfer, true), (&mut llama, false)] {
            let window = session.cache_window();
            let PerformanceObservationStart::Observe(request) =
                session.begin_cached_observation(now, window)
            else {
                panic!("first poll");
            };
            session.apply_observation(request.observe(|_, _| Ok(String::new())));
            let again = session.begin_cached_observation(now + Duration::from_millis(250), window);
            assert_eq!(
                matches!(again, PerformanceObservationStart::Observe(_)),
                polls_again
            );
        }
    }

    #[test]
    fn the_collector_polls_a_busy_request_log_fast_and_everything_else_at_its_pace() {
        let base = Duration::from_secs(2);
        let snapshot = |source: &str, processing: Option<u64>, queued: Option<u64>| {
            let mut snapshot = PerformanceSnapshot::stopped();
            snapshot.source = source.to_string();
            snapshot.current.processing_requests = processing;
            snapshot.current.queued_requests = queued;
            snapshot
        };
        let ninfer = |processing, queued| snapshot(NINFER_REQUEST_LOG_SOURCE, processing, queued);
        // Requests in flight: a fresh reading every quarter second.
        assert_eq!(
            ninfer(Some(1), None).next_poll_interval(base),
            Duration::from_millis(250)
        );
        assert_eq!(
            ninfer(Some(0), Some(2)).next_poll_interval(base),
            Duration::from_millis(250)
        );
        // Idle: slowly, but quickly enough to notice a request starting.
        assert_eq!(
            ninfer(Some(0), Some(0)).next_poll_interval(base),
            Duration::from_secs(1)
        );
        assert_eq!(
            ninfer(None, None).next_poll_interval(base),
            Duration::from_secs(1)
        );
        // A base interval shorter than that is kept.
        assert_eq!(
            ninfer(Some(0), None).next_poll_interval(Duration::from_millis(400)),
            Duration::from_millis(400)
        );
        // Other backends are asked over HTTP: at the base pace, and faster while one answers.
        for source in [
            LLAMA_METRICS_SOURCE,
            FREETOKEN_STATS_SOURCE,
            UNSUPPORTED_SOURCE,
        ] {
            assert_eq!(
                snapshot(source, Some(1), None).next_poll_interval(base),
                HTTP_BUSY_POLL_INTERVAL
            );
            assert_eq!(
                snapshot(source, Some(0), None).next_poll_interval(base),
                base
            );
        }
    }

    #[test]
    fn abandoned_cached_poll_expires_without_old_completion_unlocking_new_poll() {
        let now = Instant::now();
        let interval = Duration::from_secs(1);
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "cached".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(1),
                started_at: now,
            });
        let PerformanceObservationStart::Observe(first) =
            session.begin_cached_observation(now, interval)
        else {
            panic!("first poll");
        };
        let later = now + Duration::from_secs(6);
        let PerformanceObservationStart::Observe(second) =
            session.begin_cached_observation(later, interval)
        else {
            panic!("retry abandoned poll");
        };
        session.apply_observation(
            first.observe(|_, _| Ok("llamacpp:tokens_predicted_total 10\n".to_string())),
        );
        assert!(matches!(
            session.begin_cached_observation(later + interval, interval),
            PerformanceObservationStart::Ready(_)
        ));
        session.apply_observation(
            second.observe(|_, _| Err(PerformanceError::SetupFailed("retry".to_owned()))),
        );
        assert!(matches!(
            session.begin_cached_observation(later + interval, interval),
            PerformanceObservationStart::Observe(_)
        ));
    }

    #[test]
    fn performance_session_binds_one_process_identity_and_unavailable_error() {
        let started_at = std::time::Instant::now();
        let error = PerformanceError::SetupFailed("request log could not be prepared".to_owned());
        let session = PreparedPerformanceSession::unavailable("ninfer-request-log", error.clone())
            .bind(PerformanceSessionIdentity {
                model: "model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at,
            });

        assert_eq!(
            session.identity(),
            &PerformanceSessionIdentity {
                model: "model".to_string(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at,
            }
        );
        assert_eq!(session.source(), "ninfer-request-log");
        assert_eq!(session.unavailable_error(), Some(&error));
    }

    #[test]
    fn performance_session_applies_only_next_ninfer_collector_revision() {
        let log = TestNinferLog::new();
        log.overwrite_raw(
            r#"{"schema":"ninfer.request-log","schema_version":20,"server_instance_id":"server-a","event":"server_start"}
"#
            .as_bytes(),
        );
        let started_at = std::time::Instant::now();
        let identity = PerformanceSessionIdentity {
            model: "model".to_string(),
            pid: Pid::from(42),
            port: Port::from(8081),
            lifecycle_generation: Generation::from(7),
            started_at,
        };
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: identity.model.clone(),
                pid: identity.pid,
                port: identity.port,
                lifecycle_generation: identity.lifecycle_generation,
                started_at: identity.started_at,
            },
        );
        let Some(mut collector) = session.observation_request().into_ninfer_collector() else {
            panic!("expected NInfer observation request");
        };
        collector.poll().unwrap();

        assert!(session.apply_polled_ninfer_collector(&identity, collector.clone()));
        assert!(!session.apply_polled_ninfer_collector(&identity, collector));

        let stale_identity = PerformanceSessionIdentity {
            lifecycle_generation: Generation::from(6),
            ..identity
        };
        let Some(collector) = session.observation_request().into_ninfer_collector() else {
            panic!("expected NInfer observation request");
        };
        assert!(!session.apply_polled_ninfer_collector(&stale_identity, collector));
    }

    #[test]
    fn a_snapshot_names_its_process_and_launch_as_plain_numbers() {
        let started_at = Instant::now();
        let identity = PerformanceSessionIdentity {
            model: "llama-model".to_owned(),
            pid: Pid::from(42),
            port: Port::from(8081),
            lifecycle_generation: Generation::from(7),
            started_at,
        };

        let json = serde_json::to_value(
            PerformanceSnapshot::stopped().with_identity(&identity, started_at),
        )
        .unwrap();

        assert_eq!(json["pid"], 42);
        assert_eq!(json["lifecycle_generation"], 7);
    }

    #[test]
    fn telemetry_response_llama_cache_is_identity_bound_and_monotonic() {
        let started_at = Instant::now();
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at,
            });
        let first = session.begin_observation();
        let second = session.begin_observation();
        let first =
            first.observe(|port, _path| {
                assert_eq!(port, Port::from(8081));
                Ok("llamacpp:tokens_predicted_total 10\nllamacpp:tokens_predicted_seconds_total 2\n"
                .to_string())
            });
        let second =
            second.observe(|port, _path| {
                assert_eq!(port, Port::from(8081));
                Ok("llamacpp:tokens_predicted_total 30\nllamacpp:tokens_predicted_seconds_total 3\n"
                .to_string())
            });

        assert!(session.apply_observation(second));
        assert!(!session.apply_observation(first));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.model.as_deref(), Some("llama-model"));
        assert_eq!(snapshot.pid, Some(Pid::from(42)));
        assert_eq!(snapshot.lifecycle_generation, Some(Generation::from(7)));
        assert!(snapshot.uptime_ms.is_some());
        assert_eq!(snapshot.totals.generated_tokens, Some(30));
        assert_eq!(snapshot.averages.decode_tps, Some(10.0));
    }

    #[test]
    fn telemetry_response_transient_failure_retains_last_valid_same_generation_data() {
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at: Instant::now(),
            });
        let valid = session.begin_observation().observe(|_, _| {
            Ok("llamacpp:prompt_tokens_total 120\nllamacpp:prompt_seconds_total 2\n".to_string())
        });
        assert!(session.apply_observation(valid));

        let failed = session.begin_observation().observe(|_, _| {
            Err(PerformanceError::FetchFailed {
                path: "/metrics".to_owned(),
                error: "connection reset".to_owned(),
            })
        });
        assert!(session.apply_observation(failed));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(snapshot.stale);
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(120));
        assert_eq!(snapshot.averages.prompt_tps, Some(60.0));
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("backend_telemetry_fetch_failed")
        );
    }

    #[test]
    fn telemetry_response_late_success_populates_never_valid_cache_after_newer_failure() {
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at: Instant::now(),
            });
        let slow_success =
            session.begin_observation().observe(|_, _| {
                Ok("llamacpp:tokens_predicted_total 10\nllamacpp:tokens_predicted_seconds_total 2\n"
                .to_string())
            });
        let newer_failure = session.begin_observation().observe(|_, _| {
            Err(PerformanceError::FetchFailed {
                path: "/metrics".to_owned(),
                error: "connection reset".to_owned(),
            })
        });

        assert!(session.apply_observation(newer_failure));
        assert!(!session.snapshot(Instant::now()).available);
        assert!(session.apply_observation(slow_success));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(snapshot.stale);
        assert_eq!(snapshot.totals.generated_tokens, Some(10));
        assert_eq!(snapshot.averages.decode_tps, Some(5.0));
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("backend_telemetry_fetch_failed")
        );
    }

    #[test]
    fn telemetry_response_late_success_updates_cache_but_preserves_newer_failure() {
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at: Instant::now(),
            });
        let initial =
            session.begin_observation().observe(|_, _| {
                Ok("llamacpp:tokens_predicted_total 10\nllamacpp:tokens_predicted_seconds_total 2\n"
                .to_string())
            });
        assert!(session.apply_observation(initial));
        let slow_success =
            session.begin_observation().observe(|_, _| {
                Ok("llamacpp:tokens_predicted_total 30\nllamacpp:tokens_predicted_seconds_total 3\n"
                .to_string())
            });
        let newer_failure = session.begin_observation().observe(|_, _| {
            Err(PerformanceError::FetchFailed {
                path: "/metrics".to_owned(),
                error: "connection reset".to_owned(),
            })
        });

        assert!(session.apply_observation(newer_failure));
        assert_eq!(
            session.snapshot(Instant::now()).totals.generated_tokens,
            Some(10)
        );
        assert!(session.apply_observation(slow_success));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(snapshot.stale);
        assert_eq!(snapshot.totals.generated_tokens, Some(30));
        assert_eq!(snapshot.averages.decode_tps, Some(10.0));
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("backend_telemetry_fetch_failed")
        );
    }

    #[test]
    fn telemetry_response_never_valid_failure_is_unavailable_not_stale() {
        let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "llama-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at: Instant::now(),
            });
        let failed = session.begin_observation().observe(|_, _| {
            Err(PerformanceError::FetchFailed {
                path: "/metrics".to_owned(),
                error: "connection refused".to_owned(),
            })
        });

        assert!(session.apply_observation(failed));
        let snapshot = session.snapshot(Instant::now());

        assert!(!snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.model.as_deref(), Some("llama-model"));
        assert_eq!(snapshot.pid, Some(Pid::from(42)));
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("backend_telemetry_fetch_failed")
        );
    }

    #[test]
    fn telemetry_response_never_valid_ninfer_integrity_error_is_not_stale() {
        let log = TestNinferLog::new();
        log.append_raw(b"{not-json}\n");
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: "ninfer-model".into(),
                pid: Pid::from(43),
                port: Port::from(8082),
                lifecycle_generation: Generation::from(8),
                started_at: Instant::now(),
            },
        );
        let observation = session.begin_observation().observe(|_, _| unreachable!());

        assert!(session.apply_observation(observation));
        let snapshot = session.snapshot(Instant::now());

        assert!(!snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("invalid_ninfer_record")
        );
    }

    #[test]
    fn telemetry_response_ninfer_concurrent_clone_cas_rejects_late_poll() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 12,
                computed_prefill_tokens: 10,
                prefix_cache_hit_tokens: 2,
                prefill_seconds: 1.0,
                decode_seconds: 1.0,
                accepted_tokens: 3,
                ..NinferRequest::default()
            }),
        ]);
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: "ninfer-model".into(),
                pid: Pid::from(43),
                port: Port::from(8082),
                lifecycle_generation: Generation::from(8),
                started_at: Instant::now(),
            },
        );
        let first = session.begin_observation().observe(|_, _| unreachable!());
        let second = session.begin_observation().observe(|_, _| unreachable!());

        assert!(session.apply_observation(first));
        assert!(
            !session.apply_observation(second),
            "a concurrent clone from the already-applied collector revision must be rejected"
        );
        let snapshot = session.snapshot(Instant::now());
        assert!(snapshot.available);
        assert_eq!(snapshot.model.as_deref(), Some("ninfer-model"));
        assert_eq!(snapshot.totals.generated_tokens, Some(5));
    }

    #[test]
    fn telemetry_response_ninfer_late_success_survives_newer_io_failure() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 12,
                computed_prefill_tokens: 10,
                prefix_cache_hit_tokens: 2,
                prefill_seconds: 1.0,
                decode_seconds: 1.0,
                accepted_tokens: 3,
                ..NinferRequest::default()
            }),
        ]);
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: "ninfer-model".into(),
                pid: Pid::from(43),
                port: Port::from(8082),
                lifecycle_generation: Generation::from(8),
                started_at: Instant::now(),
            },
        );
        let slow_success = session.begin_observation().observe(|_, _| unreachable!());
        fs::remove_file(log.path()).unwrap();
        let newer_failure = session.begin_observation().observe(|_, _| unreachable!());

        assert!(session.apply_observation(newer_failure));
        assert!(!session.snapshot(Instant::now()).available);
        assert!(session.apply_observation(slow_success));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(snapshot.stale);
        assert_eq!(snapshot.totals.generated_tokens, Some(5));
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("ninfer_log_io")
        );
    }

    #[test]
    fn telemetry_response_ninfer_out_of_order_poll_cannot_regress_newer_file_snapshot() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 12,
                computed_prefill_tokens: 10,
                prefix_cache_hit_tokens: 2,
                prefill_seconds: 1.0,
                decode_seconds: 1.0,
                accepted_tokens: 3,
                ..NinferRequest::default()
            }),
        ]);
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: "ninfer-model".into(),
                pid: Pid::from(43),
                port: Port::from(8082),
                lifecycle_generation: Generation::from(8),
                started_at: Instant::now(),
            },
        );
        let older = session.begin_observation().observe(|_, _| unreachable!());
        log.append_records(&[
            ninfer_request_start("server-a", 2),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 9,
                completion_tokens: 7,
                computed_prefill_tokens: 8,
                prefix_cache_hit_tokens: 1,
                prefill_seconds: 1.0,
                decode_seconds: 1.0,
                drafted_tokens: 2,
                accepted_tokens: 1,
                ..NinferRequest::short("server-a", 2)
            }),
        ]);
        let newer = session.begin_observation().observe(|_, _| unreachable!());

        assert!(session.apply_observation(newer));
        assert!(!session.apply_observation(older));
        let snapshot = session.snapshot(Instant::now());

        assert!(snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.totals.generated_tokens, Some(12));
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(18));
    }

    #[test]
    fn telemetry_response_stale_lifecycle_observation_cannot_cross_session() {
        let mut old = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "old-model".into(),
                pid: Pid::from(42),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(7),
                started_at: Instant::now(),
            });
        let old_observation = old
            .begin_observation()
            .observe(|_, _| Ok("llamacpp:tokens_predicted_total 99\n".to_string()));
        let mut current = PreparedPerformanceSession::polled(TelemetryStrategy::LlamaCppMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                model: "new-model".into(),
                pid: Pid::from(43),
                port: Port::from(8081),
                lifecycle_generation: Generation::from(8),
                started_at: Instant::now(),
            });

        assert!(!current.apply_observation(old_observation));
        let snapshot = current.snapshot(Instant::now());
        assert!(!snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.model.as_deref(), Some("new-model"));
        assert_eq!(snapshot.pid, Some(Pid::from(43)));
        assert_eq!(snapshot.lifecycle_generation, Some(Generation::from(8)));
        assert_eq!(snapshot.totals.generated_tokens, None);
    }
    use std::path::{Path, PathBuf};

    const LLAMA_METRICS: &str = r#"
# HELP llamacpp:tokens_predicted_total Number of generation tokens processed
llamacpp:tokens_predicted_total 240
llamacpp:requests_deferred 1
llamacpp:spec_decode_num_accepted_tokens_total 60
llamacpp:prompt_seconds_total 2
llamacpp:n_tokens_max 1440
llamacpp:prompt_tokens_cached_total 800
llamacpp:predicted_tokens_seconds 70.5
llamacpp:unknown_future_metric_total 987654
llamacpp:spec_decode_num_draft_tokens_total 80
llamacpp:tokens_predicted_seconds_total 3
llamacpp:requests_processing 2
llamacpp:prompt_tokens_seconds 500.25
llamacpp:prompt_tokens_total 1200
"#;

    #[test]
    fn llama_retained_speed_gauges_do_not_signal_current_generation() {
        for (counts, phase) in [
            (
                "llamacpp:requests_processing 0\nllamacpp:requests_deferred 0",
                Some("idle"),
            ),
            (
                "llamacpp:requests_processing 0\nllamacpp:requests_deferred 2",
                Some("queued"),
            ),
            (
                "llamacpp:requests_processing 1\nllamacpp:requests_deferred 0",
                Some("processing"),
            ),
            ("", None),
        ] {
            let metrics = format!(
                "llamacpp:prompt_tokens_seconds 3120\nllamacpp:predicted_tokens_seconds 98.8\n\
                 llamacpp:tokens_predicted_total 240\nllamacpp:tokens_predicted_seconds_total 3\n{counts}"
            );
            let snapshot = parse_llama_metrics(&metrics).unwrap();
            assert_eq!(snapshot.current.phase.as_deref(), phase, "{counts}");
            assert_eq!(
                snapshot.current.prompt_tps, None,
                "averages are not live rates"
            );
            assert_eq!(
                snapshot.current.decode_tps, None,
                "averages are not live rates"
            );
            assert_eq!(snapshot.averages.decode_tps, Some(80.0));
            assert_eq!(snapshot.totals.generated_tokens, Some(240));
        }
    }

    #[test]
    fn ninfer_scheduler_state_overrides_recent_throughput_after_completion_or_cancel() {
        for cancelled in [false, true] {
            let log = TestNinferLog::new();
            log.append_records(&[
                ninfer_server_start("server-a"),
                ninfer_request_start("server-a", 1),
                ninfer_throughput("server-a", [1, 0, 1, 0], (321.5, 64.25)),
            ]);
            let mut collector = NinferLogCollector::new(log.path());
            assert_eq!(
                collector.poll().unwrap().current.phase.as_deref(),
                Some("decode")
            );
            log.append_records(&[
                if cancelled {
                    ninfer_request_error("server-a", 1)
                } else {
                    ninfer_request_done(NinferRequest {
                        completion_tokens: 8,
                        computed_prefill_tokens: 8,
                        prefix_cache_hit_tokens: 2,
                        decode_seconds: 0.5,
                        ..NinferRequest::short("server-a", 1)
                    })
                },
                // Interval rates can still contain work from the completed request.
                ninfer_throughput("server-a", [0, 0, 0, 0], (321.5, 64.25)),
            ]);
            let idle = collector.poll().unwrap();
            assert_eq!(
                idle.current.phase.as_deref(),
                Some("idle"),
                "cancelled={cancelled}"
            );
            assert_eq!(idle.current.prompt_tps, None);
            assert_eq!(idle.current.decode_tps, None);
            log.append_records(&[ninfer_throughput("server-a", [0, 0, 0, 2], (321.5, 64.25))]);
            assert_eq!(
                collector.poll().unwrap().current.phase.as_deref(),
                Some("queued")
            );
            log.append_records(&[
                ninfer_request_start("server-a", 2),
                ninfer_throughput("server-a", [1, 1, 0, 0], (321.5, 64.25)),
            ]);
            let prefill = collector.poll().unwrap();
            assert_eq!(prefill.current.phase.as_deref(), Some("prefill"));
            assert_eq!(prefill.current.prompt_tps, Some(321.5));
            assert_eq!(prefill.current.decode_tps, None);
        }
    }

    #[test]
    fn ninfer_concurrent_prefill_and_decode_keep_only_observed_active_rates() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_throughput("server-a", [2, 1, 1, 0], (321.5, 64.25)),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        let concurrent = collector.poll().unwrap();
        assert_eq!(concurrent.current.phase.as_deref(), Some("decode"));
        assert_eq!(concurrent.current.prompt_tps, Some(321.5));
        assert_eq!(concurrent.current.decode_tps, Some(64.25));
        log.append_records(&[ninfer_throughput("server-a", [1, 0, 0, 0], (321.5, 64.25))]);
        let processing = collector.poll().unwrap();
        assert_eq!(processing.current.phase.as_deref(), Some("processing"));
        assert_eq!(processing.current.prompt_tps, None);
        assert_eq!(processing.current.decode_tps, None);
    }

    /// A throughput record that covers `seconds`, as NInfer writes one every
    /// `--log-stats-interval-ms`.
    fn over(mut record: serde_json::Value, seconds: f64) -> serde_json::Value {
        record["interval_seconds"] = serde_json::json!(seconds);
        record
    }

    fn live_rates(collector: &mut NinferLogCollector) -> (Option<f64>, Option<f64>) {
        let current = collector.poll().unwrap().current;
        (current.prompt_tps, current.decode_tps)
    }

    #[test]
    fn ninfer_live_decode_rate_is_the_last_second_of_intervals() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 300.0)), 0.5),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        // One interval is all there is: its own rate.
        assert_eq!(live_rates(&mut collector).1, Some(300.0));
        log.append_records(&[over(
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 200.0)),
            0.5,
        )]);
        // Two half seconds make the second.
        assert_eq!(live_rates(&mut collector).1, Some(250.0));
        log.append_records(&[over(
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 100.0)),
            0.5,
        )]);
        // The oldest interval has left the second.
        assert_eq!(live_rates(&mut collector).1, Some(150.0));
    }

    #[test]
    fn ninfer_live_rate_weights_intervals_by_their_length() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 100.0)), 0.25),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 300.0)), 0.75),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        // 25 + 225 tokens over one second.
        assert_eq!(live_rates(&mut collector).1, Some(250.0));
    }

    /// A log that has already been read: a server start, one finished request and enough
    /// throughput records to make the file `records` records long.
    #[cfg(unix)]
    fn consumed_ninfer_log(records: usize) -> (TestNinferLog, NinferLogCollector) {
        let log = TestNinferLog::new();
        let mut all = vec![
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            ninfer_request_done(NinferRequest {
                completion_tokens: 8,
                computed_prefill_tokens: 8,
                prefix_cache_hit_tokens: 2,
                decode_seconds: 0.5,
                ..NinferRequest::short("s", 1)
            }),
        ];
        all.extend((0..records).map(|_| ninfer_throughput("s", [0, 0, 0, 0], (0.0, 0.0))));
        log.append_records(&all);
        let mut collector = NinferLogCollector::new(log.path());
        collector.poll().unwrap();
        (log, collector)
    }

    #[cfg(unix)]
    #[test]
    fn ninfer_request_log_is_emptied_once_it_has_been_read_past_the_cap() {
        let (log, mut collector) = consumed_ninfer_log(20);
        let size = fs::metadata(log.path()).unwrap().len();
        assert!(size > 1000);
        assert_eq!(collector.offset, size);
        let before = collector.poll().unwrap().totals;

        // Below the cap nothing happens.
        assert!(!collector.compact_log(size + 1));
        assert_eq!(fs::metadata(log.path()).unwrap().len(), size);

        assert!(collector.compact_log(size));
        assert_eq!(fs::metadata(log.path()).unwrap().len(), 0);
        assert_eq!(collector.offset, 0);

        // What was counted stays counted, and the next records of the same server go on from
        // there: the server start that named it is gone from the file.
        log.append_records(&[
            ninfer_request_start("s", 2),
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 200.0)),
        ]);
        let snapshot = collector.poll().unwrap();
        assert!(snapshot.available, "{:?}", snapshot.error);
        assert_eq!(snapshot.error, None);
        assert_eq!(snapshot.current.phase.as_deref(), Some("decode"));
        assert_eq!(snapshot.current.decode_tps, Some(200.0));
        assert_eq!(snapshot.totals, before);
        assert_eq!(snapshot.current.processing_requests, Some(1));
        log.append_records(&[ninfer_request_done(NinferRequest {
            completion_tokens: 8,
            computed_prefill_tokens: 8,
            prefix_cache_hit_tokens: 2,
            decode_seconds: 0.5,
            ..NinferRequest::short("s", 2)
        })]);
        let done = collector.poll().unwrap();
        assert_eq!(done.recent_requests.len(), 2);
        assert_eq!(done.totals.generated_tokens, Some(16));
    }

    #[cfg(unix)]
    #[test]
    fn ninfer_request_log_is_not_emptied_while_a_request_runs_or_bytes_are_unread() {
        let (log, mut collector) = consumed_ninfer_log(20);
        let size = fs::metadata(log.path()).unwrap().len();

        // A request in flight: its end would be lost.
        log.append_records(&[ninfer_request_start("s", 2)]);
        collector.poll().unwrap();
        let size_with_request = fs::metadata(log.path()).unwrap().len();
        assert!(size_with_request > size);
        assert!(!collector.compact_log(size));
        assert_eq!(fs::metadata(log.path()).unwrap().len(), size_with_request);
        // Far past the cap it is emptied anyway, so the file cannot grow without bound.
        assert!(collector.compact_log(size_with_request / NINFER_LOG_HARD_CAP_FACTOR));
        assert_eq!(fs::metadata(log.path()).unwrap().len(), 0);

        // Bytes the collector has not read are not its to throw away.
        let (log, mut collector) = consumed_ninfer_log(20);
        let size = fs::metadata(log.path()).unwrap().len();
        log.append_records(&[ninfer_throughput("s", [0, 0, 0, 0], (0.0, 0.0))]);
        assert!(!collector.compact_log(size));
        assert!(
            !collector.compact_log(1),
            "even far past the cap, unread records stay"
        );
        assert!(fs::metadata(log.path()).unwrap().len() > size);
    }

    #[cfg(unix)]
    #[test]
    fn ninfer_request_log_is_not_emptied_when_the_file_is_not_the_one_read() {
        let (log, mut collector) = consumed_ninfer_log(20);
        let size = fs::metadata(log.path()).unwrap().len();
        // Another file under the same name: same length, new inode.
        let replacement = log.path().with_extension("new");
        fs::write(
            &replacement,
            vec![b'x'; crate::units::saturating_usize(size)],
        )
        .unwrap();
        crate::platform::fs::replace(&replacement, log.path()).unwrap();
        assert!(!collector.compact_log(size));
        assert_eq!(fs::metadata(log.path()).unwrap().len(), size);
    }

    #[cfg(unix)]
    #[test]
    fn applying_a_polled_collector_empties_the_request_log_once_it_is_past_the_cap() {
        let log = TestNinferLog::new();
        let padded = |mut record: serde_json::Value| {
            record["padding"] = serde_json::json!("x".repeat(900 * 1024));
            record
        };
        // Records of about 0.9 MiB, read a MiB per poll: the file is read in full, and over
        // the cap, only on the last polls.
        let records = crate::units::saturating_usize(NINFER_LOG_CAP_BYTES) / (900 * 1024) + 4;
        let mut all = vec![ninfer_server_start("s")];
        all.extend((0..records).map(|_| padded(ninfer_throughput("s", [0, 0, 0, 0], (0.0, 0.0)))));
        log.append_records(&all);

        let identity = PerformanceSessionIdentity {
            model: "model".to_string(),
            pid: Pid::from(42),
            port: Port::from(8081),
            lifecycle_generation: Generation::from(7),
            started_at: Instant::now(),
        };
        let mut session = PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
            PerformanceSessionIdentity {
                model: identity.model.clone(),
                pid: identity.pid,
                port: identity.port,
                lifecycle_generation: identity.lifecycle_generation,
                started_at: identity.started_at,
            },
        );
        let mut emptied_at = None;
        for poll in 0..records + 2 {
            let Some(mut collector) = session.observation_request().into_ninfer_collector() else {
                panic!("expected NInfer observation request");
            };
            collector.poll().unwrap();
            assert!(session.apply_polled_ninfer_collector(&identity, collector));
            if fs::metadata(log.path()).unwrap().len() == 0 {
                emptied_at = Some(poll);
                break;
            }
        }
        let emptied_at = emptied_at.expect("the log is emptied once it has been read in full");
        assert!(
            emptied_at as u64 >= NINFER_LOG_CAP_BYTES / (1024 * 1024) - 1,
            "emptied after poll {emptied_at}"
        );
        // And the session goes on reading the file from its start.
        log.append_records(&[ninfer_throughput("s", [1, 0, 1, 0], (0.0, 120.0))]);
        let Some(mut collector) = session.observation_request().into_ninfer_collector() else {
            panic!("expected NInfer observation request");
        };
        let snapshot = collector.poll().unwrap();
        assert_eq!(snapshot.current.decode_tps, Some(120.0));
    }

    #[test]
    fn ninfer_live_rate_of_a_long_interval_is_that_interval() {
        // The default log interval is five seconds: the window is one record, as before.
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 90.0)), 5.0),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 280.0)), 5.0),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        assert_eq!(live_rates(&mut collector).1, Some(280.0));
    }

    #[test]
    fn ninfer_live_rate_without_an_interval_is_the_records_own_rate() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 64.25)),
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 70.0)),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        assert_eq!(live_rates(&mut collector).1, Some(70.0));
    }

    #[test]
    fn ninfer_live_decode_window_does_not_reach_back_across_prefill_or_a_request() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 300.0)), 0.5),
            // The server is reading a prompt again: no decode in this interval.
            over(ninfer_throughput("s", [1, 1, 0, 0], (4000.0, 0.0)), 0.5),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 100.0)), 0.5),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        assert_eq!(live_rates(&mut collector).1, Some(100.0));
        log.append_records(&[
            ninfer_request_done(NinferRequest {
                completion_tokens: 8,
                computed_prefill_tokens: 8,
                prefix_cache_hit_tokens: 2,
                decode_seconds: 0.5,
                ..NinferRequest::short("s", 1)
            }),
            over(ninfer_throughput("s", [0, 0, 0, 0], (0.0, 0.0)), 0.5),
            ninfer_request_start("s", 2),
            over(ninfer_throughput("s", [1, 0, 1, 0], (0.0, 500.0)), 0.5),
        ]);
        // Nothing of the finished request is in the new one's second.
        assert_eq!(live_rates(&mut collector).1, Some(500.0));
    }

    #[test]
    fn ninfer_live_prompt_rate_is_the_last_second_of_prefill_intervals() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("s"),
            ninfer_request_start("s", 1),
            // A chunk lands in one interval and not in the next.
            over(ninfer_throughput("s", [1, 1, 0, 0], (8000.0, 0.0)), 0.5),
            over(ninfer_throughput("s", [1, 1, 0, 0], (0.0, 0.0)), 0.5),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        assert_eq!(live_rates(&mut collector).0, Some(4000.0));
        log.append_records(&[over(
            ninfer_throughput("s", [1, 0, 1, 0], (0.0, 250.0)),
            0.5,
        )]);
        let (prompt, decode) = live_rates(&mut collector);
        assert_eq!((prompt, decode), (None, Some(250.0)));
    }

    #[test]
    fn llama_metrics_map_to_weighted_lifetime_averages() {
        let snapshot = parse_llama_metrics(LLAMA_METRICS).unwrap();

        assert!(snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.source, "llama-cpp-metrics");
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(1200));
        assert_eq!(snapshot.totals.cached_prompt_tokens, Some(800));
        assert_eq!(snapshot.totals.generated_tokens, Some(240));
        assert_eq!(snapshot.totals.prompt_seconds, Some(2.0));
        assert_eq!(snapshot.totals.decode_seconds, Some(3.0));
        assert_eq!(snapshot.totals.context_peak_tokens, Some(1440));
        assert_eq!(snapshot.totals.drafted_tokens, Some(80));
        assert_eq!(snapshot.totals.accepted_draft_tokens, Some(60));
        assert_eq!(snapshot.averages.prompt_tps, Some(600.0));
        assert_eq!(snapshot.averages.decode_tps, Some(80.0));
        assert_eq!(snapshot.averages.cache_reuse_ratio, Some(0.4));
        assert_eq!(snapshot.averages.mtp_acceptance_ratio, Some(0.75));
        assert_eq!(snapshot.current.processing_requests, Some(2));
        assert_eq!(snapshot.current.queued_requests, Some(1));
        assert_eq!(snapshot.current.prompt_tps, None);
        assert_eq!(snapshot.current.decode_tps, None);
        assert_eq!(snapshot.current.phase.as_deref(), Some("processing"));
        assert_eq!(snapshot.error, None);
    }

    #[test]
    fn zero_denominators_are_serialized_as_null_not_zero_or_nonfinite() {
        let snapshot = parse_llama_metrics(
            r#"
llamacpp:prompt_tokens_total 0
llamacpp:prompt_tokens_cached_total 0
llamacpp:prompt_seconds_total 0
llamacpp:tokens_predicted_total 0
llamacpp:tokens_predicted_seconds_total 0
llamacpp:spec_decode_num_draft_tokens_total 0
llamacpp:spec_decode_num_accepted_tokens_total 0
"#,
        )
        .unwrap();

        assert_eq!(snapshot.averages.prompt_tps, None);
        assert_eq!(snapshot.averages.decode_tps, None);
        assert_eq!(snapshot.averages.cache_reuse_ratio, None);
        assert_eq!(snapshot.averages.mtp_acceptance_ratio, None);

        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["averages"]["prompt_tps"], serde_json::Value::Null);
        assert_eq!(json["averages"]["decode_tps"], serde_json::Value::Null);
        assert_eq!(
            json["averages"]["cache_reuse_ratio"],
            serde_json::Value::Null
        );
        assert_eq!(
            json["averages"]["mtp_acceptance_ratio"],
            serde_json::Value::Null
        );
        assert_eq!(json["model"], serde_json::Value::Null);
        assert_eq!(json["pid"], serde_json::Value::Null);
    }

    #[test]
    fn unknown_metrics_are_ignored_even_when_their_values_are_not_numeric() {
        let snapshot = parse_llama_metrics(
            r#"
llamacpp:future_metric_total definitely-not-a-number
other_backend:prompt_tokens_total NaN
llamacpp:prompt_tokens_total 9
llamacpp:prompt_seconds_total 3
"#,
        )
        .unwrap();

        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(9));
        assert_eq!(snapshot.averages.prompt_tps, Some(3.0));
    }

    #[test]
    fn empty_metrics_body_is_rejected_as_unavailable() {
        let error = parse_llama_metrics("").unwrap_err();

        assert_eq!(error.code(), "missing_llama_metrics");
        assert!(error.to_string().contains("supported"));
    }

    #[test]
    fn comment_only_metrics_body_is_rejected_as_unavailable() {
        let error = parse_llama_metrics(
            "# HELP llamacpp:prompt_tokens_total Prompt tokens\n\
             # TYPE llamacpp:prompt_tokens_total counter\n",
        )
        .unwrap_err();

        assert_eq!(error.code(), "missing_llama_metrics");
    }

    #[test]
    fn body_with_only_unknown_metric_namespaces_is_rejected_as_unavailable() {
        let error = parse_llama_metrics(
            r#"
process_cpu_seconds_total 12
other_backend:prompt_tokens_total 300
llamacpp:future_metric_total 99
"#,
        )
        .unwrap_err();

        assert_eq!(error.code(), "missing_llama_metrics");
    }

    #[test]
    fn malformed_supported_numeric_values_are_rejected() {
        for metrics in [
            "llamacpp:prompt_tokens_total nope\n",
            "llamacpp:prompt_tokens_total\n",
            "llamacpp:prompt_tokens_total 1.5\n",
        ] {
            let error = parse_llama_metrics(metrics).unwrap_err();
            assert!(error.to_string().contains("prompt_tokens_total"));
        }
    }

    #[test]
    fn negative_and_nonfinite_supported_values_are_rejected() {
        for metrics in [
            "llamacpp:prompt_seconds_total -0.5\n",
            "llamacpp:tokens_predicted_seconds_total NaN\n",
            "llamacpp:prompt_tokens_seconds inf\n",
            "llamacpp:requests_processing -1\n",
        ] {
            assert!(
                parse_llama_metrics(metrics).is_err(),
                "accepted {metrics:?}"
            );
        }
    }

    #[test]
    fn inconsistent_ratio_counters_do_not_escape_the_unit_interval() {
        let snapshot = parse_llama_metrics(
            r#"
llamacpp:spec_decode_num_draft_tokens_total 8
llamacpp:spec_decode_num_accepted_tokens_total 9
"#,
        )
        .unwrap();

        assert_eq!(snapshot.averages.mtp_acceptance_ratio, None);
    }

    #[test]
    fn ninfer_jsonl_aggregates_lifetime_totals_and_latest_scheduler_state() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 10),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 2048,
                completion_tokens: 129,
                computed_prefill_tokens: 1536,
                prefix_cache_hit_tokens: 512,
                prefill_seconds: 0.75,
                decode_seconds: 1.0,
                drafted_tokens: 8,
                accepted_tokens: 6,
                ..NinferRequest::short("server-a", 10)
            }),
            ninfer_request_start("server-a", 11),
            ninfer_request_error("server-a", 11),
            ninfer_request_start("server-a", 12),
            ninfer_throughput("server-a", [1, 1, 0, 2], (2048.0, 128.0)),
        ]);

        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();

        assert!(snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.source, "ninfer-request-log");
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(1536));
        assert_eq!(snapshot.totals.cached_prompt_tokens, Some(512));
        assert_eq!(snapshot.totals.generated_tokens, Some(129));
        assert_eq!(snapshot.totals.prompt_seconds, Some(0.75));
        assert_eq!(snapshot.totals.decode_seconds, Some(1.0));
        assert_eq!(snapshot.totals.context_peak_tokens, Some(2177));
        assert_eq!(snapshot.totals.drafted_tokens, Some(8));
        assert_eq!(snapshot.totals.accepted_draft_tokens, Some(6));
        assert_eq!(snapshot.averages.prompt_tps, Some(1536.0 / 0.75));
        assert_eq!(snapshot.averages.decode_tps, Some(128.0 / 1.0));
        assert_eq!(snapshot.averages.cache_reuse_ratio, Some(512.0 / 2048.0));
        assert_eq!(snapshot.averages.mtp_acceptance_ratio, Some(6.0 / 8.0));
        assert_eq!(snapshot.current.processing_requests, Some(1));
        assert_eq!(snapshot.current.queued_requests, Some(2));
        assert_eq!(snapshot.current.prompt_tps, Some(2048.0));
        assert_eq!(snapshot.current.decode_tps, None);
        assert_eq!(snapshot.current.phase.as_deref(), Some("prefill"));
        assert_eq!(snapshot.error, None);
    }

    #[test]
    fn ninfer_schema_21_records_aggregate_like_schema_20() {
        let schema_21 = |mut record: serde_json::Value| {
            record["schema_version"] = serde_json::json!(21);
            record
        };
        let log = TestNinferLog::new();
        log.append_records(&[
            schema_21(ninfer_server_start("server-a")),
            schema_21(ninfer_request_start("server-a", 10)),
            schema_21(ninfer_request_done(NinferRequest {
                prompt_tokens: 2048,
                completion_tokens: 129,
                computed_prefill_tokens: 1536,
                prefix_cache_hit_tokens: 512,
                prefill_seconds: 0.75,
                decode_seconds: 1.0,
                drafted_tokens: 8,
                accepted_tokens: 6,
                ..NinferRequest::short("server-a", 10)
            })),
        ]);

        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();

        assert!(snapshot.available);
        assert!(!snapshot.stale);
        assert_eq!(snapshot.error, None);
        assert_eq!(snapshot.totals.generated_tokens, Some(129));
        assert_eq!(snapshot.averages.decode_tps, Some(128.0 / 1.0));
    }

    #[test]
    fn ninfer_unknown_schema_version_is_rejected() {
        let mut start = ninfer_server_start("server-a");
        start["schema_version"] = serde_json::json!(19);
        let log = TestNinferLog::new();
        log.append_records(&[start]);

        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();

        assert!(!snapshot.available);
        let error = format!("{:?}", snapshot.error);
        assert!(
            error.contains("schema_version is not one of 20, 21, 23, 24, 25, 27, 29 or 33"),
            "{error}"
        );
    }

    #[test]
    fn ninfer_second_poll_consumes_only_appended_records() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let first = collector.poll().unwrap();
        assert_eq!(first.totals.evaluated_prompt_tokens, Some(80));
        assert_eq!(first.totals.generated_tokens, Some(5));

        log.append_records(&[
            ninfer_request_start("server-a", 2),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 50,
                completion_tokens: 3,
                computed_prefill_tokens: 40,
                prefix_cache_hit_tokens: 10,
                drafted_tokens: 2,
                accepted_tokens: 1,
                ..NinferRequest::short("server-a", 2)
            }),
        ]);
        let second = collector.poll().unwrap();

        assert_eq!(second.totals.evaluated_prompt_tokens, Some(120));
        assert_eq!(second.totals.cached_prompt_tokens, Some(30));
        assert_eq!(second.totals.generated_tokens, Some(8));
        assert!((second.averages.decode_tps.unwrap() - (6.0 / 0.6)).abs() < 1e-12);
    }

    #[test]
    fn ninfer_bound_poll_shares_one_mib_budget_between_tail_guard_and_append() {
        let log = TestNinferLog::new();
        log.append_records(&[ninfer_server_start("server-a")]);
        let mut collector = NinferLogCollector::new(log.path());
        collector.poll().unwrap();
        let previous_offset = collector.offset;
        let server_identity_bytes = collector
            .server_identity_guard
            .as_ref()
            .unwrap()
            .bytes
            .len();
        let verification_bytes = NINFER_TAIL_GUARD_BYTES + server_identity_bytes;
        assert!(previous_offset > NINFER_TAIL_GUARD_BYTES as u64);

        log.append_raw(&vec![b' '; NINFER_POLL_READ_BUDGET_BYTES]);
        collector.poll().unwrap();

        assert_eq!(
            collector.last_poll_io.verification_bytes,
            verification_bytes
        );
        assert_eq!(
            collector.last_poll_io.appended_bytes,
            NINFER_POLL_READ_BUDGET_BYTES - verification_bytes
        );
        assert_eq!(
            collector.last_poll_io.total_bytes(),
            NINFER_POLL_READ_BUDGET_BYTES
        );
        assert_eq!(
            collector.offset,
            previous_offset
                + u64::try_from(NINFER_POLL_READ_BUDGET_BYTES - verification_bytes).unwrap()
        );
    }

    #[test]
    fn ninfer_incomplete_final_line_is_consumed_after_it_is_completed() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
        ]);
        let done = serde_json::to_string(&ninfer_request_done(NinferRequest::default())).unwrap();
        let split = done.len() / 2;
        log.append_raw(&done.as_bytes()[..split]);

        let mut collector = NinferLogCollector::new(log.path());
        let before_completion = collector.poll().unwrap();
        assert_eq!(before_completion.totals.generated_tokens, None);

        log.append_raw(&done.as_bytes()[split..]);
        log.append_raw(b"\n");
        let after_completion = collector.poll().unwrap();

        assert_eq!(after_completion.totals.generated_tokens, Some(5));
        assert_eq!(after_completion.totals.context_peak_tokens, Some(105));
    }

    #[test]
    fn ninfer_ignores_other_server_instances_after_binding() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
            ninfer_server_start("server-b"),
            ninfer_request_start("server-b", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 9999,
                completion_tokens: 999,
                computed_prefill_tokens: 9000,
                prefix_cache_hit_tokens: 999,
                prefill_seconds: 9.0,
                decode_seconds: 9.0,
                drafted_tokens: 90,
                accepted_tokens: 80,
                ..NinferRequest::short("server-b", 1)
            }),
            ninfer_throughput("server-b", [9, 8, 7, 6], (5.0, 4.0)),
        ]);

        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();

        assert_eq!(collector.server_instance_id.as_deref(), Some("server-a"));
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(80));
        assert_eq!(snapshot.totals.generated_tokens, Some(5));
        assert_eq!(snapshot.current.processing_requests, Some(0));
        assert_eq!(snapshot.current.queued_requests, None);
    }

    #[test]
    fn ninfer_malformed_lines_report_a_diagnostic_without_erasing_totals() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        let before = collector.poll().unwrap();
        assert_eq!(before.totals.generated_tokens, Some(5));

        log.append_raw(b"this is not json\n");
        let after = collector.poll().unwrap();

        assert!(after.available);
        assert!(after.stale);
        assert_eq!(after.totals, before.totals);
        assert_eq!(after.averages, before.averages);
        assert_eq!(
            after.error.as_ref().map(|error| error.code()),
            Some("invalid_ninfer_record")
        );

        log.append_records(&[
            ninfer_request_start("server-a", 2),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 50,
                completion_tokens: 3,
                computed_prefill_tokens: 40,
                prefix_cache_hit_tokens: 10,
                drafted_tokens: 2,
                accepted_tokens: 1,
                ..NinferRequest::short("server-a", 2)
            }),
        ]);
        let later_valid = collector.poll().unwrap();
        assert!(later_valid.stale);
        assert_eq!(later_valid.totals.generated_tokens, Some(8));
        assert_eq!(
            later_valid.error.as_ref().map(|error| error.code()),
            Some("invalid_ninfer_record")
        );
    }

    #[test]
    fn ninfer_request_error_and_success_close_active_requests() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_start("server-a", 2),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let active = collector.poll().unwrap();
        assert_eq!(active.current.processing_requests, Some(2));
        assert_eq!(active.current.phase.as_deref(), Some("processing"));

        log.append_records(&[
            ninfer_request_error("server-a", 1),
            ninfer_request_done(NinferRequest {
                completion_tokens: 1,
                computed_prefill_tokens: 8,
                prefix_cache_hit_tokens: 2,
                decode_seconds: 0.0,
                ..NinferRequest::short("server-a", 2)
            }),
        ]);
        let complete = collector.poll().unwrap();

        assert_eq!(complete.current.processing_requests, Some(0));
        assert_eq!(complete.current.phase.as_deref(), Some("idle"));
    }

    #[test]
    fn ninfer_same_length_or_larger_rewrite_resets_to_the_new_server_instance() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
        ]);
        let mut collector = NinferLogCollector::new(log.path());
        let first = collector.poll().unwrap();
        assert_eq!(first.totals.generated_tokens, Some(5));
        let previous_offset = collector.offset;
        let server_identity_bytes = collector
            .server_identity_guard
            .as_ref()
            .unwrap()
            .bytes
            .len();

        let mut replacement_start = ninfer_server_start("server-b");
        replacement_start["padding"] =
            serde_json::Value::String("x".repeat(usize::try_from(previous_offset).unwrap()));
        log.overwrite_records(&[
            replacement_start,
            ninfer_request_start("server-b", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 200,
                completion_tokens: 7,
                computed_prefill_tokens: 150,
                prefix_cache_hit_tokens: 50,
                prefill_seconds: 0.3,
                decode_seconds: 0.5,
                drafted_tokens: 6,
                accepted_tokens: 4,
                ..NinferRequest::short("server-b", 1)
            }),
        ]);
        assert!(fs::metadata(log.path()).unwrap().len() >= previous_offset);

        let replacement = collector.poll().unwrap();

        assert_eq!(collector.server_instance_id.as_deref(), Some("server-b"));
        assert_eq!(replacement.totals.evaluated_prompt_tokens, Some(150));
        assert_eq!(replacement.totals.generated_tokens, Some(7));
        assert_eq!(replacement.totals.context_peak_tokens, Some(207));
        assert!(!replacement.stale);
        assert_eq!(
            collector.last_poll_io.verification_bytes,
            server_identity_bytes
        );
        assert!(collector.last_poll_io.total_bytes() <= NINFER_POLL_READ_BUDGET_BYTES);
    }

    #[test]
    fn ninfer_same_length_in_place_rewrite_with_identical_tail_resets_on_server_identity() {
        let log = TestNinferLog::new();
        let mut original_bytes = ninfer_records_bytes(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
        ]);
        original_bytes.extend(std::iter::repeat_n(b' ', NINFER_TAIL_GUARD_BYTES * 2));
        log.overwrite_raw(&original_bytes);
        #[cfg(unix)]
        let original_file_identity =
            NinferFileIdentity::from_metadata(&fs::metadata(log.path()).unwrap());

        let mut collector = NinferLogCollector::new(log.path());
        let original = collector.poll().unwrap();
        assert_eq!(original.totals.generated_tokens, Some(5));
        let server_identity_bytes = collector
            .server_identity_guard
            .as_ref()
            .unwrap()
            .bytes
            .len();

        let mut replacement_bytes = ninfer_records_bytes(&[
            ninfer_server_start("server-b"),
            ninfer_request_start("server-b", 1),
            ninfer_request_done(NinferRequest {
                prompt_tokens: 200,
                completion_tokens: 7,
                computed_prefill_tokens: 90,
                prefix_cache_hit_tokens: 10,
                prefill_seconds: 0.3,
                decode_seconds: 0.5,
                drafted_tokens: 6,
                accepted_tokens: 4,
                ..NinferRequest::short("server-b", 1)
            }),
        ]);
        replacement_bytes.extend(std::iter::repeat_n(b' ', NINFER_TAIL_GUARD_BYTES * 2));
        assert_eq!(replacement_bytes.len(), original_bytes.len());
        assert_eq!(
            &replacement_bytes[replacement_bytes.len() - NINFER_TAIL_GUARD_BYTES..],
            &original_bytes[original_bytes.len() - NINFER_TAIL_GUARD_BYTES..]
        );
        log.overwrite_raw(&replacement_bytes);
        #[cfg(unix)]
        assert_eq!(
            NinferFileIdentity::from_metadata(&fs::metadata(log.path()).unwrap()),
            original_file_identity
        );

        let replacement = collector.poll().unwrap();

        assert_eq!(collector.server_instance_id.as_deref(), Some("server-b"));
        assert_eq!(replacement.totals.evaluated_prompt_tokens, Some(90));
        assert_eq!(replacement.totals.generated_tokens, Some(7));
        assert_eq!(replacement.totals.context_peak_tokens, Some(207));
        assert!(!replacement.stale);
        assert_eq!(
            collector.last_poll_io.verification_bytes,
            server_identity_bytes
        );
        assert_eq!(
            collector.last_poll_io.total_bytes(),
            server_identity_bytes + replacement_bytes.len()
        );
        assert!(collector.last_poll_io.total_bytes() <= NINFER_POLL_READ_BUDGET_BYTES);
    }

    #[test]
    fn ninfer_duplicate_start_is_an_integrity_error() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_start("server-a", 1),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let snapshot = collector.poll().unwrap();

        assert_eq!(snapshot.current.processing_requests, Some(1));
        assert!(snapshot.stale);
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("invalid_ninfer_record")
        );
    }

    #[test]
    fn ninfer_terminal_before_start_is_rejected_without_counting_totals() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_done(NinferRequest::default()),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let snapshot = collector.poll().unwrap();

        assert_eq!(snapshot.totals.generated_tokens, None);
        assert_eq!(snapshot.current.processing_requests, Some(0));
        assert!(snapshot.stale);
    }

    #[test]
    fn ninfer_duplicate_done_is_rejected_without_double_counting() {
        let log = TestNinferLog::new();
        let done = ninfer_request_done(NinferRequest::default());
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            done.clone(),
            done,
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let snapshot = collector.poll().unwrap();

        assert_eq!(snapshot.totals.generated_tokens, Some(5));
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(80));
        assert!(snapshot.stale);
    }

    #[test]
    fn ninfer_duplicate_error_is_an_integrity_error() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_error("server-a", 1),
            ninfer_request_error("server-a", 1),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let snapshot = collector.poll().unwrap();

        assert_eq!(snapshot.current.processing_requests, Some(0));
        assert!(snapshot.stale);
    }

    #[test]
    fn ninfer_seen_request_ids_are_compacted_across_the_session() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_request_start("server-a", 1),
            ninfer_request_error("server-a", 1),
            ninfer_request_start("server-a", 3),
            ninfer_request_error("server-a", 3),
            ninfer_request_rejected("server-a", 2),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let snapshot = collector.poll().unwrap();

        assert!(!snapshot.stale);
        assert_eq!(collector.aggregate.seen_request_ids.runs().len(), 1);
    }

    #[test]
    fn ninfer_oversized_record_keeps_the_session_stale_after_later_valid_data() {
        let log = TestNinferLog::new();
        log.append_records(&[ninfer_server_start("server-a")]);
        log.append_raw(&vec![b'x'; NINFER_MAX_RECORD_BYTES + 1]);
        log.append_raw(b"\n");
        log.append_records(&[
            ninfer_request_start("server-a", 1),
            ninfer_request_done(NinferRequest::default()),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let mut snapshot = collector.poll().unwrap();
        while collector.offset < fs::metadata(log.path()).unwrap().len() {
            snapshot = collector.poll().unwrap();
        }

        assert_eq!(snapshot.totals.generated_tokens, Some(5));
        assert!(snapshot.stale);
        assert_eq!(
            snapshot.error.as_ref().map(|error| error.code()),
            Some("invalid_ninfer_record")
        );
    }

    #[test]
    fn ninfer_polled_clone_revision_rejects_out_of_order_application() {
        let log = TestNinferLog::new();
        log.append_records(&[ninfer_server_start("server-a")]);
        let mut current = NinferLogCollector::new(log.path());
        current.poll().unwrap();
        let base_revision = current.revision();

        let mut first = current.clone();
        let mut second = current.clone();
        log.append_records(&[ninfer_request_start("server-a", 1)]);
        first.poll().unwrap();
        log.append_records(&[ninfer_request_error("server-a", 1)]);
        second.poll().unwrap();

        assert_eq!(first.poll_base_revision(), Some(base_revision));
        assert_eq!(second.poll_base_revision(), Some(base_revision));
        assert_eq!(first.revision(), base_revision + 1);
        assert_eq!(second.revision(), base_revision + 1);
        assert!(current.can_apply_polled_clone(&first));

        current = first;
        assert!(!current.can_apply_polled_clone(&second));
    }

    #[test]
    fn ninfer_lifecycle_events_supersede_older_throughput_gauges() {
        let log = TestNinferLog::new();
        log.append_records(&[
            ninfer_server_start("server-a"),
            ninfer_throughput("server-a", [0, 0, 0, 2], (321.5, 64.25)),
        ]);
        let mut collector = NinferLogCollector::new(log.path());

        let throughput = collector.poll().unwrap();
        assert_eq!(throughput.current.processing_requests, Some(0));
        assert_eq!(throughput.current.queued_requests, Some(2));
        assert_eq!(throughput.current.prompt_tps, None);
        assert_eq!(throughput.current.decode_tps, None);
        assert_eq!(throughput.current.phase.as_deref(), Some("queued"));

        log.append_records(&[
            ninfer_request_start("server-a", 1),
            ninfer_request_start("server-a", 2),
        ]);
        let active = collector.poll().unwrap();
        assert_eq!(active.current.processing_requests, Some(2));
        assert_eq!(active.current.queued_requests, None);
        assert_eq!(active.current.prompt_tps, None);
        assert_eq!(active.current.decode_tps, None);
        assert_eq!(active.current.phase.as_deref(), Some("processing"));

        log.append_records(&[
            ninfer_request_done(NinferRequest {
                completion_tokens: 1,
                computed_prefill_tokens: 8,
                prefix_cache_hit_tokens: 2,
                decode_seconds: 0.0,
                ..NinferRequest::short("server-a", 1)
            }),
            ninfer_request_error("server-a", 2),
        ]);
        let complete = collector.poll().unwrap();
        assert_eq!(complete.current.processing_requests, Some(0));
        assert_eq!(complete.current.queued_requests, None);
        assert_eq!(complete.current.prompt_tps, None);
        assert_eq!(complete.current.decode_tps, None);
        assert_eq!(complete.current.phase.as_deref(), Some("idle"));
    }

    fn ninfer_base(server_instance_id: &str, event: &str) -> serde_json::Value {
        serde_json::json!({
            "artifact_type": "ninfer_serve_request_log",
            "schema_version": 20,
            "timestamp_unix_ms": 1,
            "server_instance_id": server_instance_id,
            "event": event,
        })
    }

    pub(super) fn ninfer_server_start(server_instance_id: &str) -> serde_json::Value {
        ninfer_base(server_instance_id, "server_start")
    }

    fn ninfer_request_start(server_instance_id: &str, request_id: u64) -> serde_json::Value {
        let mut record = ninfer_base(server_instance_id, "request_start");
        record["request"] = serde_json::json!({ "request_id": request_id });
        record
    }

    fn ninfer_request_error(server_instance_id: &str, request_id: u64) -> serde_json::Value {
        let mut record = ninfer_base(server_instance_id, "request_error");
        record["request"] = serde_json::json!({ "request_id": request_id });
        record
    }

    fn ninfer_request_rejected(server_instance_id: &str, request_id: u64) -> serde_json::Value {
        let mut record = ninfer_base(server_instance_id, "request_rejected");
        record["request"] = serde_json::json!({ "request_id": request_id });
        record
    }

    /// The fields of a `request_done` record. The default is a request that reused part of its
    /// prompt from the cache and drafted tokens; [`NinferRequest::short`] is one that did
    /// neither. A test names only the fields its assertions depend on.
    #[derive(Clone, Copy)]
    struct NinferRequest<'a> {
        server: &'a str,
        id: u64,
        prompt_tokens: u64,
        completion_tokens: u64,
        computed_prefill_tokens: u64,
        prefix_cache_hit_tokens: u64,
        prefill_seconds: f64,
        decode_seconds: f64,
        drafted_tokens: u64,
        accepted_tokens: u64,
    }

    impl Default for NinferRequest<'_> {
        fn default() -> Self {
            Self {
                server: "server-a",
                id: 1,
                prompt_tokens: 100,
                completion_tokens: 5,
                computed_prefill_tokens: 80,
                prefix_cache_hit_tokens: 20,
                prefill_seconds: 0.2,
                decode_seconds: 0.4,
                drafted_tokens: 4,
                accepted_tokens: 2,
            }
        }
    }

    impl<'a> NinferRequest<'a> {
        /// A request of 10 prompt tokens that computed all of them, with nothing cached and
        /// nothing drafted.
        fn short(server: &'a str, id: u64) -> Self {
            Self {
                server,
                id,
                prompt_tokens: 10,
                completion_tokens: 5,
                computed_prefill_tokens: 10,
                prefix_cache_hit_tokens: 0,
                prefill_seconds: 0.1,
                decode_seconds: 0.2,
                drafted_tokens: 0,
                accepted_tokens: 0,
            }
        }
    }

    fn ninfer_request_done(request: NinferRequest<'_>) -> serde_json::Value {
        let NinferRequest {
            server: server_instance_id,
            id: request_id,
            prompt_tokens,
            completion_tokens,
            computed_prefill_tokens,
            prefix_cache_hit_tokens,
            prefill_seconds,
            decode_seconds,
            drafted_tokens,
            accepted_tokens,
        } = request;
        let mut record = ninfer_base(server_instance_id, "request_done");
        record["request"] = serde_json::json!({ "request_id": request_id });
        record["result"] = serde_json::json!({
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "computed_prefill_tokens": computed_prefill_tokens,
            "prefix_cache_hit_tokens": prefix_cache_hit_tokens,
        });
        record["timings_seconds"] = serde_json::json!({
            "prefill": prefill_seconds,
            "decode": decode_seconds,
        });
        record["speculative"] = serde_json::json!({
            "drafted_tokens": drafted_tokens,
            "accepted_tokens": accepted_tokens,
        });
        record
    }

    /// A `throughput` record. `scheduler` is the counts of running, prefilling, decode-ready and
    /// waiting requests, `rates` the prefill and decode rates in tokens per second.
    pub(super) fn ninfer_throughput(
        server_instance_id: &str,
        scheduler: [u64; 4],
        rates: (f64, f64),
    ) -> serde_json::Value {
        let [running, prefilling, decode_ready, waiting] = scheduler;
        let (prefill_tps, decode_tps) = rates;
        let mut record = ninfer_base(server_instance_id, "throughput");
        record["scheduler"] = serde_json::json!({
            "running": running,
            "prefilling": prefilling,
            "decode_ready": decode_ready,
            "waiting": waiting,
        });
        record["throughput_tokens_per_second"] = serde_json::json!({
            "prefill": prefill_tps,
            "decode": decode_tps,
        });
        record
    }

    fn ninfer_records_bytes(records: &[serde_json::Value]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for record in records {
            serde_json::to_writer(&mut bytes, record).unwrap();
            bytes.push(b'\n');
        }
        bytes
    }

    pub(super) struct TestNinferLog {
        // Owns the directory the log lives in; it is removed with the log.
        _directory: crate::testkit::TempDir,
        path: PathBuf,
    }

    impl TestNinferLog {
        pub(super) fn new() -> Self {
            let directory = crate::testkit::TempDir::new("performance-ninfer");
            let path = directory.write("ninfer.jsonl", []);
            Self {
                _directory: directory,
                path,
            }
        }

        pub(super) fn path(&self) -> &Path {
            &self.path
        }

        pub(super) fn append_records(&self, records: &[serde_json::Value]) {
            let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
            for record in records {
                serde_json::to_writer(&mut file, record).unwrap();
                file.write_all(b"\n").unwrap();
            }
            file.flush().unwrap();
        }

        fn overwrite_records(&self, records: &[serde_json::Value]) {
            let mut file = fs::File::create(&self.path).unwrap();
            for record in records {
                serde_json::to_writer(&mut file, record).unwrap();
                file.write_all(b"\n").unwrap();
            }
            file.flush().unwrap();
        }

        fn overwrite_raw(&self, bytes: &[u8]) {
            let mut file = fs::File::create(&self.path).unwrap();
            file.write_all(bytes).unwrap();
            file.flush().unwrap();
        }

        fn append_raw(&self, bytes: &[u8]) {
            let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
            file.write_all(bytes).unwrap();
            file.flush().unwrap();
        }
    }

    #[test]
    fn freetoken_stats_reports_live_rates_and_token_totals() {
        // Verbatim shape from a live FreeToken /v1/stats.
        let snapshot = parse_freetoken_stats(
            r#"{"instance_id":"x","model":{"id":"inference-brain","ctx":131072},
                "throughput":{"decode_tps":41.5,"prefill_tps":7912.0},
                "requests":{"active":1,"completed":3,"p95_ms":70610,"ttft_mean_ms":31540,
                            "prompt_tokens_total":147729,"completion_tokens_total":1565},
                "kv":{"used_pages":10,"total_pages":4096}}"#,
        )
        .expect("live stats must parse");
        assert!(snapshot.available);
        assert_eq!(snapshot.source, FREETOKEN_STATS_SOURCE);
        assert_eq!(snapshot.current.prompt_tps, Some(7912.0));
        assert_eq!(snapshot.current.decode_tps, Some(41.5));
        assert_eq!(snapshot.current.processing_requests, Some(1));
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(147_729));
        assert_eq!(snapshot.totals.generated_tokens, Some(1_565));
        // This shape (no timing patch) publishes no cumulative prompt/decode seconds, so a session average
        // would have to be invented. It stays absent instead.
        assert_eq!(snapshot.averages.prompt_tps, None);
        assert_eq!(snapshot.averages.decode_tps, None);
    }

    #[test]
    fn freetoken_stats_timing_totals_feed_session_totals_and_averages() {
        // Shape from a FreeToken build that publishes cumulative timing on /v1/stats.
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":0.0,"prefill_tps":0.0},
                "requests":{"active":0,"completed":2,"p95_ms":21000,"ttft_mean_ms":750,
                            "prompt_tokens_total":10000,"completion_tokens_total":905,
                            "cached_prompt_tokens_total":4000,"decode_tokens_total":900,
                            "prefill_tokens_total":6000,"prefill_cached_tokens_total":4000,
                            "prefill_seconds_total":1.5,"decode_seconds_total":20.0}}"#,
        )
        .expect("timed stats must parse");
        // Cache hits were not computed, so they are not evaluated prompt work.
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(6_000));
        assert_eq!(snapshot.totals.cached_prompt_tokens, Some(4_000));
        assert_eq!(snapshot.totals.generated_tokens, Some(905));
        assert_eq!(snapshot.totals.decode_work_tokens, Some(900));
        assert_eq!(snapshot.totals.prompt_seconds, Some(1.5));
        assert_eq!(snapshot.totals.decode_seconds, Some(20.0));
        assert_eq!(snapshot.averages.prompt_tps, Some(6_000.0 / 1.5));
        assert_eq!(snapshot.averages.decode_tps, Some(900.0 / 20.0));
        assert_eq!(
            snapshot.averages.cache_reuse_ratio,
            Some(4_000.0 / 10_000.0)
        );
    }

    #[test]
    fn freetoken_stats_original_timing_patch_excludes_unpaired_prefill_history() {
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":12.0,"prefill_tps":0.0},
                "requests":{"active":1,"prompt_tokens_total":1000,
                            "cached_prompt_tokens_total":200,"completion_tokens_total":21,
                            "prefill_seconds_total":1.0,"decode_tokens_total":20,
                            "decode_seconds_total":2.0}}"#,
        )
        .expect("the original timing patch remains compatible");
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(800));
        assert_eq!(snapshot.totals.cached_prompt_tokens, Some(200));
        assert_eq!(snapshot.totals.prompt_seconds, None);
        assert_eq!(snapshot.averages.prompt_tps, None);
        assert_eq!(snapshot.averages.decode_tps, Some(10.0));
    }

    #[test]
    fn freetoken_stats_prefill_cache_reuse_excludes_pending_requests() {
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":0.0,"prefill_tps":0.0},
                "requests":{"active":1,"prompt_tokens_total":1100,
                            "cached_prompt_tokens_total":100,
                            "prefill_tokens_total":100,"prefill_cached_tokens_total":0,
                            "prefill_seconds_total":1.0}}"#,
        )
        .unwrap();
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(100));
        assert_eq!(snapshot.totals.cached_prompt_tokens, Some(0));
        assert_eq!(snapshot.averages.cache_reuse_ratio, Some(0.0));
        assert_eq!(snapshot.averages.prompt_tps, Some(100.0));
    }

    #[test]
    fn freetoken_stats_without_timing_totals_leave_history_inputs_absent() {
        // An older FreeToken publishes no seconds; nothing may be inferred for history.
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":12.0,"prefill_tps":0.0},
                "requests":{"active":1,"prompt_tokens_total":500,"completion_tokens_total":40}}"#,
        )
        .expect("untimed stats must parse");
        assert_eq!(snapshot.totals.evaluated_prompt_tokens, Some(500));
        assert_eq!(snapshot.totals.prompt_seconds, None);
        assert_eq!(snapshot.totals.decode_seconds, None);
        assert_eq!(snapshot.totals.decode_work_tokens, None);
        assert_eq!(snapshot.averages.decode_tps, None);
    }

    #[test]
    fn freetoken_stats_accepts_an_idle_server_reporting_zero_rates() {
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":0.0,"prefill_tps":0.0},
                "requests":{"active":0,"completed":0,"prompt_tokens_total":0,
                            "completion_tokens_total":0}}"#,
        )
        .expect("an idle server is still reporting");
        assert!(snapshot.available, "idle is not the same as unavailable");
        assert_eq!(snapshot.current.prompt_tps, Some(0.0));
        assert_eq!(snapshot.current.decode_tps, Some(0.0));
    }

    #[test]
    fn freetoken_stats_rejects_a_body_that_is_not_its_stats() {
        // A different server answering on the port must not be read as zero throughput.
        assert!(parse_freetoken_stats("not json").is_err());
        assert!(parse_freetoken_stats(r#"{"detail":"Not Found"}"#).is_err());
    }

    #[test]
    fn freetoken_stats_ignores_nonsense_rates_rather_than_reporting_them() {
        let snapshot = parse_freetoken_stats(
            r#"{"throughput":{"decode_tps":-3.0,"prefill_tps":null},"requests":{"active":0}}"#,
        )
        .expect("the objects are present");
        assert_eq!(
            snapshot.current.decode_tps, None,
            "negative rate is not a rate"
        );
        assert_eq!(snapshot.current.prompt_tps, None);
    }

    mod recent_requests_tests {
        use super::*;
        use serde_json::json;

        fn record(ended_ms: u64) -> RequestRecord {
            RequestRecord {
                request_id: None,
                ended_ms,
                prompt_tokens: 1,
                cached_tokens: 0,
                output_tokens: 1,
                ttft_ms: None,
                prompt_ms: None,
                decode_tps: None,
                duration_ms: 1,
                approximate: false,
            }
        }

        fn at(mut record: serde_json::Value, timestamp_unix_ms: u64) -> serde_json::Value {
            record["timestamp_unix_ms"] = json!(timestamp_unix_ms);
            record
        }

        fn ninfer_session(log: &TestNinferLog) -> PerformanceSession {
            PreparedPerformanceSession::ninfer_request_log(log.path()).bind(
                PerformanceSessionIdentity {
                    model: "model".into(),
                    pid: Pid::from(42),
                    port: Port::from(8081),
                    lifecycle_generation: Generation::from(7),
                    started_at: Instant::now(),
                },
            )
        }

        fn freetoken_session() -> PerformanceSession {
            PreparedPerformanceSession::polled(TelemetryStrategy::FreeTokenStats)
                .unwrap()
                .bind(PerformanceSessionIdentity {
                    model: "model".into(),
                    pid: Pid::from(42),
                    port: Port::from(8081),
                    lifecycle_generation: Generation::from(7),
                    started_at: Instant::now(),
                })
        }

        /// Applies one `/v1/stats` reading and returns the snapshot it produced.
        fn apply_freetoken(session: &mut PerformanceSession, body: &str) -> PerformanceSnapshot {
            let observation = session
                .begin_observation()
                .observe(|_, _| Ok(body.to_owned()));
            assert!(session.apply_observation(observation));
            session.snapshot(Instant::now())
        }

        /// The counters a FreeToken `/v1/stats` body reports.
        #[derive(Clone, Copy)]
        struct FreeTokenCounts {
            completed: u64,
            evaluated: u64,
            cached: u64,
            generated: u64,
            decode_tokens: u64,
        }

        fn freetoken_stats_body(counts: FreeTokenCounts, seconds: (f64, f64)) -> String {
            let FreeTokenCounts {
                completed,
                evaluated,
                cached,
                generated,
                decode_tokens,
            } = counts;
            json!({
                "throughput": {"decode_tps": 0.0, "prefill_tps": 0.0},
                "requests": {
                    "active": 0,
                    "completed": completed,
                    "ttft_mean_ms": 800,
                    "prompt_tokens_total": evaluated + cached,
                    "cached_prompt_tokens_total": cached,
                    "completion_tokens_total": generated,
                    "decode_tokens_total": decode_tokens,
                    "prefill_tokens_total": evaluated,
                    "prefill_cached_tokens_total": cached,
                    "prefill_seconds_total": seconds.0,
                    "decode_seconds_total": seconds.1,
                }
            })
            .to_string()
        }

        #[test]
        fn ninfer_request_done_pushes_an_exact_record() {
            let log = TestNinferLog::new();
            log.append_records(&[
                ninfer_server_start("s"),
                at(ninfer_request_start("s", 1), 1_000),
                at(
                    ninfer_request_done(NinferRequest {
                        prompt_tokens: 80_942,
                        completion_tokens: 1_205,
                        computed_prefill_tokens: 17_942,
                        prefix_cache_hit_tokens: 63_000,
                        prefill_seconds: 5.8,
                        decode_seconds: 4.2,
                        ..NinferRequest::short("s", 1)
                    }),
                    11_100,
                ),
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            let [record] = snapshot.recent_requests.as_slice() else {
                panic!("one finished request: {:?}", snapshot.recent_requests);
            };
            assert_eq!(record.ended_ms, 11_100);
            assert_eq!(record.prompt_tokens, 80_942);
            assert_eq!(record.cached_tokens, 63_000);
            assert_eq!(record.output_tokens, 1_205);
            assert_eq!(record.ttft_ms, Some(5_800));
            assert_eq!(record.duration_ms, 10_100);
            let tps = record.decode_tps.expect("decode rate");
            assert!((tps - 1_204.0 / 4.2).abs() < 1e-9, "{tps}");
            assert!((tps - 286.7).abs() < 0.05, "{tps}");
            assert!(!record.approximate);
        }

        /// The prefill the log times for one request is that request's own prompt-read time.
        #[test]
        fn the_ninfer_record_carries_its_own_prefill_time() {
            let log = TestNinferLog::new();
            log.append_records(&[
                ninfer_server_start("s"),
                at(ninfer_request_start("s", 1), 1_000),
                at(
                    ninfer_request_done(NinferRequest {
                        prompt_tokens: 80_942,
                        completion_tokens: 1_205,
                        computed_prefill_tokens: 17_942,
                        prefix_cache_hit_tokens: 63_000,
                        prefill_seconds: 5.8,
                        decode_seconds: 4.2,
                        ..NinferRequest::short("s", 1)
                    }),
                    11_100,
                ),
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            let [record] = snapshot.recent_requests.as_slice() else {
                panic!("one finished request: {:?}", snapshot.recent_requests);
            };
            assert_eq!(
                record.prompt_ms,
                Some(5_800.0),
                "5.8 s of prefill, in milliseconds"
            );
            // 17,942 tokens were read anew in that time: what a prefill speed divides them by.
            assert_eq!(
                record.prompt_tokens - record.cached_tokens,
                17_942,
                "the new part of the prompt"
            );
        }

        #[test]
        fn ninfer_records_are_served_newest_first() {
            let log = TestNinferLog::new();
            let mut records = vec![ninfer_server_start("s")];
            for id in 1..=3 {
                records.push(at(ninfer_request_start("s", id), id * 1_000));
                records.push(at(
                    ninfer_request_done(NinferRequest::short("s", id)),
                    id * 1_000 + 500,
                ));
            }
            log.append_records(&records);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            let ended: Vec<u64> = snapshot
                .recent_requests
                .iter()
                .map(|record| record.ended_ms)
                .collect();
            assert_eq!(ended, [3_500, 2_500, 1_500]);
            let served = serde_json::to_value(&snapshot).unwrap();
            assert_eq!(served["recent_requests"][0]["ended_ms"], 3_500);
        }

        #[test]
        fn ninfer_duration_and_rate_fall_back_when_the_log_cannot_supply_them() {
            let log = TestNinferLog::new();
            let mut unstamped_start = ninfer_request_start("s", 1);
            unstamped_start
                .as_object_mut()
                .unwrap()
                .remove("timestamp_unix_ms");
            log.append_records(&[
                ninfer_server_start("s"),
                unstamped_start,
                at(
                    ninfer_request_done(NinferRequest {
                        completion_tokens: 1,
                        prefill_seconds: 1.5,
                        decode_seconds: 3.0,
                        ..NinferRequest::short("s", 1)
                    }),
                    9_000,
                ),
                // A clock that ran backwards between the two records.
                at(ninfer_request_start("s", 2), 20_000),
                at(
                    ninfer_request_done(NinferRequest {
                        completion_tokens: 4,
                        prefill_seconds: 1.0,
                        decode_seconds: 0.0,
                        ..NinferRequest::short("s", 2)
                    }),
                    19_000,
                ),
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            let [second, first] = snapshot.recent_requests.as_slice() else {
                panic!("two finished requests: {:?}", snapshot.recent_requests);
            };
            assert_eq!(first.duration_ms, 4_500, "prefill + decode seconds");
            assert_eq!(first.decode_tps, None, "one token has no decode work");
            assert_eq!(second.duration_ms, 1_000);
            assert_eq!(second.decode_tps, None, "no decode time");
        }

        #[test]
        fn ninfer_prefers_the_logged_first_token_and_total_times() {
            let log = TestNinferLog::new();
            let with_timings = |mut done: serde_json::Value, ttft: f64, total: f64| {
                done["timings_seconds"]["ttft"] = json!(ttft);
                done["timings_seconds"]["total"] = json!(total);
                done
            };
            let mut unstamped_start = ninfer_request_start("s", 2);
            unstamped_start
                .as_object_mut()
                .unwrap()
                .remove("timestamp_unix_ms");
            log.append_records(&[
                ninfer_server_start("s"),
                at(ninfer_request_start("s", 1), 1_000),
                at(
                    with_timings(
                        ninfer_request_done(NinferRequest {
                            prompt_tokens: 691,
                            completion_tokens: 199,
                            computed_prefill_tokens: 691,
                            prefill_seconds: 0.061,
                            decode_seconds: 0.762,
                            ..NinferRequest::short("s", 1)
                        }),
                        0.066,
                        0.972,
                    ),
                    2_000,
                ),
                // No start stamp: the duration is the logged total, not prefill + decode.
                unstamped_start,
                at(
                    with_timings(
                        ninfer_request_done(NinferRequest {
                            prompt_tokens: 691,
                            completion_tokens: 257,
                            computed_prefill_tokens: 691,
                            prefill_seconds: 0.061,
                            decode_seconds: 0.762,
                            ..NinferRequest::short("s", 2)
                        }),
                        0.066,
                        1.086,
                    ),
                    3_000,
                ),
                // Nothing was generated, so there was no first token either.
                at(ninfer_request_start("s", 3), 4_000),
                at(
                    with_timings(
                        ninfer_request_done(NinferRequest {
                            prompt_tokens: 691,
                            completion_tokens: 0,
                            computed_prefill_tokens: 691,
                            prefill_seconds: 0.061,
                            decode_seconds: 0.0,
                            ..NinferRequest::short("s", 3)
                        }),
                        0.066,
                        0.07,
                    ),
                    4_100,
                ),
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            let [none_generated, unstamped, stamped] = snapshot.recent_requests.as_slice() else {
                panic!("three finished requests: {:?}", snapshot.recent_requests);
            };
            assert_eq!(stamped.ttft_ms, Some(66), "ttft, not the 61 ms prefill");
            assert_eq!(stamped.duration_ms, 1_000, "the log's own timestamps win");
            assert_eq!(
                unstamped.duration_ms, 1_086,
                "total, not 823 ms of prefill + decode"
            );
            assert_eq!(none_generated.ttft_ms, None);
            assert_eq!(none_generated.decode_tps, None);
        }

        #[test]
        fn ninfer_failures_and_unstamped_completions_leave_no_record() {
            let log = TestNinferLog::new();
            let mut unstamped_done = ninfer_request_done(NinferRequest::short("s", 3));
            unstamped_done
                .as_object_mut()
                .unwrap()
                .remove("timestamp_unix_ms");
            log.append_records(&[
                ninfer_server_start("s"),
                ninfer_request_start("s", 1),
                ninfer_request_error("s", 1),
                ninfer_request_rejected("s", 2),
                ninfer_request_start("s", 3),
                unstamped_done,
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();

            assert!(snapshot.recent_requests.is_empty());
            assert_eq!(snapshot.totals.generated_tokens, Some(5), "still counted");
        }

        #[test]
        fn ninfer_electricity_records_include_failed_and_unstamped_requests() {
            let log = TestNinferLog::new();
            let mut unstamped = ninfer_request_done(NinferRequest::short("s", 3));
            unstamped
                .as_object_mut()
                .unwrap()
                .remove("timestamp_unix_ms");
            log.append_records(&[
                ninfer_server_start("s"),
                at(ninfer_request_start("s", 1), 1_000),
                at(ninfer_request_error("s", 1), 2_500),
                at(ninfer_request_start("s", 3), 3_000),
                unstamped,
            ]);
            let snapshot = NinferLogCollector::new(log.path()).poll().unwrap();
            assert!(
                snapshot.recent_requests.is_empty(),
                "RECENT keeps its existing semantics"
            );
            let served = serde_json::to_value(snapshot).unwrap();
            let records = served["energy_requests"]
                .as_array()
                .expect("electricity evidence");
            assert_eq!(records.len(), 2);
            let failed = records
                .iter()
                .find(|record| record["request_id"] == "s:1")
                .unwrap();
            assert_eq!(failed["output_tokens"], 0);
            assert_eq!(failed["duration_ms"], 1_500);
            assert_eq!(failed["ended_ms"], 2_500);
            let unknown = records
                .iter()
                .find(|record| record["request_id"] == "s:3")
                .unwrap();
            assert_eq!(unknown["output_tokens"], 5);
            assert_eq!(unknown["ended_ms"], 0);
            assert_eq!(
                unknown["duration_ms"], 0,
                "never invent a timestamp for coverage"
            );
        }

        #[test]
        fn ninfer_electricity_handoff_keeps_bursts_and_reports_dropped_evidence() {
            let log = TestNinferLog::new();
            let mut records = vec![ninfer_server_start("s")];
            for id in 1..=64 {
                records.push(at(ninfer_request_start("s", id), id * 1_000));
                records.push(at(ninfer_request_error("s", id), id * 1_000 + 500));
            }
            log.append_records(&records);
            let mut collector = NinferLogCollector::new(log.path());
            let served = serde_json::to_value(collector.poll().unwrap()).unwrap();
            assert_eq!(served["energy_requests"].as_array().unwrap().len(), 64);
            assert_eq!(served["finished_requests"], 64);
            let mut more = Vec::new();
            for id in 65..=400 {
                more.push(at(ninfer_request_start("s", id), id * 1_000));
                more.push(at(ninfer_request_error("s", id), id * 1_000 + 500));
            }
            log.append_records(&more);
            let served = serde_json::to_value(collector.poll().unwrap()).unwrap();
            assert_eq!(
                served["finished_requests"], 400,
                "zero-output failures remain visible to coverage"
            );
            assert!(
                served["energy_requests"].as_array().unwrap().len() <= 256,
                "handoff stays bounded"
            );
        }

        #[test]
        fn a_rewritten_ninfer_log_restarts_the_ring() {
            let log = TestNinferLog::new();
            let request = |server: &str, id: u64, ended: u64| {
                [
                    at(ninfer_request_start(server, id), ended - 100),
                    at(ninfer_request_done(NinferRequest::short(server, id)), ended),
                ]
            };
            let mut before = vec![ninfer_server_start("old")];
            before.extend(request("old", 1, 1_000));
            log.append_records(&before);
            let mut collector = NinferLogCollector::new(log.path());
            assert_eq!(collector.poll().unwrap().recent_requests.len(), 1);

            let mut after = vec![ninfer_server_start("new")];
            after.extend(request("new", 1, 5_000));
            after.extend(request("new", 2, 6_000));
            log.overwrite_records(&after);
            let ended: Vec<u64> = collector
                .poll()
                .unwrap()
                .recent_requests
                .iter()
                .map(|record| record.ended_ms)
                .collect();
            assert_eq!(ended, [6_000, 5_000], "nothing left of the old server");
        }

        #[test]
        fn a_late_ninfer_poll_does_not_push_its_records_twice() {
            let log = TestNinferLog::new();
            log.append_records(&[
                ninfer_server_start("s"),
                at(ninfer_request_start("s", 1), 1_000),
                at(ninfer_request_done(NinferRequest::short("s", 1)), 1_500),
            ]);
            let mut session = ninfer_session(&log);
            let never_fetched = |_: Port, _: &'static str| -> Result<String, PerformanceError> {
                unreachable!("NInfer reads its log, not the backend")
            };
            let first = session.begin_observation().observe(never_fetched);
            let second = session.begin_observation().observe(never_fetched);

            assert!(session.apply_observation(second));
            assert!(!session.apply_observation(first), "stale ticket");
            assert_eq!(session.snapshot(Instant::now()).recent_requests.len(), 1);
        }

        #[test]
        fn ring_keeps_the_newest_32_newest_first() {
            let mut ring = RecentRequests::default();
            assert!(ring.newest_first().is_empty());
            for ended_ms in 1..=40 {
                ring.push(record(ended_ms));
            }
            let ended: Vec<u64> = ring
                .newest_first()
                .iter()
                .map(|record| record.ended_ms)
                .collect();
            assert_eq!(ended, (9..=40).rev().collect::<Vec<u64>>());
            assert_eq!(ended.len(), 32);
        }

        #[test]
        fn freetoken_completed_bump_pushes_an_approximate_record() {
            let mut session = freetoken_session();
            let baseline = freetoken_stats_body(
                FreeTokenCounts {
                    completed: 2,
                    evaluated: 6_000,
                    cached: 4_000,
                    generated: 905,
                    decode_tokens: 900,
                },
                (1.5, 20.0),
            );
            assert!(
                apply_freetoken(&mut session, &baseline)
                    .recent_requests
                    .is_empty(),
                "the first reading has nothing to compare with"
            );
            let before = crate::clock::unix_ms();
            // Two more requests: 6000 prompt tokens (2000 of them cached), 600
            // generated tokens, 1 s of prefill and 4 s of decode between them.
            let snapshot = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 4,
                        evaluated: 10_000,
                        cached: 6_000,
                        generated: 1_505,
                        decode_tokens: 1_498,
                    },
                    (2.5, 24.0),
                ),
            );
            let after = crate::clock::unix_ms();

            let [record] = snapshot.recent_requests.as_slice() else {
                panic!("one record per bump: {:?}", snapshot.recent_requests);
            };
            assert!(record.approximate);
            assert_eq!(record.prompt_tokens, 3_000);
            assert_eq!(record.cached_tokens, 1_000);
            assert_eq!(record.output_tokens, 300);
            assert_eq!(record.ttft_ms, Some(800), "the reported mean");
            assert_eq!(record.decode_tps, Some(598.0 / 4.0));
            assert_eq!(record.duration_ms, 2_500);
            assert!((before..=after).contains(&record.ended_ms));

            // No completion since: the same record, not another one.
            let idle = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 4,
                        evaluated: 10_000,
                        cached: 6_000,
                        generated: 1_505,
                        decode_tokens: 1_498,
                    },
                    (2.5, 24.0),
                ),
            );
            assert_eq!(idle.recent_requests, snapshot.recent_requests);
        }

        /// The prefill seconds the counters moved are spread over the requests completed, as
        /// every other figure of this approximate record is.
        #[test]
        fn the_freetoken_record_divides_its_prefill_seconds_over_the_requests() {
            let mut session = freetoken_session();
            let baseline = freetoken_stats_body(
                FreeTokenCounts {
                    completed: 2,
                    evaluated: 6_000,
                    cached: 4_000,
                    generated: 905,
                    decode_tokens: 900,
                },
                (1.5, 20.0),
            );
            apply_freetoken(&mut session, &baseline);
            let snapshot = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 4,
                        evaluated: 10_000,
                        cached: 6_000,
                        generated: 1_505,
                        decode_tokens: 1_498,
                    },
                    (2.5, 24.0),
                ),
            );

            let [record] = snapshot.recent_requests.as_slice() else {
                panic!("one record per bump: {:?}", snapshot.recent_requests);
            };
            assert_eq!(
                record.prompt_ms,
                Some(500.0),
                "1 s of prefill over the two completed requests"
            );
        }

        #[test]
        fn freetoken_record_covers_the_whole_request_across_several_readings() {
            let mut session = freetoken_session();
            apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 2,
                        evaluated: 6_000,
                        cached: 4_000,
                        generated: 905,
                        decode_tokens: 900,
                    },
                    (1.5, 20.0),
                ),
            );
            // One request: 2 s of prefill (counted at its first output), then
            // 6 s of decode at 100 t/s, seen by a reading every ~2 s. Only the
            // last reading moves `completed`.
            for body in [
                freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 2,
                        evaluated: 6_800,
                        cached: 4_200,
                        generated: 906,
                        decode_tokens: 900,
                    },
                    (3.5, 20.0),
                ),
                freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 2,
                        evaluated: 6_800,
                        cached: 4_200,
                        generated: 1_056,
                        decode_tokens: 1_050,
                    },
                    (3.5, 22.0),
                ),
            ] {
                let snapshot = apply_freetoken(&mut session, &body);
                assert!(snapshot.recent_requests.is_empty(), "still running");
            }
            let snapshot = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 3,
                        evaluated: 6_800,
                        cached: 4_200,
                        generated: 1_506,
                        decode_tokens: 1_500,
                    },
                    (3.5, 26.0),
                ),
            );

            let [record] = snapshot.recent_requests.as_slice() else {
                panic!("one record for one request: {:?}", snapshot.recent_requests);
            };
            assert_eq!(record.prompt_tokens, 1_000, "800 computed + 200 cached");
            assert_eq!(record.cached_tokens, 200);
            assert_eq!(
                record.output_tokens, 601,
                "all of it, not the last reading's"
            );
            assert_eq!(record.duration_ms, 8_000, "2 s prefill + 6 s decode");
            assert_eq!(record.decode_tps, Some(600.0 / 6.0));
        }

        #[test]
        fn freetoken_records_need_a_rise_in_completions_and_a_timing_report() {
            let mut session = freetoken_session();
            apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 5,
                        evaluated: 6_000,
                        cached: 4_000,
                        generated: 905,
                        decode_tokens: 900,
                    },
                    (1.5, 20.0),
                ),
            );
            // A counter that went backwards, e.g. after FreeToken restarted its
            // statistics, is a new baseline rather than a request.
            let restarted = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 1,
                        evaluated: 100,
                        cached: 0,
                        generated: 10,
                        decode_tokens: 9,
                    },
                    (0.1, 0.5),
                ),
            );
            assert!(restarted.recent_requests.is_empty());
            let next = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 2,
                        evaluated: 200,
                        cached: 0,
                        generated: 20,
                        decode_tokens: 18,
                    },
                    (0.2, 1.0),
                ),
            );
            assert_eq!(
                next.recent_requests.len(),
                1,
                "measured from the new baseline"
            );
            assert_eq!(next.recent_requests[0].prompt_tokens, 100);

            // The same holds when only the token counters restart.
            apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 2,
                        evaluated: 50,
                        cached: 0,
                        generated: 5,
                        decode_tokens: 4,
                    },
                    (0.05, 0.25),
                ),
            );
            let after_restart = apply_freetoken(
                &mut session,
                &freetoken_stats_body(
                    FreeTokenCounts {
                        completed: 3,
                        evaluated: 90,
                        cached: 0,
                        generated: 15,
                        decode_tokens: 13,
                    },
                    (0.09, 0.75),
                ),
            );
            assert_eq!(after_restart.recent_requests.len(), 2);
            assert_eq!(after_restart.recent_requests[0].prompt_tokens, 40);

            // Builds without the timing patch report no seconds: no duration to show.
            let mut untimed = freetoken_session();
            let body = |completed: u64, prompt: u64| {
                json!({
                    "throughput": {"decode_tps": 12.0, "prefill_tps": 0.0},
                    "requests": {
                        "active": 0, "completed": completed, "ttft_mean_ms": 31_540,
                        "prompt_tokens_total": prompt, "completion_tokens_total": prompt / 10,
                    }
                })
                .to_string()
            };
            apply_freetoken(&mut untimed, &body(3, 1_000));
            let snapshot = apply_freetoken(&mut untimed, &body(4, 2_000));
            assert!(snapshot.recent_requests.is_empty());
        }

        #[test]
        fn served_records_round_the_decode_rate_to_a_tenth() {
            let mut precise = record(1);
            precise.decode_tps = Some(1_204.0 / 4.2);
            let served = serde_json::to_value(&precise).unwrap();
            assert_eq!(served["decode_tps"], 286.7);
            assert_eq!(
                served["duration_ms"], 1,
                "other fields are served as they are"
            );
            assert!(serde_json::to_value(record(1)).unwrap()["decode_tps"].is_null());
            assert_eq!(
                precise.decode_tps,
                Some(1_204.0 / 4.2),
                "in memory it stays exact"
            );
        }

        #[test]
        fn recent_requests_absent_when_empty() {
            let snapshot = parse_llama_metrics("llamacpp:tokens_predicted_total 10\n").unwrap();
            let served = serde_json::to_value(&snapshot).unwrap();
            assert!(
                served.get("recent_requests").is_none(),
                "no key while nothing has finished: {served}"
            );

            let mut with_one = snapshot;
            with_one.recent_requests = vec![record(7)];
            let served = serde_json::to_value(&with_one).unwrap();
            assert_eq!(served["recent_requests"][0]["ended_ms"], 7);
            assert!(served["recent_requests"][0]["ttft_ms"].is_null());
        }
    }

    mod strata {
        use super::*;
        use serde_json::json;

        /// The fields of a live Strata `/metrics` (v0.1.31) that the parser reads, verbatim
        /// from a running server; `live` and `requests` are swapped per test.
        #[allow(clippy::needless_pass_by_value)] // why: every caller passes `json!` literals
        fn body(live: serde_json::Value, requests: serde_json::Value) -> String {
            json!({
                "engine": {"model": "inference-brain", "max_context": 262144, "version": "0.1.31"},
                "live": live,
                "requests": requests,
                "requests_kept": 21,
                "totals": {
                    "since": 1790926079.4421434, "requests": 21, "prompt_tokens": 1301891,
                    "reused": 1240763, "output_tokens": 18630,
                    "prompt_ms": 16730.799999999996, "decode_ms": 123564.20000000001
                },
                "hardware": {"gpu_util": 24, "tok_s": 0.0},
                "time": 1790926471.7769735
            })
            .to_string()
        }

        fn idle() -> serde_json::Value {
            json!({"state": "idle", "queued": 0, "phase": null, "prompt_tokens": null,
                   "prompt_read": null, "prompt_total": null, "generated": null,
                   "max_tokens": null, "elapsed_s": null, "tok_s": null, "tok_s_mean": null,
                   "prefill_tok_s_mean": null, "tok_s_window_s": null})
        }

        /// A record as Strata writes it: `time` is when the request started.
        fn record(
            started: f64,
            duration: f64,
            prompt: u64,
            reused: u64,
            output: u64,
        ) -> serde_json::Value {
            json!({"projection": null, "time": started, "duration_s": duration, "finish": "stop",
                   "prompt_tokens": prompt, "reused": reused, "output_tokens": output,
                   "engine_generated": output, "prompt_ms": 223.3, "decode_ms": 1111.9,
                   "decode_tok_s": 153.8, "hit_rate": 0.936, "ram_blobs": 0, "file_blobs": 0,
                   "file_mb": 0.0})
        }

        #[test]
        fn strata_metrics_reports_totals_averages_and_its_own_request_records() {
            let snapshot = parse_strata_metrics(&body(
                idle(),
                json!([record(1790926437.3740344, 1.3, 79591, 79482, 171)]),
            ))
            .unwrap();
            assert!(snapshot.available);
            assert_eq!(snapshot.source, STRATA_METRICS_SOURCE);
            // The reused prefix is cached; the rest was read anew, in prompt_ms.
            let totals = &snapshot.totals;
            assert_eq!(totals.evaluated_prompt_tokens, Some(1301891 - 1240763));
            assert_eq!(totals.cached_prompt_tokens, Some(1240763));
            assert_eq!(totals.generated_tokens, Some(18630));
            assert_eq!(totals.decode_work_tokens, Some(18630));
            let prompt_tps = snapshot.averages.prompt_tps.unwrap();
            let decode_tps = snapshot.averages.decode_tps.unwrap();
            assert!((prompt_tps - 61128.0 / 16.7308).abs() < 1.0, "{prompt_tps}");
            assert!(
                (decode_tps - 18630.0 / 123.5642).abs() < 0.1,
                "{decode_tps}"
            );
            // Idle: nothing running, both rates zero.
            let current = &snapshot.current;
            assert_eq!(current.phase, None);
            assert_eq!(current.processing_requests, Some(0));
            assert_eq!(
                (current.prompt_tps, current.decode_tps),
                (Some(0.0), Some(0.0))
            );
            // The record is the backend's own: it ends at start plus duration.
            let request = &snapshot.recent_requests[0];
            assert_eq!(request.ended_ms, 1790926438674);
            assert_eq!(request.duration_ms, 1300);
            assert_eq!(
                (request.prompt_tokens, request.cached_tokens),
                (79591, 79482)
            );
            assert_eq!(request.output_tokens, 171);
            assert_eq!(request.ttft_ms, Some(223));
            assert_eq!(request.decode_tps, Some(153.8));
            assert!(!request.approximate);
        }

        /// The request's own prompt-read time is what a prefill speed is worked out of, so
        /// the record carries it beside the first-token time it feeds.
        #[test]
        fn the_strata_record_carries_its_own_prompt_read_time() {
            let snapshot = parse_strata_metrics(&body(
                idle(),
                json!([record(1790926437.3740344, 1.3, 79591, 79482, 171)]),
            ))
            .unwrap();
            let [request] = snapshot.recent_requests.as_slice() else {
                panic!("one finished request: {:?}", snapshot.recent_requests);
            };
            assert_eq!(
                request.prompt_ms,
                Some(223.3),
                "the engine's `prompt_ms`, in ms"
            );
            assert_eq!(
                request.ttft_ms,
                Some(223),
                "the same reading, as the first-token time"
            );
        }

        #[test]
        fn strata_live_state_is_the_phase_and_its_rate() {
            // Both shapes verbatim from a live server while a request ran.
            let reading = parse_strata_metrics(&body(
                json!({"state": "reading", "queued": 0, "phase": "reading the prompt",
                       "prompt_tokens": 79788, "prompt_read": 79783, "prompt_total": 79788,
                       "generated": 0, "max_tokens": 100000, "elapsed_s": 0.1, "tok_s": null,
                       "tok_s_mean": null, "prefill_tok_s_mean": 219.2, "tok_s_window_s": null}),
                json!([]),
            ))
            .unwrap();
            assert_eq!(reading.current.phase.as_deref(), Some("prefill"));
            assert_eq!(reading.current.processing_requests, Some(1));
            assert_eq!(reading.current.prompt_tps, Some(219.2));
            let generating = parse_strata_metrics(&body(
                json!({"state": "generating", "queued": 0, "phase": "thinking",
                       "prompt_tokens": 79788, "prompt_read": null, "prompt_total": null,
                       "generated": 65, "max_tokens": 100000, "elapsed_s": 0.6, "tok_s": 121.3,
                       "tok_s_mean": 135.2, "prefill_tok_s_mean": 201.6, "tok_s_window_s": 2.0}),
                json!([]),
            ))
            .unwrap();
            assert_eq!(generating.current.phase.as_deref(), Some("decode"));
            assert_eq!(generating.current.decode_tps, Some(121.3));
            assert_eq!(generating.current.queued_requests, Some(0));
            // An unloaded engine knows no rate.
            let unloaded =
                parse_strata_metrics(&body(json!({"state": "unloaded"}), json!([]))).unwrap();
            assert_eq!(unloaded.current.processing_requests, None);
            assert_eq!(unloaded.current.decode_tps, None);
        }

        #[test]
        fn strata_metrics_that_are_not_strata_metrics_are_an_error() {
            let error = parse_strata_metrics("not json").unwrap_err();
            assert_eq!(error.code(), "strata_metrics_unparsable");
            let error = parse_strata_metrics("{\"status\": \"ok\"}").unwrap_err();
            assert_eq!(error.code(), "strata_metrics_unrecognised");
            // A record cut short (no duration) is left out, the rest is kept.
            let snapshot = parse_strata_metrics(&body(
                idle(),
                json!([{"time": 1790926400.0, "prompt_tokens": 5}, record(1790926300.0, 0.1, 26, 19, 7)]),
            ))
            .unwrap();
            assert_eq!(snapshot.recent_requests.len(), 1);
        }

        /// Applies one `/metrics` reading with `requests` as its record list.
        fn apply_strata_reading(
            session: &mut PerformanceSession,
            requests: serde_json::Value,
        ) -> PerformanceSnapshot {
            let body = body(idle(), requests);
            let observation = session.begin_observation().observe(|_, path| {
                assert_eq!(path, "/metrics");
                Ok(body.clone())
            });
            assert!(session.apply_observation(observation));
            session.snapshot(Instant::now())
        }

        #[test]
        fn a_strata_session_keeps_each_record_once_across_readings() {
            let mut session = PreparedPerformanceSession::polled(TelemetryStrategy::StrataMetrics)
                .unwrap()
                .bind(PerformanceSessionIdentity {
                    model: "model".into(),
                    pid: Pid::from(42),
                    port: Port::from(8081),
                    lifecycle_generation: Generation::from(7),
                    started_at: Instant::now(),
                });
            let apply = apply_strata_reading;
            let (a, b, c) = (
                record(1790926100.0, 0.1, 26, 0, 7),
                record(1790926200.0, 0.1, 26, 19, 7),
                record(1790926300.0, 0.2, 20, 0, 7),
            );
            // Newest first, as Strata serves them.
            let first = apply(&mut session, json!([b, a]));
            assert_eq!(first.recent_requests.len(), 2);
            // The next reading carries the same two and a new one: three, newest first.
            let second = apply(&mut session, json!([c, b, a]));
            let ended: Vec<u64> = second.recent_requests.iter().map(|r| r.ended_ms).collect();
            assert_eq!(ended, [1790926300200, 1790926200100, 1790926100100]);
            assert_eq!(second.source, STRATA_METRICS_SOURCE);
        }
    }
}
