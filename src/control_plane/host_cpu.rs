//! The CPU package's power and energy as the plane reads them: the observer's launch energy
//! (`observe`) and the energy ledger's lifetime totals (`ledger_reading`).
//!
//! One [`CpuMeter`] reads the sysfs source, because a second reader would break zenpower's
//! "average since the previous read" and meet its "try again" answer. The observer ticks it
//! every 250 ms; the energy sampler asks [`HostCpu::ledger_reading`] once a second, which hands
//! back the observer's reading while that is young (under `LEDGER_FRESH`) and reads the source
//! itself only when the observer has stalled behind the lifecycle lock. Held by the plane for one statement (a leaf).

use crate::host_power::{self, CpuLifetime, CpuMeter, CpuReading};
use crate::protocol::host::HostDto;
use crate::units::Generation;
use std::time::{Duration, Instant};

/// How old the observer's reading may be for the ledger to use it as it is. Under it the observer
/// is alive (it reads every 250 ms) and is the only reader of the source; past it the ledger reads
/// the source itself. It is shorter than the sampler's second on purpose: with a longer one, a
/// stalled observer would leave the sampler handing back the reading it took a second ago, and
/// the meter's own time would then alternate between zero and two seconds, which the ledger
/// refuses; with this one every pass of a stalled observer reads the source and the intervals are
/// contiguous.
pub(super) const LEDGER_FRESH: Duration = Duration::from_millis(800);

/// The CPU package's power and the energy it used since the model process
/// started: the whole package, every process on the machine, not the model's
/// share. `generation` is the process the energy counts from.
#[derive(Default)]
pub(super) struct HostCpu {
    pub(super) meter: Option<CpuMeter>,
    pub(super) generation: Option<Generation>,
    /// The newest reading of that process and when it was taken.
    pub(super) reading: Option<(CpuReading, Instant)>,
    pub(super) reading_epoch: Option<u64>,
}

impl HostCpu {
    pub(super) fn new(meter: Option<CpuMeter>) -> Self {
        Self {
            meter,
            ..Self::default()
        }
    }

    /// Reads the package once. A launch the energy does not count from yet
    /// starts it over.
    ///
    /// A read that fails now and then keeps the last reading (zenpower answers
    /// "try again" to a read that follows another one within a millisecond,
    /// and any program can be that other reader). A source that stays
    /// unreadable for longer than an interval leaves it unknown, not zero.
    pub(super) fn observe(&mut self, generation: Option<Generation>, now: Instant) {
        let Some(meter) = self.meter.as_mut() else {
            return;
        };
        if self.generation != generation {
            meter.reset();
            self.generation = generation;
            self.reading = None;
            self.reading_epoch = None;
        }
        self.read_meter(now);
    }

    /// Samples the source and keeps the reading, or drops the one kept when the source has been
    /// unreadable for longer than an interval. The launch the energy counts from is untouched.
    fn read_meter(&mut self, now: Instant) -> Option<CpuReading> {
        let meter = self.meter.as_mut()?;
        match meter.sample(now) {
            Some(reading) => {
                self.reading = Some((reading, now));
                self.reading_epoch = Some(meter.coverage_epoch());
                Some(reading)
            }
            None => {
                let stale = self.reading.is_some_and(|(_, at)| {
                    now.checked_duration_since(at)
                        .is_none_or(|age| age > host_power::MAX_GAP)
                });
                if stale {
                    self.reading = None;
                }
                None
            }
        }
    }

    /// What the energy ledger reads: the meter's lifetime totals. The observer's reading is used
    /// while it is younger than [`LEDGER_FRESH`], so the observer stays the only reader of the
    /// source in normal operation; the meter is sampled here only while the observer is stalled
    /// (the lifecycle lock is held). A sample taken here updates the kept reading like the
    /// observer's, and moves no launch generation.
    pub(super) fn ledger_reading(&mut self, now: Instant) -> Option<CpuLifetime> {
        self.meter.as_ref()?;
        let young = self.reading.filter(|(_, at)| {
            now.checked_duration_since(*at)
                .is_some_and(|age| age < LEDGER_FRESH)
        });
        let reading = match young {
            Some((reading, _)) => Some(reading),
            None => self.read_meter(now),
        };
        reading.map(|reading| reading.lifetime())
    }

    /// `"rapl"` or `"hwmon"`: where the package's energy comes from. `None` without a source.
    pub(super) fn source_name(&self) -> Option<&'static str> {
        self.meter.as_ref().map(CpuMeter::source_name)
    }

    /// The `host` component. The source is known before its first reading; the
    /// power only while the source can be read. Without a source it is empty.
    pub(super) fn host_dto(&self) -> HostDto {
        let Some(meter) = &self.meter else {
            return HostDto::default();
        };
        let power_w = self.reading.and_then(|(reading, _)| reading.power_w);
        HostDto {
            cpu_power_w: power_w.map(|watts| (watts * 10.0).round() / 10.0),
            cpu_source: Some(meter.source_name().into()),
            // The machine's memory is not the meter's to say: the plane fills it from
            // `host_memory` at the same publish.
            ..HostDto::default()
        }
    }

    /// The joules the package used since `generation` began, while that is the
    /// launch the meter counts for.
    pub(super) fn energy_since_load_j(&self, generation: Generation) -> Option<f64> {
        if self.generation != Some(generation) {
            return None;
        }
        let (reading, _) = self.reading?;
        Some((reading.energy_j * 1000.0).round() / 1000.0)
    }

    /// A stale display reading cannot cover a pricing window after a meter gap.
    pub(super) fn pricing_energy(&self, generation: Generation) -> (Option<f64>, Option<u64>) {
        let epoch = self.meter.as_ref().map(CpuMeter::coverage_epoch);
        if epoch.is_none() || epoch != self.reading_epoch {
            return (None, None);
        }
        let energy = self.energy_since_load_j(generation);
        (energy, energy.and(epoch))
    }
}
