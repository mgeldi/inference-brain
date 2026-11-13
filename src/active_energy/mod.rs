//! The energy the machine used while the model was working on a request, and no other.
//!
//! Idle time never enters. Only the window of each finished request counts, from its start to
//! its end as the backend (or the slot sampler) timed it. What the board and the CPU package
//! drew while no request was in flight, a desktop rendering two monitors, a script the agent
//! waits for, is left out, so the cost of a token does not grow while nobody asks for one.
//!
//! The observer feeds it a reading of both running energy counters at every tick and the
//! finished requests as they appear. Nothing here reads a clock or a socket.

use crate::backend_kind::BackendKind;
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::telemetry::{IdRanges, PerLaunch};
use crate::units::Generation;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// How long readings are kept: the longest request that can still be timed against them.
const HORIZON_MS: u64 = 60 * 60 * 1000;
/// How far past the newest reading a window may end: two processes' clocks never agree to
/// the millisecond.
const SKEW_MS: u64 = 1_000;
/// Four readings a second for the whole horizon, with room for a faster observer.
const CAP: usize = 16_384;

/// A span of time a request was in flight, in Unix milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl Window {
    /// The windows of a telemetry's `recent_requests`: each record ended at `ended_ms` and
    /// took `duration_ms`. A record without either, or that took no time, has none.
    pub(crate) fn from_records(records: &Value) -> Vec<Self> {
        records
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Self::from_record)
            .collect()
    }

    /// The window of one record, if it says when it ended and took some time.
    fn from_record(record: &Value) -> Option<Self> {
        let end_ms = record["ended_ms"].as_u64()?;
        let duration_ms = record["duration_ms"].as_u64().filter(|ms| *ms > 0)?;
        Some(Self {
            start_ms: end_ms.checked_sub(duration_ms)?,
            end_ms,
        })
    }
}

impl Window {
    /// The windows of the finished requests `telemetry` lists, for a backend that times them.
    /// One that does not (FreeToken ends a request when it was asked, not when it ended) has
    /// none: a window of the wrong moment would hold idle energy.
    pub(crate) fn from_telemetry(backend: Option<BackendKind>, telemetry: &Value) -> Vec<Self> {
        if backend.is_some_and(|backend| backend.capabilities().telemetry.times_requests()) {
            Self::from_records(&telemetry["recent_requests"])
        } else {
            Vec::new()
        }
    }
}

/// What was measured inside the windows since the launch began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Active {
    /// The board's energy over the windows, in joules.
    pub gpu_j: f64,
    /// The CPU package's over the same windows. `None` when it has no reading for one of them.
    pub cpu_j: Option<f64>,
    /// How long the windows add up to; time two requests shared counts once.
    pub seconds: f64,
}

/// Both running energy counters at one moment: the board's in millijoules, the CPU package's in
/// joules, each `None` when it could not be read.
#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub(crate) t_ms: u64,
    pub(crate) gpu_mj: Option<u64>,
    pub(crate) cpu_j: Option<f64>,
    /// The CPU meter changes epoch whenever its accumulated counter omits an interval.
    pub(crate) cpu_epoch: Option<u64>,
}

/// The counters between two readings, as a window needs them: a counter only runs forward, so
/// the energy between two moments is the difference of its values there.
struct Counters {
    gpu_mj: Option<f64>,
    cpu_j: Option<f64>,
    cpu_epoch: Option<u64>,
}

/// The running counters while a window walks through the readings inside it. A counter only
/// runs forward, and the CPU meter must stay in one epoch.
struct CounterWalk {
    gpu_mj: f64,
    cpu_j: f64,
    cpu_epoch: Option<u64>,
    include_cpu: bool,
}

impl CounterWalk {
    /// Moves the counters to `reading`; `None` when one went backwards, was not a number or
    /// came from another CPU epoch.
    fn step(&mut self, reading: &Reading) -> Option<()> {
        if let Some(gpu) = reading.gpu_mj {
            if (gpu as f64) < self.gpu_mj {
                return None;
            }
            self.gpu_mj = gpu as f64;
        }
        if self.include_cpu {
            if reading.cpu_epoch != self.cpu_epoch {
                return None;
            }
            let cpu = reading.cpu_j?;
            if !cpu.is_finite() || cpu < self.cpu_j {
                return None;
            }
            self.cpu_j = cpu;
        }
        Some(())
    }
}

/// A backend identity when it has one; otherwise immutable record fields and their
/// occurrence within a poll distinguish identical concurrent requests.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RequestIdentity {
    Backend(String),
    Sampled([Option<u64>; 5], usize),
}

impl RequestIdentity {
    /// The identity of one record: the backend's own request id when it has one, else the
    /// record's fingerprint and its place among identical records in the same list.
    fn of(record: &Value, occurrences: &mut BTreeMap<[Option<u64>; 5], usize>) -> Self {
        match &record["request_id"] {
            Value::String(id) if !id.is_empty() => Self::Backend(format!("string:{id}")),
            Value::Number(id) if id.as_u64().is_some() => Self::Backend(format!("number:{id}")),
            _ => {
                let fingerprint = [
                    record["ended_ms"].as_u64(),
                    record["duration_ms"].as_u64(),
                    record["prompt_tokens"].as_u64(),
                    record["cached_tokens"].as_u64(),
                    record["output_tokens"].as_u64(),
                ];
                let occurrence = occurrences.entry(fingerprint).or_default();
                let identity = Self::Sampled(fingerprint, *occurrence);
                *occurrence += 1;
                identity
            }
        }
    }
}

#[derive(Clone, Copy)]
struct RequestEvidence {
    window: Option<Window>,
    ended_ms: Option<u64>,
    output_tokens: u64,
    approximate: bool,
    timed: bool,
    gpu_counted: bool,
    system_counted: bool,
}

impl RequestEvidence {
    fn from_record(record: &Value, timed: bool) -> Self {
        Self {
            window: Window::from_record(record),
            ended_ms: record["ended_ms"].as_u64().filter(|ms| *ms > 0),
            output_tokens: record["output_tokens"].as_u64().unwrap_or(0),
            approximate: record["approximate"].as_bool().unwrap_or(false),
            timed,
            gpu_counted: false,
            system_counted: false,
        }
    }
}

/// Full evidence is retained only for the input ring and requests awaiting an end reading.
/// Timed tombstones live for the reading horizon, after which a timestamp watermark rejects
/// aged replay. Unstamped native IDs are retained exactly as numeric runs where possible.
/// Arbitrary unstamped opaque identities have no ordering/watermark contract: their compact
/// exact tombstones must survive the launch rather than falsely recounting an old failure.
#[derive(Default)]
struct RetiredRequests {
    timed: BTreeMap<RequestIdentity, u64>,
    untimed_numeric: BTreeMap<String, IdRanges>,
    untimed_opaque: BTreeSet<RequestIdentity>,
    retired_before_ms: u64,
}

impl RetiredRequests {
    fn contains(&self, identity: &RequestIdentity, ended_ms: Option<u64>) -> bool {
        self.timed.contains_key(identity)
            || ended_ms.is_some_and(|end| end < self.retired_before_ms)
            || numeric_identity(identity).is_some_and(|(prefix, id)| {
                self.untimed_numeric
                    .get(prefix)
                    .is_some_and(|ranges| ranges.contains(id))
            })
            || self.untimed_opaque.contains(identity)
    }

    fn insert(&mut self, identity: RequestIdentity, evidence: RequestEvidence) {
        if let Some(end_ms) = evidence.ended_ms {
            self.timed.insert(identity, end_ms);
        } else if let Some((prefix, id)) = numeric_identity(&identity) {
            self.untimed_numeric
                .entry(prefix.to_string())
                .or_default()
                .insert(id);
        } else {
            self.untimed_opaque.insert(identity);
        }
    }

    fn compact(&mut self, oldest_ms: u64) {
        if self.timed.values().any(|end| *end < oldest_ms) {
            self.retired_before_ms = self.retired_before_ms.max(oldest_ms);
            self.timed.retain(|_, end| *end >= oldest_ms);
        }
    }
}

fn numeric_identity(identity: &RequestIdentity) -> Option<(&str, u64)> {
    let RequestIdentity::Backend(id) = identity else {
        return None;
    };
    let (prefix, suffix) = id.rsplit_once(':')?;
    Some((prefix, suffix.parse().ok()?))
}

#[derive(Default)]
struct PricedWindows {
    counted: Vec<Window>,
    totals: EnergyLedger,
}

impl PricedWindows {
    fn account(&mut self, window: Window, evidence: &RequestEvidence, energy_j: f64) {
        self.totals.energy_j += energy_j;
        self.totals.output_tokens = self
            .totals
            .output_tokens
            .saturating_add(evidence.output_tokens);
        self.totals.requests = self.totals.requests.saturating_add(1);
        self.totals.approximate_requests = self
            .totals
            .approximate_requests
            .saturating_add(u64::from(evidence.approximate));
        merge_window(&mut self.counted, window);
    }
}

pub(crate) struct ActiveEnergy {
    generation: Option<Generation>,
    /// Oldest first, at most an hour back.
    readings: VecDeque<Reading>,
    /// The windows already counted: ascending, apart from one another.
    counted: Vec<Window>,
    gpu_j: f64,
    cpu_j: f64,
    /// A window had no package reading, so `cpu_j` is not the whole of it.
    cpu_missing: bool,
    seconds: f64,
    priced_gpu: PricedWindows,
    priced_system: PricedWindows,
    /// Current input-ring records and pending full windows only.
    requests: BTreeMap<RequestIdentity, RequestEvidence>,
    latest_request_ids: BTreeSet<RequestIdentity>,
    retired_requests: RetiredRequests,
    observed_record_requests: u64,
    reported_finished_requests: u64,
    observed_output_tokens: u64,
    reported_output_tokens: u64,
    /// The public port's count of the model's output when this launch was first observed
    /// (`gateway_output`): an engine without figures of its own is counted from there.
    gateway_baseline: Option<u64>,
}

/// The readings belong to one launch: its counters started from zero again, and a stopped model
/// (`None`) has measured nothing.
impl PerLaunch for ActiveEnergy {
    fn generation(&self) -> Option<Generation> {
        self.generation
    }

    fn restart(generation: Option<Generation>) -> Self {
        Self {
            generation,
            ..Self::new()
        }
    }
}

impl ActiveEnergy {
    pub(crate) fn new() -> Self {
        Self {
            generation: None,
            readings: VecDeque::new(),
            counted: Vec::new(),
            gpu_j: 0.0,
            cpu_j: 0.0,
            cpu_missing: false,
            seconds: 0.0,
            priced_gpu: PricedWindows::default(),
            priced_system: PricedWindows::default(),
            requests: BTreeMap::new(),
            latest_request_ids: BTreeSet::new(),
            retired_requests: RetiredRequests::default(),
            observed_record_requests: 0,
            reported_finished_requests: 0,
            observed_output_tokens: 0,
            reported_output_tokens: 0,
            gateway_baseline: None,
        }
    }

    /// Matches each finished request's output to its complete energy window. Untimed or
    /// unmeasurable requests still contribute coverage evidence, never a price denominator.
    pub(crate) fn observe_requests(&mut self, backend: Option<BackendKind>, telemetry: &Value) {
        if self.generation.is_none() {
            return;
        }
        self.reported_output_tokens = self.reported_output_tokens.max(
            telemetry["totals"]["generated_tokens"]
                .as_u64()
                .unwrap_or(0),
        );
        self.reported_finished_requests = self
            .reported_finished_requests
            .max(telemetry["finished_requests"].as_u64().unwrap_or(0));
        let timed = backend.is_some_and(|kind| kind.capabilities().telemetry.times_requests());
        let records = telemetry["energy_requests"]
            .as_array()
            .or_else(|| telemetry["recent_requests"].as_array());
        let mut occurrences = BTreeMap::<[Option<u64>; 5], usize>::new();
        let mut latest_ids = BTreeSet::new();
        for record in records.into_iter().flatten().filter(|r| r.is_object()) {
            let identity = RequestIdentity::of(record, &mut occurrences);
            latest_ids.insert(identity.clone());
            let Some(evidence) = self.evidence_for(&identity, record, timed) else {
                continue;
            };
            let evidence = self.account_request(evidence);
            self.requests.insert(identity, evidence);
        }
        self.latest_request_ids = latest_ids;
        self.reported_output_tokens = self.reported_output_tokens.max(self.observed_output_tokens);
        self.compact_requests();
    }

    /// What is known of a record: the evidence already held for it, else its first reading,
    /// which counts as newly observed. A record that was retired before is `None`.
    fn evidence_for(
        &mut self,
        identity: &RequestIdentity,
        record: &Value,
        timed: bool,
    ) -> Option<RequestEvidence> {
        if let Some(evidence) = self.requests.get(identity).copied() {
            return Some(evidence);
        }
        let fresh = RequestEvidence::from_record(record, timed);
        if self.retired_requests.contains(identity, fresh.ended_ms) {
            return None;
        }
        self.observed_record_requests = self.observed_record_requests.saturating_add(1);
        self.observed_output_tokens = self
            .observed_output_tokens
            .saturating_add(fresh.output_tokens);
        Some(fresh)
    }

    /// Electricity evidence with the output tokens measured by each ledger.
    pub(crate) fn electricity(&self) -> ElectricityTotals {
        ElectricityTotals {
            gpu: self.priced_gpu.totals.clone(),
            system: self.priced_system.totals.clone(),
            reported_output_tokens: self.reported_output_tokens,
            observed_requests: self
                .observed_record_requests
                .max(self.reported_finished_requests),
        }
    }

    fn account_request(&mut self, mut evidence: RequestEvidence) -> RequestEvidence {
        if evidence.timed
            && let Some(window) = evidence.window
        {
            if !evidence.gpu_counted
                && let Some(joules) =
                    self.new_window_energy(window, &self.priced_gpu.counted, false)
            {
                self.priced_gpu.account(window, &evidence, joules);
                evidence.gpu_counted = true;
            }
            if !evidence.system_counted
                && let Some(joules) =
                    self.new_window_energy(window, &self.priced_system.counted, true)
            {
                self.priced_system.account(window, &evidence, joules);
                evidence.system_counted = true;
            }
        }
        evidence
    }

    fn retry_requests(&mut self) {
        let pending = self
            .requests
            .iter()
            .filter(|(_, request)| !request.gpu_counted || !request.system_counted)
            .map(|(identity, evidence)| (identity.clone(), *evidence))
            .collect::<Vec<_>>();
        for (identity, evidence) in pending {
            let evidence = self.account_request(evidence);
            self.requests.insert(identity, evidence);
        }
    }

    fn compact_requests(&mut self) {
        let oldest = self.readings.front().map(|reading| reading.t_ms);
        let newest = self.readings.back().map(|reading| reading.t_ms);
        let retired = self
            .requests
            .iter()
            .filter(|(identity, evidence)| {
                if self.latest_request_ids.contains(*identity) {
                    return false;
                }
                !evidence.timed
                    || !evidence.window.is_some_and(|window| {
                        oldest.is_none_or(|oldest| window.start_ms >= oldest)
                            && newest.is_none_or(|newest| window.end_ms > newest)
                    })
            })
            .map(|(identity, evidence)| (identity.clone(), *evidence))
            .collect::<Vec<_>>();
        for (identity, evidence) in retired {
            self.requests.remove(&identity);
            self.retired_requests.insert(identity, evidence);
        }
        if let Some(oldest) = oldest {
            self.retired_requests.compact(oldest);
        }
    }

    /// A request must be measurable whole before its output is admitted, even when some
    /// or all of its energy is already in this ledger's interval union.
    fn new_window_energy(
        &self,
        window: Window,
        counted: &[Window],
        include_cpu: bool,
    ) -> Option<f64> {
        self.window_energy(window, include_cpu)?;
        uncounted_parts(counted, window)
            .into_iter()
            .try_fold(0.0, |total, part| {
                Some(total + self.window_energy(part, include_cpu)?)
            })
    }

    fn window_energy(&self, window: Window, include_cpu: bool) -> Option<f64> {
        if window.end_ms <= window.start_ms {
            return None;
        }
        let from = self.counters_at(window.start_ms)?;
        let to = self.counters_at(window.end_ms)?;
        let gpu_from = from.gpu_mj?;
        let gpu_to = to.gpu_mj?;
        let cpu_epoch = if include_cpu {
            let epoch = from.cpu_epoch?;
            if to.cpu_epoch != Some(epoch) {
                return None;
            }
            Some(epoch)
        } else {
            None
        };
        let mut walk = CounterWalk {
            gpu_mj: gpu_from,
            cpu_j: if include_cpu { from.cpu_j? } else { 0.0 },
            cpu_epoch,
            include_cpu,
        };
        for reading in self
            .readings
            .iter()
            .filter(|reading| window.start_ms < reading.t_ms && reading.t_ms < window.end_ms)
        {
            walk.step(reading)?;
        }
        let (gpu_previous, cpu_previous) = (walk.gpu_mj, walk.cpu_j);
        if gpu_to < gpu_previous {
            return None;
        }
        let gpu_j = (gpu_to - gpu_from) / 1000.0;
        if !include_cpu {
            return Some(gpu_j);
        }
        let cpu_to = to.cpu_j?;
        if !cpu_to.is_finite() || cpu_to < cpu_previous {
            return None;
        }
        let cpu_j = cpu_to - from.cpu_j?;
        (cpu_j.is_finite() && cpu_j >= 0.0).then_some(gpu_j + cpu_j)
    }

    /// Takes in one reading of the running energy counters.
    #[cfg(test)]
    pub(crate) fn sample(
        &mut self,
        generation: Option<Generation>,
        now_ms: u64,
        gpu_mj: Option<u64>,
        cpu_j: Option<f64>,
    ) {
        let reading = Reading {
            t_ms: now_ms,
            gpu_mj,
            cpu_j,
            cpu_epoch: cpu_j.map(|_| 0),
        };
        self.sample_with_cpu_epoch(generation, reading);
    }

    /// Takes in a reading with the CPU meter's epoch. A board counter can still measure
    /// across a gap that changed the epoch; a system ledger cannot.
    pub(crate) fn sample_with_cpu_epoch(
        &mut self,
        generation: Option<Generation>,
        reading: Reading,
    ) {
        let Reading {
            t_ms: now_ms,
            gpu_mj,
            cpu_j,
            cpu_epoch,
        } = reading;
        self.follow(generation);
        if generation.is_none() {
            return;
        }
        // The clock stepped back: readings newer than now are from a future that did not
        // happen. The rest of the hour stays.
        while self.readings.back().is_some_and(|last| last.t_ms > now_ms) {
            self.readings.pop_back();
        }
        if self.readings.back().is_some_and(|last| last.t_ms == now_ms) {
            return;
        }
        let cpu_j = cpu_j.filter(|joules| joules.is_finite() && *joules >= 0.0);
        self.readings.push_back(Reading {
            t_ms: now_ms,
            gpu_mj,
            cpu_j,
            cpu_epoch: cpu_epoch.filter(|_| cpu_j.is_some()),
        });
        while self
            .readings
            .front()
            .is_some_and(|first| now_ms - first.t_ms > HORIZON_MS)
            || self.readings.len() > CAP
        {
            self.readings.pop_front();
        }
        // A window that ended before the oldest reading can never be counted again.
        if let Some(oldest) = self.readings.front().map(|first| first.t_ms) {
            self.counted.retain(|window| window.end_ms >= oldest);
            self.priced_gpu
                .counted
                .retain(|window| window.end_ms >= oldest);
            self.priced_system
                .counted
                .retain(|window| window.end_ms >= oldest);
        }
        self.retry_requests();
        self.compact_requests();
    }

    /// Adds the energy of finished requests. A window already counted, or the part of one
    /// that overlaps a counted one, adds nothing.
    ///
    /// A window counts whole or not at all, and only when the readings reach both its ends:
    /// one that began before the first reading, or ends well after the last, is left for a
    /// later call (the second never comes for the first).
    pub(crate) fn account(&mut self, windows: &[Window]) {
        for window in windows {
            self.account_window(*window);
        }
    }

    fn account_window(&mut self, window: Window) {
        let (Some(oldest), Some(newest)) = (
            self.readings.front().map(|first| first.t_ms),
            self.readings.back().map(|last| last.t_ms),
        ) else {
            return;
        };
        let (start_ms, mut end_ms) = (window.start_ms, window.end_ms);
        if start_ms < oldest || end_ms <= start_ms {
            return;
        }
        if end_ms > newest {
            if end_ms - newest > SKEW_MS {
                return;
            }
            end_ms = newest;
            if end_ms <= start_ms {
                return;
            }
        }
        let parts = self.uncounted(start_ms, end_ms);
        if parts.is_empty() {
            return;
        }
        let (mut gpu_mj, mut cpu_j, mut seconds) = (0.0, Some(0.0), 0.0);
        for part in &parts {
            let (Some(from), Some(to)) = (
                self.counters_at(part.start_ms),
                self.counters_at(part.end_ms),
            ) else {
                return;
            };
            // A counter that went backwards was reset by its driver: that says nothing about
            // what the window used.
            let Some(board) = from
                .gpu_mj
                .zip(to.gpu_mj)
                .map(|(from, to)| to - from)
                .filter(|delta| *delta >= 0.0)
            else {
                return;
            };
            gpu_mj += board;
            cpu_j = cpu_j
                .zip(from.cpu_j.zip(to.cpu_j))
                .and_then(|(sum, (from, to))| (to >= from).then_some(sum + (to - from)));
            seconds += (part.end_ms - part.start_ms) as f64 / 1000.0;
        }
        self.gpu_j += gpu_mj / 1000.0;
        match cpu_j {
            Some(joules) => self.cpu_j += joules,
            None => self.cpu_missing = true,
        }
        self.seconds += seconds;
        self.mark_counted(Window { start_ms, end_ms });
    }

    /// What the windows hold so far; `None` until one has been counted.
    pub(crate) fn active(&self) -> Option<Active> {
        (self.seconds > 0.0).then_some(Active {
            gpu_j: self.gpu_j,
            cpu_j: (!self.cpu_missing).then_some(self.cpu_j),
            seconds: self.seconds,
        })
    }

    /// The counters at `t_ms`, between the two readings around it, or `None` outside them.
    fn counters_at(&self, t_ms: u64) -> Option<Counters> {
        let after = self
            .readings
            .partition_point(|reading| reading.t_ms <= t_ms);
        let before = self.readings.get(after.checked_sub(1)?)?;
        let Some(next) = self.readings.get(after).filter(|_| before.t_ms < t_ms) else {
            return (before.t_ms == t_ms).then_some(Counters {
                gpu_mj: before.gpu_mj.map(|mj| mj as f64),
                cpu_j: before.cpu_j,
                cpu_epoch: before.cpu_epoch,
            });
        };
        let share = (t_ms - before.t_ms) as f64 / (next.t_ms - before.t_ms) as f64;
        let between = |from: f64, to: f64| from + (to - from) * share;
        let cpu_epoch = before
            .cpu_epoch
            .filter(|epoch| next.cpu_epoch == Some(*epoch));
        Some(Counters {
            gpu_mj: before
                .gpu_mj
                .zip(next.gpu_mj)
                .map(|(from, to)| between(from as f64, to as f64)),
            cpu_j: before
                .cpu_j
                .zip(next.cpu_j)
                .and_then(|(from, to)| cpu_epoch.map(|_| between(from, to))),
            cpu_epoch,
        })
    }

    /// The parts of `start_ms..end_ms` no counted window covers.
    fn uncounted(&self, start_ms: u64, end_ms: u64) -> Vec<Window> {
        uncounted_parts(&self.counted, Window { start_ms, end_ms })
    }

    /// Records `window` as counted, joined with the counted windows it overlaps or touches.
    fn mark_counted(&mut self, window: Window) {
        merge_window(&mut self.counted, window);
    }
}

fn uncounted_parts(counted_windows: &[Window], window: Window) -> Vec<Window> {
    let mut parts = Vec::new();
    let mut from = window.start_ms;
    for counted in counted_windows {
        if counted.end_ms <= from {
            continue;
        }
        if counted.start_ms >= window.end_ms {
            break;
        }
        if counted.start_ms > from {
            parts.push(Window {
                start_ms: from,
                end_ms: counted.start_ms,
            });
        }
        from = from.max(counted.end_ms);
    }
    if from < window.end_ms {
        parts.push(Window {
            start_ms: from,
            end_ms: window.end_ms,
        });
    }
    parts
}

fn merge_window(counted_windows: &mut Vec<Window>, window: Window) {
    let first = counted_windows.partition_point(|counted| counted.end_ms < window.start_ms);
    let last = counted_windows.partition_point(|counted| counted.start_ms <= window.end_ms);
    let mut joined = window;
    if first < last {
        joined.start_ms = joined.start_ms.min(counted_windows[first].start_ms);
        joined.end_ms = joined.end_ms.max(counted_windows[last - 1].end_ms);
    }
    counted_windows.splice(first..last, [joined]);
}

mod gateway_output;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod window_tests {
    use super::*;
    use serde_json::json;

    const STEP_MS: u64 = 250;

    fn close(left: f64, right: f64) {
        assert!((left - right).abs() < 1e-6, "{left} != {right}");
    }

    /// A launch sampled every 250 ms for `seconds` whose board draws `gpu_w(t_ms)` watts and
    /// whose CPU package draws `cpu_w(t_ms)`: each step uses the power at its start.
    fn launch(
        seconds: u64,
        gpu_w: impl Fn(u64) -> f64,
        cpu_w: impl Fn(u64) -> f64,
    ) -> ActiveEnergy {
        let mut energy = ActiveEnergy::new();
        let (mut gpu_mj, mut cpu_j) = (1_000_000.0_f64, 0.0_f64);
        let mut t_ms = 0;
        while t_ms <= seconds * 1000 {
            energy.sample(
                Some(Generation::from(1)),
                t_ms,
                Some(crate::units::f64_to_u64_saturating(gpu_mj)),
                Some(cpu_j),
            );
            gpu_mj += gpu_w(t_ms) * STEP_MS as f64;
            cpu_j += cpu_w(t_ms) * STEP_MS as f64 / 1000.0;
            t_ms += STEP_MS;
        }
        energy
    }

    fn busy(from_ms: u64, to_ms: u64) -> impl Fn(u64) -> bool {
        move |t_ms| (from_ms..to_ms).contains(&t_ms)
    }

    fn window(start_ms: u64, end_ms: u64) -> Window {
        Window { start_ms, end_ms }
    }

    /// 100 W board and 50 W package at rest; 400 W and 150 W for the two seconds from a minute in.
    fn rested_launch() -> ActiveEnergy {
        let working = busy(60_000, 62_000);
        launch(
            130,
            |t| if working(t) { 400.0 } else { 100.0 },
            |t| if working(t) { 150.0 } else { 50.0 },
        )
    }

    #[test]
    fn only_the_window_of_a_request_counts_not_the_idle_around_it() {
        let mut energy = rested_launch();
        energy.account(&[window(60_000, 62_000)]);
        let active = energy.active().expect("one window counted");
        close(active.gpu_j, 800.0);
        close(active.cpu_j.expect("the package was read"), 300.0);
        close(active.seconds, 2.0);
        // The whole run drew 13 600 J on the board; none of the 128 idle seconds is in it.
        assert!(active.gpu_j < 13_600.0 / 10.0);
    }

    #[test]
    fn nothing_is_reported_before_a_request_is_counted() {
        let energy = rested_launch();
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn waiting_longer_between_requests_does_not_change_what_a_request_cost() {
        // The same two seconds of work after one minute and after an hour of rest.
        let cost = |rest_s: u64| {
            let working = busy(rest_s * 1000, rest_s * 1000 + 2_000);
            let mut energy = launch(
                rest_s + 10,
                |t| if working(t) { 400.0 } else { 120.0 },
                |t| if working(t) { 150.0 } else { 60.0 },
            );
            energy.account(&[window(rest_s * 1000, rest_s * 1000 + 2_000)]);
            energy.active().expect("counted")
        };
        assert_eq!(cost(60), cost(3_000));
    }

    #[test]
    fn a_window_inside_a_sample_interval_takes_its_share_of_it() {
        let mut energy = ActiveEnergy::new();
        // 100 W on the board and 20 W on the package over one second.
        energy.sample(Some(Generation::from(1)), 0, Some(5_000), Some(1.0));
        energy.sample(Some(Generation::from(1)), 1_000, Some(105_000), Some(21.0));
        energy.account(&[window(250, 750)]);
        let active = energy.active().expect("counted");
        close(active.gpu_j, 50.0);
        close(active.cpu_j.expect("read"), 10.0);
        close(active.seconds, 0.5);
    }

    #[test]
    fn the_same_request_seen_again_counts_once() {
        let mut energy = rested_launch();
        energy.account(&[window(60_000, 62_000)]);
        let once = energy.active();
        energy.account(&[window(60_000, 62_000)]);
        energy.account(&[window(60_000, 62_000), window(60_000, 62_000)]);
        assert_eq!(energy.active(), once);
    }

    #[test]
    fn requests_that_overlap_share_their_energy_once() {
        let working = busy(10_000, 16_000);
        let launch = || {
            launch(
                30,
                |t| if working(t) { 300.0 } else { 100.0 },
                |t| if working(t) { 100.0 } else { 40.0 },
            )
        };
        // 10-14 s and 12-16 s: together the six seconds from 10 to 16.
        let mut forward = launch();
        forward.account(&[window(10_000, 14_000)]);
        forward.account(&[window(12_000, 16_000)]);
        let mut backward = launch();
        backward.account(&[window(12_000, 16_000)]);
        backward.account(&[window(10_000, 14_000)]);
        for energy in [forward, backward] {
            let active = energy.active().expect("counted");
            close(active.gpu_j, 1_800.0);
            close(active.cpu_j.expect("read"), 600.0);
            close(active.seconds, 6.0);
        }
    }

    #[test]
    fn a_request_inside_another_adds_nothing() {
        let mut energy = rested_launch();
        energy.account(&[window(60_000, 62_000)]);
        let outer = energy.active();
        energy.account(&[window(60_500, 61_000)]);
        assert_eq!(energy.active(), outer);
    }

    #[test]
    fn requests_with_idle_between_them_count_their_own_time_only() {
        let first = busy(10_000, 11_000);
        let second = busy(20_000, 21_000);
        let mut energy = launch(
            30,
            |t| if first(t) || second(t) { 400.0 } else { 100.0 },
            |t| if first(t) || second(t) { 150.0 } else { 50.0 },
        );
        energy.account(&[window(10_000, 11_000), window(20_000, 21_000)]);
        let active = energy.active().expect("counted");
        close(active.gpu_j, 800.0);
        close(active.seconds, 2.0);
    }

    #[test]
    fn a_window_that_began_before_the_first_reading_is_left_out_whole() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 10_000, Some(0), Some(0.0));
        energy.sample(
            Some(Generation::from(1)),
            20_000,
            Some(1_000_000),
            Some(100.0),
        );
        energy.account(&[window(5_000, 15_000)]);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn a_window_that_ends_well_after_the_last_reading_waits_for_it() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, Some(0), Some(0.0));
        energy.sample(
            Some(Generation::from(1)),
            10_000,
            Some(1_000_000),
            Some(100.0),
        );
        energy.account(&[window(8_000, 15_000)]);
        assert_eq!(energy.active(), None);
        // Once the readings reach its end the same record counts.
        energy.sample(
            Some(Generation::from(1)),
            16_000,
            Some(1_600_000),
            Some(160.0),
        );
        energy.account(&[window(8_000, 15_000)]);
        let active = energy.active().expect("counted now");
        close(active.gpu_j, 700.0);
        close(active.seconds, 7.0);
    }

    #[test]
    fn a_window_a_hair_past_the_last_reading_is_cut_to_it() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, Some(0), Some(0.0));
        energy.sample(
            Some(Generation::from(1)),
            10_000,
            Some(1_000_000),
            Some(100.0),
        );
        energy.account(&[window(8_000, 10_300)]);
        let active = energy.active().expect("counted");
        close(active.gpu_j, 200.0);
        close(active.seconds, 2.0);
    }

    #[test]
    fn a_window_that_took_no_time_counts_nothing() {
        let mut energy = rested_launch();
        energy.account(&[window(61_000, 61_000), window(62_000, 61_000)]);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn a_new_launch_starts_over() {
        let mut energy = rested_launch();
        energy.account(&[window(60_000, 62_000)]);
        assert!(energy.active().is_some());
        energy.sample(Some(Generation::from(2)), 200_000, Some(5), Some(5.0));
        assert_eq!(energy.generation(), Some(Generation::from(2)));
        assert_eq!(energy.active(), None);
        // Its readings start at 200 s: a window before them is not in this launch.
        energy.account(&[window(60_000, 62_000)]);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn a_stopped_model_has_nothing() {
        let mut energy = rested_launch();
        energy.account(&[window(60_000, 62_000)]);
        energy.follow(None);
        assert_eq!(energy.generation(), None);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn without_a_board_counter_nothing_is_counted() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, None, Some(0.0));
        energy.sample(Some(Generation::from(1)), 10_000, None, Some(100.0));
        energy.account(&[window(2_000, 4_000)]);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn without_a_cpu_source_the_board_alone_is_reported() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, Some(0), None);
        energy.sample(Some(Generation::from(1)), 10_000, Some(1_000_000), None);
        energy.account(&[window(2_000, 4_000)]);
        let active = energy.active().expect("counted");
        close(active.gpu_j, 200.0);
        assert_eq!(active.cpu_j, None);
    }

    #[test]
    fn a_window_the_package_was_not_read_for_takes_its_figure_away() {
        let mut energy = ActiveEnergy::new();
        for second in 0..=20 {
            let cpu = (!(9..=12).contains(&second)).then_some(second as f64 * 50.0);
            energy.sample(
                Some(Generation::from(1)),
                second * 1000,
                Some(second * 100_000),
                cpu,
            );
        }
        energy.account(&[window(2_000, 4_000)]);
        assert_eq!(energy.active().expect("counted").cpu_j, Some(100.0));
        // Neither end of this one has a package reading: its board energy counts, the
        // package total is no longer the whole of it, so it is not reported.
        energy.account(&[window(10_000, 11_000)]);
        let active = energy.active().expect("counted");
        close(active.gpu_j, 300.0);
        assert_eq!(active.cpu_j, None);
        energy.account(&[window(15_000, 16_000)]);
        assert_eq!(energy.active().expect("counted").cpu_j, None);
    }

    #[test]
    fn a_counter_that_restarted_is_not_negative_energy() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, Some(9_000_000), Some(0.0));
        energy.sample(Some(Generation::from(1)), 5_000, Some(100), Some(10.0));
        energy.account(&[window(1_000, 4_000)]);
        assert_eq!(energy.active(), None);
    }

    #[test]
    fn readings_older_than_an_hour_are_dropped() {
        let mut energy = ActiveEnergy::new();
        let hour = 3_600_000;
        for t_ms in (0..=2 * hour + 10_000).step_by(1_000) {
            energy.sample(
                Some(Generation::from(1)),
                t_ms,
                Some(t_ms * 100),
                Some(t_ms as f64 / 20.0),
            );
        }
        // A request from the first minute no longer has readings to count.
        energy.account(&[window(10_000, 20_000)]);
        assert_eq!(energy.active(), None);
        // One from the last minutes does.
        energy.account(&[window(2 * hour, 2 * hour + 5_000)]);
        close(energy.active().expect("counted").gpu_j, 500.0);
    }

    #[test]
    fn a_clock_that_steps_back_drops_the_readings_from_the_future() {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(1)), 0, Some(0), Some(0.0));
        energy.sample(
            Some(Generation::from(1)),
            10_000,
            Some(1_000_000),
            Some(100.0),
        );
        energy.sample(
            Some(Generation::from(1)),
            20_000,
            Some(2_000_000),
            Some(200.0),
        );
        energy.sample(
            Some(Generation::from(1)),
            12_000,
            Some(1_200_000),
            Some(120.0),
        );
        // 12 s is now the newest reading; the 20 s one is from a future that did not happen.
        energy.account(&[window(10_000, 18_000)]);
        assert_eq!(energy.active(), None);
        energy.account(&[window(10_000, 12_000)]);
        close(energy.active().expect("counted").gpu_j, 200.0);
    }

    #[test]
    fn only_a_backend_that_times_its_requests_has_windows() {
        let telemetry = json!({"recent_requests": [{"ended_ms": 62_000, "duration_ms": 2_000}]});
        for kind in [
            BackendKind::Strata,
            BackendKind::NInfer,
            BackendKind::LlamaCpp,
        ] {
            assert_eq!(
                Window::from_telemetry(Some(kind), &telemetry),
                vec![window(60_000, 62_000)],
                "{kind:?}"
            );
        }
        for kind in [BackendKind::FreeToken, BackendKind::Vllm] {
            assert_eq!(
                Window::from_telemetry(Some(kind), &telemetry),
                Vec::new(),
                "{kind:?}"
            );
        }
        assert_eq!(Window::from_telemetry(None, &telemetry), Vec::new());
    }

    /// Deterministic constant-power samples isolate five request windows from idle time.
    #[test]
    fn synthetic_burst_counts_energy_only_inside_request_windows() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/active-energy/synthetic-burst.json"
        ))
        .unwrap();
        let mut energy = ActiveEnergy::new();
        let (mut first_ms, mut last_ms) = (u64::MAX, 0);
        let (mut first_mj, mut last_mj) = (0, 0);
        for tick in fixture["ticks"].as_array().unwrap() {
            let (t_ms, gpu_mj) = (tick[0].as_u64().unwrap(), tick[1].as_u64().unwrap());
            energy.sample(
                Some(Generation::from(1)),
                t_ms,
                Some(gpu_mj),
                tick[2].as_f64(),
            );
            if first_ms == u64::MAX {
                (first_ms, first_mj) = (t_ms, gpu_mj);
            }
            (last_ms, last_mj) = (t_ms, gpu_mj);
        }
        let telemetry = json!({"recent_requests": fixture["records"]});
        energy.account(&Window::from_telemetry(
            Some(BackendKind::Strata),
            &telemetry,
        ));
        let active = energy.active().expect("five requests counted");

        let truth = fixture["truth_gpu_j"].as_f64().unwrap();
        let error = (active.gpu_j - truth) / truth;
        // The quarter-second ring under-reads a window's edges a little: never by 6 %.
        assert!(
            (-0.06..=0.01).contains(&error),
            "{} J against {truth} J",
            active.gpu_j
        );
        // The five requests took 5.8 s of the twelve; the synthetic board remains powered while idle.
        close(active.seconds, 5.8);
        let whole = (last_mj - first_mj) as f64 / 1000.0;
        assert!(
            active.gpu_j < whole * 0.75,
            "{} J of {whole} J",
            active.gpu_j
        );
        assert!(last_ms - first_ms >= 11_000);
        // The synthetic CPU package draws 100 watts.
        let cpu = active.cpu_j.expect("the package was read");
        assert!((40.0..160.0).contains(&(cpu / active.seconds)), "{cpu} J");
    }

    #[test]
    fn windows_come_from_the_records_of_a_telemetry() {
        let records = json!([
            {"ended_ms": 62_000, "duration_ms": 2_000, "output_tokens": 10},
            {"ended_ms": 70_000, "duration_ms": 400},
            {"ended_ms": 80_000, "duration_ms": 0},
            {"ended_ms": 90_000},
            {"duration_ms": 500},
            {"ended_ms": 1_000, "duration_ms": 5_000},
            "junk"
        ]);
        assert_eq!(
            Window::from_records(&records),
            vec![window(60_000, 62_000), window(69_600, 70_000)]
        );
        assert_eq!(Window::from_records(&json!(null)), Vec::new());
        assert_eq!(Window::from_records(&json!({})), Vec::new());
    }
}
