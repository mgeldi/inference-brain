//! The plane's side of the energy ledger: the sampler thread, the routes, and the already-priced
//! figures it writes into the published snapshot.
//!
//! **The sampler** ([`spawn_sampler`]) runs on a thread of its own, about once a second, and never
//! takes the Supervisor lock: the observer stalls behind it (a load, a cache save), and the ledger
//! keeps recording through that. [`step`] is one pass over [`EnergySensors`]: the CPU through the
//! plane's one `HostCpu` meter (`ledger_reading`: the observer's reading while it is young, the
//! source only when the observer is stalled), the board through NVML's energy counter and, where
//! there is none, the collector's cached power; the owner from the published status. Who has the
//! machine is `lent` while a lease holds the card, the primary model while its process runs (the
//! approval sidecar counts with its primary), and `none` otherwise (stopped, crashed, asleep).
//! The thread ends when the daemon's shutdown flag is set; the daemon joins it and flushes.
//!
//! **The routes** are `GET /energy/history`, `GET /energy/tariff` (reads) and `POST /energy/tariff`
//! ([`ControlPlane::set_tariff`], answered without the lifecycle worker). A tariff change writes
//! the file first, swaps the timeline, then updates the published `energy` and every rate under the
//! published write lock directly, so the next read already has the new price; nothing waits for
//! the Supervisor.
//!
//! **The decoration** ([`decorate`]) is idempotent and a function of the published snapshot and
//! the ledger's [`Facts`]: it writes `performance_history.electricity_rate` into the model rows,
//! `telemetry.electricity_rate` and `telemetry.energy_cost_since_load`, and the dashboard's
//! `energy`. The observer applies the telemetry part again after it republishes the launch's
//! electricity ([`decorate_telemetry`]). The caller copies [`Facts`] before it takes the
//! published write lock; the ledger's lock is a leaf and is never held with it.

use super::snapshot::PublishedSnapshot;
use super::{ControlPlane, Response};
use crate::control_error::error_json;
use crate::electricity::ElectricityTotals;
use crate::energy::meter::{Meter, Sample};
use crate::energy::query::Env;
use crate::energy::rate::{rate_of, session_cost};
use crate::energy::tariff::{TariffChange, TariffError};
use crate::energy::watch::ClockWatch;
use crate::energy::{
    DayRoll, EnergyError, EnergyLedger, Facts, Force, Notice, Owner, Pass, Price, TariffApplyError,
};
use crate::gpu::GpuCollector;
use crate::host_power::CpuLifetime;
use crate::platform::stdio::error_line;
use crate::protocol::energy::{ElectricityRateDto, HistoryQuery, PersistenceStatus, TariffRequest};
use crate::protocol::history::PerformanceHistoryDto;
use crate::protocol::models::ModelRowDto;
use crate::protocol::status::{HibernationState, ProcessState, StatusDto};
use crate::protocol::telemetry::EnergyRateDto;
use crate::protocol::to_json;
use crate::sync::{LockExt, RwLockExt};
use crate::telemetry::{EventKind, EventLog, EventRecord, EventSeverity};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The pause between two passes of the sampler.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

/// What one pass of the sampler reads. The plane's implementation is [`LiveSensors`]; a test
/// states every reading.
pub(super) trait EnergySensors {
    /// The CPU meter's lifetime totals at `now`.
    fn cpu(&mut self, now: Instant) -> Option<CpuLifetime>;
    /// Where the CPU's energy comes from, once known.
    fn cpu_source(&mut self) -> Option<&'static str>;
    /// The board's running energy counter, in millijoules.
    fn gpu_counter_mj(&mut self) -> Option<u64>;
    /// The board's power in watts, from the collector's cached sample.
    fn gpu_power_w(&mut self) -> Option<f64>;
    /// Who has the machine now.
    fn owner(&mut self) -> Owner;
}

/// The sensors of a daemon: the plane's meter and published status, NVML, and the collector.
struct LiveSensors {
    plane: Arc<ControlPlane>,
    gpu: Arc<GpuCollector>,
}

impl EnergySensors for LiveSensors {
    fn cpu(&mut self, now: Instant) -> Option<CpuLifetime> {
        // a leaf held for this statement; the meter is read here only while the observer is stalled
        self.plane.host_cpu.lock_recover().ledger_reading(now)
    }

    fn cpu_source(&mut self) -> Option<&'static str> {
        self.plane.host_cpu.lock_recover().source_name()
    }

    fn gpu_counter_mj(&mut self) -> Option<u64> {
        crate::gpu::energy_mj()
    }

    fn gpu_power_w(&mut self) -> Option<f64> {
        self.gpu.snapshot_dto(None, None, None).power_draw_w()
    }

    fn owner(&mut self) -> Owner {
        owner_of(&self.plane.published.read_recover().status)
    }
}

/// Who has the machine, from a published status.
pub(super) fn owner_of(status: &StatusDto) -> Owner {
    if !status.lease.holders.is_empty() {
        return Owner::Lent;
    }
    match (&status.model, status.state) {
        (Some(model), ProcessState::Running)
            if status.hibernation.state != HibernationState::Sleeping =>
        {
            Owner::Model(model.clone())
        }
        _ => Owner::None,
    }
}

/// One reading of the sensors, as a tick of the meter; the day it began, when it began one.
pub(super) fn step(
    sensors: &mut impl EnergySensors,
    meter: &mut Meter,
    ledger: &EnergyLedger,
    now: (Instant, u64),
) -> Option<DayRoll> {
    let (mono, wall_ms) = now;
    ledger.set_cpu_source(sensors.cpu_source());
    let cpu = sensors.cpu(mono);
    let gpu_counter_mj = sensors.gpu_counter_mj();
    let gpu_power_w = if gpu_counter_mj.is_none() {
        sensors.gpu_power_w()
    } else {
        None
    };
    let owner = sensors.owner();
    let tick = meter.tick(Sample {
        mono,
        wall_ms,
        cpu,
        gpu_counter_mj,
        gpu_power_w,
        owner,
    })?;
    ledger.add(&tick)
}

/// Says a failure once per distinct message, and forgets it when a write succeeds.
fn report(result: Result<(), EnergyError>, last: &mut Option<String>) {
    match result {
        Ok(()) => *last = None,
        Err(error) => {
            let message = error.to_string();
            if last.as_ref() != Some(&message) {
                error_line!("[inference-brain] energy history save failed: {message}");
                *last = Some(message);
            }
        }
    }
}

/// What the sampler thread keeps between its passes.
pub(super) struct Sampler {
    meter: Meter,
    /// Whether the wall clock still agrees with the boot clock.
    watch: ClockWatch,
    /// The last failure of a write, told once.
    last_error: Option<String>,
    events: Arc<Mutex<EventLog>>,
}

impl Sampler {
    pub(super) fn new(events: Arc<Mutex<EventLog>>) -> Self {
        Self {
            meter: Meter::default(),
            watch: ClockWatch::default(),
            last_error: None,
            events,
        }
    }

    /// The first thing the sampler does: look at every past day's file once, and roll the old
    /// minute days up to hours (when the clock agrees with the data, see `energy::trust`).
    pub(super) fn begin(&mut self, ledger: &EnergyLedger, boot: Duration, now_ms: u64) {
        ledger.audit(now_ms);
        report(
            ledger.compact(Pass::Start { now_ms, boot }),
            &mut self.last_error,
        );
        self.tell(ledger);
    }

    /// One pass: read the sensors, put the tick in the ledger, do what a day roll asks, write what
    /// is due, and say what the ledger has to say.
    pub(super) fn pass(
        &mut self,
        sensors: &mut impl EnergySensors,
        ledger: &EnergyLedger,
        now: (Instant, u64),
        boot: Duration,
    ) {
        ledger.note_clock(self.watch.observe(boot, now.1), now.1);
        if let Some(roll) = step(sensors, &mut self.meter, ledger, now) {
            let pass = Pass::Roll {
                now_ms: now.1,
                boot,
                trusted: roll.trusted,
            };
            report(ledger.compact(pass), &mut self.last_error);
        }
        let was_locked = ledger.facts().dto.persistence.status == PersistenceStatus::Locked;
        report(ledger.flush(Force::No), &mut self.last_error);
        // The flush took the writer lock over: make the start pass this run never made while it
        // was locked (the start audit's damaged-days tell and the start-scope roll-up, m4).
        if was_locked && ledger.facts().dto.persistence.status == PersistenceStatus::Writable {
            ledger.audit(now.1);
            report(
                ledger.compact(Pass::Start {
                    now_ms: now.1,
                    boot,
                }),
                &mut self.last_error,
            );
        }
        self.tell(ledger);
    }

    /// Records what the ledger has to say as events, and on the standard error.
    fn tell(&self, ledger: &EnergyLedger) {
        for notice in ledger.take_notices() {
            let (kind, message) = match notice {
                Notice::ClockAhead { ahead_ms } => (
                    EventKind::EnergyClockAhead,
                    format!(
                        "the clock reads {} hours after the newest energy data: the energy history \
                         is neither rolled up nor trimmed until it agrees with the data again",
                        ahead_ms / 3_600_000
                    ),
                ),
                Notice::DayDamaged { day, what } => (
                    EventKind::EnergyHistoryDamaged,
                    format!(
                        "the energy file of {} {what}: that time shows as not measured",
                        crate::energy::calendar::day_name(day)
                    ),
                ),
                Notice::DayAhead { day } => (
                    EventKind::EnergyFileAhead,
                    format!(
                        "the energy file of {} is dated after the clock: it is kept, and neither \
                         trimmed nor taken as the newest data",
                        crate::energy::calendar::day_name(day)
                    ),
                ),
            };
            error_line!("[inference-brain] {message}");
            self.events.lock_recover().record(EventRecord {
                kind,
                severity: EventSeverity::Warn,
                message,
                model: None,
                pid: None,
                duration_ms: None,
                preflight_facts: None,
            });
        }
    }
}

/// Starts the sampler. The thread ends when `shutdown` is set (it is woken at once by
/// `unpark`); the daemon joins it and then flushes the ledger.
pub(crate) fn spawn_sampler(
    plane: &Arc<ControlPlane>,
    gpu: Arc<GpuCollector>,
    shutdown: Arc<AtomicBool>,
) -> JoinHandle<()> {
    let sensors = LiveSensors {
        plane: Arc::clone(plane),
        gpu,
    };
    let sampler = Sampler::new(Arc::clone(&plane.events));
    spawn_with(
        (sensors, sampler),
        Arc::clone(plane.energy()),
        shutdown,
        SAMPLE_EVERY,
    )
}

/// The sampler's loop over any sensors, pausing `every` between passes.
pub(super) fn spawn_with(
    (mut sensors, mut sampler): (impl EnergySensors + Send + 'static, Sampler),
    ledger: Arc<EnergyLedger>,
    shutdown: Arc<AtomicBool>,
    every: Duration,
) -> JoinHandle<()> {
    thread::spawn(move || {
        sampler.begin(
            &ledger,
            crate::platform::boot::time(),
            crate::clock::unix_ms(),
        );
        while !shutdown.load(Ordering::SeqCst) {
            let now = (Instant::now(), crate::clock::unix_ms());
            sampler.pass(&mut sensors, &ledger, now, crate::platform::boot::time());
            thread::park_timeout(every);
        }
    })
}

/// The `names` the history answer gives a model key: the catalog's display names, copied out of
/// the published rows so that no lock is held while files are read.
fn display_names(plane: &ControlPlane) -> BTreeMap<String, String> {
    plane
        .published
        .read_recover()
        .models
        .models
        .iter()
        .map(|row| (row.key.clone(), row.display_name.clone()))
        .collect()
}

/// A 409 or 500 with a stable word beside the words.
fn coded(status: u16, code: &str, message: &str) -> Response {
    let body = json!({"ok": false, "error": message, "error_code": code, "code": code});
    (status, body.to_string())
}

/// The energy routes that read: `GET /energy/history?...` and `GET /energy/tariff`.
pub(super) fn read(plane: &ControlPlane, path: &str, query: &str) -> Response {
    if path == "/energy/tariff" {
        return (200, to_json(&plane.energy.tariff()));
    }
    let query = match HistoryQuery::parse(query) {
        Ok(query) => query,
        Err(error) => return error_json(400, &error.to_string()),
    };
    let names = display_names(plane);
    let name_of = |key: &str| names.get(key).cloned();
    let env = Env {
        now_ms: crate::clock::unix_ms(),
        offset: &crate::platform::local_offset,
        names: &name_of,
    };
    match plane.energy.history(query, &env) {
        Ok(history) => (200, to_json(&history)),
        Err(error @ EnergyError::TooManyBuckets { .. }) => error_json(400, &error.to_string()),
        Err(error) => error_json(500, &error.to_string()),
    }
}

impl ControlPlane {
    /// The ledger the plane keeps and the sampler fills.
    pub(crate) fn energy(&self) -> &Arc<EnergyLedger> {
        &self.energy
    }

    /// `POST /energy/tariff`, without the lifecycle worker: the body is validated, the file written,
    /// the timeline swapped, and the published figures repriced under the published write lock.
    pub(crate) fn set_tariff(&self, body: &str) -> Response {
        let request: TariffRequest = match serde_json::from_str(body) {
            Ok(request) => request,
            Err(error) => return error_json(400, &error.to_string()),
        };
        let change = match TariffChange::from_request(&request) {
            Ok(change) => change,
            Err(error) => return error_json(400, &error.to_string()),
        };
        match self.energy.apply_tariff(&change, crate::clock::unix_ms()) {
            Ok(applied) => {
                if applied.applied {
                    self.reprice();
                }
                (200, to_json(&applied))
            }
            Err(TariffApplyError::Refused(error)) => refusal(error),
            Err(TariffApplyError::NotSaved(error)) => {
                error_line!("[inference-brain] electricity price not saved: {error}");
                coded(500, "tariff_not_saved", &error.to_string())
            }
            Err(TariffApplyError::Locked) => coded(
                503,
                "energy_locked",
                "another Inference Brain service is still saving the energy history; try again in a moment",
            ),
        }
    }

    /// The published figures at the price the ledger holds now.
    fn reprice(&self) {
        let facts = self.energy.facts();
        let mut published = self.published.write_recover();
        decorate(&mut published, &facts);
        published.revision = self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

fn refusal(error: TariffError) -> Response {
    coded(409, error.code(), &error.to_string())
}

/// What a model row's totals make of its rate at `price`.
fn row_rate(row: &ModelRowDto, price: Option<&Price>) -> Option<ElectricityRateDto> {
    let PerformanceHistoryDto::Profiled(profiled) = &row.performance_history else {
        return None;
    };
    rate_of(profiled.electricity.as_ref()?).map(|rate| rate.dto(price))
}

/// Remembers the rates the last list carried, and counts the passes that changed any of them, so
/// that a price change moves the revision the dashboard serves for the list (the twin of
/// `FitLedger`).
#[derive(Debug, Default)]
pub(super) struct RateLedger {
    rates: Vec<Option<ElectricityRateDto>>,
    generation: u64,
}

impl RateLedger {
    /// Notes the rates of the rows just decorated: the generation moves when any rate (a price
    /// included) is not what the previous list said, or the rows are not the same number.
    fn note(&mut self, rates: Vec<Option<ElectricityRateDto>>) {
        if rates != self.rates {
            self.rates = rates;
            self.generation = self.generation.saturating_add(1);
        }
    }

    /// The number of passes that changed a rate; `0` before the first.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

/// The telemetry of the launch with its rate and the cost since load at `price`.
pub(super) fn decorate_telemetry(telemetry: &mut Value, price: Option<&Price>) {
    if !telemetry.is_object() {
        return;
    }
    // The same choice the terminal made: the history of the profile, else the session's. A history
    // that is there and invalid is no rate, not the session's.
    let evidence = telemetry
        .get("electricity_history")
        .or_else(|| telemetry.get("electricity_session"))
        .and_then(|raw| serde_json::from_value::<ElectricityTotals>(raw.clone()).ok());
    let number = |key: &str| telemetry.get(key).and_then(Value::as_f64);
    let cost = price
        .zip(number("energy_since_load_j"))
        .and_then(|(price, gpu_j)| session_cost(gpu_j, number("cpu_energy_since_load_j"), price));
    EnergyRateDto {
        electricity_rate: evidence
            .as_ref()
            .and_then(rate_of)
            .map(|rate| rate.dto(price)),
        energy_cost_since_load: cost,
    }
    .apply_to(telemetry);
}

/// Writes the priced figures into `published`: the rate of every model row, the launch's rate and
/// cost, and the dashboard's `energy`. Idempotent.
pub(super) fn decorate(published: &mut PublishedSnapshot, facts: &Facts) {
    let price = facts.price.as_ref();
    let mut rates = Vec::with_capacity(published.models.models.len());
    for row in &mut published.models.models {
        let rate = row_rate(row, price);
        if let PerformanceHistoryDto::Profiled(profiled) = &mut row.performance_history {
            profiled.electricity_rate.clone_from(&rate);
        }
        rates.push(rate);
    }
    published.rate_ledger.note(rates);
    decorate_telemetry(&mut published.telemetry, price);
    published.energy = facts.dto.clone();
}
