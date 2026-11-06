//! The last hour of speed, busy time and power, one sample every five seconds.
//! The control plane's observer feeds it; nothing here reads a clock or a socket.
//!
//! What a backend does not report stays unknown (`None`, `null` on the wire)
//! instead of becoming a zero.

use crate::telemetry::{Live, PerLaunch, Totals};
use crate::units::Generation;
use std::collections::VecDeque;

/// Time between two samples.
const INTERVAL_MS: u64 = 5_000;
/// Samples kept: an hour's worth.
const CAP: usize = 720;
/// The span `telemetry.window_1h` covers.
pub(crate) const HOUR_MS: u64 = CAP as u64 * INTERVAL_MS;

/// One point of the graph. `prompt_s`, `decode_s`, `energy_mj` and `generated`
/// are running totals of the model process: a span's share is the difference
/// between two samples. The rates are those of the interval before the sample.
/// Rates, seconds and power go out rounded to a tenth; the ring keeps them exact.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub(crate) struct HistorySample {
    pub t_ms: u64,
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub prompt_tps: Option<f64>,
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub decode_tps: Option<f64>,
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub prompt_s: Option<f64>,
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub decode_s: Option<f64>,
    pub gpu_util: Option<u32>,
    #[serde(serialize_with = "crate::units::serialize_tenths")]
    pub power_w: Option<f64>,
    pub energy_mj: Option<u64>,
    pub generated: Option<u64>,
}

/// What one observation of the process saw: its counters, the board and the live speeds.
#[derive(Clone, Copy)]
pub(crate) struct Observed<'a> {
    pub totals: &'a Totals,
    pub gpu: GpuPoint,
    pub live: Live,
}

/// What the board said at the moment of a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GpuPoint {
    pub util: Option<u32>,
    pub power_w: Option<f64>,
    pub energy_mj: Option<u64>,
}

/// How an hour divides between prefill, decode and idle. A share is left out
/// when the backend reports nothing to work it out from, and `idle_pct` needs
/// both busy shares.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Window {
    pub seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefill_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_j: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated: Option<u64>,
}

/// Running mean of the speeds seen since the last sample.
#[derive(Clone, Copy, Default)]
struct Mean {
    sum: f64,
    count: u32,
}

impl Mean {
    /// Counts `speed` unless it is unknown or not a speed.
    fn add(&mut self, speed: Option<f64>) {
        if let Some(speed) = speed.filter(|speed| speed.is_finite() && *speed >= 0.0) {
            self.sum += speed;
            self.count += 1;
        }
    }

    /// The mean so far, if any speed was counted; starts over.
    fn take(&mut self) -> Option<f64> {
        let mean = (self.count > 0).then(|| self.sum / f64::from(self.count));
        *self = Self::default();
        mean
    }
}

#[derive(Clone)]
pub(crate) struct TelemetryRing {
    generation: Option<Generation>,
    samples: VecDeque<HistorySample>,
    /// Prompt tokens evaluated as of the newest sample, which keeps no count
    /// of them.
    last_evaluated: Option<u64>,
    /// Live speeds since the newest sample.
    prompt_live: Mean,
    decode_live: Mean,
    start_energy_mj: Option<u64>,
}

/// The samples belong to one process: another one's say nothing about it, and a stopped model
/// (`None`) has no history.
impl PerLaunch for TelemetryRing {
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

/// What `json` serializes: the ring, borrowed.
#[derive(serde::Serialize)]
struct RingView<'a> {
    interval_ms: u64,
    generation: Option<Generation>,
    samples: &'a VecDeque<HistorySample>,
}

impl Default for TelemetryRing {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryRing {
    pub(crate) fn new() -> Self {
        Self {
            generation: None,
            samples: VecDeque::with_capacity(CAP),
            last_evaluated: None,
            prompt_live: Mean::default(),
            decode_live: Mean::default(),
            start_energy_mj: None,
        }
    }

    /// Takes in what one observation of the process saw, and keeps a sample of
    /// it when the last one is at least an interval old. Returns whether it did.
    ///
    /// A sample's speed is the mean of the live speeds seen since the previous
    /// sample. Without any, it is the change of the counters since then, and
    /// without those it is unknown: the first sample of a process has nothing
    /// to compare with.
    pub(crate) fn observe(
        &mut self,
        generation: Option<Generation>,
        now_ms: u64,
        observed: Observed<'_>,
    ) -> bool {
        let Observed { totals, gpu, live } = observed;
        self.follow(generation);
        if generation.is_none() {
            return false;
        }
        self.prompt_live.add(live.prompt_tps);
        self.decode_live.add(live.decode_tps);
        // The clock stepped back: samples newer than now are from a future
        // that did not happen. The rest of the hour stays.
        let kept = self.samples.len();
        while self.samples.back().is_some_and(|last| last.t_ms > now_ms) {
            self.samples.pop_back();
        }
        if self.samples.len() < kept {
            self.last_evaluated = None;
        }
        if let Some(last) = self.samples.back()
            && now_ms - last.t_ms < INTERVAL_MS
        {
            return false;
        }
        let previous = self.samples.back();
        let changed = |tokens: Option<u64>, was: Option<u64>, seconds: Option<f64>, was_s| {
            Some(rate(tokens?.saturating_sub(was?), seconds? - was_s?))
        };
        let prompt_tps = self.prompt_live.take().or_else(|| {
            changed(
                totals.evaluated,
                self.last_evaluated,
                totals.prompt_s,
                previous.and_then(|last| last.prompt_s),
            )
        });
        let decode_tps = self.decode_live.take().or_else(|| {
            changed(
                totals.generated,
                previous.and_then(|last| last.generated),
                totals.decode_s,
                previous.and_then(|last| last.decode_s),
            )
        });
        self.last_evaluated = totals.evaluated;
        // The first reading of the process, even when it comes late.
        self.start_energy_mj = self.start_energy_mj.or(gpu.energy_mj);
        if self.samples.len() == CAP {
            self.samples.pop_front();
        }
        self.samples.push_back(HistorySample {
            t_ms: now_ms,
            prompt_tps,
            decode_tps,
            prompt_s: totals.prompt_s,
            decode_s: totals.decode_s,
            gpu_util: gpu.util,
            power_w: gpu.power_w,
            energy_mj: gpu.energy_mj,
            generated: totals.generated,
        });
        true
    }

    #[allow(clippy::expect_used)] // INVARIANT: `RingView` holds plain numbers, which serde_json cannot fail on
    pub(crate) fn json(&self) -> String {
        serde_json::to_string(&RingView {
            interval_ms: INTERVAL_MS,
            generation: self.generation,
            samples: &self.samples,
        })
        .expect("plain numbers serialize")
    }

    /// The share of the newest `span_ms` spent in each phase, from the oldest
    /// sample inside it to the newest. That is the oldest one that has
    /// everything the newest has: a counter the backend had not reported yet
    /// says nothing about the time before it, so the window starts where the
    /// counters do. `None` until two such samples span some time.
    pub(crate) fn window(&self, span_ms: u64) -> Option<Window> {
        let newest = self.samples.back()?;
        let from = newest.t_ms.saturating_sub(span_ms);
        let inside = self.samples.partition_point(|sample| sample.t_ms < from);
        let oldest = self.samples.iter().skip(inside).find(|sample| {
            (newest.prompt_s.is_none() || sample.prompt_s.is_some())
                && (newest.decode_s.is_none() || sample.decode_s.is_some())
                && (newest.generated.is_none() || sample.generated.is_some())
                && (newest.energy_mj.is_none() || sample.energy_mj.is_some())
        })?;
        let seconds = (newest.t_ms - oldest.t_ms) as f64 / 1000.0;
        if seconds <= 0.0 {
            return None;
        }
        let share = |now: Option<f64>, then: Option<f64>| {
            Some(((now? - then?) * 100.0 / seconds).clamp(0.0, 100.0))
        };
        let prefill_pct = share(newest.prompt_s, oldest.prompt_s);
        let decode_pct = share(newest.decode_s, oldest.decode_s);
        Some(Window {
            seconds,
            prefill_pct,
            decode_pct,
            idle_pct: prefill_pct
                .zip(decode_pct)
                .map(|(prefill, decode)| (100.0 - prefill - decode).max(0.0)),
            energy_j: newest
                .energy_mj
                .zip(oldest.energy_mj)
                .and_then(|(now, then)| now.checked_sub(then))
                .map(|mj| mj as f64 / 1000.0),
            generated: newest
                .generated
                .zip(oldest.generated)
                .map(|(now, then)| now.saturating_sub(then)),
        })
    }

    /// Energy since the process's first reading, from the board's running
    /// counter. It outlives the samples the ring has dropped.
    pub(crate) fn energy_since_start_j(&self, now_energy_mj: Option<u64>) -> Option<f64> {
        let mj = now_energy_mj?.checked_sub(self.start_energy_mj?)?;
        Some(mj as f64 / 1000.0)
    }
}

/// Tokens per second over `seconds`; zero when no time passed in the phase.
fn rate(tokens: u64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        tokens as f64 / seconds
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::decode;
    use serde_json::{Value, json};

    /// The counters of a published `telemetry`, while its backend is reporting.
    fn decoded_totals(telemetry: &Value) -> Option<Totals> {
        decode(telemetry).map(|sample| sample.totals)
    }

    /// The live speeds of a published `telemetry` whose backend is reporting.
    fn decoded_live(telemetry: &Value) -> Live {
        decode(telemetry).expect("the backend is reporting").live
    }

    fn totals(evaluated: u64, generated: u64, prompt_s: f64, decode_s: f64) -> Totals {
        Totals {
            evaluated: Some(evaluated),
            generated: Some(generated),
            prompt_s: Some(prompt_s),
            decode_s: Some(decode_s),
        }
    }

    fn nothing() -> Totals {
        totals(0, 0, 0.0, 0.0)
    }

    fn gpu(energy_mj: Option<u64>) -> GpuPoint {
        GpuPoint {
            util: Some(90),
            power_w: Some(400.0),
            energy_mj,
        }
    }

    fn speeds(prompt_tps: Option<f64>, decode_tps: Option<f64>) -> Live {
        Live {
            prompt_tps,
            decode_tps,
        }
    }

    /// One observation of launch 1 with no live speed.
    fn observe(ring: &mut TelemetryRing, now_ms: u64, totals: &Totals, gpu: GpuPoint) -> bool {
        ring.observe(
            Some(Generation::from(1)),
            now_ms,
            Observed {
                totals,
                gpu,
                live: Live::default(),
            },
        )
    }

    fn rates(ring: &TelemetryRing) -> Vec<(Option<f64>, Option<f64>)> {
        ring.samples
            .iter()
            .map(|sample| (sample.prompt_tps, sample.decode_tps))
            .collect()
    }

    #[test]
    fn pushes_at_most_every_interval() {
        let mut ring = TelemetryRing::new();
        assert!(observe(&mut ring, 1_000, &nothing(), gpu(None)));
        assert!(!observe(&mut ring, 1_000, &nothing(), gpu(None)));
        assert!(!observe(&mut ring, 5_999, &nothing(), gpu(None)));
        assert!(observe(&mut ring, 6_000, &nothing(), gpu(None)));
        // The gate counts from the last sample kept, not from the last call.
        assert!(!observe(&mut ring, 10_999, &nothing(), gpu(None)));
        assert_eq!(ring.samples.len(), 2);
    }

    #[test]
    fn rates_are_deltas_between_samples() {
        let mut ring = TelemetryRing::new();
        // Observation can begin mid-life: the first sample has nothing to
        // compare with, whatever the totals already say.
        observe(&mut ring, 0, &totals(400, 100, 1.0, 1.0), gpu(None));
        observe(&mut ring, 5_000, &totals(1_400, 400, 3.0, 2.5), gpu(None));
        // Nothing ran: no seconds passed in either phase.
        observe(&mut ring, 10_000, &totals(1_400, 400, 3.0, 2.5), gpu(None));
        observe(
            &mut ring,
            15_000,
            &totals(1_900, 1_000, 4.0, 5.5),
            gpu(None),
        );
        // A counter that went backwards is not a negative speed.
        observe(&mut ring, 20_000, &totals(1_000, 500, 5.0, 6.5), gpu(None));

        assert_eq!(
            rates(&ring),
            [
                (None, None),
                (Some(500.0), Some(200.0)),
                (Some(0.0), Some(0.0)),
                (Some(500.0), Some(200.0)),
                (Some(0.0), Some(0.0))
            ]
        );
        let last = ring.samples.back().unwrap();
        assert_eq!(
            (last.prompt_s, last.decode_s, last.generated),
            (Some(5.0), Some(6.5), Some(500))
        );
    }

    #[test]
    fn history_ring_clears_on_generation_change() {
        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &totals(100, 50, 1.0, 1.0), gpu(Some(1_000)));
        observe(
            &mut ring,
            5_000,
            &totals(200, 80, 2.0, 2.0),
            gpu(Some(2_000)),
        );

        // The interval gate does not apply to the first sample of a launch.
        assert!(ring.observe(
            Some(Generation::from(2)),
            6_000,
            Observed {
                totals: &totals(10, 5, 0.1, 0.1),
                gpu: gpu(Some(9_000)),
                live: Live::default()
            }
        ));
        assert_eq!(ring.generation(), Some(Generation::from(2)));
        let [only] = ring.samples.make_contiguous() else {
            panic!("only the new process's sample is left");
        };
        assert_eq!(only.t_ms, 6_000);
        // No speed against the previous process's totals.
        assert_eq!((only.prompt_tps, only.decode_tps), (None, None));
        assert_eq!(ring.window(HOUR_MS), None);
        // Energy counts from the new launch's first reading.
        assert_eq!(ring.energy_since_start_j(Some(9_500)), Some(0.5));
    }

    #[test]
    fn following_another_process_drops_the_old_samples() {
        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &nothing(), gpu(Some(1_000)));
        ring.follow(Some(Generation::from(1)));
        assert_eq!(ring.samples.len(), 1, "the same process keeps its samples");

        ring.follow(Some(Generation::from(2)));
        assert!(ring.samples.is_empty());
        assert_eq!(ring.generation(), Some(Generation::from(2)));
        assert_eq!(ring.energy_since_start_j(Some(2_000)), None);

        // A stopped model has no history, and nothing to sample.
        ring.observe(
            Some(Generation::from(2)),
            0,
            Observed {
                totals: &nothing(),
                gpu: gpu(None),
                live: Live::default(),
            },
        );
        assert!(!ring.observe(
            None,
            60_000,
            Observed {
                totals: &nothing(),
                gpu: gpu(None),
                live: Live::default()
            }
        ));
        assert!(ring.samples.is_empty());
        assert_eq!(ring.generation(), None);
    }

    #[test]
    fn window_splits_busy_time_and_energy() {
        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &nothing(), gpu(Some(1_000_000)));
        observe(
            &mut ring,
            60_000,
            &totals(5_000, 3_000, 12.0, 30.0),
            gpu(Some(19_000_000)),
        );

        let window = ring.window(HOUR_MS).unwrap();
        assert_eq!(
            window,
            Window {
                seconds: 60.0,
                prefill_pct: Some(20.0),
                decode_pct: Some(50.0),
                idle_pct: Some(30.0),
                energy_j: Some(18_000.0),
                generated: Some(3_000),
            }
        );
    }

    #[test]
    fn window_covers_the_samples_inside_the_span_and_stays_in_bounds() {
        let mut ring = TelemetryRing::new();
        assert_eq!(ring.window(HOUR_MS), None);
        observe(&mut ring, 0, &nothing(), gpu(Some(0)));
        assert_eq!(ring.window(HOUR_MS), None, "one sample spans no time");

        observe(
            &mut ring,
            300_000,
            &totals(0, 100, 0.0, 50.0),
            gpu(Some(3_000)),
        );
        observe(&mut ring, 600_000, &totals(0, 400, 30.0, 350.0), gpu(None));

        // Only the two newest samples lie inside the last 400 s.
        let window = ring.window(400_000).unwrap();
        assert_eq!(window.seconds, 300.0);
        assert_eq!(window.prefill_pct, Some(10.0));
        // 300 s of decode in 300 s, plus prefill: more than the wall clock.
        assert_eq!(window.decode_pct, Some(100.0));
        assert_eq!(window.idle_pct, Some(0.0));
        assert_eq!(window.generated, Some(300));
        // The newest sample has no reading: the energy is unknown.
        assert_eq!(window.energy_j, None);

        assert_eq!(ring.window(HOUR_MS).unwrap().seconds, 600.0);
        // The oldest sample is exactly `span` old and still counts.
        assert_eq!(ring.window(600_000).unwrap().seconds, 600.0);
    }

    #[test]
    fn energy_since_start_survives_ring_rollover() {
        let mut ring = TelemetryRing::new();
        let extra = 80;
        for i in 0..(CAP as u64 + extra) {
            observe(
                &mut ring,
                i * INTERVAL_MS,
                &nothing(),
                gpu(Some(1_000_000 + i * 10_000)),
            );
        }
        let now = 1_000_000 + (CAP as u64 + extra - 1) * 10_000;

        // The window only knows the samples still in the ring ...
        let window = ring.window(HOUR_MS).unwrap();
        assert_eq!(window.energy_j, Some((CAP as f64 - 1.0) * 10.0));
        // ... the session knows the first reading of the launch.
        assert_eq!(
            ring.energy_since_start_j(Some(now)),
            Some((CAP as f64 + extra as f64 - 1.0) * 10.0)
        );
    }

    #[test]
    fn energy_since_start_begins_at_the_first_reading_and_never_goes_negative() {
        let mut ring = TelemetryRing::new();
        assert_eq!(ring.energy_since_start_j(Some(5)), None, "no launch yet");

        // The first sample has no energy counter (a board read through
        // nvidia-smi); a later one does.
        observe(&mut ring, 0, &nothing(), gpu(None));
        assert_eq!(ring.energy_since_start_j(Some(5)), None);
        observe(&mut ring, 5_000, &nothing(), gpu(Some(1_000)));
        assert_eq!(ring.energy_since_start_j(Some(3_500)), Some(2.5));
        assert_eq!(ring.energy_since_start_j(None), None);
        // A counter that restarted is not negative energy.
        assert_eq!(ring.energy_since_start_j(Some(500)), None);
    }

    #[test]
    fn a_clock_step_back_drops_only_the_samples_from_the_future() {
        let mut ring = TelemetryRing::new();
        for t in [100_000, 105_000, 110_000, 115_000] {
            observe(&mut ring, t, &nothing(), gpu(None));
        }
        let times = |ring: &TelemetryRing| -> Vec<u64> {
            ring.samples.iter().map(|sample| sample.t_ms).collect()
        };

        // The clock steps back 12 s. What is newer than it is dropped; the
        // rest of the hour stays, and the interval counts from what is left.
        assert!(!observe(&mut ring, 103_000, &nothing(), gpu(None)));
        assert_eq!(times(&ring), [100_000]);
        assert!(observe(&mut ring, 105_000, &nothing(), gpu(None)));
        assert_eq!(times(&ring), [100_000, 105_000]);

        // A big step back keeps everything older than the new time.
        let mut ring = TelemetryRing::new();
        for i in 0..100 {
            observe(&mut ring, i * INTERVAL_MS, &nothing(), gpu(None));
        }
        assert!(!observe(&mut ring, 251_000, &nothing(), gpu(None)));
        assert_eq!(ring.samples.len(), 51, "the samples up to 250 s stay");
    }

    #[test]
    fn a_clock_step_back_does_not_pair_an_old_token_count_with_newer_seconds() {
        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &totals(100, 10, 1.0, 1.0), gpu(None));
        observe(&mut ring, 5_000, &totals(1_100, 60, 2.0, 2.0), gpu(None));
        // The 5 s sample is dropped by the step back; the 1 000 prompt tokens
        // it counted are not this sample's baseline any more.
        observe(&mut ring, 3_000, &totals(1_100, 60, 2.0, 2.0), gpu(None));
        assert!(observe(
            &mut ring,
            5_500,
            &totals(1_600, 210, 3.0, 2.0),
            gpu(None)
        ));
        let last = ring.samples.back().unwrap();
        assert_eq!(last.prompt_tps, None, "no baseline for the prompt tokens");
        assert_eq!(last.decode_tps, Some(200.0));
    }

    #[test]
    fn json_has_interval_generation_and_samples() {
        assert_eq!(
            TelemetryRing::new().json(),
            r#"{"interval_ms":5000,"generation":null,"samples":[]}"#
        );

        let mut ring = TelemetryRing::new();
        ring.observe(
            Some(Generation::from(7)),
            1_700_000_000_000,
            Observed {
                totals: &totals(400, 100, 1.0, 1.0),
                gpu: GpuPoint {
                    util: Some(97),
                    power_w: Some(478.2),
                    energy_mj: Some(123_456_789),
                },
                live: speeds(None, Some(291.4321)),
            },
        );
        ring.observe(
            Some(Generation::from(7)),
            1_700_000_005_000,
            Observed {
                totals: &totals(400, 100, 1234.5678, 1.0),
                gpu: GpuPoint {
                    util: None,
                    power_w: Some(478.26),
                    energy_mj: None,
                },
                live: Live::default(),
            },
        );
        let value: Value = serde_json::from_str(&ring.json()).unwrap();
        assert_eq!(value["interval_ms"], 5000);
        assert_eq!(value["generation"], 7);
        let samples = value["samples"].as_array().unwrap();
        assert_eq!(samples.len(), 2);
        // Rates, seconds and power go out to a tenth; a rate nobody measured is null.
        assert_eq!(
            samples[0],
            json!({
                "t_ms": 1_700_000_000_000u64, "prompt_tps": null, "decode_tps": 291.4,
                "prompt_s": 1.0, "decode_s": 1.0, "gpu_util": 97, "power_w": 478.2,
                "energy_mj": 123_456_789u64, "generated": 100
            })
        );
        assert_eq!(samples[1]["prompt_s"], 1234.6);
        assert_eq!(samples[1]["power_w"], 478.3);
        assert!(samples[1]["gpu_util"].is_null() && samples[1]["energy_mj"].is_null());
        // The ring itself keeps the exact numbers.
        assert_eq!(ring.samples[1].prompt_s, Some(1234.5678));
        assert_eq!(ring.samples[0].decode_tps, Some(291.4321));
    }

    #[test]
    fn cap_is_one_hour() {
        assert_eq!(HOUR_MS, 3_600_000);
        let mut ring = TelemetryRing::new();
        let pushed = CAP as u64 + 5;
        for i in 0..pushed {
            assert!(observe(&mut ring, i * INTERVAL_MS, &nothing(), gpu(None)));
        }
        assert_eq!(ring.samples.len(), CAP);
        assert_eq!(ring.samples.front().unwrap().t_ms, 5 * INTERVAL_MS);
        assert_eq!(
            ring.samples.back().unwrap().t_ms,
            (pushed - 1) * INTERVAL_MS
        );
        assert_eq!(ring.window(HOUR_MS).unwrap().seconds, 3_595.0);
    }

    #[test]
    fn totals_come_from_available_telemetry_only() {
        let telemetry = json!({
            "available": true,
            "totals": {
                "evaluated_prompt_tokens": 800, "cached_prompt_tokens": 5,
                "generated_tokens": 200, "prompt_seconds": 2.5, "decode_seconds": 1.0
            }
        });
        assert_eq!(decoded_totals(&telemetry), Some(totals(800, 200, 2.5, 1.0)));
        // No snapshot to speak of: nothing is known.
        assert_eq!(
            decoded_totals(&json!({"available": false, "totals": {}})),
            None
        );
        assert_eq!(decoded_totals(&json!({})), None);
    }

    #[test]
    fn a_counter_the_backend_does_not_report_stays_unknown() {
        // An older FreeToken reports no prompt seconds.
        let telemetry = json!({
            "available": true,
            "totals": {"evaluated_prompt_tokens": 800, "generated_tokens": 3, "decode_seconds": 1.5}
        });
        let older = decoded_totals(&telemetry).unwrap();
        assert_eq!(
            older,
            Totals {
                evaluated: Some(800),
                generated: Some(3),
                prompt_s: None,
                decode_s: Some(1.5)
            }
        );
        // A backend that has counted nothing yet reports nothing at all.
        let idle = json!({"available": true, "totals": {}});
        assert_eq!(decoded_totals(&idle), Some(Totals::default()));

        let mut ring = TelemetryRing::new();
        let at = |generated, decode_s| Totals {
            generated: Some(generated),
            decode_s: Some(decode_s),
            ..older
        };
        observe(&mut ring, 0, &at(0, 0.0), gpu(Some(0)));
        observe(&mut ring, 60_000, &at(600, 30.0), gpu(Some(1_000)));

        // The prompt speed cannot be known; the decode speed can.
        let last = ring.samples.back().unwrap();
        assert_eq!((last.prompt_tps, last.prompt_s), (None, None));
        assert_eq!((last.decode_tps, last.decode_s), (Some(20.0), Some(30.0)));
        // So is the window: it owns up to the decode share and no more.
        let window = ring.window(HOUR_MS).unwrap();
        assert_eq!(window.decode_pct, Some(50.0));
        assert_eq!((window.prefill_pct, window.idle_pct), (None, None));
        assert_eq!(window.generated, Some(600));
        assert_eq!(window.energy_j, Some(1.0));
        let wire = serde_json::to_value(window).unwrap();
        assert!(wire.get("prefill_pct").is_none() && wire.get("idle_pct").is_none());
        assert_eq!(wire["decode_pct"], 50.0);
        // The samples say null, not zero.
        let wire: Value = serde_json::from_str(&ring.json()).unwrap();
        assert!(wire["samples"][1]["prompt_tps"].is_null());
        assert!(wire["samples"][1]["prompt_s"].is_null());
    }

    #[test]
    fn the_window_starts_where_the_counters_do() {
        // NInfer reports no totals until its first request finishes.
        let mut ring = TelemetryRing::new();
        let unknown = Totals::default();
        observe(&mut ring, 0, &unknown, gpu(Some(0)));
        observe(&mut ring, 5_000, &unknown, gpu(Some(1_000)));
        observe(
            &mut ring,
            10_000,
            &totals(100, 50, 1.0, 1.0),
            gpu(Some(2_000)),
        );
        assert_eq!(
            ring.window(HOUR_MS).map(|window| window.prefill_pct),
            None,
            "one counted sample spans no time"
        );
        // Energy is known all along; the busy split is not.
        observe(
            &mut ring,
            15_000,
            &totals(600, 250, 2.0, 5.0),
            gpu(Some(5_000)),
        );
        let window = ring.window(HOUR_MS).unwrap();
        assert_eq!(window.seconds, 5.0, "from the first counted sample");
        assert_eq!(window.prefill_pct, Some(20.0));
        assert_eq!(window.decode_pct, Some(80.0));
        assert_eq!(window.idle_pct, Some(0.0));
        assert_eq!(window.generated, Some(200));
        assert_eq!(window.energy_j, Some(3.0));

        // A stale sample has no counters: its window is the energy alone.
        observe(&mut ring, 20_000, &unknown, gpu(Some(9_000)));
        let window = ring.window(HOUR_MS).unwrap();
        assert_eq!(window.seconds, 20.0);
        assert_eq!(window.energy_j, Some(9.0));
        assert_eq!(
            (
                window.prefill_pct,
                window.decode_pct,
                window.idle_pct,
                window.generated
            ),
            (None, None, None, None)
        );
    }

    #[test]
    fn a_stale_snapshot_records_no_rates() {
        let stale = json!({
            "available": true, "stale": true,
            "totals": {"evaluated_prompt_tokens": 800, "generated_tokens": 200,
                       "prompt_seconds": 2.5, "decode_seconds": 1.0},
            "current": {"prompt_tps": 500.0, "decode_tps": 60.0}
        });
        // Its counters and speeds are old: they must not be read as "nothing ran".
        assert_eq!(decoded_totals(&stale), Some(Totals::default()));
        assert_eq!(decoded_live(&stale), Live::default());

        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &totals(800, 200, 2.5, 1.0), gpu(None));
        assert!(ring.observe(
            Some(Generation::from(1)),
            5_000,
            Observed {
                totals: &decoded_totals(&stale).unwrap(),
                gpu: gpu(None),
                live: decoded_live(&stale)
            }
        ));
        let last = ring.samples.back().unwrap();
        assert_eq!((last.prompt_tps, last.decode_tps), (None, None));
        assert_eq!(
            (last.prompt_s, last.decode_s, last.generated),
            (None, None, None)
        );
        // The board is still read.
        assert_eq!((last.gpu_util, last.power_w), (Some(90), Some(400.0)));
    }

    #[test]
    fn live_speeds_come_from_current_and_fill_each_others_gaps() {
        let telemetry = json!({
            "available": true,
            "current": {"prompt_tps": null, "decode_tps": 64.25}
        });
        assert_eq!(decoded_live(&telemetry), speeds(None, Some(64.25)));
        assert_eq!(decoded_live(&json!({"available": true})), Live::default());

        let backend = speeds(None, Some(64.0));
        let observer = speeds(Some(900.0), Some(10.0));
        assert_eq!(backend.or(observer), speeds(Some(900.0), Some(64.0)));
        assert_eq!(Live::default().or(Live::default()), Live::default());
    }

    #[test]
    fn a_sample_during_a_long_decode_reports_the_live_mean_not_zero() {
        let mut ring = TelemetryRing::new();
        // One long request: the totals do not move until it ends.
        let running = totals(1_000, 500, 4.0, 8.0);
        ring.observe(
            Some(Generation::from(1)),
            0,
            Observed {
                totals: &running,
                gpu: gpu(None),
                live: Live::default(),
            },
        );
        for (t, decode) in [
            (250, Some(60.0)),
            (500, Some(64.0)),
            (750, None),
            (1_000, Some(f64::NAN)),
        ] {
            // Ticks inside the interval only feed the mean.
            assert!(!ring.observe(
                Some(Generation::from(1)),
                t,
                Observed {
                    totals: &running,
                    gpu: gpu(None),
                    live: speeds(None, decode)
                }
            ));
        }
        ring.observe(
            Some(Generation::from(1)),
            1_250,
            Observed {
                totals: &running,
                gpu: gpu(None),
                live: speeds(None, Some(-3.0)),
            },
        );
        assert!(ring.observe(
            Some(Generation::from(1)),
            5_000,
            Observed {
                totals: &running,
                gpu: gpu(None),
                live: speeds(None, Some(62.0))
            }
        ));

        let last = ring.samples.back().unwrap();
        // Null, NaN and negative ticks are left out: (60 + 64 + 62) / 3.
        assert_eq!(last.decode_tps, Some(62.0));
        // Nothing live for the prompt: the totals answer, and nothing ran.
        assert_eq!(last.prompt_tps, Some(0.0));
    }

    #[test]
    fn a_speed_comes_from_live_ticks_then_the_totals_then_nowhere() {
        let mut ring = TelemetryRing::new();
        observe(&mut ring, 0, &totals(0, 0, 0.0, 0.0), gpu(None));
        // Live ticks win over what the totals say.
        ring.observe(
            Some(Generation::from(1)),
            1_000,
            Observed {
                totals: &nothing(),
                gpu: gpu(None),
                live: speeds(Some(1_000.0), Some(50.0)),
            },
        );
        assert!(ring.observe(
            Some(Generation::from(1)),
            5_000,
            Observed {
                totals: &totals(500, 100, 1.0, 1.0),
                gpu: gpu(None),
                live: speeds(Some(3_000.0), Some(70.0))
            }
        ));
        // The mean starts over with each sample: without live ticks the
        // totals decide, here 250 prompt tokens in 0.5 s and 300 in 1.5 s.
        assert!(observe(
            &mut ring,
            10_000,
            &totals(750, 400, 1.5, 2.5),
            gpu(None)
        ));
        // No live tick and no counters: nothing is known.
        assert!(observe(&mut ring, 15_000, &Totals::default(), gpu(None)));

        assert_eq!(
            rates(&ring),
            [
                (None, None),
                (Some(2_000.0), Some(60.0)),
                (Some(500.0), Some(200.0)),
                (None, None)
            ]
        );
    }
}
