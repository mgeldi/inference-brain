//! The last hour of speed, one sample a second, for the SPEED chart, and the live energy per
//! token.
//!
//! Live samples come from the snapshots the loop ingests; at start the daemon's own history
//! (`/telemetry/history`, 5 s samples) fills in what happened before the TUI was opened.
//! A sample's fields are `None` where the value was not known, never a made-up zero.

use super::derive::joules_per_token;
use super::state::SpeedWindow;
use crate::units::{f64_to_u64_saturating, to_i64_saturating};
use serde_json::Value;

/// One hour at one sample a second.
pub(crate) const CAPACITY: usize = 3600;
pub(crate) const SECOND_MS: u64 = 1_000;
/// Energy per token is measured over at least this long.
const ENERGY_WINDOW_MS: u64 = 10_000;
/// Counter readings older than this (before the newest) are of no use any more.
const COUNTER_KEEP_MS: u64 = 30_000;
/// The load sparkline has this many bars over the window; the gauge resamples them to its width.
pub(crate) const SPARK_BARS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    pub t_ms: u64,
    pub decode_tps: Option<f64>,
    pub prompt_tps: Option<f64>,
    pub gpu_util: Option<f64>,
    pub power_w: Option<f64>,
}

/// The cumulative board energy and generated-token counters at one instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Counters {
    pub energy_mj: u64,
    pub generated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CounterReading {
    t_ms: u64,
    counters: Counters,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SpeedHistory {
    /// Oldest first, at most one per second.
    samples: Vec<Sample>,
    /// Oldest first, the last half minute.
    readings: Vec<CounterReading>,
    /// When the finished requests already painted into the samples ended, oldest first.
    painted: Vec<u64>,
}

/// A finished request as the chart paints it (see [`SpeedHistory::paint`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Finished {
    pub ended_ms: u64,
    pub duration_ms: u64,
    pub ttft_ms: Option<u64>,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub decode_tps: Option<f64>,
}

/// How many painted requests are remembered (the daemon's ring holds 32).
const PAINTED_KEEP: usize = 64;

fn second(t_ms: u64) -> u64 {
    t_ms / SECOND_MS
}

/// Which rate [`SpeedHistory::raise`] raises.
#[derive(Clone, Copy)]
enum Field {
    Decode,
    Prompt,
}

impl Field {
    fn of(self, sample: &mut Sample) -> &mut Option<f64> {
        match self {
            Field::Decode => &mut sample.decode_tps,
            Field::Prompt => &mut sample.prompt_tps,
        }
    }
}

/// The samples of the last `window_ms`, counted back from the newest one (`samples` oldest
/// first); a history shorter than the window is all of it.
fn within(samples: &[Sample], window_ms: u64) -> &[Sample] {
    let Some(newest) = samples.last() else {
        return &[];
    };
    // The samples after `newest - window`.
    let start = newest.t_ms.checked_sub(window_ms).map_or(0, |cutoff| {
        samples.partition_point(|sample| sample.t_ms <= cutoff)
    });
    &samples[start..]
}

impl SpeedHistory {
    /// Adds a live sample. One in the same second as the newest replaces it (the later look
    /// wins); one older than the newest is dropped, which only a clock stepping back causes.
    /// `counters` are the energy and token counters read at the same moment, when both are
    /// known. Returns whether the sample opened a new second, which is when the chart has a
    /// new point.
    pub(crate) fn push(&mut self, sample: Sample, counters: Option<Counters>) -> bool {
        let mut opened = false;
        match self.samples.last_mut() {
            Some(last) if second(last.t_ms) == second(sample.t_ms) => *last = sample,
            Some(last) if second(last.t_ms) > second(sample.t_ms) => return false,
            _ => {
                self.samples.push(sample);
                opened = true;
                if self.samples.len() > CAPACITY {
                    self.samples.remove(0);
                }
            }
        }
        // A snapshot without counters is skipped: one blip must not throw the readings away. A
        // model that stays gone (no model, the GPU lent) is left behind by the staleness rule
        // in `joules_per_token`.
        if let Some(counters) = counters {
            self.push_reading(CounterReading {
                t_ms: sample.t_ms,
                counters,
            });
        }
        opened
    }

    fn push_reading(&mut self, reading: CounterReading) {
        // A counter that went backwards means the model restarted: nothing before it counts.
        if self.readings.last().is_some_and(|last| {
            last.counters.energy_mj > reading.counters.energy_mj
                || last.counters.generated > reading.counters.generated
        }) {
            self.readings.clear();
        }
        match self.readings.last_mut() {
            Some(last) if second(last.t_ms) == second(reading.t_ms) => *last = reading,
            _ => self.readings.push(reading),
        }
        let keep_from = reading.t_ms.saturating_sub(COUNTER_KEEP_MS);
        self.readings.retain(|kept| kept.t_ms >= keep_from);
    }

    /// Forgets everything: the model changed, and its history says nothing about the new one.
    pub(crate) fn reset(&mut self) {
        self.samples.clear();
        self.readings.clear();
        self.painted.clear();
    }

    /// Paints finished requests into the samples: every second a request was decoding gets at
    /// least its mean decode rate, and every second it was reading its prompt at least its
    /// prompt rate. A request shorter than the snapshot interval (a 7-token answer in 40 ms)
    /// never shows in a live sample; this way it still has its bar, as RECENT has its row.
    ///
    /// A request is painted once, when its last second is behind the newest sample's (the
    /// newest second's sample is still replaced by each look, which would drop the paint), and
    /// only raises values, so painting again changes nothing. A second without a sample gets
    /// one, with the GPU readings of the sample before it when that is at most
    /// [`CARRY_SECONDS`] older (so the GPU charts keep bridging the poll's skipped seconds).
    /// Returns whether a sample changed.
    pub(crate) fn paint(&mut self, finished: &[Finished]) -> bool {
        let Some(newest) = self.samples.last().map(|sample| second(sample.t_ms)) else {
            return false;
        };
        let mut changed = false;
        for request in finished {
            if second(request.ended_ms) >= newest || self.painted.contains(&request.ended_ms) {
                continue;
            }
            self.painted.push(request.ended_ms);
            if self.painted.len() > PAINTED_KEEP {
                self.painted.remove(0);
            }
            let started = request.ended_ms.saturating_sub(request.duration_ms);
            let decode = request
                .decode_tps
                .filter(|rate| rate.is_finite() && *rate > 0.0 && request.output_tokens > 0);
            let decode_from = decode.map_or(request.ended_ms, |rate| {
                let decode_ms = f64_to_u64_saturating(request.output_tokens as f64 / rate * 1000.0);
                request.ended_ms.saturating_sub(decode_ms).max(started)
            });
            if let Some(rate) = decode {
                changed |= self.raise(decode_from, request.ended_ms, Field::Decode, rate);
            }
            let fresh = request.prompt_tokens.saturating_sub(request.cached_tokens);
            if let Some(ttft) = request.ttft_ms.filter(|ttft| *ttft > 0)
                && fresh > 0
            {
                let rate = fresh as f64 * 1000.0 / ttft as f64;
                let prefill_to = started.saturating_add(ttft).min(decode_from).max(started);
                changed |= self.raise(started, prefill_to, Field::Prompt, rate);
            }
        }
        changed
    }

    /// Raises `field` to at least `rate` in every second from `from_ms` to `to_ms`. Seconds more
    /// than the held hour before the newest sample are left alone; seconds before the oldest
    /// sample are not (a TUI opened a minute ago still paints the requests RECENT lists).
    fn raise(&mut self, from_ms: u64, to_ms: u64, field: Field, rate: f64) -> bool {
        let Some(newest) = self.samples.last().map(|sample| second(sample.t_ms)) else {
            return false;
        };
        let held_from = newest.saturating_sub(CAPACITY as u64 - 1);
        let mut changed = false;
        for at_second in second(from_ms).max(held_from)..=second(to_ms) {
            changed |= self.raise_second(at_second, field, rate);
        }
        let excess = self.samples.len().saturating_sub(CAPACITY);
        self.samples.drain(..excess);
        changed
    }

    /// Raises `field` of the sample of second `at_second` to at least `rate`; a second with no
    /// sample gets one, which carries the GPU readings of the sample before it when that is
    /// near enough. Returns whether anything changed.
    fn raise_second(&mut self, at_second: u64, field: Field, rate: f64) -> bool {
        let at = self
            .samples
            .partition_point(|sample| second(sample.t_ms) < at_second);
        if let Some(sample) = self
            .samples
            .get_mut(at)
            .filter(|sample| second(sample.t_ms) == at_second)
        {
            let slot = field.of(sample);
            if slot.is_none_or(|value| value < rate) {
                *slot = Some(rate);
                return true;
            }
            return false;
        }
        let before = at
            .checked_sub(1)
            .map(|index| self.samples[index])
            .filter(|before| at_second - second(before.t_ms) <= CARRY_SECONDS);
        let mut sample = Sample {
            t_ms: at_second * SECOND_MS,
            decode_tps: None,
            prompt_tps: None,
            gpu_util: before.and_then(|before| before.gpu_util),
            power_w: before.and_then(|before| before.power_w),
        };
        *field.of(&mut sample) = Some(rate);
        self.samples.insert(at, sample);
        true
    }

    /// The samples of the last `window`, counted back from the newest one.
    #[cfg(test)]
    pub(crate) fn window(&self, window: SpeedWindow) -> &[Sample] {
        within(&self.samples, window.millis())
    }

    /// Every sample held, oldest first: the last hour at one a second.
    pub(crate) fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Joules per generated token over the last 10 s or a little more; `None` until there
    /// are readings that far apart, when no token was generated in between, and once the
    /// newest reading is more than twice that window older than the newest sample.
    pub(crate) fn joules_per_token(&self) -> Option<f64> {
        let newest = self.readings.last()?;
        let latest = self
            .samples
            .last()
            .map_or(newest.t_ms, |sample| sample.t_ms);
        if latest.saturating_sub(newest.t_ms) > 2 * ENERGY_WINDOW_MS {
            return None;
        }
        let base = self
            .readings
            .iter()
            .rev()
            .find(|reading| reading.t_ms + ENERGY_WINDOW_MS <= newest.t_ms)?;
        let energy = newest
            .counters
            .energy_mj
            .checked_sub(base.counters.energy_mj)?;
        let tokens = newest
            .counters
            .generated
            .checked_sub(base.counters.generated)?;
        joules_per_token(energy, tokens)
    }

    /// Fills in the time before the TUI started from the daemon's `/telemetry/history` answer.
    ///
    /// Each 5 s sample stands for the seconds it covers. A sample whose field is `null` is
    /// unknown there, and gaps between samples stay gaps. Where a live sample already exists
    /// it wins. Returns whether anything was taken: an answer that does not parse, or that
    /// belongs to another model lifecycle than the snapshot's (`snapshot_generation`), is
    /// ignored.
    pub(crate) fn seed(&mut self, history_json: &str, snapshot_generation: Option<u64>) -> bool {
        let Some((seeded, readings)) = parse_history(history_json, snapshot_generation) else {
            return false;
        };
        if seeded.is_empty() {
            return false;
        }
        self.samples = merge_by_second(seeded, std::mem::take(&mut self.samples));
        self.adopt_earlier_readings(readings);
        true
    }

    /// The daemon's counters come first in time; the live ones we already hold follow.
    fn adopt_earlier_readings(&mut self, mut readings: Vec<CounterReading>) {
        let first_live = self.readings.first().map(|reading| reading.t_ms);
        readings.retain(|reading| first_live.is_none_or(|first| reading.t_ms < first));
        if let Some(newest) = readings.last().map(|reading| reading.t_ms) {
            readings.retain(|reading| reading.t_ms + COUNTER_KEEP_MS >= newest);
        }
        readings.append(&mut self.readings);
        self.readings = readings;
    }
}

/// The samples (one per second) and the counter readings of a `/telemetry/history` answer; `None`
/// for one that does not parse or belongs to another lifecycle than `snapshot_generation`.
fn parse_history(
    history_json: &str,
    snapshot_generation: Option<u64>,
) -> Option<(Vec<Sample>, Vec<CounterReading>)> {
    let history = serde_json::from_str::<Value>(history_json).ok()?;
    let samples = history["samples"].as_array()?;
    let generation = history["generation"].as_u64();
    if generation.is_none() || generation != snapshot_generation {
        return None;
    }
    let interval_ms = history["interval_ms"].as_u64().unwrap_or(5 * SECOND_MS);
    let covers = (interval_ms / SECOND_MS).clamp(1, 60);
    let mut seeded: Vec<Sample> = Vec::with_capacity(samples.len() * covers as usize);
    let mut readings: Vec<CounterReading> = Vec::new();
    for sample in samples {
        let Some(t_ms) = sample["t_ms"].as_u64() else {
            continue;
        };
        expand_sample(&mut seeded, sample, t_ms, covers);
        if let (Some(energy_mj), Some(generated)) =
            (sample["energy_mj"].as_u64(), sample["generated"].as_u64())
        {
            readings.push(CounterReading {
                t_ms,
                counters: Counters {
                    energy_mj,
                    generated,
                },
            });
        }
    }
    Some((seeded, readings))
}

/// Appends the `covers` seconds one history sample stands for, ending at `t_ms`; a second that
/// `seeded` already has stays as it is. A field that is `null` is unknown there.
fn expand_sample(seeded: &mut Vec<Sample>, sample: &Value, t_ms: u64, covers: u64) {
    let number = |key: &str| sample[key].as_f64().filter(|value| value.is_finite());
    let expanded = Sample {
        t_ms,
        decode_tps: number("decode_tps"),
        prompt_tps: number("prompt_tps"),
        gpu_util: number("gpu_util"),
        power_w: number("power_w"),
    };
    // A sample is taken at the end of the seconds it covers.
    for back in (0..covers).rev() {
        let Some(t_ms) = t_ms.checked_sub(back * SECOND_MS) else {
            continue;
        };
        let expanded = Sample { t_ms, ..expanded };
        match seeded.last() {
            Some(last) if second(last.t_ms) >= second(t_ms) => {}
            _ => seeded.push(expanded),
        }
    }
}

/// `seeded` and `live` merged by second, the newest [`CAPACITY`] of them; a live sample beats a
/// seeded one field by field.
fn merge_by_second(seeded: Vec<Sample>, live: Vec<Sample>) -> Vec<Sample> {
    let mut merged = Vec::with_capacity(seeded.len() + live.len());
    let (mut old, mut new) = (seeded.into_iter().peekable(), live.into_iter().peekable());
    loop {
        match (old.peek(), new.peek()) {
            (Some(a), Some(b)) if second(a.t_ms) < second(b.t_ms) => merged.extend(old.next()),
            (Some(a), Some(b)) if second(a.t_ms) == second(b.t_ms) => {
                merged.push(prefer_live(*a, *b));
                old.next();
                new.next();
            }
            (_, Some(_)) => merged.extend(new.next()),
            (Some(_), None) => merged.extend(old.next()),
            (None, None) => break,
        }
    }
    let excess = merged.len().saturating_sub(CAPACITY);
    merged.drain(..excess);
    merged
}

/// The live sample, and what it does not know (a second painted from a finished request has no
/// GPU readings) filled in from the seeded one.
fn prefer_live(seeded: Sample, live: Sample) -> Sample {
    Sample {
        decode_tps: live.decode_tps.or(seeded.decode_tps),
        prompt_tps: live.prompt_tps.or(seeded.prompt_tps),
        gpu_util: live.gpu_util.or(seeded.gpu_util),
        power_w: live.power_w.or(seeded.power_w),
        ..live
    }
}

// ---- the charts' data -------------------------------------------------------------------------

/// Where the buckets of a history chart lie: one bucket is `bucket_ms` of absolute time (a
/// sample belongs to bucket `t_ms / bucket_ms`, whatever "now" is), drawn at least `per` columns
/// wide, with spare columns spread across the buckets. The chart shows the newest `buckets`
/// of them with the newest at the right edge.
///
/// A finished bucket never changes: only the newest one still fills, and when the next one
/// opens the picture moves left by whole buckets and nothing else. The size depends on the
/// window and the plot's width alone, so it stays while the terminal does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub bucket_ms: u64,
    pub buckets: usize,
    pub per: usize,
}

/// The grid for `window_ms` over `dot_columns`, with no bucket shorter than `min_bucket_ms`
/// (a sample a second makes buckets of a second the least that is not striped). A window that
/// has fewer buckets than dot columns draws each one several columns wide.
pub(crate) fn grid(window_ms: u64, dot_columns: usize, min_bucket_ms: u64) -> Grid {
    let columns = dot_columns.max(1);
    let bucket_ms = window_ms.div_ceil(columns as u64).max(min_bucket_ms).max(1);
    let buckets = usize::try_from(window_ms.div_ceil(bucket_ms))
        .unwrap_or(columns)
        .clamp(1, columns);
    Grid {
        bucket_ms,
        buckets,
        per: (columns / buckets).max(1),
    }
}

/// How a bucket's samples become its one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Agg {
    /// The highest value: bursts stay visible whatever the bucket's length.
    Max,
    /// The mean of all the known values.
    Mean,
    /// The mean of the values above zero (the speed while it was running); zero when the
    /// known values are all zero.
    MeanActive,
}

/// Samples at most this many whole seconds apart (second 8 and second 11 are three) had no real
/// silence between them: a poll that skipped a second or two (the poll takes a second plus the
/// accept and mailbox latency) is not a gap in the data. Whole seconds, not milliseconds: the
/// newest sample's time grows within its second, and a comparison of raw times would flip a
/// finished bucket between filled and empty as the sample is replaced.
const CARRY_SECONDS: u64 = 3;

/// The value of each of the grid's buckets, oldest first and the newest sample's bucket last,
/// from `samples` (oldest first). A bucket with no known value is `None`.
///
/// A bucket that holds no sample but lies between two samples at most [`CARRY_SECONDS`] seconds
/// apart takes the earlier one's value, so a second the poll skipped is not a hole in a chart of
/// one-second buckets. Whether it is filled depends only on the seconds of the two samples
/// around it, so a finished bucket never changes afterwards, whichever look of the newest
/// second is the sample.
pub(crate) fn bucketed(
    samples: &[Sample],
    pick: fn(&Sample) -> Option<f64>,
    agg: Agg,
    grid: Grid,
) -> Vec<Option<f64>> {
    accumulate(samples, pick, grid)
        .iter()
        .map(|acc| acc.value(agg))
        .collect()
}

/// What the values that fall in one bucket add up to.
#[derive(Clone, Copy, Default)]
struct Acc {
    count: u32,
    sum: f64,
    max: f64,
    active: u32,
    active_sum: f64,
}

impl Acc {
    fn add(&mut self, value: f64) {
        self.max = if self.count == 0 {
            value
        } else {
            self.max.max(value)
        };
        self.count += 1;
        self.sum += value;
        if value > 0.0 {
            self.active += 1;
            self.active_sum += value;
        }
    }

    /// The bucket's one value; `None` when no value fell in it.
    fn value(&self, agg: Agg) -> Option<f64> {
        (self.count > 0).then(|| match agg {
            Agg::Max => self.max,
            Agg::Mean => self.sum / f64::from(self.count),
            Agg::MeanActive if self.active > 0 => self.active_sum / f64::from(self.active),
            Agg::MeanActive => 0.0,
        })
    }
}

/// The values of `samples` (oldest first) added up per bucket of the grid, the newest sample's
/// bucket last; a sample skipped by the poll carries the earlier value over its buckets.
fn accumulate(samples: &[Sample], pick: fn(&Sample) -> Option<f64>, grid: Grid) -> Vec<Acc> {
    let mut accs = vec![Acc::default(); grid.buckets];
    let Some(newest) = samples.last() else {
        return accs;
    };
    let last = to_i64_saturating(newest.t_ms / grid.bucket_ms);
    let first = last - (i64::try_from(grid.buckets).unwrap_or(i64::MAX) - 1);
    let mut add = |bucket: i64, value: f64| {
        if let Some(acc) = usize::try_from(bucket - first)
            .ok()
            .and_then(|slot| accs.get_mut(slot))
        {
            acc.add(value);
        }
    };
    // Samples before the first bucket's start are not on the chart, but the last of them
    // can still carry into it.
    let from = u64::try_from(first).unwrap_or(0) * grid.bucket_ms;
    let begin = samples.partition_point(|sample| sample.t_ms < from);
    let mut earlier: Option<(&Sample, i64)> = None;
    for sample in &samples[begin.saturating_sub(1)..] {
        let bucket = to_i64_saturating(sample.t_ms / grid.bucket_ms);
        if let Some((before, before_bucket)) = earlier
            && second(sample.t_ms).saturating_sub(second(before.t_ms)) <= CARRY_SECONDS
            && let Some(value) = pick(before)
        {
            for skipped in before_bucket + 1..bucket {
                add(skipped, value);
            }
        }
        if let Some(value) = pick(sample) {
            add(bucket, value);
        }
        earlier = Some((sample, bucket));
    }
    accs
}

/// The charts' data, prepared once when the samples or the window change so that drawing does
/// no arithmetic beyond bucketing and no formatting.
///
/// What is drawn is not here: the bars come from [`bucketed`] over the held samples at the
/// plot's width. What is here is what must not move while the data does: the axes' upper ends,
/// held until the data leaves their range ([`ChartData::build_held`]), and the peaks the
/// headings quote.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChartData {
    /// The decode and prompt axes' upper ends in tok/s: a round number (1, 1.5, 2, 2.5, 3, 4, 5,
    /// 6 or 8 times a power of ten) above the window's highest rate, kept until a rate leaves it
    /// or the whole window falls below [`HOLD_LOWER`] of it.
    pub decode_max: f64,
    pub prompt_max: f64,
    /// The window's length in seconds.
    pub window_s: f64,
    /// The highest decode and prompt rates in the window; `None` when none was known.
    pub peak_decode: Option<f64>,
    pub peak_prompt: Option<f64>,
    /// GPU load over the window as [`SPARK_BARS`] bars, oldest first: `0..=8` eighths of a
    /// cell, `None` where no load was known.
    pub spark: Vec<Option<u8>>,
    /// How many samples the window holds.
    pub samples: usize,
    /// The highest board power in the window; `None` when none was known.
    pub power_peak: Option<f64>,
    /// The POWER axis's upper end in watts, a round number held like the decode axis (the
    /// view raises it to the power limit when that is higher).
    pub power_max: f64,
    /// Some GPU reading (load or power) lies in the window: the GPU history has data.
    pub gpu_known: bool,
    /// The highest per-minute mean decode rate of the last hour and its held axis end, for the
    /// HOUR chart; `None` when the model has not decoded in the hour.
    pub hour_peak: Option<f64>,
    pub hour_max: f64,
}

/// An axis is lowered only when the highest value of the window is under this share of it.
pub(crate) const HOLD_LOWER: f64 = 0.6;

/// The HOUR chart: the last hour, a bucket a minute.
pub(crate) const HOUR_MS: u64 = 3_600_000;
pub(crate) const HOUR_BUCKET_MS: u64 = 60_000;
const HOUR_GRID: Grid = Grid {
    bucket_ms: HOUR_BUCKET_MS,
    buckets: 60,
    per: 1,
};

/// The axis ends within a decade, in tenths of it: no step is more than half as large again as
/// the one before (1 to 1.5 is the widest), so a peak never leaves more than a third of the
/// axis empty (a 309 tok/s peak reads a 400 axis, where 1, 2, 2.5, 5 gave 500).
const NICE_STEPS: [f64; 10] = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];

/// The smallest round number (1, 1.5, 2, 2.5, 3, 4, 5, 6 or 8 times a power of ten) that is at
/// least `value`; 1 for a value that is zero, negative or not a number.
pub(crate) fn nice_ceiling(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 1.0;
    }
    let magnitude = 10_f64.powf(value.log10().floor());
    let mantissa = value / magnitude;
    let step = NICE_STEPS
        .iter()
        .copied()
        .find(|step| mantissa <= step * (1.0 + 1e-9))
        .unwrap_or(10.0);
    step * magnitude
}

/// The axis end for a window whose highest value is `peak`, given the end it had (`held`, for
/// the same window): kept while the peak lies between [`HOLD_LOWER`] of it and the end itself,
/// else the round number above the peak. A window with nothing above zero keeps what it had.
pub(crate) fn held_axis(peak: Option<f64>, held: Option<f64>) -> f64 {
    let Some(peak) = peak.filter(|peak| *peak > 0.0) else {
        return held.unwrap_or(1.0);
    };
    match held {
        Some(held) if peak <= held && peak >= held * HOLD_LOWER => held,
        _ => nice_ceiling(peak),
    }
}

/// The window's GPU load as [`SPARK_BARS`] bars, each the mean of the samples in one absolute
/// bucket, in eighths of a cell.
fn spark_bars(samples: &[Sample], window_ms: u64) -> Vec<Option<u8>> {
    let grid = Grid {
        bucket_ms: window_ms.div_ceil(SPARK_BARS as u64).max(1),
        buckets: SPARK_BARS,
        per: 1,
    };
    bucketed(samples, |sample| sample.gpu_util, Agg::Mean, grid)
        .into_iter()
        .map(|load| {
            load.map(|load| {
                let eighths = f64_to_u64_saturating((load.clamp(0.0, 100.0) / 100.0 * 8.0).round());
                u8::try_from(eighths).unwrap_or(u8::MAX)
            })
        })
        .collect()
}

fn highest(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(f64::max)
}

impl ChartData {
    /// The chart of `samples` (every sample held, oldest first) for a chart `window` long, with
    /// its axes fresh.
    pub(crate) fn build(samples: &[Sample], window: SpeedWindow) -> ChartData {
        ChartData::build_held(samples, window, None)
    }

    /// The chart of `samples`, keeping the axes of `held` (the chart built before for the same
    /// window) where the data still fits them.
    pub(crate) fn build_held(
        samples: &[Sample],
        window: SpeedWindow,
        held: Option<&ChartData>,
    ) -> ChartData {
        let in_window = within(samples, window.millis());
        let window_s = window.millis() as f64 / SECOND_MS as f64;
        // Axes carry over only between looks at the same window of the same history.
        let held = held
            .filter(|held| !in_window.is_empty() && held.samples > 0 && held.window_s == window_s);
        let known = |value: fn(&Sample) -> Option<f64>| {
            in_window
                .iter()
                .filter_map(value)
                .filter(|value| value.is_finite())
                .map(|value| value.max(0.0))
        };
        let peak_decode = highest(known(|sample| sample.decode_tps));
        let peak_prompt = highest(known(|sample| sample.prompt_tps));
        let power_peak = highest(known(|sample| sample.power_w));

        let minutes = bucketed(
            within(samples, HOUR_MS),
            |sample| sample.decode_tps,
            Agg::MeanActive,
            HOUR_GRID,
        );
        let hour_peak = highest(minutes.into_iter().flatten()).filter(|peak| *peak > 0.0);
        ChartData {
            decode_max: held_axis(peak_decode, held.map(|held| held.decode_max)),
            prompt_max: held_axis(peak_prompt, held.map(|held| held.prompt_max)),
            window_s,
            peak_decode,
            peak_prompt,
            spark: spark_bars(in_window, window.millis()),
            samples: in_window.len(),
            power_peak,
            power_max: held_axis(power_peak, held.map(|held| held.power_max)),
            gpu_known: in_window
                .iter()
                .any(|sample| sample.gpu_util.is_some() || sample.power_w.is_some()),
            hour_peak,
            hour_max: held_axis(hour_peak, held.map(|held| held.hour_max)),
        }
    }

    /// Whether either line has something to draw: some rate in the window is above zero. An
    /// idle model reports a rate of zero every second, which is known but not worth a chart.
    pub(crate) fn has_data(&self) -> bool {
        [self.peak_decode, self.peak_prompt]
            .into_iter()
            .flatten()
            .any(|peak| peak > 0.0)
    }
}

#[cfg(test)]
mod limits_tests;
