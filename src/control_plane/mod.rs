//! Serial lifecycle commands and published snapshots keep reads independent of slow cache, process
//! and GPU work. The existing switch reply still waits for spawn.
//!
//! Lock order, outermost first (a lock is never taken while one to its right is held):
//!
//! - the Supervisor mutex (the lifecycle lock), then `configuration` (a reload installs under
//!   both), then `transition` (shared with `readiness`);
//! - the Supervisor mutex, then `published`, then `llama_requests`, `telemetry_history`,
//!   `request_history` and `active_energy`, then the model history's own locks (the observer and
//!   the electricity checkpoint write the snapshot under the Supervisor lock).
//!
//! `host_cpu`, `load_progress`, `events`, `logs` and `last_panic` are leaves held for one
//! statement, and so are the two locks of `EngineBuilds` (`backends::builds`). A reload hands its
//! catalog to the builds once its parse is accepted as the newest, inside the block that stages
//! it, so catalogs reach them in order; the probes run on the builds' own thread, so no lock is
//! held across them and the reload never waits for one. A read never takes the Supervisor lock;
//! it holds at most `configuration` and then `transition`. The energy ledger (`energy`) takes its
//! `writer` and then its `state`, a leaf, and the plane copies what it needs from it before it takes
//! `published`; the energy sampler takes neither the Supervisor lock nor `published` for writing.
//! Every lock is taken with `*_recover()`.

use crate::active_energy::ActiveEnergy;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::context_probe::ContextProbeManager;
use crate::control_error::ControlError;
use crate::gpu::GpuCollector;
use crate::host_power::{self, CpuMeter};
use crate::model_history::ModelHistory;
use crate::performance::{RecentRequests, RequestRecord};
use crate::platform::stdio::error_line;
use crate::protocol::status::{ConfigurationDto, DegradedDto, LoadProgressDto};
use crate::protocol::telemetry::{
    ActiveEnergyDto, ElectricitySessionDto, HostEnergyDto, LaunchTelemetryDto, RequestSpeedLogDto,
};
use crate::protocol::{gpu::GpuDto, to_json};
use crate::readiness::TransitionHandle;
use crate::request_history::RequestLedger;
use crate::supervisor::{ControlSnapshot, Supervisor, SupervisorError};
use crate::sync::{LockExt, RwLockExt};
use crate::telemetry::{Live, PerLaunch};
use crate::telemetry_history::{HOUR_MS, TelemetryRing};
use crate::units::{Generation, Pid};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak, mpsc};
use std::time::{Duration, Instant};

mod builds;
mod busy;
pub(crate) mod energy;
mod error;
mod host_cpu;
mod host_memory;
mod model_fit;
mod observation;
mod snapshot;
use error::SubmitError;
use host_cpu::HostCpu;
use observation::CheckpointTarget;
use snapshot::{PublishedSnapshot, dashboard_document, lifecycle_generation, status_document};
#[cfg(all(test, unix))]
mod builds_order_tests;
#[cfg(all(test, unix))]
mod builds_tests;
#[cfg(all(test, unix))]
mod energy_plane_tests;
#[cfg(test)]
mod energy_tests;
#[cfg(test)]
mod gpu_point_tests;
#[cfg(test)]
mod gpu_samples;
#[cfg(test)]
mod host_cpu_tests;
#[cfg(test)]
mod host_memory_tests;
#[cfg(all(test, target_os = "linux"))]
mod lease_borrower_tests;
#[cfg(all(test, unix))]
mod model_fit_auto_tests;
#[cfg(test)]
mod model_fit_ledger_tests;
#[cfg(all(test, unix))]
mod model_fit_tests;
#[cfg(all(test, target_os = "linux"))]
mod observation_scope_tests;
#[cfg(all(test, unix))]
mod served_bytes_tests;
#[cfg(all(test, unix))]
mod slots_reading_tests;
#[cfg(all(test, unix))]
mod user_catalog_tests;
#[cfg(all(test, unix))]
use crate::protocol::to_value;
#[cfg(all(test, unix))]
use {
    crate::active_energy::Window,
    crate::http_lite::HttpError,
    crate::telemetry_history::{GpuPoint, Observed},
    crate::units::Port,
    observation::Sensors,
};

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_owned())
}

/// The supervisor's hook for saving a launch's last request before another launch resets the
/// counters: the plane takes the final readings, if it is still there.
fn electricity_checkpoint(
    plane: Weak<ControlPlane>,
    history: ModelHistory,
) -> crate::electricity::ElectricityCheckpointFn {
    Arc::new(move |backend, port, snapshot| {
        if let Some(plane) = plane.upgrade() {
            plane.checkpoint_electricity(
                CheckpointTarget {
                    backend,
                    port,
                    snapshot,
                    history: &history,
                },
                crate::gpu::answer_energy_mj,
                crate::backend_http::fetch_body_quickly,
            )?;
        }
        Ok(())
    })
}

type Response = (u16, String);
type Job = Box<dyn FnOnce() -> Response + Send>;
struct Command {
    job: Job,
    reply: mpsc::SyncSender<Response>,
    abandoned: Arc<AtomicBool>,
}

/// A caught job panic leaves the daemon degraded: the locks it may have
/// poisoned stay in use because every holder recovers them (`sync::LockExt`).
/// Readers see the panic as `status.degraded` and as an event.
#[derive(Default)]
struct WorkerHealth {
    panics: AtomicU64,
    last_panic: Mutex<Option<String>>,
}

impl WorkerHealth {
    fn record(&self, events: &Mutex<crate::telemetry::EventLog>, message: &str) {
        self.panics.fetch_add(1, Ordering::Relaxed);
        *self.last_panic.lock_recover() = Some(message.to_owned());
        events.lock_recover().record(crate::telemetry::EventRecord {
            kind: crate::telemetry::EventKind::LifecycleWorkerPanic,
            severity: crate::telemetry::EventSeverity::Error,
            message: message.to_owned(),
            model: None,
            pid: None,
            duration_ms: None,
            preflight_facts: None,
        });
    }

    fn degraded(&self) -> Option<DegradedDto> {
        let panics = self.panics.load(Ordering::Relaxed);
        (panics != 0).then(|| DegradedDto {
            lifecycle_worker_panics: panics,
            last_panic: self.last_panic.lock_recover().clone(),
        })
    }
}

#[derive(Default)]
struct Configuration {
    path: Option<PathBuf>,
    local_path: PathBuf,
    /// Where the user catalog would be; the reload watches it like the other two files.
    user_path: Option<PathBuf>,
    checked: Option<Value>,
    /// The stamp of the newest parse accepted as valid. A parse that fails advances `checked`
    /// and moves no catalog, so it moves no marker: the marker is what decides whose caller asks
    /// the builds for the catalog's runtimes.
    accepted: Option<Value>,
    pending: Option<Config>,
    generation: u64,
    error: Option<String>,
}

impl Configuration {
    /// Takes the result of parsing the file: a valid config waits to be installed, a failure is
    /// kept as the error and drops the config that waited.
    fn stage(&mut self, loaded: Result<Config, crate::config::ConfigError>) {
        match loaded {
            Ok(config) => {
                self.pending = Some(config);
                self.error = None;
            }
            Err(error) => {
                self.pending = None;
                self.error = Some(error.to_string());
            }
        }
    }
}

/// What one reload read of the catalog file: where, under which stamp, what the plane had seen
/// before it parsed, and the parse itself (`None` when the file's stamp had not changed).
struct Parsed {
    path: PathBuf,
    stamp: Value,
    checked: Option<Value>,
    loaded: Option<Result<Config, crate::config::ConfigError>>,
}

/// What a staged parse leaves its caller: whether a catalog waits to be installed, and the catalog
/// whose engine-build rules are to be handed to the prober. The ask is the **caller's** to make,
/// after the install, and only while the parse is still the newest accepted as valid — a parse a
/// concurrent reload superseded hands the builds nothing — because the prober reads a held
/// lifecycle lock as "a model serves" (`control_plane::builds::model_serving`), and the install
/// takes that lock.
struct Staged {
    has_pending: bool,
    refresh: Option<Config>,
}

/// The lifecycle worker: runs the commands one at a time, so lifecycle work never overlaps.
struct Worker {
    shutdown: Arc<AtomicBool>,
    events: Arc<Mutex<crate::telemetry::EventLog>>,
    health: Arc<WorkerHealth>,
}

impl Worker {
    fn run(&self, receiver: &mpsc::Receiver<Command>) {
        while let Ok(command) = receiver.recv() {
            if command.abandoned.load(Ordering::Acquire) {
                continue;
            }
            let response = self.respond(command.job);
            // best effort: the requester gave up waiting, so nobody is left to tell
            let _ = command.reply.send(response);
        }
    }

    fn respond(&self, job: Job) -> Response {
        if self.shutdown.load(Ordering::Acquire) {
            return ControlError::ShuttingDown.reply();
        }
        // The only lifecycle worker must outlive any one job's panic;
        // the caller gets an error and later commands still run.
        match std::panic::catch_unwind(AssertUnwindSafe(job)) {
            Ok(response) => response,
            Err(payload) => {
                let panicked = SubmitError::Panicked(panic_message(payload.as_ref()));
                let message = panicked.to_string();
                error_line!("[inference-brain] {message}");
                self.health.record(&self.events, &message);
                panicked.reply()
            }
        }
    }
}

/// Refreshes the published snapshot every 250 ms, without waiting for a lifecycle change, until the plane is gone or shuts down.
fn refresh_until_shutdown(
    weak: &Weak<ControlPlane>,
    supervisor: &Arc<Mutex<Supervisor>>,
    gpu: &GpuCollector,
    probe: &ContextProbeManager,
) {
    while let Some(plane) = weak.upgrade() {
        if plane.shutdown.load(Ordering::Acquire) {
            break;
        }
        plane.refresh_or_observe(supervisor, |model, approval| {
            gpu.snapshot_dto(model, approval, None)
        });
        plane.observe_backend(supervisor, gpu, probe);
        drop(plane);
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The read rate of a loading model from `/proc/<pid>/io`, taken between two
/// consecutive samples of the same process.
struct LoadProgress {
    origin: Instant,
    /// Process, `read_bytes` and time of the previous sample.
    last: Option<(Pid, u64, u64)>,
}

impl LoadProgress {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            last: None,
        }
    }

    /// Records the sample and returns the bytes per second since the previous
    /// one. `None` for the first sample of a process, when no time has passed
    /// and when the counter went backwards.
    fn update(&mut self, pid: Pid, read_bytes: u64, now_ms: u64) -> Option<f64> {
        let (last_pid, last_bytes, last_ms) = self.last.replace((pid, read_bytes, now_ms))?;
        if last_pid != pid || now_ms <= last_ms {
            return None;
        }
        let bytes = read_bytes.checked_sub(last_bytes)?;
        Some(bytes as f64 * 1000.0 / (now_ms - last_ms) as f64)
    }

    fn sample(&mut self, pid: Pid, read_bytes: u64) -> Option<f64> {
        let now_ms = crate::clock::saturating_ms(self.origin.elapsed().as_millis());
        self.update(pid, read_bytes, now_ms)
    }
}

/// `startup.progress` from one GPU sample and one I/O sample. A field whose
/// source is unknown is left out: a process the card does not list has an
/// unknown VRAM, not a zero one. With neither VRAM nor a read counter there is
/// nothing to report.
fn load_progress_value(
    gpu: &GpuDto,
    expected_mib: Option<u64>,
    read_bytes: Option<u64>,
    read_bytes_per_s: Option<f64>,
) -> Option<LoadProgressDto> {
    let vram_mib = gpu.model_memory_mib().map(u64::from);
    if vram_mib.is_none() && read_bytes.is_none() {
        return None;
    }
    Some(LoadProgressDto {
        vram_mib,
        expected_mib,
        read_bytes,
        read_bytes_per_s: read_bytes_per_s
            .map(|rate| crate::units::f64_to_u64_saturating(rate.round())),
    })
}

/// What one `/slots` entry says about the request its slot is running.
struct SlotSample {
    id_task: Option<u64>,
    is_processing: bool,
    cached_tokens: u64,
    processed_tokens: u64,
    decoded_tokens: u64,
}

impl SlotSample {
    /// The slot's id and what it reports. An entry without an id is not a slot.
    fn parse(slot: &Value) -> Option<(u64, Self)> {
        let id = slot.get("id")?.as_u64()?;
        let count = |value: Option<&Value>| value.and_then(Value::as_u64).unwrap_or(0);
        let decoded = slot
            .get("next_token")
            .and_then(Value::as_array)
            .and_then(|tokens| tokens.first())
            .and_then(|token| token.get("n_decoded"));
        Some((
            id,
            Self {
                id_task: slot.get("id_task").and_then(Value::as_u64),
                is_processing: slot
                    .get("is_processing")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                cached_tokens: count(slot.get("n_prompt_tokens_cache")),
                processed_tokens: count(slot.get("n_prompt_tokens_processed")),
                decoded_tokens: count(decoded),
            },
        ))
    }
}

/// The first sample of a request that showed output.
#[derive(Clone, Copy)]
struct FirstDecode {
    at_ms: u64,
    decoded_tokens: u64,
}

/// What a busy slot did between two of its samples.
struct SlotProgress {
    prompt_tokens: u64,
    decoded_tokens: u64,
    ms: u64,
}

/// A request a slot is running, as far as sampling has seen it.
struct SlotRequest {
    /// The latest task id the slot reported. Samples that omit it keep it.
    task: Option<u64>,
    /// The latest sample taken while the slot was busy with it. An idle slot
    /// reports nothing worth keeping, so the last busy sample is the account.
    last: SlotSample,
    first_seen_ms: u64,
    last_busy_ms: u64,
    first_decode: Option<FirstDecode>,
}

impl SlotRequest {
    fn begin(sample: SlotSample, now_ms: u64) -> Self {
        Self {
            task: sample.id_task,
            first_decode: (sample.decoded_tokens > 0).then_some(FirstDecode {
                at_ms: now_ms,
                decoded_tokens: sample.decoded_tokens,
            }),
            last: sample,
            first_seen_ms: now_ms,
            last_busy_ms: now_ms,
        }
    }

    /// Whether `sample` is another task's. A task id nobody reported cannot
    /// tell requests apart, so then only the slot going idle ends one.
    fn is_another_task(&self, sample: &SlotSample) -> bool {
        self.task
            .zip(sample.id_task)
            .is_some_and(|(mine, theirs)| mine != theirs)
    }

    /// Takes the slot's newest sample of this request and returns how far it
    /// got since the previous one.
    fn update(&mut self, sample: SlotSample, now_ms: u64) -> SlotProgress {
        let progress = SlotProgress {
            prompt_tokens: sample
                .processed_tokens
                .saturating_sub(self.last.processed_tokens),
            decoded_tokens: sample
                .decoded_tokens
                .saturating_sub(self.last.decoded_tokens),
            ms: now_ms.saturating_sub(self.last_busy_ms),
        };
        if self.first_decode.is_none() && sample.decoded_tokens > 0 {
            self.first_decode = Some(FirstDecode {
                at_ms: now_ms,
                decoded_tokens: sample.decoded_tokens,
            });
        }
        self.task = sample.id_task.or(self.task);
        self.last = sample;
        self.last_busy_ms = now_ms;
        progress
    }

    /// Tokens per second between the first sample that showed output and the
    /// last busy one, which leaves out what was decoded before sampling
    /// started. With one decoding sample only there is no speed: the time to
    /// the end the next sample noticed is mostly idle, and a 64-token answer at
    /// 280 tokens/s read as 8 there.
    fn decode_tps(&self) -> Option<f64> {
        let first = self.first_decode?;
        if self.last_busy_ms <= first.at_ms {
            return None;
        }
        let tokens = self.last.decoded_tokens.checked_sub(first.decoded_tokens)?;
        let ms = self.last_busy_ms - first.at_ms;
        let rate = tokens as f64 / (ms as f64 / 1000.0);
        (rate.is_finite() && rate > 0.0).then_some(rate)
    }

    fn finish(&self, ended_ms: u64) -> RequestRecord {
        RequestRecord {
            request_id: self
                .task
                .map(|task| format!("slot-task:{task}:{}", self.first_seen_ms)),
            ended_ms,
            prompt_tokens: self
                .last
                .cached_tokens
                .saturating_add(self.last.processed_tokens),
            cached_tokens: self.last.cached_tokens,
            output_tokens: self.last.decoded_tokens,
            // A request first seen already decoding began before sampling did.
            ttft_ms: self
                .first_decode
                .filter(|first| first.at_ms > self.first_seen_ms)
                .map(|first| first.at_ms - self.first_seen_ms),
            // llama.cpp reports no per-request prompt time, so a reader falls back to `ttft_ms`.
            prompt_ms: None,
            decode_tps: self.decode_tps(),
            duration_ms: ended_ms.saturating_sub(self.first_seen_ms),
            approximate: true,
        }
    }
}

/// `total` plus the speed of `tokens` over `ms`, when there is one. Slots run
/// side by side, so their speeds add up.
fn add_speed(total: Option<f64>, tokens: u64, ms: u64) -> Option<f64> {
    if tokens == 0 || ms == 0 {
        return total;
    }
    Some(total.unwrap_or(0.0) + tokens as f64 * 1000.0 / ms as f64)
}

/// llama.cpp reports no per-request timings, so finished requests are inferred
/// from `/slots` samples taken at the observer's cadence: a request ends when
/// its slot changes task or stops processing. Everything here is approximate,
/// and a request that starts and ends between two samples is not seen at all.
/// Nothing survives a change of lifecycle generation.
#[derive(Default)]
struct LlamaRequestTracker {
    generation: Option<Generation>,
    slots: BTreeMap<u64, SlotRequest>,
    recent: RecentRequests,
    /// What the busy slots advanced between the last two samples.
    live: Live,
}

impl LlamaRequestTracker {
    /// Takes one `/slots` sample of the process of `generation` and returns
    /// the requests it finished, which `recent` keeps as well. The work is
    /// proportional to the number of slots.
    fn observe(
        &mut self,
        generation: Generation,
        slots: &Value,
        now_ms: u64,
    ) -> Vec<RequestRecord> {
        if self.generation != Some(generation) {
            *self = Self {
                generation: Some(generation),
                ..Self::default()
            };
        }
        let mut finished = Vec::new();
        let (mut prompt_tps, mut decode_tps) = (None::<f64>, None::<f64>);
        for (id, sample) in slots
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(SlotSample::parse)
        {
            if sample.is_processing
                && let Some(request) = self.slots.get_mut(&id)
                && !request.is_another_task(&sample)
            {
                let progress = request.update(sample, now_ms);
                prompt_tps = add_speed(prompt_tps, progress.prompt_tokens, progress.ms);
                decode_tps = add_speed(decode_tps, progress.decoded_tokens, progress.ms);
                continue;
            }
            if let Some(request) = self.slots.remove(&id) {
                finished.push(request.finish(now_ms));
            }
            if sample.is_processing {
                self.slots.insert(id, SlotRequest::begin(sample, now_ms));
            }
        }
        for record in &finished {
            self.recent.push(record.clone());
        }
        self.live = Live {
            prompt_tps,
            decode_tps,
        };
        finished
    }

    /// The speeds of the busy slots between the last two samples. A phase in
    /// which no slot moved has none.
    fn live(&self) -> Live {
        self.live
    }

    /// Newest first. Empty for any process but the one last observed.
    fn recent(&self, generation: Generation) -> Vec<RequestRecord> {
        if self.generation == Some(generation) {
            self.recent.newest_first()
        } else {
            Vec::new()
        }
    }
}

/// Adds `recent_requests` to a published `telemetry`. A backend that reports
/// its own keeps them: an empty list changes nothing.
fn set_recent_requests(telemetry: &mut Value, recent: &[RequestRecord]) {
    LaunchTelemetryDto::recent(recent).apply_to(telemetry);
}

/// `value` to a thousandth: the precision the counters report.
fn to_millis(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

pub(crate) struct ControlPlane {
    commands: mpsc::SyncSender<Command>,
    events: Arc<Mutex<crate::telemetry::EventLog>>,
    logs: Arc<Mutex<crate::raw_logs::RawLogStore>>,
    published: RwLock<PublishedSnapshot>,
    configuration: Mutex<Configuration>,
    /// The supervisor's engine builds, refreshed from every catalog this plane parses.
    builds: Arc<EngineBuilds>,
    transition: TransitionHandle,
    generation: AtomicU64,
    shutdown: Arc<AtomicBool>,
    observed: AtomicBool,
    worker_health: Arc<WorkerHealth>,
    load_progress: Mutex<LoadProgress>,
    llama_requests: Mutex<LlamaRequestTracker>,
    telemetry_history: Mutex<TelemetryRing>,
    /// The requests the plane has seen, past the last few: what a speed figure of a range over
    /// them reads. Fed from the telemetry the observer has just published, and published beside it.
    request_history: Mutex<RequestLedger>,
    active_energy: Mutex<ActiveEnergy>,
    host_cpu: Mutex<HostCpu>,
    /// The energy ledger the sampler (`energy::spawn_sampler`) fills and the routes read.
    energy: Arc<crate::energy::EnergyLedger>,
    /// The system memory of the host, in bytes: the machine an offloading launch's weights are
    /// judged against, beside the card, when the plane publishes a model row's `fit`. The
    /// host's total does not move while the daemon runs, so it is read once, here, and never in a
    /// lock or on a read path.
    ram_total_bytes: Option<u64>,
    /// Where the machine's memory in the `host` part comes from: the system's own reading, once a
    /// publish. A plane that serves pinned bytes states a fixed reading, as it states
    /// `ram_total_bytes`, so the text a fixture test compares is the fixture's.
    host_memory: host_memory::Reader,
}

impl ControlPlane {
    pub(crate) fn start(
        supervisor: Arc<Mutex<Supervisor>>,
        gpu: Arc<GpuCollector>,
        probe: Arc<ContextProbeManager>,
        config_path: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
    ) -> Arc<Self> {
        let (plane, receiver) = Self::new(&supervisor, config_path, shutdown);
        *plane.host_cpu.lock_recover() = HostCpu::new(
            host_power::detect(crate::platform::machine::sysfs_root()).map(CpuMeter::new),
        );
        let source = plane.host_cpu.lock_recover().source_name();
        plane.energy.set_cpu_source(source);
        // The caller starts serving reads once this returns, so the first
        // snapshot waits for the supervisor instead of publishing nothing.
        plane.refresh(&supervisor);
        plane.publish_probe(&probe);
        plane.spawn_worker(receiver);
        plane.spawn_refresher(supervisor, gpu, probe);
        plane
    }

    fn new(
        supervisor: &Arc<Mutex<Supervisor>>,
        config_path: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
    ) -> (Arc<Self>, mpsc::Receiver<Command>) {
        // The host's total memory, read once for every row's `fit`: the plane answers
        // `null` for a host that does not report it, and a row of an offloading launch is
        // `unknown` with it.
        Self::build(
            supervisor,
            config_path,
            shutdown,
            crate::platform::machine::memory_total(),
            host_memory::reader(),
        )
    }

    /// [`Self::new`] over a stated system memory and a stated reading of the machine's memory: the
    /// figure a row's `fit` judges an offloading launch's weights against, beside the card, and the
    /// two numbers of the `host` part. A test states them, so the verdicts and the bytes it reads do
    /// not depend on the machine that runs it.
    fn build(
        supervisor: &Arc<Mutex<Supervisor>>,
        config_path: Option<PathBuf>,
        shutdown: Arc<AtomicBool>,
        ram_total_bytes: Option<u64>,
        host_memory: host_memory::Reader,
    ) -> (Arc<Self>, mpsc::Receiver<Command>) {
        let (commands, receiver) = mpsc::sync_channel::<Command>(8);
        let (transition, local_path, user_path, events, logs, builds, log_dir) = {
            let mut guard = supervisor.lock_recover();
            guard.set_shutdown_signal(Arc::clone(&shutdown));
            let config = guard.config_snapshot();
            (
                guard.transition_handle(),
                config.local_config_path().to_owned(),
                config.user_catalog_path().map(Path::to_owned),
                guard.event_log(),
                guard.raw_log_store(),
                guard.engine_builds(),
                guard.log_dir().map(Path::to_owned),
            )
        };
        let plane = Arc::new(Self {
            commands,
            events,
            logs,
            published: RwLock::new(PublishedSnapshot::empty()),
            configuration: Mutex::new(Configuration {
                path: config_path,
                local_path,
                user_path,
                generation: 1,
                ..Configuration::default()
            }),
            builds,
            transition,
            generation: AtomicU64::new(0),
            shutdown,
            observed: AtomicBool::new(false),
            worker_health: Arc::default(),
            load_progress: Mutex::new(LoadProgress::new()),
            llama_requests: Mutex::default(),
            telemetry_history: Mutex::new(TelemetryRing::new()),
            request_history: Mutex::new(RequestLedger::new()),
            active_energy: Mutex::new(ActiveEnergy::new()),
            host_cpu: Mutex::default(),
            energy: Arc::new(crate::energy::EnergyLedger::open(
                log_dir.as_deref(),
                crate::clock::unix_ms(),
            )),
            ram_total_bytes,
            host_memory,
        });
        let history = supervisor.lock_recover().performance.model_history();
        supervisor
            .lock_recover()
            .performance
            .set_electricity_checkpoint(electricity_checkpoint(Arc::downgrade(&plane), history));
        (plane, receiver)
    }

    /// Reload the on-disk config and publish a fresh supervisor snapshot.
    fn refresh(&self, supervisor: &Arc<Mutex<Supervisor>>) {
        // The outcome stays readable as `configuration.last_error`.
        // best effort: the outcome stays readable as `configuration.last_error`
        let _ = self.reload_config(supervisor);
        self.publish(supervisor);
    }

    fn spawn_worker(&self, receiver: mpsc::Receiver<Command>) {
        let worker = Worker {
            shutdown: Arc::clone(&self.shutdown),
            events: Arc::clone(&self.events),
            health: Arc::clone(&self.worker_health),
        };
        std::thread::spawn(move || worker.run(&receiver));
    }

    fn spawn_refresher(
        self: &Arc<Self>,
        supervisor: Arc<Mutex<Supervisor>>,
        gpu: Arc<GpuCollector>,
        probe: Arc<ContextProbeManager>,
    ) {
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || refresh_until_shutdown(&weak, &supervisor, &gpu, &probe));
    }

    pub(crate) fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
    pub(crate) fn shutting_down(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    pub(crate) fn subscribe_events(&self) -> crate::telemetry::EventSubscription {
        self.events.lock_recover().subscribe()
    }

    pub(crate) fn set_config_path(&self, path: Option<&Path>) {
        let mut configuration = self.configuration.lock_recover();
        if configuration.path.as_deref() != path {
            configuration.path = path.map(Path::to_owned);
            configuration.checked = None;
            configuration.pending = None;
        }
    }

    /// A failed disk update is observable but never replaces the running config.
    /// Only metadata is checked until the catalog, the user catalog or the local overlay changes.
    ///
    /// Waits for the supervisor: a mutation that runs right after must see the
    /// current catalog. `Err` means a valid new config exists on disk but could
    /// not be installed, so the running config is stale; an unparsable file
    /// leaves the running config authoritative and is reported through
    /// `configuration.last_error` only.
    pub(crate) fn reload_config(
        &self,
        supervisor: &Arc<Mutex<Supervisor>>,
    ) -> Result<(), SupervisorError> {
        let (path, local_path, user_path, checked) = {
            let state = self.configuration.lock_recover();
            let Some(path) = state.path.clone() else {
                return Ok(());
            };
            (
                path,
                state.local_path.clone(),
                state.user_path.clone(),
                state.checked.clone(),
            )
        };
        let stamp = json!([
            crate::model_profile::file_identity(&path),
            crate::model_profile::file_identity(&local_path),
            user_path
                .as_deref()
                .map(crate::model_profile::file_identity),
        ]);
        // Neither the supervisor nor a lock a control read needs is held across
        // filesystem I/O or parsing; the supervisor waits only for the install.
        let loaded = if checked.as_ref() != Some(&stamp) {
            Some(Config::load(&path))
        } else {
            None
        };
        // The stamp this parse would record: the marker that, after the install, says the parse
        // is still the newest accepted, and so its caller is the one the asks must follow.
        let ask_stamp = stamp.clone();
        let parsed = Parsed {
            path,
            stamp,
            checked,
            loaded,
        };
        let Some(staged) = self.stage_parse(parsed) else {
            return Ok(());
        };
        let outcome = if staged.has_pending {
            self.install_pending(supervisor)
        } else {
            Ok(())
        };
        // The runtimes of the catalog this parse accepted go to the prober **after** the install,
        // with the lifecycle lock let go, and **only while the parse is still the newest accepted
        // as valid**: a concurrent reload that accepted a newer parse in the meantime makes the
        // ask for it, so the asks follow the order the plane accepted the catalogs, and a parse a
        // newer one superseded hands the builds nothing. (A parse that failed moves no marker and
        // no catalog, so it withholds no ask.) A refresh asked from the staging races the install
        // of the same reload, and the prober reads a held lifecycle lock as "a model serves"
        // (`control_plane::builds::model_serving`), so its pass defers every rule of the catalog it
        // came for and the new catalog's build stays the static one — the cause of the M2 flake of
        // `control_plane::builds_tests::a_reload_asks_for_a_refresh_and_does_not_wait_for_the_probe_it_starts`.
        // The ask never waits for the probe it starts, on either path. The marker read lets go of
        // the plane's lock before the ask, with the lifecycle lock of the install let go with it.
        let still_newest = self
            .configuration
            .lock_recover()
            .accepted
            .as_ref()
            .is_some_and(|stamp| stamp == &ask_stamp);
        if let Some(config) = &staged.refresh
            && still_newest
        {
            self.builds.refresh(config, &builds::probe_ctx(supervisor));
        }
        outcome
    }

    /// Install the catalog that waits, under the lifecycle lock. `Ok` says the running config is
    /// the file the plane read; `Err` leaves the old one authoritative and says so.
    fn install_pending(&self, supervisor: &Arc<Mutex<Supervisor>>) -> Result<(), SupervisorError> {
        let mut guard = supervisor.lock_recover();
        // Re-read under both locks: a concurrent reload may have installed this
        // file or parsed a newer one while the supervisor was busy.
        let mut state = self.configuration.lock_recover();
        let Some(config) = state.pending.clone() else {
            return Ok(());
        };
        let replacement = guard.replace_config(config.clone());
        match replacement {
            Ok(()) => {
                state.local_path = config.local_config_path().to_owned();
                state.user_path = config.user_catalog_path().map(Path::to_owned);
                state.pending = None;
                state.generation = state.generation.saturating_add(1);
                state.error = None;
                Ok(())
            }
            Err(error) => {
                state.error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Stages the parse of a reload, unless the plane moved on while it ran: `None` when the plane
    /// now follows another file, else what the staging left for its caller: whether a catalog waits
    /// to be installed, and the config whose engine-build rules are to be handed to the prober.
    ///
    /// Invariant: one parse per observed file stamp. If another reload advanced `checked` while
    /// this one parsed, its result is the newer (or the same) one and stays; this parse is dropped
    /// rather than reinstalling an older file or installing the same edit twice. Only a parse that
    /// stays hands its catalog to the builds, and only the newest one accepted as valid may make
    /// the ask for it (the caller's, after the install): a parse a concurrent reload superseded
    /// hands the builds nothing, so the builds see the catalogs in the order the plane accepted
    /// them. The prober reads a held lifecycle lock as "a model serves", and the install runs
    /// under that lock.
    fn stage_parse(&self, parsed: Parsed) -> Option<Staged> {
        let mut state = self.configuration.lock_recover();
        if state.path.as_ref() != Some(&parsed.path) {
            return None;
        }
        let mut refresh = None;
        if let Some(loaded) = parsed.loaded
            && state.checked == parsed.checked
        {
            refresh = loaded.as_ref().ok().cloned();
            if refresh.is_some() {
                state.accepted = Some(parsed.stamp.clone());
            }
            state.checked = Some(parsed.stamp);
            state.stage(loaded);
        }
        Some(Staged {
            has_pending: state.pending.is_some(),
            refresh,
        })
    }

    pub(crate) fn submit(&self, job: impl FnOnce() -> Response + Send + 'static) -> Response {
        let (reply, receiver) = mpsc::sync_channel(1);
        let abandoned = Arc::new(AtomicBool::new(false));
        let command = Command {
            job: Box::new(job),
            reply,
            abandoned: Arc::clone(&abandoned),
        };
        match self.commands.try_send(command) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => return SubmitError::QueueFull.reply(),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                return SubmitError::WorkerUnavailable.reply();
            }
        }
        match receiver.recv_timeout(Duration::from_secs(120)) {
            Ok(response) => response,
            Err(_) => {
                abandoned.store(true, Ordering::Release);
                SubmitError::DeadlineExceeded.reply()
            }
        }
    }

    /// Waits for the supervisor so a mutation's result is visible to the next read.
    pub(crate) fn publish(&self, supervisor: &Arc<Mutex<Supervisor>>) {
        // The first read of a model file's cache dimensions is several MiB: made with the lock
        // released, so that a cold catalog on slow storage does not stall the control routes.
        let reads = supervisor.lock_recover().kv_shape_reads();
        reads.run();
        let parts = supervisor.lock_recover().control_snapshot();
        self.publish_parts(parts);
    }

    fn publish_parts(&self, parts: ControlSnapshot) {
        // The machine's memory is a read of a file: taken before any lock, like the model file's
        // dimensions above, and put into the `host` part below.
        let memory = (self.host_memory)();
        // The package's power is the machine's, whatever process runs; its
        // energy counts from one launch, like the board's. Taken before the
        // write lock, so readers never wait behind the observer's sysfs read.
        let (mut host, cpu_energy_j) = {
            let host = self.host_cpu.lock_recover();
            let launch = lifecycle_generation(&parts.telemetry).map(Generation::from);
            (
                host.host_dto(),
                launch.and_then(|launch| host.energy_since_load_j(launch)),
            )
        };
        host_memory::fill(&mut host, memory);
        let energy = self.energy.facts();
        let mut published = self.published.write_recover();
        // Keep backend observations only while they still belong to this process. The plane's
        // first publish has nothing of its own to keep, which is what a publish count of zero
        // says.
        let same_process = self.generation.load(Ordering::Acquire) != 0
            && published.status.pid == parts.status.pid
            && published.status.model == parts.status.model
            && published.status.port == parts.status.port
            && published.status.native_port() == parts.status.native_port()
            && published.lifecycle_generation() == lifecycle_generation(&parts.telemetry);
        let slots = (same_process && published.runtime.slots.is_array())
            .then(|| published.runtime.slots.clone());
        let slots_error = same_process.then(|| published.runtime.slots_error.clone());
        let gpu = same_process.then(|| published.gpu.clone());
        let progress = (same_process && parts.status.weights_are_loading())
            .then(|| published.load_progress())
            .flatten();
        published.fill(parts);
        if let Some(slots) = slots {
            published.runtime.slots = slots;
        }
        if let Some(slots_error) = slots_error {
            published.runtime.slots_error = slots_error;
        }
        published.gpu = gpu.unwrap_or_else(GpuDto::pending);
        // The rows of the list this publish serves are judged against the board of the same
        // publish, so `/models` and the dashboard's model list answer one verdict per row.
        model_fit::apply_fit(&mut published, self.ram_total_bytes, memory.commit_free_mib);
        if progress.is_some() {
            published.set_load_progress(progress);
        }
        // Keyed by the launch, so it needs no `same_process` check of its own.
        if let Some(generation) = published.lifecycle_generation().map(Generation::from) {
            self.publish_launch_telemetry(&mut published, generation);
        }
        published.host = host;
        if let Some(joules) = cpu_energy_j {
            HostEnergyDto::of(joules).apply_to(&mut published.telemetry);
        }
        energy::decorate(&mut published, &energy);
        published.generation = published.lifecycle_generation();
        published.revision = self.generation.fetch_add(1, Ordering::Relaxed);
        published.sampled_at_ms = crate::clock::unix_ms();
    }

    /// What the plane has recorded about one launch, into the document that describes it: its
    /// recent requests, the requests it has seen past them, its hour of history and the energy of
    /// its requests.
    fn publish_launch_telemetry(&self, published: &mut PublishedSnapshot, generation: Generation) {
        let recent = self.llama_requests.lock_recover().recent(generation);
        let mut launch = LaunchTelemetryDto::recent(&recent);
        // The ring describes one launch; another one starts its own hour.
        let history = self.telemetry_history.lock_recover();
        if history.generation() == Some(generation) {
            launch.window_1h = history.window(HOUR_MS);
            launch.energy_since_load_j = history.energy_since_start_j(published.gpu_energy_mj());
        }
        launch.apply_to(&mut published.telemetry);
        // Likewise one launch's: what the windows of its requests held.
        let measured = self.active_energy.lock_recover();
        if measured.generation() == Some(generation) {
            publish_electricity_session(&mut published.telemetry, &measured);
        }
    }

    pub(crate) fn publish_probe(&self, probe: &ContextProbeManager) {
        self.published.write_recover().context_probe = probe.status_dto();
    }

    #[cfg(all(test, unix))]
    pub(crate) fn wait_for_initial_observation(&self) {
        crate::testkit::wait_until(
            "the initial backend observation",
            crate::testkit::PATIENCE,
            || self.observed.load(Ordering::Acquire),
        );
    }

    /// `path` may carry a query string. `/dashboard` looks at it for `models_rev` and
    /// `/energy/history` for its range and step; unknown keys and every other route ignore it.
    pub(crate) fn read(&self, path: &str) -> Option<Response> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        match path {
            "/logs" => Some((200, self.logs.lock_recover().snapshot().json())),
            "/telemetry/history" => {
                // A copy, so serializing never keeps the observer waiting.
                let history = self.telemetry_history.lock_recover().clone();
                Some((200, history.json()))
            }
            "/telemetry/requests" => {
                // The launch's finished requests past the last few, newest first: the same reason
                // as the ring's read — the copy is taken, the writing of the body happens outside
                // the lock, and a cheap dashboard poll never carries this list.
                let kept = self.request_history.lock_recover().newest_first();
                let generation = self.request_history.lock_recover().generation();
                Some((
                    200,
                    to_json(&RequestSpeedLogDto {
                        generation: generation.map(Generation::get),
                        kept: u64::try_from(kept.len()).unwrap_or(u64::MAX),
                        requests: &kept,
                    }),
                ))
            }
            "/gateway" => {
                // Where the public inference port stands and how it guards itself. The
                // supervisor fills this part from the gateway's own leaf; the token is not in
                // the document, in any shape.
                let published = self.published.read_recover();
                Some((200, to_json(&published.gateway)))
            }
            "/hibernation" => {
                let published = self.published.read_recover();
                Some((200, to_json(&published.status.hibernation)))
            }
            "/slots" => Some(self.read_slots()),
            "/energy/history" | "/energy/tariff" => Some(energy::read(self, path, query)),
            "/dashboard" | "/status" => Some((200, self.read_snapshot(path, query))),
            _ => published_field(path)
                .and_then(|field| self.published.read_recover().body(field))
                .map(|body| (200, body)),
        }
    }

    fn read_slots(&self) -> Response {
        let published = self.published.read_recover();
        if published.status.native_port().is_none() {
            return crate::control_error::error_json(503, "model is not running");
        }
        if let Some(error) = published.runtime.slots_error.as_deref() {
            return crate::control_error::error_json(502, &format!("slots proxy: {error}"));
        }
        (200, published.runtime.slots.to_string())
    }

    /// The `/status` document, or the `/dashboard` one: the published parts with the
    /// configuration, the transition and the worker's health attached. The document is assembled
    /// while the locks are held and the text written after they are released, so serializing
    /// never keeps a publish, or the observer, waiting.
    fn read_snapshot(&self, path: &str, query: &str) -> String {
        let state = {
            let configuration = self.configuration.lock_recover();
            snapshot::CatalogState::capture(&configuration)
        };
        // Resolved after the lock is let go: a relative path is read against the working directory.
        let configuration = snapshot::configuration_dto(&state);
        let document = {
            let transition = self.transition.lock_recover().dto();
            let degraded = self.worker_health.degraded();
            let published = self.published.read_recover();
            if path == "/status" {
                status_document(&published.status, configuration, &transition, &degraded)
            } else {
                dashboard_document(&published, query, &configuration, &transition, &degraded)
            }
        };
        document.to_string()
    }
}

/// The published field a read-only route serves as it is.
fn published_field(path: &str) -> Option<&'static str> {
    Some(match path {
        "/models" => "models",
        "/runtime" => "runtime",
        "/events" => "events",
        "/stats" => "stats",
        "/gpu" => "gpu",
        "/host" => "host",
        "/telemetry" => "telemetry",
        "/context-probe" => "context_probe",
        "/gateway/usage" => "role_usage",
        _ => return None,
    })
}

/// The ledger of request electricity of a launch and the energy of its request windows.
fn electricity_session(measured: &ActiveEnergy) -> ElectricitySessionDto {
    let active = measured.active();
    ElectricitySessionDto {
        electricity_session: measured.electricity(),
        active: ActiveEnergyDto {
            active_energy_since_load_j: active.map(|active| to_millis(active.gpu_j)),
            cpu_active_energy_since_load_j: active.and_then(|active| active.cpu_j).map(to_millis),
            active_seconds_since_load: active.map(|active| to_millis(active.seconds)),
        },
    }
}

/// The observer publishes energy and its matched tokens together, without a refresh-cycle lag.
fn publish_electricity_session(telemetry: &mut Value, measured: &ActiveEnergy) {
    electricity_session(measured).apply_to(telemetry);
}

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::fs;

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

    fn fixture_supervisor() -> Arc<Mutex<Supervisor>> {
        let config = crate::config::parse_config(CATALOG).unwrap();
        Arc::new(Mutex::new(Supervisor::new(config, None)))
    }

    fn start_plane(
        supervisor: &Arc<Mutex<Supervisor>>,
        dir: &TempDir,
        config_path: Option<PathBuf>,
    ) -> Arc<ControlPlane> {
        ControlPlane::start(
            Arc::clone(supervisor),
            Arc::new(GpuCollector::new()),
            Arc::new(ContextProbeManager::new(dir.join("probes"))),
            config_path,
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// Returns once another thread holds the supervisor lock; it keeps holding
    /// it until the returned sender is used or dropped.
    fn hold_supervisor_lock(
        supervisor: &Arc<Mutex<Supervisor>>,
    ) -> (mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (held_tx, held_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let supervisor = Arc::clone(supervisor);
        let holder = std::thread::spawn(move || {
            let guard = supervisor.lock_recover();
            held_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
            drop(guard);
        });
        held_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        (release_tx, holder)
    }

    fn revision(plane: &ControlPlane) -> Option<u64> {
        Some(plane.published.read_recover().revision)
    }

    fn poison_mutex<T>(mutex: &Mutex<T>) {
        crate::testkit::poison(mutex);
        assert!(mutex.is_poisoned());
    }

    #[test]
    fn native_observation_uses_private_port_and_keeps_public_route_identity() {
        let supervisor = fixture_supervisor();
        supervisor
            .lock_recover()
            .set_current_port_for_test(Some(Port::from(19001)));
        supervisor
            .lock_recover()
            .set_current_backend_for_test(Some(crate::backend_kind::BackendKind::LlamaCpp));
        supervisor
            .lock_recover()
            .set_current_launch_for_test(crate::launch::LaunchCommand {
                program: "/synthetic/backend".into(),
                args: Vec::new(),
                env: Vec::new(),
                model_key: "fixture".into(),
                port: Port::from(9001),
                backend: crate::backend_kind::BackendKind::LlamaCpp,
                backend_label: "fixture".into(),
            });
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.publish(&supervisor);
        let dir = TempDir::new("control-plane");
        let probe = ContextProbeManager::new(dir.join("probes"));
        plane.observe_with_gpu(
            &supervisor,
            &probe,
            Sensors {
                sample_gpu: |_, _| gpu_samples::board(None),
                read_energy_mj: || None,
                fetch_slots: |port, path| {
                    assert_eq!(port, Port::from(19001));
                    assert_eq!(path, "/slots");
                    Ok(r#"[{"id":0,"is_processing":false}]"#.into())
                },
            },
        );
        assert!(plane.observed.load(Ordering::Acquire));
        let published = plane.published.read_recover();
        assert_eq!(published.status.port, Some(9001));
        assert_eq!(published.status.backend_port, Some(19001));
        assert_eq!(published.runtime.slots[0]["id"], json!(0));
        drop(published);
        assert_eq!(plane.read("/slots").unwrap().0, 200);
    }

    #[test]
    fn status_reads_survive_a_poisoned_transition_without_poisoning_configuration() {
        let supervisor = fixture_supervisor();
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.publish(&supervisor);
        poison_mutex(&plane.transition);

        for path in ["/status", "/dashboard"] {
            let response = std::panic::catch_unwind(AssertUnwindSafe(|| plane.read(path)));
            assert!(
                !plane.configuration.is_poisoned(),
                "reading {path} propagated transition poison into configuration"
            );
            let (code, body) = response.expect("status read stays available").unwrap();
            assert_eq!(code, 200);
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["configuration"]["pending"], false);
        }
        plane.reload_config(&supervisor).unwrap();
        plane.publish(&supervisor);
    }

    #[test]
    fn published_snapshot_and_configuration_reads_survive_poison() {
        let supervisor = fixture_supervisor();
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.publish(&supervisor);
        crate::testkit::poison_rwlock(&plane.published);
        crate::testkit::poison(&plane.configuration);
        assert!(plane.published.is_poisoned());
        assert!(plane.configuration.is_poisoned());

        for path in ["/status", "/models"] {
            let (code, body) = plane.read(path).expect("a published route");
            assert_eq!(code, 200, "{path}");
            let body: Value = serde_json::from_str(&body).unwrap();
            assert!(!body.is_null(), "{path}");
        }
        let (code, body) = plane.read("/status").unwrap();
        assert_eq!(code, 200);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["configuration"]["pending"], false);
        let served = revision(&plane).expect("the first publish stamped a revision");
        plane.reload_config(&supervisor).unwrap();
        plane.publish(&supervisor);
        assert!(
            revision(&plane).is_some_and(|after| after > served),
            "the publish after the reload stamped a newer revision"
        );
    }

    #[test]
    fn log_reads_survive_a_poisoned_raw_log_store() {
        let supervisor = fixture_supervisor();
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        poison_mutex(&plane.logs);

        let (code, body) = plane.read("/logs").unwrap();
        assert_eq!(code, 200);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert!(body.is_object());
        assert!(!plane.configuration.is_poisoned());
    }

    #[test]
    fn event_subscriptions_survive_a_poisoned_event_log() {
        let supervisor = fixture_supervisor();
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        poison_mutex(&plane.events);

        let subscription = plane.subscribe_events();
        plane
            .events
            .lock_recover()
            .record(crate::telemetry::EventRecord {
                kind: crate::telemetry::EventKind::Recovered,
                severity: crate::telemetry::EventSeverity::Info,
                message: "event delivery continues after the panic".into(),
                model: None,
                pid: None,
                duration_ms: None,
                preflight_facts: None,
            });
        let body = subscription.recv_timeout(Duration::from_secs(1)).unwrap();
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["event"]["kind"], "recovered");
        assert!(!plane.configuration.is_poisoned());
    }

    #[test]
    fn mutation_reload_waits_for_a_contended_supervisor_lock() {
        let dir = TempDir::new("control-plane");
        let path = dir.join("catalog.toml");
        fs::write(&path, CATALOG).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            Config::load(&path).unwrap(),
            None,
        )));
        let plane = start_plane(&supervisor, &dir, Some(path.clone()));
        let (release, holder) = hold_supervisor_lock(&supervisor);
        fs::write(&path, CATALOG.replace("context = 153600", "context = 4096")).unwrap();
        let job_plane = Arc::clone(&plane);
        let job_supervisor = Arc::clone(&supervisor);
        let submitter = Arc::clone(&plane);
        let job = std::thread::spawn(move || {
            submitter.submit(move || {
                // The prologue every mutation job runs before it takes the lock.
                job_plane.reload_config(&job_supervisor).unwrap();
                let context = job_supervisor.lock_recover().config_snapshot().models[0].context;
                (200, json!({"context": context}).to_string())
            })
        });
        std::thread::sleep(Duration::from_millis(200));
        release.send(()).unwrap();
        holder.join().unwrap();
        let (status, body) = job.join().unwrap();
        assert_eq!(status, 200, "{body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            body["context"],
            json!(4096),
            "mutation ran on a stale catalog"
        );
    }

    #[test]
    fn publish_waits_for_a_contended_supervisor_lock() {
        let supervisor = fixture_supervisor();
        // No refresher thread: only the publish under test touches `revision`.
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.publish(&supervisor);
        let (release, holder) = hold_supervisor_lock(&supervisor);
        let before = revision(&plane).unwrap();
        let publisher = {
            let plane = Arc::clone(&plane);
            let supervisor = Arc::clone(&supervisor);
            std::thread::spawn(move || plane.publish(&supervisor))
        };
        // negative assertion: bounded observation window
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !publisher.is_finished(),
            "publish returned while another thread held the supervisor lock"
        );
        assert_eq!(revision(&plane), Some(before));
        release.send(()).unwrap();
        holder.join().unwrap();
        publisher.join().unwrap();
        assert!(revision(&plane).unwrap() > before);
    }

    /// Only the control plane's own worker is covered: it keeps serving and
    /// reports the panic. The lock sites that a panic leaves poisoned have their
    /// own tests next to them.
    #[test]
    fn lifecycle_worker_keeps_serving_and_reports_a_job_panic() {
        let dir = TempDir::new("control-plane");
        let supervisor = fixture_supervisor();
        let plane = start_plane(&supervisor, &dir, None);
        let status = |plane: &ControlPlane| -> Value {
            serde_json::from_str(&plane.read("/status").unwrap().1).unwrap()
        };
        assert!(status(&plane)["degraded"].is_null());
        let (code, body) = plane.submit(|| panic!("job exploded"));
        assert_eq!(code, 500, "{body}");
        assert!(body.contains("job exploded"), "{body}");
        assert_eq!(
            plane.submit(|| (200, "{\"ok\":true}".into())),
            (200, "{\"ok\":true}".to_string())
        );
        let degraded = status(&plane)["degraded"].clone();
        assert_eq!(degraded["lifecycle_worker_panics"], json!(1), "{degraded}");
        assert!(
            degraded["last_panic"]
                .as_str()
                .is_some_and(|message| message.contains("job exploded")),
            "{degraded}"
        );
        plane.publish(&supervisor);
        let events: Value = serde_json::from_str(&plane.read("/events").unwrap().1).unwrap();
        let recorded = events["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "lifecycle_worker_panic")
            .cloned();
        let recorded = recorded.expect("panic event in the event log");
        assert_eq!(recorded["severity"], "error");
        assert!(
            recorded["message"]
                .as_str()
                .is_some_and(|message| message.contains("job exploded")),
            "{recorded}"
        );
    }

    #[test]
    fn initial_refresh_waits_for_the_supervisor_instead_of_publishing_nothing() {
        let supervisor = fixture_supervisor();
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        let (release, holder) = hold_supervisor_lock(&supervisor);
        let refresher = {
            let plane = Arc::clone(&plane);
            let supervisor = Arc::clone(&supervisor);
            std::thread::spawn(move || plane.refresh(&supervisor))
        };
        // negative assertion: bounded observation window
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !refresher.is_finished(),
            "the initial refresh returned while another thread held the supervisor lock"
        );
        release.send(()).unwrap();
        holder.join().unwrap();
        refresher.join().unwrap();
        let status: Value = serde_json::from_str(&plane.read("/status").unwrap().1).unwrap();
        assert!(status.get("pid").is_some(), "pid-less status: {status}");
        assert_eq!(status["state"], "stopped");
        for path in ["/models", "/runtime", "/gpu"] {
            let body = plane.read(path).unwrap().1;
            assert_ne!(body, "null", "{path} published nothing");
        }
        // start() itself must have run that refresh before returning.
        let dir = TempDir::new("control-plane");
        let started = start_plane(&fixture_supervisor(), &dir, None);
        let status: Value = serde_json::from_str(&started.read("/status").unwrap().1).unwrap();
        assert!(status.get("pid").is_some(), "pid-less status: {status}");
    }

    #[test]
    fn backend_observation_cannot_attach_to_a_different_published_process() {
        let config =
            crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let guard = supervisor.lock_recover();
        let (commands, _receiver) = mpsc::sync_channel(1);
        // No collector thread: simulate an old publication while the supervisor
        // already refers to a stopped/new process, then drive the real observer.
        let plane = ControlPlane {
            commands,
            events: guard.event_log(),
            logs: guard.raw_log_store(),
            published: RwLock::new(PublishedSnapshot::from_parts(guard.control_snapshot())),
            configuration: Mutex::new(Configuration::default()),
            builds: guard.engine_builds(),
            transition: guard.transition_handle(),
            generation: AtomicU64::new(0),
            shutdown: Arc::new(AtomicBool::new(false)),
            observed: AtomicBool::new(false),
            worker_health: Arc::default(),
            load_progress: Mutex::new(LoadProgress::new()),
            llama_requests: Mutex::default(),
            telemetry_history: Mutex::new(TelemetryRing::new()),
            request_history: Mutex::new(RequestLedger::new()),
            active_energy: Mutex::new(ActiveEnergy::new()),
            host_cpu: Mutex::default(),
            energy: Arc::new(crate::energy::EnergyLedger::memory_only(0)),
            // A fixture plane with no host memory stated: the rows it judges answer `unknown`
            // for a launch that offloads, which is what these tests read.
            ram_total_bytes: None,
            // The same for the `host` part: this plane says nothing of the machine's memory.
            host_memory: host_memory_tests::fixed(None, None),
        };
        drop(guard);
        let gpu = GpuCollector::new();
        let probe = ContextProbeManager::new(PathBuf::from("unused-probe-output"));
        // One publication that describes another process, in each of the fields the observer
        // matches on.
        for describes_another_process in [
            |published: &mut PublishedSnapshot| {
                published.telemetry["lifecycle_generation"] = json!(123);
            },
            |published: &mut PublishedSnapshot| published.status.pid = Some(123),
            |published: &mut PublishedSnapshot| published.status.port = Some(123),
            |published: &mut PublishedSnapshot| published.status.backend_port = Some(123),
        ] {
            plane.publish(&supervisor);
            {
                let mut published = plane.published.write_recover();
                describes_another_process(&mut published);
                published.runtime.slots = json!([{"id": "previous"}]);
                published.gpu = gpu_samples::unavailable("previous");
            }
            plane.observe_backend(&supervisor, &gpu, &probe);
            let published = plane.published.read_recover();
            assert_eq!(published.runtime.slots, json!([{"id": "previous"}]));
            assert_eq!(
                published.gpu,
                gpu_samples::unavailable("previous"),
                "the observer of another process leaves the board alone"
            );
        }
        plane.publish(&supervisor);
        plane.observe_backend(&supervisor, &gpu, &probe);
        assert!(plane.observed.load(Ordering::Acquire));
        assert_eq!(plane.published.read_recover().runtime.slots, json!([]));
    }
}

#[cfg(all(test, unix))]
mod dashboard_models_rev_tests {
    use super::*;

    fn published_plane() -> (Arc<ControlPlane>, Arc<Mutex<Supervisor>>) {
        let config =
            crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.publish(&supervisor);
        (plane, supervisor)
    }

    fn get(plane: &ControlPlane, path: &str) -> (Value, usize) {
        let (code, body) = plane.read(path).unwrap();
        assert_eq!(code, 200, "{path}");
        (serde_json::from_str(&body).unwrap(), body.len())
    }

    #[test]
    fn dashboard_omits_unchanged_models_and_ignores_query_elsewhere() {
        let (plane, _supervisor) = published_plane();
        let (full, full_len) = get(&plane, "/dashboard");
        let rev = full["models_revision"].as_u64().unwrap();
        let (lite, lite_len) = get(&plane, &format!("/dashboard?models_rev={rev}"));
        assert_eq!(lite["models"], json!({"unchanged": true}));
        let (stale, _) = get(&plane, &format!("/dashboard?models_rev={}", rev + 7));
        assert!(stale["models"]["models"].is_array());
        assert_eq!(
            plane.read("/status?x=1").unwrap().1,
            plane.read("/status").unwrap().1
        );
        assert!(
            lite.to_string().len() < 16 * 1024,
            "steady-state poll must stay under 16 KiB"
        );
        assert!(lite_len < full_len);
        // Everything but the model list is served either way.
        for field in [
            "status",
            "runtime",
            "telemetry",
            "revision",
            "models_revision",
        ] {
            assert_eq!(lite[field], full[field], "{field}");
        }
    }

    #[test]
    fn an_absent_or_malformed_models_rev_serves_the_full_list_like_before() {
        let (plane, _supervisor) = published_plane();
        let (full, _) = get(&plane, "/dashboard");
        let rev = full["models_revision"].as_u64().unwrap();
        let cases = [
            ("/dashboard?".to_owned(), false),
            ("/dashboard?x".to_owned(), false),
            ("/dashboard?models_rev=".to_owned(), false),
            ("/dashboard?models_rev=abc".to_owned(), false),
            ("/dashboard?models_rev=-1".to_owned(), false),
            (format!("/dashboard?models_revision={rev}"), false),
            (format!("/dashboard?x=1&models_rev={rev}&y=2"), true),
        ];
        for (path, unchanged) in cases {
            let (value, _) = get(&plane, &path);
            assert_eq!(
                value["models"] == json!({"unchanged": true}),
                unchanged,
                "{path}"
            );
        }
        assert_eq!(get(&plane, "/dashboard?models_rev=abc").0, full);
    }

    #[test]
    fn models_rev_applies_only_to_the_dashboard() {
        let (plane, _supervisor) = published_plane();
        let rev = get(&plane, "/dashboard").0["models_revision"]
            .as_u64()
            .unwrap();
        let query = format!("?models_rev={rev}");
        let (models, _) = get(&plane, &format!("/models{query}"));
        assert!(models["models"].is_array());
        assert_eq!(get(&plane, "/models").0, models);
        assert_eq!(
            plane.read(&format!("/status{query}")).unwrap().1,
            plane.read("/status").unwrap().1
        );
        assert!(plane.read("/nope?models_rev=1").is_none());
    }

    #[test]
    fn a_changed_model_list_bumps_the_revision_the_dashboard_reports() {
        let (plane, supervisor) = published_plane();
        let rev = get(&plane, "/dashboard").0["models_revision"]
            .as_u64()
            .unwrap();
        let mut edited = supervisor.lock_recover().config_snapshot();
        edited.models[0].display_name = "Renamed entry".into();
        supervisor.lock_recover().replace_config(edited).unwrap();
        plane.publish(&supervisor);
        let (after, _) = get(&plane, &format!("/dashboard?models_rev={rev}"));
        assert!(after["models_revision"].as_u64().unwrap() > rev);
        assert!(
            after["models"]["models"].is_array(),
            "a client holding the old revision gets the new list"
        );
    }
}

#[cfg(all(test, unix))]
mod load_progress_tests {
    use super::*;
    use crate::protocol::status::{StartupDto, StartupState, StatusDto};
    use crate::testkit::backend::{cache_dir_settings, write_fake_server};
    use crate::testkit::{PATIENCE, TempDir, wait_until};
    use std::fs;

    pub(super) const MAIN_LOOP: &str = "main: starting the main loop...";
    pub(super) const ALL_IDLE: &str = "srv  update_slots: all slots are idle";

    /// A running fake model (a script that prints `lines` on stderr and then
    /// idles) behind a real supervisor and control plane, with the GPU sample
    /// injected so nothing depends on the machine's card.
    pub(super) struct Fixture {
        pub(super) supervisor: Arc<Mutex<Supervisor>>,
        pub(super) plane: Arc<ControlPlane>,
        pub(super) probe: ContextProbeManager,
        /// Last on purpose: fields drop in order, and stopping the supervisor writes into the
        /// prompt-cache directory below it, which would otherwise be created again after the
        /// directory was removed.
        _dir: TempDir,
    }

    impl Fixture {
        /// Returns once the model's startup has reached `state`.
        pub(super) fn start(lines: &[&str], state: &str) -> Self {
            let dir = TempDir::new("control-plane");
            let program = dir.join("fake-llama/build/bin/llama-server");
            let models = dir.join("models");
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::create_dir_all(&models).unwrap();
            let echoes: String = lines
                .iter()
                .map(|line| format!("echo '{line}' >&2\n"))
                .collect();
            write_fake_server(
                &program,
                &format!("#!/usr/bin/env bash\n{echoes}exec sleep 60\n"),
            );
            fs::write(models.join("model.gguf"), "").unwrap();
            let catalog = dir.join("catalog.toml");
            fs::write(
                &catalog,
                format!(
                    "[settings]\ndefault_model = \"fake\"\ndefault_preset = \"balanced\"\n\
                     default_port = 0\nllama_cpp_dir = \"{}\"\nmodel_dir = \"{}\"\n{}\n\
                     [presets.balanced]\nargs = []\n\n[[models]]\nkey = \"fake\"\n\
                     file = \"model.gguf\"\nalias = \"fake\"\npurpose = \"test\"\n\
                     context = 4096\nquant = \"fake\"\nkv = \"f16\"\nbackend = \"raw llama.cpp\"\n\
                     hint = \"test\"\nargs = []\n",
                    dir.join("fake-llama").display(),
                    models.display(),
                    cache_dir_settings(&dir)
                ),
            )
            .unwrap();
            let mut supervisor =
                Supervisor::with_terminal_output(Config::load(&catalog).unwrap(), None, false);
            supervisor.start_fallback().unwrap();
            let supervisor = Arc::new(Mutex::new(supervisor));
            let (plane, _receiver) =
                ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
            wait_until(&format!("startup to reach {state}"), PATIENCE, || {
                plane.publish(&supervisor);
                plane
                    .published
                    .read_recover()
                    .status
                    .startup_state()
                    .is_some_and(|reached| reached.to_string() == state)
            });
            let probe = ContextProbeManager::new(dir.join("probes"));
            Self {
                supervisor,
                plane,
                probe,
                _dir: dir,
            }
        }

        fn loading() -> Self {
            Self::start(&[], "starting")
        }

        fn observe(&self, gpu: GpuDto) {
            self.plane.observe_with_gpu(
                &self.supervisor,
                &self.probe,
                Sensors {
                    sample_gpu: move |_, _| gpu,
                    read_energy_mj: || None,
                    fetch_slots: |_, _| {
                        Err(HttpError::Connect("no backend behind the fixture".into()))
                    },
                },
            );
        }

        fn status(&self) -> Value {
            to_value(&self.plane.published.read_recover().status)
        }

        fn progress(&self) -> Value {
            self.status()["startup"]["progress"].clone()
        }
    }

    /// A board sample that lists `model_memory_mib` for the model's process.
    fn gpu(model_memory_mib: Option<u32>) -> GpuDto {
        gpu_samples::board(model_memory_mib)
    }

    #[test]
    fn progress_rate_uses_the_previous_sample_of_the_same_pid() {
        let mut tracker = LoadProgress::new();
        assert_eq!(
            tracker.update(Pid::from(10), 1_000_000, 1_000),
            None,
            "first sample"
        );
        assert_eq!(
            tracker.update(Pid::from(10), 51_000_000, 1_250),
            Some(200_000_000.0),
            "50 MB in 250 ms"
        );
        assert_eq!(
            tracker.update(Pid::from(11), 60_000_000, 1_500),
            None,
            "new process"
        );
        assert_eq!(
            tracker.update(Pid::from(11), 60_000_000, 1_500),
            None,
            "no time passed"
        );
        assert_eq!(
            tracker.update(Pid::from(11), 10, 1_750),
            None,
            "counter went backwards"
        );
        assert_eq!(tracker.update(Pid::from(11), 510, 2_750), Some(500.0));
    }

    #[test]
    fn a_loading_model_reports_vram_against_its_recorded_peak() {
        let fixture = Fixture::loading();
        assert!(fixture.progress().is_null(), "nothing observed yet");
        fixture
            .supervisor
            .lock_recover()
            .performance
            .model_history()
            .record_peak_vram(20_000);

        fixture.observe(gpu(Some(12_000)));
        let first = fixture.progress();
        assert_eq!(first["vram_mib"], 12_000);
        assert_eq!(first["expected_mib"], 20_000);
        assert!(first["read_bytes"].is_u64(), "{first}");
        assert!(
            first.get("read_bytes_per_s").is_none(),
            "no earlier sample: {first}"
        );

        std::thread::sleep(Duration::from_millis(5));
        fixture.observe(gpu(Some(13_000)));
        let second = fixture.progress();
        assert_eq!(second["vram_mib"], 13_000);
        assert!(second["read_bytes_per_s"].is_u64(), "{second}");
    }

    #[test]
    fn progress_omits_vram_when_model_memory_is_unknown() {
        let fixture = Fixture::loading();
        fixture
            .supervisor
            .lock_recover()
            .performance
            .model_history()
            .record_peak_vram(20_000);

        // The card does not list the process yet: unknown, not zero.
        fixture.observe(gpu(None));
        let unlisted = fixture.progress();
        assert!(unlisted.get("vram_mib").is_none(), "{unlisted}");
        assert_eq!(unlisted["expected_mib"], 20_000);
        assert!(unlisted["read_bytes"].is_u64(), "{unlisted}");

        // No GPU reading at all leaves the rest of the sample alone.
        fixture.observe(gpu_samples::unavailable("no GPU"));
        let unavailable = fixture.progress();
        assert!(unavailable.get("vram_mib").is_none(), "{unavailable}");
        assert!(unavailable["read_bytes"].is_u64(), "{unavailable}");

        // A known VRAM of zero is still a reading.
        fixture.observe(gpu(Some(0)));
        assert_eq!(fixture.progress()["vram_mib"], 0);

        // Neither VRAM nor a read counter: nothing to report, whatever is expected.
        assert_eq!(
            load_progress_value(&gpu(None), Some(20_000), None, None),
            None
        );
        assert_eq!(
            load_progress_value(&gpu(Some(3_000)), None, None, None),
            Some(LoadProgressDto {
                vram_mib: Some(3_000),
                ..LoadProgressDto::default()
            })
        );
    }

    #[test]
    fn progress_is_absent_once_ready() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        fixture.observe(gpu(Some(20_000)));
        assert!(fixture.progress().is_null(), "{}", fixture.status());

        for (state, loading) in [
            ("starting", true),
            ("main_loop", true),
            ("restoring_cache", true),
            ("ready", false),
            ("failed", false),
            ("cancelled", false),
        ] {
            let status = StatusDto {
                pid: Some(7),
                startup: Some(StartupDto {
                    state: serde_json::from_value(json!(state)).unwrap(),
                    ..StartupDto::default()
                }),
                ..StatusDto::default()
            };
            assert_eq!(status.weights_are_loading(), loading, "{state}");
        }
        assert!(
            !StatusDto {
                pid: None,
                startup: Some(StartupDto {
                    state: StartupState::Starting,
                    ..StartupDto::default()
                }),
                ..StatusDto::default()
            }
            .weights_are_loading(),
            "no process, no progress"
        );
        assert!(
            !StatusDto {
                pid: Some(7),
                startup: None,
                ..StatusDto::default()
            }
            .weights_are_loading(),
            "no startup, no progress"
        );
    }

    #[test]
    fn publish_keeps_progress_between_observations() {
        let fixture = Fixture::loading();
        fixture.observe(gpu(Some(12_000)));
        let observed = fixture.progress();
        assert_eq!(observed["vram_mib"], 12_000);

        fixture.plane.publish(&fixture.supervisor);
        assert_eq!(fixture.progress(), observed);
        let served: Value =
            serde_json::from_str(&fixture.plane.read("/status").unwrap().1).unwrap();
        assert_eq!(served["startup"]["progress"], observed);

        // Another process is not the one the progress was measured on.
        fixture.plane.published.write_recover().status.pid = Some(1);
        fixture.plane.publish(&fixture.supervisor);
        assert!(fixture.progress().is_null());
    }

    #[test]
    fn publish_drops_progress_when_startup_is_no_longer_loading() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        fixture
            .plane
            .published
            .write_recover()
            .set_load_progress(Some(LoadProgressDto {
                vram_mib: Some(1),
                ..LoadProgressDto::default()
            }));
        fixture.plane.publish(&fixture.supervisor);
        assert!(fixture.progress().is_null(), "{}", fixture.status());
    }
}

#[cfg(all(test, unix))]
mod llama_request_tracker_tests {
    use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
    use super::*;

    /// A slot: its id and task, whether it is processing, the prompt tokens as
    /// `(cached, processed)`, and the tokens decoded so far.
    fn slot(
        id: u64,
        task: i64,
        processing: bool,
        (cached, processed): (u64, u64),
        decoded: u64,
    ) -> Value {
        json!({
            "id": id, "id_task": task, "is_processing": processing, "n_ctx": 4096,
            "n_prompt_tokens": cached.saturating_add(processed),
            "n_prompt_tokens_cache": cached,
            "n_prompt_tokens_processed": processed,
            "next_token": [{"n_decoded": decoded, "n_remain": -1}],
        })
    }

    /// Feeds one sample of a single slot: `(time, task, busy, cached, processed, decoded)`.
    fn feed(
        tracker: &mut LlamaRequestTracker,
        generation: u64,
        samples: &[(u64, i64, bool, u64, u64, u64)],
    ) -> Vec<RequestRecord> {
        samples
            .iter()
            .flat_map(|&(at, task, busy, cached, processed, decoded)| {
                tracker.observe(
                    Generation::from(generation),
                    &json!([slot(0, task, busy, (cached, processed), decoded)]),
                    at,
                )
            })
            .collect()
    }

    /// A 1000-token prompt (800 cached), then decoding from 500 ms on.
    const REQUEST_7: [(u64, i64, bool, u64, u64, u64); 5] = [
        (0, 7, true, 800, 40, 0),
        (250, 7, true, 800, 200, 0),
        (500, 7, true, 800, 200, 3),
        (750, 7, true, 800, 200, 40),
        (1000, 7, true, 800, 200, 80),
    ];

    #[test]
    fn llama_slot_task_change_closes_a_request() {
        let mut tracker = LlamaRequestTracker::default();
        assert!(
            feed(&mut tracker, 1, &REQUEST_7).is_empty(),
            "still running"
        );

        // The slot moves on to the next task: the old request ends here.
        let finished = feed(&mut tracker, 1, &[(1250, 8, true, 0, 10, 0)]);
        let [record] = finished.as_slice() else {
            panic!("one finished request: {finished:?}");
        };
        assert_eq!(record.ended_ms, 1250);
        assert_eq!(record.prompt_tokens, 1000);
        assert_eq!(record.cached_tokens, 800);
        assert_eq!(record.output_tokens, 80);
        assert_eq!(record.ttft_ms, Some(500), "first token seen at 500 ms");
        assert_eq!(record.duration_ms, 1250);
        assert_eq!(
            record.decode_tps,
            Some(77.0 / 0.5),
            "77 tokens between the first decoding sample (3) and the last (80)"
        );
        assert!(record.approximate);
        assert_eq!(tracker.recent(Generation::from(1)), finished);

        // The new task is tracked from its own first sample.
        let next = feed(&mut tracker, 1, &[(1500, 8, false, 0, 10, 0)]);
        assert_eq!(next[0].duration_ms, 250);
        assert_eq!(next[0].ttft_ms, None, "it never decoded");
        assert_eq!(next[0].decode_tps, None);
        assert_eq!(tracker.recent(Generation::from(1)).len(), 2);
        assert_eq!(
            tracker.recent(Generation::from(1))[0],
            next[0],
            "newest first"
        );
    }

    #[test]
    fn a_slot_that_stops_processing_closes_its_request_from_the_last_busy_sample() {
        let mut tracker = LlamaRequestTracker::default();
        feed(&mut tracker, 1, &REQUEST_7);
        // An idle slot reports no task and zeroed counters.
        let finished = feed(&mut tracker, 1, &[(1250, -1, false, 0, 0, 0)]);
        let [record] = finished.as_slice() else {
            panic!("one finished request: {finished:?}");
        };
        assert_eq!(record.prompt_tokens, 1000);
        assert_eq!(record.output_tokens, 80);
        assert_eq!(record.duration_ms, 1250);

        // Nothing more happens while it stays idle.
        assert!(feed(&mut tracker, 1, &[(1500, -1, false, 0, 0, 0)]).is_empty());
        assert_eq!(tracker.recent(Generation::from(1)).len(), 1);
    }

    #[test]
    fn slots_are_tracked_independently_and_odd_entries_are_skipped() {
        let mut tracker = LlamaRequestTracker::default();
        let both = |first: Value, second: Value| json!([first, second, {"no": "id"}, 5]);
        assert!(
            tracker
                .observe(
                    Generation::from(1),
                    &both(slot(0, 3, true, (0, 10), 1), slot(1, 4, true, (0, 20), 2)),
                    0
                )
                .is_empty()
        );
        // Slot 1 goes idle while slot 0 keeps its task.
        let finished = tracker.observe(
            Generation::from(1),
            &both(slot(0, 3, true, (0, 10), 9), slot(1, -1, false, (0, 0), 0)),
            100,
        );
        let [record] = finished.as_slice() else {
            panic!("only slot 1 finished: {finished:?}");
        };
        assert_eq!(record.prompt_tokens, 20);
        assert_eq!(record.output_tokens, 2);

        // A sample that is not a list of slots leaves the running one alone.
        assert!(
            tracker
                .observe(Generation::from(1), &json!({"error": "no slots"}), 200)
                .is_empty()
        );
        let finished = tracker.observe(
            Generation::from(1),
            &json!([slot(0, 3, false, (0, 10), 12)]),
            300,
        );
        assert_eq!(finished[0].output_tokens, 9, "the last busy sample");
    }

    #[test]
    fn llama_request_tracker_resets_on_generation_change() {
        let mut tracker = LlamaRequestTracker::default();
        feed(&mut tracker, 1, &REQUEST_7);
        feed(&mut tracker, 1, &[(1250, 8, true, 0, 10, 0)]);
        assert_eq!(tracker.recent(Generation::from(1)).len(), 1);

        // Another process: the request slot 0 was running belongs to the old
        // one and must not be closed by the new process's first sample, nor
        // may the old finished requests show up under the new generation. A
        // restarted server numbers its tasks afresh, so this one is task 9.
        let finished = feed(&mut tracker, 2, &[(1500, 9, true, 0, 10, 0)]);
        assert!(finished.is_empty(), "{finished:?}");
        assert!(tracker.recent(Generation::from(1)).is_empty());
        assert!(tracker.recent(Generation::from(2)).is_empty());

        let finished = feed(&mut tracker, 2, &[(1750, -1, false, 0, 0, 0)]);
        assert_eq!(
            finished[0].duration_ms, 250,
            "measured from the new process"
        );
        assert_eq!(tracker.recent(Generation::from(2)), finished);
    }

    #[test]
    fn a_request_first_seen_already_decoding_has_no_first_token_time() {
        let mut tracker = LlamaRequestTracker::default();
        // The prompt was done before the first sample: 20 tokens already out.
        feed(
            &mut tracker,
            1,
            &[
                (0, 9, true, 0, 100, 20),
                (250, 9, true, 0, 100, 45),
                (500, 9, true, 0, 100, 70),
            ],
        );
        let finished = feed(&mut tracker, 1, &[(750, -1, false, 0, 0, 0)]);
        let [record] = finished.as_slice() else {
            panic!("one finished request: {finished:?}");
        };
        assert_eq!(record.ttft_ms, None, "it started before sampling did");
        assert_eq!(record.output_tokens, 70);
        assert_eq!(
            record.decode_tps,
            Some(50.0 / 0.5),
            "the 20 tokens decoded before the first sample are not in the rate"
        );

        // Seen decoding once only: no speed, because the time to the end the
        // next sample noticed is mostly idle (a throughput, not a speed).
        let finished = feed(
            &mut tracker,
            1,
            &[(1000, 10, true, 0, 100, 20), (1250, 11, true, 0, 5, 0)],
        );
        assert_eq!(finished[0].ttft_ms, None);
        assert_eq!(finished[0].output_tokens, 20);
        assert_eq!(finished[0].decode_tps, None);
    }

    #[test]
    fn slots_without_a_task_id_end_only_when_they_stop_processing() {
        let without_task = |processing: bool, decoded: u64| {
            let mut slot = slot(0, 0, processing, (0, 10), decoded);
            slot.as_object_mut().unwrap().remove("id_task");
            slot
        };
        let mut tracker = LlamaRequestTracker::default();
        for (at, decoded) in [(0, 0), (250, 4), (500, 9)] {
            assert!(
                tracker
                    .observe(
                        Generation::from(1),
                        &json!([without_task(true, decoded)]),
                        at
                    )
                    .is_empty(),
                "nothing tells this request from the next"
            );
        }
        let finished = tracker.observe(Generation::from(1), &json!([without_task(false, 0)]), 750);
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].output_tokens, 9);

        // A sample that drops the id mid-request is not another request, and
        // the id it had is still the one to compare the next sample with.
        let mut tracker = LlamaRequestTracker::default();
        for (at, task) in [(0, Some(7)), (250, None), (500, Some(7))] {
            let mut busy = slot(0, 7, true, (0, 10), 1);
            if task.is_none() {
                busy.as_object_mut().unwrap().remove("id_task");
            }
            assert!(
                tracker
                    .observe(Generation::from(1), &json!([busy]), at)
                    .is_empty()
            );
        }
        let finished = tracker.observe(
            Generation::from(1),
            &json!([slot(0, 8, true, (0, 10), 0)]),
            750,
        );
        assert_eq!(finished.len(), 1, "task 8 followed task 7");
        assert_eq!(finished[0].duration_ms, 750);
    }

    #[test]
    fn absurd_token_counts_saturate_instead_of_overflowing() {
        let mut tracker = LlamaRequestTracker::default();
        tracker.observe(
            Generation::from(1),
            &json!([slot(0, 1, true, (u64::MAX, 5), 0)]),
            0,
        );
        let finished = tracker.observe(
            Generation::from(1),
            &json!([slot(0, 1, false, (0, 0), 0)]),
            250,
        );
        assert_eq!(finished[0].prompt_tokens, u64::MAX);
    }

    #[test]
    fn an_empty_list_leaves_the_backends_own_records_alone() {
        let mut telemetry = json!({"recent_requests": [{"ended_ms": 1}]});
        set_recent_requests(&mut telemetry, &[]);
        assert_eq!(telemetry["recent_requests"][0]["ended_ms"], 1);

        let mut tracker = LlamaRequestTracker::default();
        feed(&mut tracker, 1, &REQUEST_7);
        let recent = feed(&mut tracker, 1, &[(1250, -1, false, 0, 0, 0)]);
        set_recent_requests(&mut telemetry, &recent);
        assert_eq!(telemetry["recent_requests"][0]["output_tokens"], 80);
    }

    /// The live speeds after one sample of these `(slot, task, busy, processed, decoded)`.
    fn live_after(
        tracker: &mut LlamaRequestTracker,
        at: u64,
        slots: &[(u64, i64, bool, u64, u64)],
    ) -> Live {
        let slots: Vec<Value> = slots
            .iter()
            .map(|&(id, task, busy, processed, decoded)| {
                slot(id, task, busy, (0, processed), decoded)
            })
            .collect();
        tracker.observe(Generation::from(1), &json!(slots), at);
        tracker.live()
    }

    #[test]
    fn live_speeds_are_what_the_busy_slots_advanced_since_the_last_sample() {
        let mut tracker = LlamaRequestTracker::default();
        let live = |prompt_tps, decode_tps| Live {
            prompt_tps,
            decode_tps,
        };
        // The first sight of a request has nothing to compare with.
        assert_eq!(
            live_after(&mut tracker, 0, &[(0, 7, true, 40, 0)]),
            Live::default()
        );
        // 160 prompt tokens in 250 ms, no output yet.
        assert_eq!(
            live_after(&mut tracker, 250, &[(0, 7, true, 200, 0)]),
            live(Some(640.0), None)
        );
        // 3 tokens out in 250 ms, the prompt is done.
        assert_eq!(
            live_after(&mut tracker, 500, &[(0, 7, true, 200, 3)]),
            live(None, Some(12.0))
        );
        // Nothing moved: an idle tick says nothing about speed.
        assert_eq!(
            live_after(&mut tracker, 750, &[(0, 7, true, 200, 3)]),
            Live::default()
        );
        // Two slots decoding at once add up: 25 and 15 tokens in 250 ms.
        live_after(
            &mut tracker,
            1_000,
            &[(0, 7, true, 200, 3), (1, 9, true, 50, 0)],
        );
        assert_eq!(
            live_after(
                &mut tracker,
                1_250,
                &[(0, 7, true, 200, 28), (1, 9, true, 50, 15)]
            ),
            live(None, Some(160.0))
        );
        // A read that listed no slot, a slot that stopped and one that moved on
        // to another task: no speed to report.
        assert_eq!(live_after(&mut tracker, 1_500, &[]), Live::default());
        assert_eq!(
            live_after(
                &mut tracker,
                1_750,
                &[(0, 7, false, 0, 0), (1, 10, true, 5, 90)]
            ),
            Live::default()
        );
    }

    #[test]
    fn live_speeds_start_over_with_a_new_process() {
        let mut tracker = LlamaRequestTracker::default();
        live_after(&mut tracker, 0, &[(0, 7, true, 40, 0)]);
        assert_ne!(
            live_after(&mut tracker, 250, &[(0, 7, true, 200, 5)]),
            Live::default()
        );
        tracker.observe(
            Generation::from(2),
            &json!([slot(0, 7, true, (0, 400), 50)]),
            500,
        );
        assert_eq!(tracker.live(), Live::default());
    }

    fn observe_slots(fixture: &Fixture, slots: Result<Value, &str>) {
        fixture.plane.observe_with_gpu(
            &fixture.supervisor,
            &fixture.probe,
            Sensors {
                sample_gpu: |_, _| gpu_samples::board(None),
                read_energy_mj: || None,
                fetch_slots: |_, _| {
                    slots
                        .map(|slots| slots.to_string())
                        .map_err(|message| HttpError::Connect(message.to_owned()))
                },
            },
        );
    }

    fn recent_requests(fixture: &Fixture) -> Value {
        fixture.plane.published.read_recover().telemetry["recent_requests"].clone()
    }

    #[test]
    fn observed_slots_feed_the_published_ring_and_publish_keeps_it() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        assert!(recent_requests(&fixture).is_null(), "nothing finished yet");

        observe_slots(&fixture, Ok(json!([slot(0, 7, true, (800, 200), 5)])));
        assert!(recent_requests(&fixture).is_null(), "still running");
        // A failed read says nothing about the request: it must not end it.
        observe_slots(&fixture, Err("slots proxy: timed out"));
        assert!(recent_requests(&fixture).is_null());
        observe_slots(&fixture, Ok(json!([slot(0, 7, true, (800, 200), 9)])));
        observe_slots(&fixture, Ok(json!([slot(0, -1, false, (0, 0), 0)])));

        let recent = recent_requests(&fixture);
        let [record] = recent.as_array().unwrap().as_slice() else {
            panic!("one finished request: {recent}");
        };
        assert_eq!(record["prompt_tokens"], 1000);
        assert_eq!(record["cached_tokens"], 800);
        assert_eq!(record["output_tokens"], 9);
        assert_eq!(record["approximate"], true);
        assert!(record["ended_ms"].as_u64().unwrap() > 0);

        // The supervisor snapshot replaces `telemetry` every 250 ms.
        fixture.plane.publish(&fixture.supervisor);
        assert_eq!(recent_requests(&fixture), recent);
        let served: Value =
            serde_json::from_str(&fixture.plane.read("/telemetry").unwrap().1).unwrap();
        assert_eq!(served["recent_requests"], recent);

        // Another process is not the one those requests ran on.
        let generation = fixture.plane.published.read_recover().telemetry["lifecycle_generation"]
            .as_u64()
            .expect("a running model has a generation");
        fixture.plane.llama_requests.lock_recover().observe(
            Generation::from(generation + 1),
            &json!([]),
            0,
        );
        fixture.plane.publish(&fixture.supervisor);
        assert!(recent_requests(&fixture).is_null());
    }

    /// `GET /telemetry/requests` is the plane's record of the launch's finished requests past
    /// the last few, so a speed figure of a longer range reads generation speeds, and a cheap
    /// dashboard poll carries none of it.
    #[test]
    fn the_request_history_route_keeps_the_finished_requests_and_goes_with_the_launch() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let read = |plane: &ControlPlane| -> Value {
            serde_json::from_str(&plane.read("/telemetry/requests").unwrap().1).unwrap()
        };
        assert_eq!(
            read(&fixture.plane)["requests"].as_array().map(Vec::len),
            Some(0),
            "no request has ended"
        );
        assert_eq!(read(&fixture.plane)["kept"], 0);

        observe_slots(&fixture, Ok(json!([slot(0, 7, true, (800, 200), 5)])));
        observe_slots(&fixture, Ok(json!([slot(0, -1, false, (0, 0), 0)])));
        let kept = read(&fixture.plane);
        assert_eq!(
            kept["requests"].as_array().map(Vec::len),
            Some(1),
            "the request that ended is kept: {kept}"
        );
        assert_eq!(kept["kept"], 1);
        assert_eq!(
            kept["requests"][0]["output_tokens"], 5,
            "the slot's last count of tokens"
        );
        assert_eq!(
            kept["requests"],
            fixture.plane.published.read_recover().telemetry["recent_requests"],
            "the same records, in the same order, that the ring of last requests publishes"
        );
        assert!(
            fixture
                .plane
                .published
                .read_recover()
                .telemetry
                .get("request_history")
                .is_none(),
            "the dashboard poll carries no list of requests"
        );

        // A publish of the supervisor's snapshot, which names no requests of its own, keeps the list.
        fixture.plane.publish(&fixture.supervisor);
        let again = read(&fixture.plane);
        assert_eq!(
            again["requests"], kept["requests"],
            "one request is stored once"
        );

        // The next one joins it, newest first.
        observe_slots(&fixture, Ok(json!([slot(0, 7, true, (800, 200), 7)])));
        observe_slots(&fixture, Ok(json!([slot(0, -1, false, (0, 0), 0)])));
        let grown = read(&fixture.plane);
        assert_eq!(
            grown["requests"].as_array().map(Vec::len),
            Some(2),
            "the list grows by one: {grown}"
        );
        assert_eq!(grown["kept"], 2);
        assert!(
            grown["requests"][0]["ended_ms"].as_u64() >= grown["requests"][1]["ended_ms"].as_u64(),
            "newest first"
        );
    }
}

#[cfg(all(test, unix))]
mod telemetry_history_route_tests {
    use super::gpu_samples;
    use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
    use super::*;
    use crate::telemetry::Totals;

    fn observe(fixture: &Fixture, gpu: GpuDto) {
        fixture.plane.observe_with_gpu(
            &fixture.supervisor,
            &fixture.probe,
            Sensors {
                sample_gpu: move |_, _| gpu,
                read_energy_mj: || None,
                fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
            },
        );
    }

    fn get(fixture: &Fixture, path: &str) -> Value {
        let (status, body) = fixture.plane.read(path).expect("the route exists");
        assert_eq!(status, 200);
        serde_json::from_str(&body).unwrap()
    }

    fn generation(fixture: &Fixture) -> u64 {
        fixture.plane.published.read_recover().telemetry["lifecycle_generation"]
            .as_u64()
            .expect("a running model has a generation")
    }

    fn report_totals(fixture: &Fixture) {
        let mut published = fixture.plane.published.write_recover();
        published.telemetry["available"] = json!(true);
        published.telemetry["totals"] = json!({
            "evaluated_prompt_tokens": 800, "generated_tokens": 200,
            "prompt_seconds": 2.5, "decode_seconds": 1.0
        });
    }

    #[test]
    fn telemetry_history_route_serves_the_ring() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let board = gpu_samples::sampled(97, 478.2, Some(5_000_000));

        // Before the backend reports anything there is nothing to sample, and
        // what another process left behind is dropped.
        fixture.plane.telemetry_history.lock_recover().observe(
            Some(Generation::from(generation(&fixture) + 1)),
            0,
            Observed {
                totals: &Totals {
                    evaluated: Some(1),
                    generated: Some(1),
                    prompt_s: Some(1.0),
                    decode_s: Some(1.0),
                },
                gpu: GpuPoint {
                    util: None,
                    power_w: None,
                    energy_mj: None,
                },
                live: Live::default(),
            },
        );
        observe(&fixture, board.clone());
        let served = get(&fixture, "/telemetry/history");
        assert_eq!(served["interval_ms"], 5000);
        assert_eq!(served["samples"], json!([]));

        report_totals(&fixture);
        observe(&fixture, board);
        // The query string is ignored, and the ring is not part of the dashboard.
        let served = get(&fixture, "/telemetry/history?unused=1");
        let [sample] = served["samples"].as_array().unwrap().as_slice() else {
            panic!("one sample: {served}");
        };
        assert!(sample["t_ms"].as_u64().unwrap() > 0);
        assert_eq!(sample["generated"], 200);
        assert_eq!(sample["prompt_s"], 2.5);
        assert_eq!(sample["decode_s"], 1.0);
        assert_eq!(sample["gpu_util"], 97);
        assert_eq!(sample["power_w"], 478.2);
        assert_eq!(sample["energy_mj"], 5_000_000u64);
        assert!(get(&fixture, "/dashboard")["telemetry"]["samples"].is_null());

        // Observing again inside the interval adds nothing.
        observe(&fixture, gpu_samples::board(None));
        assert_eq!(
            get(&fixture, "/telemetry/history")["samples"],
            served["samples"]
        );
    }

    #[test]
    fn publish_grafts_the_last_hour_onto_the_process_that_produced_it() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let plane = &fixture.plane;
        let launch = generation(&fixture);
        {
            let mut ring = plane.telemetry_history.lock_recover();
            let counted = |evaluated, generated, prompt_s, decode_s| Totals {
                evaluated: Some(evaluated),
                generated: Some(generated),
                prompt_s: Some(prompt_s),
                decode_s: Some(decode_s),
            };
            let nothing = counted(0, 0, 0.0, 0.0);
            let hour = counted(5_000, 3_000, 12.0, 30.0);
            let board = |energy_mj| GpuPoint {
                util: None,
                power_w: None,
                energy_mj: Some(energy_mj),
            };
            ring.observe(
                Some(Generation::from(launch)),
                0,
                Observed {
                    totals: &nothing,
                    gpu: board(1_000_000),
                    live: Live::default(),
                },
            );
            ring.observe(
                Some(Generation::from(launch)),
                60_000,
                Observed {
                    totals: &hour,
                    gpu: board(19_000_000),
                    live: Live::default(),
                },
            );
        }
        // The board reading the dashboard carries now: 19 kJ since the launch.
        observe(&fixture, gpu_samples::sampled(0, 0.0, Some(20_000_000)));
        plane.publish(&fixture.supervisor);

        let telemetry = plane.published.read_recover().telemetry.clone();
        assert_eq!(
            telemetry["window_1h"],
            json!({
                "seconds": 60.0, "prefill_pct": 20.0, "decode_pct": 50.0, "idle_pct": 30.0,
                "energy_j": 18_000.0, "generated": 3_000
            })
        );
        assert_eq!(telemetry["energy_since_load_j"], 19_000.0);
        let served = get(&fixture, "/telemetry");
        assert_eq!(served["window_1h"], telemetry["window_1h"]);

        // The next process has not earned the previous one's hour.
        plane
            .telemetry_history
            .lock_recover()
            .follow(Some(Generation::from(launch + 1)));
        plane.publish(&fixture.supervisor);
        let telemetry = plane.published.read_recover().telemetry.clone();
        assert!(telemetry["window_1h"].is_null());
        assert!(telemetry["energy_since_load_j"].is_null());
    }

    /// A running model whose backend reports a live decode speed of 70 tok/s.
    fn report_live_speed(fixture: &Fixture, stale: bool) {
        report_totals(fixture);
        let mut published = fixture.plane.published.write_recover();
        published.telemetry["stale"] = json!(stale);
        published.telemetry["current"] = json!({"prompt_tps": null, "decode_tps": 70.0});
    }

    #[test]
    fn the_backends_live_speed_is_the_samples_speed_unless_the_snapshot_is_stale() {
        let board = gpu_samples::sampled(97, 478.2, None);

        let fresh = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        report_live_speed(&fresh, false);
        observe(&fresh, board.clone());
        let served = get(&fresh, "/telemetry/history");
        assert_eq!(served["generation"], json!(generation(&fresh)));
        assert_eq!(served["samples"][0]["decode_tps"], 70.0);
        // Nothing live for the prompt and nothing before this sample to compare with.
        assert!(served["samples"][0]["prompt_tps"].is_null());

        // A stale snapshot repeats the past: no speed, but the board is read.
        let stale = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        report_live_speed(&stale, true);
        observe(&stale, board);
        let sample = get(&stale, "/telemetry/history")["samples"][0].clone();
        assert!(sample["decode_tps"].is_null() && sample["prompt_tps"].is_null());
        assert!(sample["generated"].is_null() && sample["decode_s"].is_null());
        assert_eq!(sample["gpu_util"], 97);
        assert_eq!(sample["power_w"], 478.2);
    }

    #[test]
    fn slot_progress_is_the_speed_of_a_backend_that_reports_none() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let observe_slots = |slots: Value| {
            fixture.plane.observe_with_gpu(
                &fixture.supervisor,
                &fixture.probe,
                Sensors {
                    sample_gpu: |_, _| gpu_samples::board(None),
                    read_energy_mj: || None,
                    fetch_slots: |_, _| Ok(slots.to_string()),
                },
            );
        };
        let slot = |decoded| {
            json!([{
                "id": 0, "id_task": 3, "is_processing": true,
                "n_prompt_tokens_cache": 0, "n_prompt_tokens_processed": 100,
                "next_token": [{"n_decoded": decoded}]
            }])
        };
        // llama.cpp: no live speed in `telemetry.current`. Telemetry is not
        // available yet, so the first look at the slot only starts its request.
        observe_slots(slot(10));
        assert!(get(&fixture, "/telemetry/history")["samples"] == json!([]));
        std::thread::sleep(Duration::from_millis(20));

        report_totals(&fixture);
        observe_slots(slot(40));
        let speed = get(&fixture, "/telemetry/history")["samples"][0]["decode_tps"]
            .as_f64()
            .expect("30 tokens in a few tens of milliseconds");
        // 30 tokens in at least 20 ms.
        assert!(speed > 0.0 && speed <= 1_500.0, "{speed}");
    }
}

#[cfg(all(test, unix))]
mod host_power_route_tests {
    use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
    use super::*;
    use crate::host_power::CpuSource;
    use crate::testkit::TempDir;
    use std::fs;

    /// A meter on a hwmon input that reads `microwatts`, and the input.
    fn meter_on(dir: &TempDir, microwatts: u64) -> (CpuMeter, PathBuf) {
        let input = dir.join("power1_input");
        set(&input, microwatts);
        let meter = CpuMeter::new(CpuSource::Hwmon {
            path: input.clone(),
        });
        (meter, input)
    }

    fn set(input: &Path, microwatts: u64) {
        fs::write(input, format!("{microwatts}\n")).unwrap();
    }

    fn get(fixture: &Fixture, path: &str) -> Value {
        let (status, body) = fixture.plane.read(path).expect("the route exists");
        assert_eq!(status, 200);
        serde_json::from_str(&body).unwrap()
    }

    fn observe(fixture: &Fixture) {
        fixture.plane.observe_with_gpu(
            &fixture.supervisor,
            &fixture.probe,
            Sensors {
                sample_gpu: |_, _| gpu_samples::board(None),
                read_energy_mj: || None,
                fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
            },
        );
        fixture.plane.publish(&fixture.supervisor);
    }

    #[test]
    fn dashboard_carries_host_power() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let plane = &fixture.plane;

        // No source: no CPU field, and no energy that would read as zero.
        observe(&fixture);
        let dashboard = get(&fixture, "/dashboard");
        assert!(dashboard["host"].get("cpu_power_w").is_none());
        assert!(dashboard["host"].get("cpu_source").is_none());
        assert!(dashboard["telemetry"]["cpu_energy_since_load_j"].is_null());

        let dir = TempDir::new("control-plane");
        let (meter, _input) = meter_on(&dir, 46_800_000);
        *plane.host_cpu.lock_recover() = HostCpu::new(Some(meter));
        // The source is known before its first reading.
        plane.publish(&fixture.supervisor);
        let host = get(&fixture, "/dashboard")["host"].clone();
        assert_eq!(host["cpu_source"], json!("hwmon"));
        assert!(host.get("cpu_power_w").is_none());

        observe(&fixture);
        let dashboard = get(&fixture, "/dashboard");
        assert_eq!(dashboard["host"]["cpu_power_w"], json!(46.8));
        assert_eq!(dashboard["host"]["cpu_source"], json!("hwmon"));
        assert_eq!(dashboard["telemetry"]["cpu_energy_since_load_j"], 0.0);
        assert_eq!(get(&fixture, "/host"), dashboard["host"]);
    }

    /// The machine's memory stands beside the CPU's power in the same part, read from the host at
    /// the publish: two numbers of the machine the test runs on, of which this test knows only
    /// what the kernel must hold true — a total, and a use that is never past it.
    #[test]
    fn the_dashboard_names_the_machines_memory() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");

        observe(&fixture);
        let host = get(&fixture, "/host");
        let total = host["memory_total_mib"]
            .as_u64()
            .expect("a Linux host names its memory");
        assert!(total > 0, "the host has memory to name");
        let used = host["memory_used_mib"]
            .as_u64()
            .expect("a kernel with a MemAvailable line says the use");
        assert!(
            used <= total,
            "the use is never past the total: {used} of {total}"
        );
        let dashboard = get(&fixture, "/dashboard");
        assert_eq!(dashboard["host"], host, "one reading, both routes");
    }

    #[test]
    fn cpu_energy_since_load_resets_on_generation_change() {
        let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
        let plane = &fixture.plane;
        let launch = plane.published.read_recover().telemetry["lifecycle_generation"]
            .as_u64()
            .expect("a running model has a generation");
        let dir = TempDir::new("control-plane");
        let (meter, input) = meter_on(&dir, 50_000_000);
        *plane.host_cpu.lock_recover() = HostCpu::new(Some(meter));
        let start = Instant::now();
        let tick = |generation: Option<u64>, microwatts: u64, millis: u64| {
            set(&input, microwatts);
            let now = start + Duration::from_millis(millis);
            plane
                .host_cpu
                .lock_recover()
                .observe(generation.map(Generation::from), now);
            plane.publish(&fixture.supervisor);
            plane.published.read_recover().telemetry["cpu_energy_since_load_j"].clone()
        };

        // The reading is the average power since the previous read: 70 W over
        // the second before it is 70 J since the launch.
        assert_eq!(tick(Some(launch), 50_000_000, 0), json!(0.0));
        assert_eq!(tick(Some(launch), 70_000_000, 1_000), json!(70.0));
        assert_eq!(get(&fixture, "/telemetry")["cpu_energy_since_load_j"], 70.0);

        // Another process counts from zero, and the launch still published has
        // not earned what the next one used.
        assert_eq!(tick(Some(launch + 1), 70_000_000, 2_000), json!(null));
        // The published launch stopped: nothing to report either.
        assert_eq!(tick(None, 70_000_000, 3_000), json!(null));

        let mut host = HostCpu::new(Some(meter_on(&dir, 50_000_000).0));
        host.observe(Some(Generation::from(1)), start);
        host.observe(Some(Generation::from(1)), start + Duration::from_secs(1));
        assert_eq!(host.energy_since_load_j(Generation::from(1)), Some(50.0));
        host.observe(Some(Generation::from(2)), start + Duration::from_secs(2));
        assert_eq!(host.energy_since_load_j(Generation::from(2)), Some(0.0));
        assert_eq!(
            host.energy_since_load_j(Generation::from(1)),
            None,
            "the old launch's total"
        );
        host.observe(Some(Generation::from(2)), start + Duration::from_secs(3));
        assert_eq!(host.energy_since_load_j(Generation::from(2)), Some(50.0));
        host.observe(None, start + Duration::from_secs(4));
        assert_eq!(host.energy_since_load_j(Generation::from(2)), None);
    }

    #[test]
    fn a_failing_read_keeps_the_reading_for_one_interval_only() {
        let dir = TempDir::new("control-plane");
        let (meter, input) = meter_on(&dir, 50_000_000);
        let mut host = HostCpu::new(Some(meter));
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        host.observe(Some(Generation::from(1)), at(0));
        host.observe(Some(Generation::from(1)), at(1));
        assert_eq!(host.energy_since_load_j(Generation::from(1)), Some(50.0));

        // The driver answers "try again" (here: the input is gone): the tick
        // has no new reading, and the last one still stands.
        fs::remove_file(&input).unwrap();
        host.observe(Some(Generation::from(1)), at(2));
        assert_eq!(host.host_dto().cpu_power_w, Some(50.0));
        assert_eq!(host.energy_since_load_j(Generation::from(1)), Some(50.0));

        // Failing for longer than an interval leaves both unknown.
        host.observe(Some(Generation::from(1)), at(7));
        assert!(host.host_dto().cpu_power_w.is_none());
        assert_eq!(host.energy_since_load_j(Generation::from(1)), None);

        // The source is back. The time it was gone is not counted.
        set(&input, 70_000_000);
        host.observe(Some(Generation::from(1)), at(8));
        assert_eq!(host.host_dto().cpu_power_w, Some(70.0));
        assert_eq!(host.energy_since_load_j(Generation::from(1)), Some(50.0));
        host.observe(Some(Generation::from(1)), at(9));
        assert_eq!(host.energy_since_load_j(Generation::from(1)), Some(120.0));

        // A new launch does not inherit the reading when its first read fails.
        fs::remove_file(&input).unwrap();
        host.observe(Some(Generation::from(2)), at(10));
        assert_eq!(host.energy_since_load_j(Generation::from(2)), None);
        assert!(host.host_dto().cpu_power_w.is_none());
    }
}

#[cfg(all(test, unix))]
mod active_energy_tests;
#[cfg(all(test, unix))]
mod gateway_read_tests;
#[cfg(all(test, unix))]
mod protocol_golden_tests;
#[cfg(all(test, unix))]
mod wire_tests;
