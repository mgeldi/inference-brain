//! The plane's side of the energy ledger, apart from the routes: one sampler pass over stated
//! sensors, who has the machine, and the already-priced figures written into the snapshot.
//!
//! The CPU is a real `HostCpu` over a synthetic hwmon file in a `TempDir`, so the pass that
//! reads it is the one the daemon runs; the clock is stated, so no pass sleeps.

use super::energy::{
    EnergySensors, Sampler, decorate, decorate_telemetry, owner_of, spawn_with, step,
};
use super::host_cpu::HostCpu;
use super::snapshot::PublishedSnapshot;
use crate::electricity::{ElectricityTotals, EnergyLedger as RequestLedger};
use crate::energy::buckets::Row;
use crate::energy::meter::Meter;
use crate::energy::{EnergyLedger, Force, Owner, Price};
use crate::host_power::{CpuLifetime, CpuMeter, CpuSource};
use crate::protocol::energy::{GpuSource, PersistenceStatus, RateBasis};
use crate::protocol::history::{
    HistoryStatus, PerformanceHistoryDto, ProfileRefDto, ProfileSource, ProfiledHistoryDto,
};
use crate::protocol::models::ModelRowDto;
use crate::protocol::status::{HibernationState, HolderDto, ProcessState, StatusDto};
use crate::sync::LockExt;
use crate::telemetry::EventLog;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 2026-11-01T00:00:00Z in Unix milliseconds.
const DAY_MS: u64 = 1_793_491_200_000;

/// Sensors a test states, one field per reading.
#[derive(Default)]
struct Stated {
    cpu: Option<CpuLifetime>,
    source: Option<&'static str>,
    counter_mj: Option<u64>,
    power_w: Option<f64>,
    owner: Option<Owner>,
    /// How often the board's power was asked for.
    power_asked: usize,
}

impl EnergySensors for Stated {
    fn cpu(&mut self, _now: Instant) -> Option<CpuLifetime> {
        self.cpu
    }

    fn cpu_source(&mut self) -> Option<&'static str> {
        self.source
    }

    fn gpu_counter_mj(&mut self) -> Option<u64> {
        self.counter_mj
    }

    fn gpu_power_w(&mut self) -> Option<f64> {
        self.power_asked += 1;
        self.power_w
    }

    fn owner(&mut self) -> Owner {
        self.owner.clone().unwrap_or(Owner::None)
    }
}

/// The pass at `second` seconds after `start`, on a wall clock that agrees.
fn at(start: Instant, second: u64) -> (Instant, u64) {
    (start + Duration::from_secs(second), DAY_MS + second * 1_000)
}

/// The rows of the ledger's first day, read back from a forced flush to a directory.
fn rows_of(ledger: &EnergyLedger, dir: &TempDir) -> Vec<(Owner, Row)> {
    ledger.flush(Force::Yes).unwrap();
    let files = crate::energy::store::DayFiles::under(dir.path());
    match files.load_day(20_758) {
        crate::energy::store::Loaded::Day { tier, .. } => tier
            .rows()
            .iter()
            .map(|row| (tier.owner_of(row).unwrap().clone(), *row))
            .collect(),
        other => panic!("{other:?}"),
    }
}

fn events() -> Arc<Mutex<EventLog>> {
    Arc::new(Mutex::new(EventLog::new(16)))
}

fn disk_ledger(dir: &TempDir) -> EnergyLedger {
    EnergyLedger::open(Some(dir.path()), DAY_MS)
}

#[test]
fn the_first_pass_has_nothing_to_difference_and_the_second_makes_a_tick() {
    let ledger = EnergyLedger::memory_only(DAY_MS);
    let mut meter = Meter::default();
    let mut sensors = Stated {
        cpu: Some(CpuLifetime {
            joules: 0.0,
            seconds: 0.0,
            power_w: None,
        }),
        source: Some("hwmon"),
        counter_mj: Some(0),
        owner: Some(Owner::Model("example-27b".into())),
        ..Stated::default()
    };
    let start = Instant::now();
    assert_eq!(step(&mut sensors, &mut meter, &ledger, at(start, 0)), None);
    sensors.cpu = Some(CpuLifetime {
        joules: 40.0,
        seconds: 1.0,
        power_w: Some(40.0),
    });
    sensors.counter_mj = Some(150_000);
    assert_eq!(step(&mut sensors, &mut meter, &ledger, at(start, 1)), None);
    let facts = ledger.facts();
    assert_eq!(facts.dto.recorded_since_ms, Some(DAY_MS));
    assert_eq!(facts.dto.sources.gpu, Some(GpuSource::Counter));
    assert!(
        facts.dto.sources.cpu.is_some(),
        "the pass told the ledger where the CPU is read"
    );
    assert_eq!(
        sensors.power_asked, 0,
        "with a counter, the board's power is not asked for"
    );
}

#[test]
fn a_change_of_owner_splits_the_rows() {
    let dir = TempDir::new("energy-plane");
    let ledger = disk_ledger(&dir);
    let mut meter = Meter::default();
    let mut sensors = Stated {
        counter_mj: Some(0),
        owner: Some(Owner::None),
        ..Stated::default()
    };
    let start = Instant::now();
    for second in 0..6u64 {
        sensors.counter_mj = Some(second * 100_000);
        sensors.owner = Some(match second {
            0..=2 => Owner::None,
            3..=4 => Owner::Model("example-27b".into()),
            _ => Owner::Lent,
        });
        step(&mut sensors, &mut meter, &ledger, at(start, second));
    }
    let rows = rows_of(&ledger, &dir);
    let owners: Vec<&Owner> = rows.iter().map(|(owner, _)| owner).collect();
    assert_eq!(
        owners,
        [
            &Owner::None,
            &Owner::Model("example-27b".into()),
            &Owner::Lent
        ]
    );
    let seconds: Vec<u32> = rows.iter().map(|(_, row)| row.recorded_ms).collect();
    assert_eq!(seconds, [2_000, 2_000, 1_000]);
}

/// The CPU through the plane's `HostCpu`: the way the sampler reads it when the observer is
/// stalled behind the lifecycle lock.
struct StalledObserver {
    host: HostCpu,
    owner: Owner,
}

impl EnergySensors for StalledObserver {
    fn cpu(&mut self, now: Instant) -> Option<CpuLifetime> {
        self.host.ledger_reading(now)
    }

    fn cpu_source(&mut self) -> Option<&'static str> {
        self.host.source_name()
    }

    fn gpu_counter_mj(&mut self) -> Option<u64> {
        None
    }

    fn gpu_power_w(&mut self) -> Option<f64> {
        None
    }

    fn owner(&mut self) -> Owner {
        self.owner.clone()
    }
}

#[test]
fn a_stalled_observer_still_gives_cpu_energy_through_the_ledger_reading() {
    let dir = TempDir::new("energy-plane");
    let input = dir.write("power1_input", "50000000\n");
    let mut sensors = StalledObserver {
        host: HostCpu::new(Some(CpuMeter::new(CpuSource::Hwmon { path: input }))),
        owner: Owner::None,
    };
    let ledger = EnergyLedger::memory_only(DAY_MS);
    let mut meter = Meter::default();
    let start = Instant::now();
    // Nobody calls `observe`: the observer is held behind the supervisor.
    for second in 0..=5 {
        step(&mut sensors, &mut meter, &ledger, at(start, second));
    }
    let answer = ledger_totals(&ledger, DAY_MS + 10_000);
    assert_eq!(answer.cpu_s, 5);
    assert_eq!(answer.cpu_wh, Some(0.0694), "50 W for five seconds");
    assert_eq!(
        ledger
            .facts()
            .dto
            .sources
            .cpu
            .map(|kind| format!("{kind:?}")),
        Some("Hwmon".into())
    );
}

fn ledger_totals(ledger: &EnergyLedger, now_ms: u64) -> crate::protocol::energy::FiguresDto {
    let none = |_: &str| None;
    let env = crate::energy::query::Env {
        now_ms,
        offset: &|_| 0,
        names: &none,
    };
    let query = crate::protocol::energy::HistoryQuery {
        from_ms: DAY_MS,
        to_ms: DAY_MS + 3_600_000,
        step: crate::protocol::energy::Step::Hour,
    };
    ledger.history(query, &env).unwrap().totals.figures
}

#[test]
fn without_a_counter_the_cached_board_power_stands_in_and_says_so() {
    let ledger = EnergyLedger::memory_only(DAY_MS);
    let mut meter = Meter::default();
    let mut sensors = Stated {
        power_w: Some(120.0),
        ..Stated::default()
    };
    let start = Instant::now();
    for second in 0..4 {
        step(&mut sensors, &mut meter, &ledger, at(start, second));
    }
    assert_eq!(sensors.power_asked, 4);
    assert_eq!(ledger.facts().dto.sources.gpu, Some(GpuSource::Power));
    let figures = ledger_totals(&ledger, DAY_MS + 10_000);
    assert_eq!((figures.gpu_s, figures.gpu_wh), (3, Some(0.1)));
    assert_eq!(figures.cpu_wh, None);
    // No board at all: nothing is measured.
    let none = EnergyLedger::memory_only(DAY_MS);
    let mut meter = Meter::default();
    let mut nothing = Stated::default();
    for second in 0..4 {
        step(&mut nothing, &mut meter, &none, at(start, second));
    }
    assert_eq!(none.facts().dto.sources.gpu, None);
    assert_eq!(ledger_totals(&none, DAY_MS + 10_000).gpu_wh, None);
    assert_eq!(ledger_totals(&none, DAY_MS + 10_000).recorded_s, 3);
}

fn status(state: ProcessState, model: Option<&str>) -> StatusDto {
    StatusDto {
        state,
        model: model.map(str::to_owned),
        ..StatusDto::default()
    }
}

#[test]
fn who_has_the_machine_follows_the_published_status() {
    let model = || Owner::Model("example-27b".into());
    assert_eq!(
        owner_of(&status(ProcessState::Running, Some("example-27b"))),
        model()
    );
    assert_eq!(
        owner_of(&status(ProcessState::Stopped, Some("example-27b"))),
        Owner::None
    );
    assert_eq!(
        owner_of(&status(ProcessState::Crashed, Some("example-27b"))),
        Owner::None
    );
    assert_eq!(owner_of(&status(ProcessState::Running, None)), Owner::None);
    let mut asleep = status(ProcessState::Running, Some("example-27b"));
    asleep.hibernation.state = HibernationState::Sleeping;
    assert_eq!(
        owner_of(&asleep),
        Owner::None,
        "a model asleep runs no process"
    );
    let mut lent = status(ProcessState::Running, Some("example-27b"));
    lent.lease.holders.push(HolderDto {
        id: "lease-1".into(),
        holder: "example-app".into(),
        pid: 4242,
        reason: None,
        since_ms: 1,
    });
    assert_eq!(
        owner_of(&lent),
        Owner::Lent,
        "the lease wins over the model that stays"
    );
    assert_eq!(owner_of(&StatusDto::default()), Owner::None);
}

fn totals(gpu_j: f64, system_j: f64, tokens: u64) -> ElectricityTotals {
    let ledger = |energy_j| RequestLedger {
        energy_j,
        output_tokens: tokens,
        requests: 20,
        approximate_requests: 0,
    };
    ElectricityTotals {
        gpu: ledger(gpu_j),
        system: ledger(system_j),
        reported_output_tokens: tokens,
        observed_requests: 20,
    }
}

fn row(key: &str, electricity: Option<ElectricityTotals>) -> ModelRowDto {
    ModelRowDto {
        key: key.into(),
        display_name: key.into(),
        performance_history: PerformanceHistoryDto::Profiled(Box::new(ProfiledHistoryDto {
            model: key.into(),
            status: HistoryStatus::Measured,
            profile: ProfileRefDto {
                id: "p".into(),
                label: "profile".into(),
                source: ProfileSource::Active,
            },
            history: None,
            peak_vram_mib: None,
            electricity,
            electricity_rate: None,
            other_profiles: 0,
            error: None,
        })),
        ..ModelRowDto::default()
    }
}

fn rate_of_row(published: &PublishedSnapshot, index: usize) -> Option<Value> {
    let PerformanceHistoryDto::Profiled(profiled) =
        &published.models.models[index].performance_history
    else {
        panic!("a profiled row");
    };
    profiled
        .electricity_rate
        .as_ref()
        .map(|rate| serde_json::to_value(rate).unwrap())
}

fn published_with_rows() -> PublishedSnapshot {
    let mut published = PublishedSnapshot::empty();
    published.models.models = vec![
        row(
            "measured",
            Some(totals(2_700_000.0, 3_600_000.0, 2_000_000)),
        ),
        row("unmeasured", None),
    ];
    published
}

fn price(per_kwh: f64) -> Price {
    Price {
        per_kwh,
        currency: "EUR".parse().unwrap(),
    }
}

fn decorated(published: &mut PublishedSnapshot, price: Option<Price>) {
    let ledger = EnergyLedger::memory_only(DAY_MS);
    let mut facts = ledger.facts();
    facts.price = price;
    decorate(published, &facts);
}

#[test]
fn every_row_with_evidence_carries_its_rate_and_the_cost_at_the_price() {
    let mut published = published_with_rows();
    decorated(&mut published, Some(price(0.32)));
    let rate = rate_of_row(&published, 0).expect("the measured row has a rate");
    assert_eq!(rate["basis"], "cpu_and_gpu");
    assert_eq!(rate["wh_per_million_output"], json!(500.0));
    assert_eq!(rate["cost_per_million_output"], json!(0.16));
    assert_eq!(rate["currency"], "EUR");
    assert_eq!(rate["few"], false);
    assert_eq!(rate_of_row(&published, 1), None, "no evidence, no rate");

    decorated(&mut published, None);
    let free = rate_of_row(&published, 0).unwrap();
    assert_eq!(free["wh_per_million_output"], json!(500.0));
    assert!(free.get("cost_per_million_output").is_none() && free.get("currency").is_none());
}

#[test]
fn a_price_change_moves_the_revision_the_list_is_served_under_and_a_repeat_does_not() {
    let mut published = published_with_rows();
    assert_eq!(published.served_models_revision(), 0);
    decorated(&mut published, None);
    let unpriced = published.served_models_revision();
    assert_eq!(unpriced, 1, "the first rates are a change");
    decorated(&mut published, None);
    assert_eq!(
        published.served_models_revision(),
        unpriced,
        "the same list again"
    );
    decorated(&mut published, Some(price(0.32)));
    let priced = published.served_models_revision();
    assert!(priced > unpriced, "a price is a change");
    decorated(&mut published, Some(price(0.32)));
    assert_eq!(published.served_models_revision(), priced);
    decorated(&mut published, Some(price(0.40)));
    assert!(
        published.served_models_revision() > priced,
        "so is a new price"
    );
    let before_clear = published.served_models_revision();
    decorated(&mut published, None);
    assert!(
        published.served_models_revision() > before_clear,
        "and removing it"
    );
}

fn launch_telemetry() -> Value {
    json!({
        "lifecycle_generation": 3,
        "energy_since_load_j": 341_100.0,
        "cpu_energy_since_load_j": 72_000.0,
        "electricity_history": serde_json::to_value(totals(287_100.0, 323_000.0, 153_216)).unwrap(),
        "electricity_session": serde_json::to_value(totals(1.0, 1.0, 10)).unwrap(),
    })
}

#[test]
fn the_launch_carries_its_rate_and_what_it_has_cost_since_load() {
    let mut telemetry = launch_telemetry();
    decorate_telemetry(&mut telemetry, Some(&price(0.32)));
    let rate = &telemetry["electricity_rate"];
    assert_eq!(rate["basis"], "cpu_and_gpu");
    assert_eq!(
        rate["output_tokens"], 153_216,
        "the history, not the session's"
    );
    assert_eq!(rate["cost_per_million_output"], json!(0.187_39));
    let cost = &telemetry["energy_cost_since_load"];
    assert_eq!(cost["total"], json!(0.036_72));
    assert_eq!(cost["gpu"], json!(0.030_32));
    assert_eq!(cost["cpu"], json!(0.006_4));
    assert_eq!(
        (cost["currency"].as_str(), cost["basis"].as_str()),
        (Some("EUR"), Some("cpu_and_gpu"))
    );

    // Without the package's energy the cost is the board's, and says so.
    let mut board = launch_telemetry();
    board
        .as_object_mut()
        .unwrap()
        .remove("cpu_energy_since_load_j");
    decorate_telemetry(&mut board, Some(&price(0.32)));
    assert_eq!(board["energy_cost_since_load"]["basis"], "gpu");
    assert!(board["energy_cost_since_load"].get("cpu").is_none());
}

#[test]
fn without_a_price_the_launch_has_a_rate_in_energy_and_no_cost() {
    let mut telemetry = launch_telemetry();
    decorate_telemetry(&mut telemetry, Some(&price(0.32)));
    decorate_telemetry(&mut telemetry, None);
    assert!(
        telemetry.get("energy_cost_since_load").is_none(),
        "a cleared price removes the key"
    );
    let rate = &telemetry["electricity_rate"];
    assert!(rate.get("cost_per_million_output").is_none());
    assert!(rate["wh_per_million_output"].as_f64().unwrap() > 500.0);
}

#[test]
fn the_session_ledger_stands_in_for_a_missing_history_and_an_invalid_history_is_no_rate() {
    let mut telemetry = launch_telemetry();
    telemetry
        .as_object_mut()
        .unwrap()
        .remove("electricity_history");
    decorate_telemetry(&mut telemetry, None);
    assert_eq!(telemetry["electricity_rate"]["output_tokens"], 10);

    let mut invalid = launch_telemetry();
    invalid["electricity_history"]["system"]["requests"] = json!(99);
    decorate_telemetry(&mut invalid, None);
    assert!(
        invalid.get("electricity_rate").is_none(),
        "not replaced by the session's"
    );

    let mut gone = launch_telemetry();
    decorate_telemetry(&mut gone, Some(&price(0.32)));
    let object = gone.as_object_mut().unwrap();
    object.remove("electricity_history");
    object.remove("electricity_session");
    object.remove("energy_since_load_j");
    decorate_telemetry(&mut gone, Some(&price(0.32)));
    assert!(gone.get("electricity_rate").is_none() && gone.get("energy_cost_since_load").is_none());
    let mut null = Value::Null;
    decorate_telemetry(&mut null, Some(&price(0.32)));
    assert_eq!(null, Value::Null, "a snapshot without telemetry stays so");
}

#[test]
fn the_dashboard_component_is_the_ledgers_facts() {
    let mut published = PublishedSnapshot::empty();
    let ledger = EnergyLedger::memory_only(DAY_MS);
    ledger.set_cpu_source(Some("rapl"));
    decorate(&mut published, &ledger.facts());
    assert_eq!(
        published.energy.persistence.status,
        PersistenceStatus::MemoryOnly
    );
    assert_eq!(published.energy.tariff, None);
    assert_eq!(format!("{:?}", published.energy.sources.cpu), "Some(Rapl)");
    let basis = RateBasis::Gpu;
    assert_eq!(serde_json::to_value(basis).unwrap(), "gpu");
}

/// A board whose counter gains one joule every time it is asked: 50 W at the test's pace.
struct Ramp {
    millijoules: u64,
}

impl EnergySensors for Ramp {
    fn cpu(&mut self, _now: Instant) -> Option<CpuLifetime> {
        None
    }

    fn cpu_source(&mut self) -> Option<&'static str> {
        None
    }

    fn gpu_counter_mj(&mut self) -> Option<u64> {
        self.millijoules += 1_000;
        Some(self.millijoules)
    }

    fn gpu_power_w(&mut self) -> Option<f64> {
        None
    }

    fn owner(&mut self) -> Owner {
        Owner::Lent
    }
}

#[test]
fn the_sampler_thread_records_until_the_shutdown_flag_and_is_woken_to_end() {
    let ledger = Arc::new(EnergyLedger::memory_only(crate::clock::unix_ms()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let handle = spawn_with(
        (Ramp { millijoules: 0 }, Sampler::new(events())),
        Arc::clone(&ledger),
        Arc::clone(&shutdown),
        Duration::from_millis(20),
    );
    wait_until("the sampler to record", PATIENCE, || {
        ledger.facts().dto.sources.gpu == Some(GpuSource::Counter)
    });
    shutdown.store(true, Ordering::SeqCst);
    handle.thread().unpark();
    handle.join().expect("the sampler ends without panicking");
    assert!(ledger.facts().dto.recorded_since_ms.is_some());
}

/// The kinds of the events a log holds, oldest first.
fn kinds(events: &Arc<Mutex<EventLog>>) -> Vec<String> {
    let document: Value = serde_json::from_str(&events.lock_recover().json()).unwrap();
    document["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap().to_owned())
        .collect()
}

/// A sampler over a ledger on disk with old day files and the sensors it reads: the world of the
/// jump tests.
struct Jumping {
    ledger: EnergyLedger,
    sampler: Sampler,
    sensors: Stated,
    log: Arc<Mutex<EventLog>>,
    start: Instant,
    files: crate::energy::store::DayFiles,
}

impl Jumping {
    /// `count` day files more than 2,000 days old (not old enough for the real clock to delete,
    /// old enough for a clock ten years ahead), after the start pass.
    fn new(dir: &TempDir, count: i64) -> Self {
        let days: Vec<i64> = (0..count).map(|age| 20_758 - 2_000 - age).collect();
        Self::with_days(dir, &days)
    }

    /// One day file at each of `days`, after the start pass.
    fn with_days(dir: &TempDir, days: &[i64]) -> Self {
        let files = crate::energy::store::DayFiles::under(dir.path());
        for day in days {
            let base = u64::try_from(crate::energy::calendar::day_start_s(*day)).unwrap();
            let mut tier = crate::energy::buckets::Tier::new(base, 60);
            tier.add(&crate::energy::meter::Tick {
                at_ms: base * 1_000 + 500,
                seconds: 1.0,
                cpu: None,
                gpu: Some(crate::energy::meter::Part {
                    joules: 5.0,
                    seconds: 1.0,
                    watts: 5.0,
                }),
                gpu_source: None,
                owner: Owner::None,
            });
            files.save_day(*day, &tier).unwrap();
        }
        let ledger = disk_ledger(dir);
        let log = events();
        let mut jumping = Self {
            ledger,
            sampler: Sampler::new(Arc::clone(&log)),
            sensors: Stated {
                counter_mj: Some(0),
                ..Stated::default()
            },
            log,
            start: Instant::now(),
            files,
        };
        // The start pass sees the real clock; files 2,000 days older than the newest data are a
        // pause too long to trust, so it is then skipped and they stay as they are.
        jumping.sampler.begin(&jumping.ledger, BOOT0, DAY_MS);
        jumping
    }

    /// One pass `mono_s` seconds after the start on the monotonic clock and `boot_s` on the boot
    /// clock, on a wall clock `wall_ms` after midnight. A suspend advances the boot clock and the
    /// wall clock, and not the monotonic one.
    fn pass_booted(&mut self, mono_s: u64, boot_s: u64, wall_ms: u64) {
        self.sensors.counter_mj = Some(mono_s * 1_000);
        let now = (self.start + Duration::from_secs(mono_s), DAY_MS + wall_ms);
        let boot = BOOT0 + Duration::from_secs(boot_s);
        self.sampler
            .pass(&mut self.sensors, &self.ledger, now, boot);
    }

    /// One pass on a machine that never slept: the boot clock follows the monotonic one.
    fn pass(&mut self, mono_s: u64, wall_ms: u64) {
        self.pass_booted(mono_s, mono_s, wall_ms);
    }

    /// Seconds of ordinary passes from `mono_s`, the wall clock `shift_ms` off.
    fn seconds(&mut self, from_s: u64, count: u64, shift_ms: u64) {
        for second in from_s..from_s + count {
            self.pass(second, second * 1_000 + shift_ms);
        }
    }

    /// The days of the files it started with that are still there (the ledger writes its own).
    fn days(&self) -> Vec<i64> {
        self.files
            .days()
            .into_iter()
            .filter(|day| *day < 20_000)
            .collect()
    }

    fn told(&self) -> Vec<String> {
        kinds(&self.log)
    }
}

const TEN_YEARS_MS: u64 = 3_700 * 86_400_000;
/// Where the boot clock stands when the tests begin.
const BOOT0: Duration = Duration::from_secs(10_000);

#[test]
fn a_clock_that_jumps_ahead_and_stays_trims_nothing_until_it_is_confirmed_and_then_only_a_little() {
    let dir = TempDir::new("energy-plane");
    let mut world = Jumping::new(&dir, 8);
    let before = world.days();
    assert_eq!(before.len(), 8);
    // Ordinary seconds, then the clock steps ten years ahead and the daemon keeps running.
    world.seconds(0, 5, 0);
    world.seconds(5, 3, TEN_YEARS_MS);
    // The next midnight of the wrong frame, a day of real time later: the data written under the
    // wrong clock has taught the ledger nothing, so it is skipped.
    let mono = 7 + 86_400;
    world.pass(mono, mono * 1_000 + TEN_YEARS_MS);
    world.seconds(mono + 1, 2, TEN_YEARS_MS);
    assert_eq!(world.days(), before, "after a day of the wrong clock");
    let told = world.told();
    assert_eq!(
        told.iter()
            .filter(|kind| *kind == "energy_clock_ahead")
            .count(),
        1,
        "{told:?}"
    );

    // Past 48 hours of monotonic time on it the watch takes the clock as right. Retention may
    // follow it, but only as far as the days that really passed (two, and one) and never more
    // than two in one pass: two of eight.
    let mono = 7 + 2 * 86_400;
    world.pass(mono, mono * 1_000 + TEN_YEARS_MS);
    world.seconds(mono + 1, 2, TEN_YEARS_MS);
    assert_eq!(world.days().len(), 6, "{:?}", world.days());
    // And not told again.
    assert_eq!(
        world
            .told()
            .iter()
            .filter(|kind| *kind == "energy_clock_ahead")
            .count(),
        1
    );
}

#[test]
fn a_clock_that_comes_back_is_trusted_and_the_jump_cost_nothing() {
    let dir = TempDir::new("energy-plane");
    let mut world = Jumping::new(&dir, 3);
    let before = world.days();
    world.seconds(0, 5, 0);
    world.seconds(5, 3, TEN_YEARS_MS);
    assert_eq!(world.days(), before);
    // The clock is set right again; a day later by both clocks, midnight passes in the true frame.
    world.seconds(8, 3, 0);
    let mono = 86_400;
    world.pass(mono, mono * 1_000);
    world.seconds(mono + 1, 2, 0);
    assert!(
        world.days().len() >= 3,
        "the true clock deletes what is really ten years old, and nothing else"
    );
    for day in &before {
        assert!(world.days().contains(day), "{day}");
    }
}

#[test]
fn a_damaged_past_day_is_one_event_whoever_finds_it() {
    let dir = TempDir::new("energy-plane");
    let files = crate::energy::store::DayFiles::under(dir.path());
    let day = 20_758 - 3;
    let path = files.path_of(day);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "half a fi").unwrap();

    let ledger = disk_ledger(&dir);
    let log = events();
    let mut sampler = Sampler::new(Arc::clone(&log));
    sampler.begin(&ledger, BOOT0, DAY_MS);
    sampler.begin(&ledger, BOOT0, DAY_MS);
    assert_eq!(kinds(&log), ["energy_history_damaged"]);
    let text = log.lock_recover().json();
    assert!(
        text.contains("2026-10-29") && text.contains("not measured"),
        "{text}"
    );
    assert!(path.exists(), "a past day is told, never moved or deleted");
}

#[test]
fn a_suspend_the_boot_clock_counts_is_no_jump_and_retention_goes_on() {
    let dir = TempDir::new("energy-plane");
    // The newest file is yesterday's, so the start is trusted; the old one is not yet 35 days old.
    let mut world = Jumping::with_days(&dir, &[20_758 - 34, 20_758 - 1]);
    world.seconds(0, 5, 0);
    // A three-day suspend: the wall clock and the boot clock advanced, the monotonic clock one second.
    let nap = 3 * 86_400;
    world.pass_booted(6, 6 + nap, 6_000 + nap * 1_000);
    world.pass_booted(7, 7 + nap, 7_000 + nap * 1_000);
    world.pass_booted(8, 8 + nap, 8_000 + nap * 1_000);
    // The day rolled over three times in the nap; 37 days is past the line, and the roll was
    // trusted, so the old minute day is hours now, with no event.
    let resolution = match world.files.load_day(20_758 - 34) {
        crate::energy::store::Loaded::Day { tier, .. } => tier.resolution_s(),
        other => panic!("{other:?}"),
    };
    assert_eq!(resolution, 3_600);
    assert!(
        !world.told().iter().any(|kind| kind == "energy_clock_ahead"),
        "{:?}",
        world.told()
    );
}

#[test]
fn the_same_three_days_with_no_boot_clock_advance_are_a_jump_and_skip_the_pass() {
    let dir = TempDir::new("energy-plane");
    let mut world = Jumping::with_days(&dir, &[20_758 - 34, 20_758 - 1]);
    world.seconds(0, 5, 0);
    // A platform whose boot clock does not count the nap: the wall clock moved, the other did not.
    let nap = 3 * 86_400;
    world.seconds(6, 3, nap * 1_000);
    let resolution = match world.files.load_day(20_758 - 34) {
        crate::energy::store::Loaded::Day { tier, .. } => tier.resolution_s(),
        other => panic!("{other:?}"),
    };
    assert_eq!(resolution, 60, "the pass was skipped");
    assert_eq!(
        world
            .told()
            .iter()
            .filter(|kind| *kind == "energy_clock_ahead")
            .count(),
        1
    );
}
