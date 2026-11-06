//! The meter: two readings of the sensors become one tick of energy, or nothing.
//!
//! A [`Sample`] is what the sampler read at one instant (the CPU meter's lifetime totals, the
//! board's energy counter or else its power, and who had the machine). [`Meter::tick`] keeps the
//! previous sample and turns the pair into a [`Tick`]: the energy each part used over the time
//! between them. An interval the clocks or the counters do not explain is dropped whole (no
//! energy, no coverage), and so is a part whose reading cannot be believed: the ledger shows
//! both as "not measured", never as zero. Start at [`Meter::tick`]; its rules are the numbered
//! comments below. Pure; the time is in the samples.

use super::Owner;
use crate::host_power::CpuLifetime;
use crate::protocol::energy::GpuSource;
use std::time::{Duration, Instant};

/// The longest interval that still counts as one.
const MAX_INTERVAL: Duration = Duration::from_secs(5);
/// How far the wall clock and the monotonic clock may disagree over one interval, in
/// milliseconds: more is a suspend, a resume or a clock step.
const MAX_CLOCK_SKEW_MS: u64 = 2_000;
/// How much longer than the interval the CPU meter's own time may be, in seconds.
const CPU_TIME_SLACK_S: f64 = 0.5;
/// No CPU package draws this much.
const MAX_CPU_W: f64 = 2_000.0;
/// No board draws this much.
const MAX_GPU_W: f64 = 3_000.0;

/// What the sampler read at one instant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sample {
    pub mono: Instant,
    pub wall_ms: u64,
    /// The CPU meter's lifetime totals; `None` without a source or when it could not be read.
    pub cpu: Option<CpuLifetime>,
    /// The board's energy counter, in millijoules.
    pub gpu_counter_mj: Option<u64>,
    /// The board's power, read only when there is no counter.
    pub gpu_power_w: Option<f64>,
    pub owner: Owner,
}

/// The energy one part used over a tick, and how long that was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Part {
    pub joules: f64,
    pub seconds: f64,
    pub watts: f64,
}

/// The energy of the interval that ended at `at_ms`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tick {
    pub at_ms: u64,
    /// The length of the interval.
    pub seconds: f64,
    pub cpu: Option<Part>,
    pub gpu: Option<Part>,
    pub gpu_source: Option<GpuSource>,
    /// Who had the machine at the end of the interval.
    pub owner: Owner,
}

/// Turns consecutive samples into ticks.
#[derive(Debug, Default)]
pub(crate) struct Meter {
    last: Option<Sample>,
}

impl Meter {
    /// The tick between the previous sample and `now`. `now` becomes the previous sample whatever
    /// the answer is.
    ///
    /// 1. Without a previous sample there is no tick.
    /// 2. The interval is the monotonic difference. There is no tick when it is zero or over
    ///    5 s, when the wall clock went back, or when the wall and monotonic differences
    ///    disagree by more than 2 s.
    /// 3. CPU, 4. GPU by counter and 5. GPU by power: see [`cpu_part`], [`gpu_counter_part`] and
    ///    [`gpu_power_part`].
    /// 6. The owner is the new sample's.
    pub(crate) fn tick(&mut self, now: Sample) -> Option<Tick> {
        let tick = self.last.as_ref().and_then(|last| between(last, &now));
        self.last = Some(now);
        tick
    }
}

fn between(last: &Sample, now: &Sample) -> Option<Tick> {
    let interval = now.mono.checked_duration_since(last.mono)?;
    if interval.is_zero() || interval > MAX_INTERVAL {
        return None;
    }
    let wall_ms = now.wall_ms.checked_sub(last.wall_ms)?;
    let interval_ms = u64::try_from(interval.as_millis()).unwrap_or(u64::MAX);
    if wall_ms.abs_diff(interval_ms) > MAX_CLOCK_SKEW_MS {
        return None;
    }
    let seconds = interval.as_secs_f64();
    let counted = gpu_counter_part(last, now, seconds);
    let (gpu, gpu_source) = match counted {
        Some(part) => (Some(part), Some(GpuSource::Counter)),
        None => match gpu_power_part(now, seconds) {
            Some(part) => (Some(part), Some(GpuSource::Power)),
            None => (None, None),
        },
    };
    Some(Tick {
        at_ms: now.wall_ms,
        seconds,
        cpu: cpu_part(last, now, seconds),
        gpu,
        gpu_source,
        owner: now.owner.clone(),
    })
}

/// Rule 3. Both samples have the meter's totals. The energy `dj` is not negative, the time `ds`
/// the meter covered is positive and at most half a second longer than the interval, and the
/// power `dj / ds` is at most 2 kW. The part is `dj` over `min(ds, interval)`.
fn cpu_part(last: &Sample, now: &Sample, seconds: f64) -> Option<Part> {
    let (before, after) = last.cpu.zip(now.cpu)?;
    let joules = after.joules - before.joules;
    let covered = after.seconds - before.seconds;
    let watts = joules / covered;
    let plausible = joules >= 0.0
        && covered > 0.0
        && covered <= seconds + CPU_TIME_SLACK_S
        && watts <= MAX_CPU_W;
    plausible.then(|| Part {
        joules,
        seconds: covered.min(seconds),
        watts,
    })
}

/// Rule 4. Both samples have the counter and it did not go down; the power it implies is at most
/// 3 kW.
fn gpu_counter_part(last: &Sample, now: &Sample, seconds: f64) -> Option<Part> {
    let (before, after) = last.gpu_counter_mj.zip(now.gpu_counter_mj)?;
    let millijoules = after.checked_sub(before)?;
    // millijoules fit an f64 exactly up to 2^53, far past a counter's step over 5 s
    let joules = millijoules as f64 / 1_000.0;
    let watts = joules / seconds;
    (watts <= MAX_GPU_W).then_some(Part {
        joules,
        seconds,
        watts,
    })
}

/// Rule 5. The new sample has no counter but a finite power between 0 and 3 kW: that power over
/// the interval.
fn gpu_power_part(now: &Sample, seconds: f64) -> Option<Part> {
    if now.gpu_counter_mj.is_some() {
        return None;
    }
    let watts = now.gpu_power_w?;
    let plausible = watts.is_finite() && (0.0..=MAX_GPU_W).contains(&watts);
    plausible.then_some(Part {
        joules: watts * seconds,
        seconds,
        watts,
    })
}
