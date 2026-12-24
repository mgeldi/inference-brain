//! The gateway's own request counters: what the public port saw of the requests it proxied, per
//! served model key, whatever the engine behind it reports.
//!
//! Some engines give Inference Brain no request telemetry (`backend_kind::telemetry`). The port
//! sees every request it forwards, so it counts them: **started** (admitted for the model),
//! **finished** (the backend's answer reached its end), **failed** (it never did, or it was a
//! server error, status 500 or above) and **in flight** (the difference), and the prompt and
//! completion tokens of the answers that carried an OpenAI `usage` object. The counts are the
//! fallback that makes a busy model visible; they are published beside the engine's declaration in
//! `request_telemetry` of `GET /status`.
//!
//! Which requests count, in the words `docs/control-api.md` states beside the keys:
//!
//! - a request refused **before** admission — 401 and 403 at the head, 413 for a body over the
//!   limit, a route the port does not speak, a model it has no row for, the gate's 503 (blocked,
//!   lease, no model on the endpoint) — is **not counted**: the port never admitted it;
//! - a request admitted and refused **on the way** — its turn, its slot, the preparation of its
//!   conversation, a connect that failed — is **failed**, exactly once, and so is one whose client
//!   closed its connection before the answer's end;
//! - a backend's 4xx answer is a **finished** answer; status 500 and above is failed.
//!
//! Counting adds no buffering. A request holds a [`RequestMeter`]; an answer that is relayed as it
//! comes is shown to a [`UsageTail`], which keeps **at most 8 KiB** of its end — the last
//! [`UsageTail::KEPT_BYTES`] bytes, which are read for the `usage`, twice that between two trims —
//! and nothing else, and the answer the verified path already holds whole is read the same way.
//! The usage object is found in those bytes at the end: a non-stream answer's `usage` member
//! and a stream's last chunk. An answer that is compressed, or whose `usage` lies earlier than the
//! kept end, counts no tokens (and no `usage_answers`) and is still counted finished.
//!
//! A meter that is dropped without being finished is a **failed** request, so a request that ends
//! by any path (a refusal on the way, a connect that failed, a task aborted with the gateway)
//! leaves the in-flight count. The starts of the last hour are kept as [`RequestCounters::
//! MINUTES_KEPT`] buckets of one minute each — the current minute and the 60 before it — so a
//! count never caps, its memory per model is fixed, and a start is stamped on the counters' **own
//! monotonic clock**: the milliseconds since [`RequestCounters::new`]. A step of the system clock
//! (NTP) moves no count, and the buckets never fall out of order. A window of N minutes (1, 10
//! and 60) is the current minute and the N whole minutes before it: it never misses a start
//! younger than N minutes and reaches back N to N+1 minutes, by how far into its minute the read
//! is. After an idle gap of the whole hour or more the buckets start again at the new minute.
//!
//! Locks: the `models` map is a leaf of the gateway, taken for one statement (a count, or the
//! copy of one model's figures), never across an `.await`, a host call, disk or network; it
//! takes no other lock. The key is copied into the map when a model is counted for the first
//! time, and never under the lock for a model that is already in it.

use super::error::GatewayError;
use super::routing::admit;
use super::{ConnectionContext, GatewayPorts};
use crate::clock::saturating_ms;
use crate::hibernation::RequestPermit;
use crate::protocol::request_telemetry::GatewayRequestsDto;
use crate::sync::LockExt;
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MINUTE_MS: u64 = 60_000;
/// The windows of the TUI's chart, in whole minutes.
const ONE_MINUTE: u64 = 1;
const TEN_MINUTES: u64 = 10;
const SIXTY_MINUTES: u64 = 60;

/// The starts of one model, minute by minute: the newest bucket is the minute of the newest start
/// and the oldest is at most the 60th before it. At most [`RequestCounters::MINUTES_KEPT`]
/// buckets, so the counts never cap and the memory per model does not grow with the traffic.
#[derive(Default)]
struct Minutes {
    /// The starts of each minute, oldest first.
    buckets: VecDeque<u32>,
    /// The minute [`Self::buckets`]'s front covers, in minutes of the counters' clock.
    first: u64,
}

impl Minutes {
    /// Moves the window to the minute `at_ms` stands in and counts one start there.
    ///
    /// The newest bucket is always the minute of the newest start, and [`Self::first`] always
    /// labels the front bucket. A gap shorter than the hour opens exactly as many empty buckets
    /// as it has minutes and lets the oldest fall out; a gap of the whole hour or more leaves
    /// nothing worth keeping, so the buckets start again at the new minute (N-1).
    fn add(&mut self, at_ms: u64) {
        let minute = at_ms / MINUTE_MS;
        let Some(newest) = self.newest() else {
            self.restart(minute);
            return;
        };
        let gap = minute.saturating_sub(newest);
        if gap >= u64::try_from(RequestCounters::MINUTES_KEPT).unwrap_or(u64::MAX) {
            self.restart(minute);
            return;
        }
        self.buckets.extend(std::iter::repeat_n(
            0,
            usize::try_from(gap).unwrap_or(RequestCounters::MINUTES_KEPT),
        ));
        while self.buckets.len() > RequestCounters::MINUTES_KEPT {
            self.buckets.pop_front();
            self.first = self.first.saturating_add(1);
        }
        // A stamp a moment older than the newest (two connections that took theirs before the
        // lock) has a gap of 0 and counts in the newest minute, so the buckets stay in order.
        if let Some(current) = self.buckets.back_mut() {
            *current = current.saturating_add(1);
        }
    }

    /// The minute the newest bucket covers; `None` before the first start.
    fn newest(&self) -> Option<u64> {
        let last = self.buckets.len().checked_sub(1)?;
        Some(
            self.first
                .saturating_add(u64::try_from(last).unwrap_or(u64::MAX)),
        )
    }

    /// Drops every bucket and opens one at `minute` holding the start being counted.
    fn restart(&mut self, minute: u64) {
        self.buckets.clear();
        self.buckets.push_back(1);
        self.first = minute;
    }

    /// The starts of a window of `minutes`: the minute `at_ms` stands in and the `minutes` whole
    /// minutes before it. A start younger than `minutes` is therefore never missed, and the window
    /// reaches back `minutes` to `minutes` + 1 minutes, by where in its minute the read falls.
    fn count(&self, at_ms: u64, minutes: u64) -> u64 {
        let now = at_ms / MINUTE_MS;
        let from = now.saturating_sub(minutes);
        self.buckets
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                let minute = self
                    .first
                    .saturating_add(u64::try_from(*index).unwrap_or(u64::MAX));
                (from..=now).contains(&minute)
            })
            .map(|(_, count)| u64::from(*count))
            .sum()
    }
}

/// What the gateway counted for one model.
#[derive(Default)]
struct ModelCounts {
    started: u64,
    finished: u64,
    failed: u64,
    usage_answers: u64,
    prompt_tokens: u64,
    completion_tokens: u64,
    /// The starts of the last hour, a bucket per minute.
    windows: Minutes,
}

impl ModelCounts {
    /// A model whose very first start is the one at `at_ms`.
    fn started(at_ms: u64) -> Self {
        let mut counts = Self::default();
        counts.start(at_ms);
        counts
    }

    /// Notes a start: the total counts it for good, the window its minute.
    fn start(&mut self, at_ms: u64) {
        self.started = self.started.saturating_add(1);
        self.windows.add(at_ms);
    }

    /// Ends a request: failed on the way, finished with the tokens an answer reported.
    fn settle(&mut self, failed: bool, usage: Option<Usage>) {
        if failed {
            self.failed = self.failed.saturating_add(1);
            return;
        }
        self.finished = self.finished.saturating_add(1);
        if let Some(usage) = usage {
            self.usage_answers = self.usage_answers.saturating_add(1);
            self.prompt_tokens = self.prompt_tokens.saturating_add(usage.prompt_tokens);
            self.completion_tokens = self
                .completion_tokens
                .saturating_add(usage.completion_tokens);
        }
    }

    fn dto(&self, at_ms: u64) -> GatewayRequestsDto {
        GatewayRequestsDto {
            started: self.started,
            finished: self.finished,
            failed: self.failed,
            in_flight: self
                .started
                .saturating_sub(self.finished.saturating_add(self.failed)),
            usage_answers: self.usage_answers,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            started_1m: self.windows.count(at_ms, ONE_MINUTE),
            started_10m: self.windows.count(at_ms, TEN_MINUTES),
            started_1h: self.windows.count(at_ms, SIXTY_MINUTES),
        }
    }
}

/// The counts of every model the port has proxied a request to, by catalog key.
pub(super) struct RequestCounters {
    models: Mutex<HashMap<String, ModelCounts>>,
    /// The counters' clock: taken once, when the gateway's counters were made. Every stamp and
    /// every window is measured on it, so the wall clock may step and the counts stay what they
    /// were and in the order they were in.
    base: Instant,
}

impl RequestCounters {
    /// The minutes of starts the windows keep: the current one and the 60 before it.
    pub(super) const MINUTES_KEPT: usize = 61;

    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            models: Mutex::new(HashMap::new()),
            base: Instant::now(),
        })
    }

    /// The counters' own clock: the milliseconds since [`Self::new`], which never run back.
    pub(super) fn now_ms(&self) -> u64 {
        saturating_ms(self.base.elapsed().as_millis())
    }

    /// Counts a request started for `model` on the counters' clock.
    pub(super) fn begin(self: &Arc<Self>, model: &str) -> RequestMeter {
        self.begin_at(model, self.now_ms())
    }

    /// Counts a request started for `model` at `at_ms` of the counters' clock; the meter ends it.
    pub(super) fn begin_at(self: &Arc<Self>, model: &str, at_ms: u64) -> RequestMeter {
        let mut models = self.models.lock_recover();
        match models.get_mut(model) {
            Some(counts) => counts.start(at_ms),
            None => {
                models.insert(model.to_owned(), ModelCounts::started(at_ms));
            }
        }
        RequestMeter {
            counters: Arc::clone(self),
            model: model.to_owned(),
            server_error: false,
            usage: None,
            settled: false,
        }
    }

    /// The figures of `model` as of `at_ms` of the counters' clock; all zeros for a model nothing
    /// was proxied to.
    pub(super) fn snapshot(&self, model: &str, at_ms: u64) -> GatewayRequestsDto {
        self.models
            .lock_recover()
            .get(model)
            .map(|counts| counts.dto(at_ms))
            .unwrap_or_default()
    }

    /// The keys of the models the counters hold a row for, sorted.
    #[cfg(all(test, unix))]
    pub(super) fn counted_models(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.models.lock_recover().keys().cloned().collect();
        keys.sort();
        keys
    }

    /// How many minute buckets the windows of `model` hold now.
    #[cfg(test)]
    pub(super) fn minutes_held(&self, model: &str) -> usize {
        self.models
            .lock_recover()
            .get(model)
            .map_or(0, |counts| counts.windows.buckets.len())
    }

    /// The figures of `model` as of the counters' clock, which is what the status publishes.
    pub(super) fn snapshot_now(&self, model: &str) -> GatewayRequestsDto {
        self.snapshot(model, self.now_ms())
    }

    fn settle(&self, model: &str, failed: bool, usage: Option<Usage>) {
        let mut models = self.models.lock_recover();
        // A model's entry is made at its start and a start is the only way in, so a settle for a
        // model the map has never counted is a meter that began nothing: it adds no count.
        if let Some(counts) = models.get_mut(model) {
            counts.settle(failed, usage);
        }
    }
}

/// The gate's admission of an inference request (`routing::admit`), and the meter that counts it:
/// the request is counted from the moment the gate admitted it for a model, so one that waits for
/// its turn or its slot is in flight, and one that is refused on the way settles as failed. A
/// request the port refused before admitting it, and one that is no inference request, have
/// neither. The model is the one the gate admitted it for (`RequestPermit::model_key`).
///
/// The day's figures (`role_usage`) count the **same** requests, under `sent`: the name the client
/// carried as `model`, a role name when a role asked. A request the route made no name for (`None`)
/// is counted under the key the gate admitted it for.
pub(super) fn admit_metered(
    context: &ConnectionContext,
    parts: &hyper::http::request::Parts,
    epoch: Option<u64>,
    sent: Option<&str>,
) -> Result<(Option<RequestPermit>, Option<RequestMeter>), GatewayError> {
    let permit = admit(
        &parts.method,
        parts.uri.path(),
        context.public,
        &context.admission,
        epoch,
    )?;
    let meter = permit.as_ref().map(|permit| {
        context
            .role_usage
            .note_request(sent.unwrap_or_else(|| permit.model_key()));
        context.counters.begin(permit.model_key())
    });
    Ok((permit, meter))
}

impl GatewayPorts {
    /// What the port counted of the requests it proxied to the model `model`, as of the
    /// counters' own clock.
    pub(crate) fn request_counts(&self, model: &str) -> GatewayRequestsDto {
        self.counters.snapshot_now(model)
    }
}

/// The tokens an answer reported in its OpenAI `usage` object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Usage {
    pub(super) prompt_tokens: u64,
    pub(super) completion_tokens: u64,
}

/// One counted request. [`Self::finish`] ends it as finished; dropping it ends it as failed.
pub(super) struct RequestMeter {
    counters: Arc<RequestCounters>,
    model: String,
    /// The backend answered with a status of 500 or above: the answer counts as failed even when
    /// its body ends cleanly.
    server_error: bool,
    usage: Option<Usage>,
    settled: bool,
}

impl RequestMeter {
    /// Records the status the backend answered with.
    pub(super) fn answered(&mut self, status: u16) {
        self.server_error = status >= 500;
    }

    /// Records the tokens the answer reported.
    pub(super) fn set_usage(&mut self, usage: Usage) {
        self.usage = Some(usage);
    }

    /// The backend's answer reached its end.
    pub(super) fn finish(mut self) {
        self.settle(self.server_error);
    }

    fn settle(&mut self, failed: bool) {
        if !std::mem::replace(&mut self.settled, true) {
            self.counters
                .settle(&self.model, failed, self.usage.take().filter(|_| !failed));
        }
    }
}

impl Drop for RequestMeter {
    fn drop(&mut self) {
        self.settle(true);
    }
}

/// The end of an answer, as far as it is needed to read its `usage`: at most
/// [`Self::KEPT_BYTES`] (twice that between two trims), whatever the length of the answer.
#[derive(Default)]
pub(super) struct UsageTail {
    bytes: Vec<u8>,
}

impl UsageTail {
    /// How much of the end of an answer is read for its `usage`. A server that writes more than
    /// this after its `usage` member (llama.cpp's `timings` is a few hundred bytes) is read.
    pub(super) const KEPT_BYTES: usize = 4096;

    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Shows the tail the next bytes of the answer.
    pub(super) fn push(&mut self, data: &[u8]) {
        if data.len() >= Self::KEPT_BYTES {
            self.bytes.clear();
            self.bytes
                .extend_from_slice(&data[data.len() - Self::KEPT_BYTES..]);
            return;
        }
        self.bytes.extend_from_slice(data);
        if self.bytes.len() > 2 * Self::KEPT_BYTES {
            let surplus = self.bytes.len() - Self::KEPT_BYTES;
            self.bytes.drain(..surplus);
        }
    }

    /// How many bytes are held now: at most twice [`Self::KEPT_BYTES`].
    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.bytes.len()
    }

    /// The last complete `usage` object among the last [`Self::KEPT_BYTES`] bytes shown.
    pub(super) fn usage(&self) -> Option<Usage> {
        let start = self.bytes.len().saturating_sub(Self::KEPT_BYTES);
        last_usage(&self.bytes[start..])
    }
}

/// A relayed answer and the meter that counts it: the frames pass through [`Self::frame`], and the
/// end of the body settles the meter.
pub(super) struct Metered {
    meter: RequestMeter,
    tail: UsageTail,
}

impl Metered {
    pub(super) fn new(meter: RequestMeter) -> Self {
        Self {
            meter,
            tail: UsageTail::new(),
        }
    }

    /// The next bytes of the answer.
    pub(super) fn frame(&mut self, data: &[u8]) {
        self.tail.push(data);
    }

    /// The answer reached its end: finished, with the tokens it reported.
    pub(super) fn complete(mut self) {
        if let Some(usage) = self.tail.usage() {
            self.meter.set_usage(usage);
        }
        self.meter.finish();
    }
}

/// Counts an answer the gateway holds whole as finished, with the tokens it reports.
pub(super) fn count_answer(meter: Option<RequestMeter>, answer: &[u8]) {
    if let Some(meter) = meter {
        let mut metered = Metered::new(meter);
        metered.frame(answer);
        metered.complete();
    }
}

/// The members of a `usage` object the counters read; everything else in it is ignored.
#[derive(Deserialize)]
struct UsageWire {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
}

const USAGE_KEY: &[u8] = b"\"usage\"";

/// The last `"usage": {...}` member of `bytes` that is a complete object with a token count. A
/// `"usage": null` (every chunk of a stream before the last one) and a key inside the text of an
/// answer (its quotes are escaped there, so the bytes `"usage"` do not occur) are not it.
fn last_usage(bytes: &[u8]) -> Option<Usage> {
    let mut end = bytes.len();
    while let Some(at) = bytes[..end]
        .windows(USAGE_KEY.len())
        .rposition(|window| window == USAGE_KEY)
    {
        if let Some(usage) = usage_object(&bytes[at + USAGE_KEY.len()..]) {
            return Some(usage);
        }
        end = at;
    }
    None
}

/// The usage in `rest`, which follows a `"usage"` key: `: { ... }`.
fn usage_object(rest: &[u8]) -> Option<Usage> {
    let rest = skip_space(rest).strip_prefix(b":")?;
    let rest = skip_space(rest);
    let object = &rest[..object_end(rest)?];
    let wire: UsageWire = serde_json::from_slice(object).ok()?;
    if wire.prompt_tokens.is_none() && wire.completion_tokens.is_none() {
        return None;
    }
    Some(Usage {
        prompt_tokens: wire.prompt_tokens.unwrap_or(0),
        completion_tokens: wire.completion_tokens.unwrap_or(0),
    })
}

fn skip_space(bytes: &[u8]) -> &[u8] {
    let spaces = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_whitespace())
        .count();
    &bytes[spaces..]
}

/// The length of the JSON object `bytes` starts with, or `None` when it does not start with one
/// or the object is not complete in `bytes`.
fn object_end(bytes: &[u8]) -> Option<usize> {
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let mut scan = ObjectScan::default();
    bytes
        .iter()
        .position(|byte| scan.closes(*byte))
        .map(|index| index + 1)
}

/// The brace depth of a JSON text read byte by byte; a brace inside a string is not one.
#[derive(Default)]
struct ObjectScan {
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl ObjectScan {
    /// Reads the next byte; whether it closes the outermost object.
    fn closes(&mut self, byte: u8) -> bool {
        if self.in_string {
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = true;
            } else if byte == b'"' {
                self.in_string = false;
            }
            return false;
        }
        match byte {
            b'"' => self.in_string = true,
            b'{' => self.depth += 1,
            b'}' => {
                self.depth = self.depth.saturating_sub(1);
                return self.depth == 0;
            }
            _ => {}
        }
        false
    }
}
