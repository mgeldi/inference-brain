//! The observer: one pass reads the backend's slots, the board and the energy counters, then
//! merges them into the published snapshot, unless the process they describe is gone. Every
//! outside read (GPU sample, energy counter, slots) is passed in, so a test substitutes each.
//! The board comes in as the collector's `GpuDto`, never as its text.

use super::model_fit;
use super::snapshot::{PublishedSnapshot, lifecycle_generation};
use super::{ControlPlane, load_progress_value, publish_electricity_session, set_recent_requests};
use crate::active_energy::{Reading, Window};
use crate::backend_kind::BackendKind;
use crate::context_probe::ContextProbeManager;
use crate::gpu::GpuCollector;
use crate::gpu::lease_holder::{LeaseOwner, mark_borrowers};
use crate::gpu::model_share::ShareReading;
use crate::http_lite::HttpError;
use crate::model_history::ModelHistory;
use crate::platform::machine::ModelFiles;
use crate::protocol::gpu::GpuDto;
use crate::protocol::history::HistoryErrorDto;
use crate::protocol::telemetry::ElectricityHistoryDto;
use crate::protocol::to_value;
use crate::supervisor::Supervisor;
use crate::sync::{LockExt, RwLockExt};
use crate::telemetry::{self, Live, PerLaunch};
use crate::telemetry_history::{GpuPoint, Observed};
use crate::units::{Generation, Pid, Port};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Where one observation reads the machine from.
pub(super) struct Sensors<G, E, S> {
    /// The board's sample, given the model's and the approval sidecar's process ids: what the
    /// collector read, as the DTO it built. For a model that runs, the collector reads the
    /// model's mapped files beside the board's own figures; the scope of that reading is the
    /// collector's business (`Self` is built with it in `observe_backend`).
    pub(super) sample_gpu: G,
    /// The board's running energy counter, in millijoules.
    pub(super) read_energy_mj: E,
    /// The body of a backend's slots endpoint.
    pub(super) fetch_slots: S,
}

/// The process an observation is about, as the supervisor reported it before the reads began.
struct ObservedProcess {
    pids: (Option<Pid>, Option<Pid>),
    port: Option<Port>,
    public_port: Option<Port>,
    backend: Option<BackendKind>,
    generation: Option<Generation>,
    ready: bool,
    /// The borrowers of the card, to mark the processes on it that belong to them.
    lease_owners: Vec<LeaseOwner>,
}

impl ObservedProcess {
    fn of(supervisor: &Supervisor) -> Self {
        Self {
            pids: supervisor.current_pids(),
            port: supervisor.current_port(),
            public_port: supervisor.current_public_port(),
            backend: supervisor.current_backend(),
            generation: supervisor.performance.process_generation(),
            ready: supervisor.startup_is_ready(),
            lease_owners: supervisor.lease.owners(),
        }
    }

    /// Whether `supervisor` still runs this process: the reads took time.
    fn still_runs_in(&self, supervisor: &Supervisor) -> bool {
        supervisor.current_pids() == self.pids
            && supervisor.current_port() == self.port
            && supervisor.current_public_port() == self.public_port
            && supervisor.performance.process_generation() == self.generation
    }

    /// Whether the published dashboard describes this process. A command's publish and this
    /// observer race for the write lock; a newer process observation must never be attached to
    /// an older dashboard.
    fn is_published(&self, published: &PublishedSnapshot) -> bool {
        lifecycle_generation(&published.telemetry) == self.generation.map(Generation::get)
            && published.status.pid == self.pids.0.map(Pid::get)
            && published.status.port == self.public_port.map(Port::get)
            && published.status.native_port() == self.port.map(Port::get)
    }
}

/// What one pass read from outside, before any lock but the supervisor's is taken.
struct BackendReads {
    slots: Value,
    slots_error: Option<String>,
    /// Whether the backend has a slots endpoint at all.
    has_slots_endpoint: bool,
    /// When the slots were sampled, not when the slower reads after them ended.
    slots_sampled_at_ms: u64,
    gpu_energy_mj: Option<u64>,
    cpu_energy_j: Option<f64>,
    cpu_epoch: Option<u64>,
    energy_read_at_ms: u64,
    /// The electricity price at the time of the pass, copied before any lock is taken.
    price: Option<crate::energy::Price>,
    gpu: GpuDto,
    loading: bool,
    read_bytes: Option<u64>,
    read_bytes_per_s: Option<f64>,
}

/// What the slots read says when no model runs.
const NOT_RUNNING: &str = "model is not running";

/// The slots of the model of `backend` on `port`: those of [`read_slots`] at the endpoint of its
/// backend, and for no backend at all, no model and so an error rather than an engine's guess.
pub(super) fn read_slots_of(
    backend: Option<BackendKind>,
    port: Option<Port>,
    fetch_slots: impl FnOnce(Port, &'static str) -> Result<String, HttpError>,
) -> (Value, Option<String>) {
    if backend.is_none() {
        return (json!([]), Some(NOT_RUNNING.into()));
    }
    read_slots(
        port,
        crate::backends::current_slots_path(backend),
        fetch_slots,
    )
}

/// The slots of the backend on `port`, and why there are none: no endpoint is not an error, a
/// model that is not running or a failed read is.
pub(super) fn read_slots(
    port: Option<Port>,
    path: Option<&'static str>,
    fetch_slots: impl FnOnce(Port, &'static str) -> Result<String, HttpError>,
) -> (Value, Option<String>) {
    match (port, path) {
        (Some(port), Some(path)) => match fetch_slots(port, path) {
            Ok(body) => (serde_json::from_str(&body).unwrap_or(json!([])), None),
            Err(error) => (json!([]), Some(error.to_string())),
        },
        (None, Some(_)) => (json!([]), Some(NOT_RUNNING.into())),
        _ => (json!([]), None),
    }
}

/// The highest memory reading of a ready model, kept; and, while the model loads, the peak the
/// previous load of it reached.
///
/// A peak is only worth recording once the model is ready: its memory ramps up while it loads.
/// `ready` was read before the sample was asked for, but `snapshot_dto` may hand back a sample
/// cached from just before that; harmless, because a peak only ever keeps the highest reading
/// and that one is at most a moment old.
fn note_peak_vram(
    process: &ObservedProcess,
    reads: &BackendReads,
    history: &ModelHistory,
) -> Option<u64> {
    if process.ready
        && let Some(mib) = reads.gpu.model_memory_mib()
    {
        history.record_peak_vram(u64::from(mib));
    }
    if reads.loading {
        history.active_peak_vram_mib()
    } else {
        None
    }
}

/// The reads and what they say about loading, into the published document.
fn publish_reads(
    published: &mut PublishedSnapshot,
    reads: BackendReads,
    recorded_peak: Option<u64>,
    ram_total_bytes: Option<u64>,
    commit_free_mib: Option<u64>,
) {
    published.runtime.slots = reads.slots;
    published.runtime.slots_error = reads.slots_error;
    if published.status.weights_are_loading() {
        published.set_load_progress(load_progress_value(
            &reads.gpu,
            recorded_peak,
            reads.read_bytes,
            reads.read_bytes_per_s,
        ));
    }
    published.gpu = reads.gpu;
    // The rows of the model list this pass serves are judged against the board it just wrote:
    // the same figures `GET /gpu` answers with, so a card and the dashboard's rail
    // cannot disagree about what the launch will have.
    model_fit::apply_fit(published, ram_total_bytes, commit_free_mib);
}

/// Writes the running model's share into the board this pass publishes (`gpu::model_share`):
/// measured against the supervisor's baseline of the launch, with the running row's own estimate
/// (`fit.split`, the parts the model list placed) as the last resort.
fn attribute_share(
    supervisor: &mut Supervisor,
    published: &PublishedSnapshot,
    process: &ObservedProcess,
    gpu: &mut GpuDto,
    ram_used_mib: Option<u64>,
) {
    let row = published
        .status
        .model
        .as_deref()
        .and_then(|key| published.models.models.iter().find(|row| row.key == key));
    let split = row
        .and_then(|row| row.fit.as_ref())
        .and_then(|fit| fit.split.as_ref());
    // An engine that takes a share of the card (vLLM's `--gpu-memory-utilization`) holds that share
    // whatever its parts are: its parts are no cap of its rise (it read 21.0 GB, the parts and half
    // of them, on a card it held 29 GB of).
    let takes_share = row.is_some_and(|row| takes_a_share(&row.backend));
    let on_card = split.filter(|_| !takes_share).map(|split| {
        [
            split.weights_gpu_mib,
            split.kv_mib,
            split.projector_mib,
            split.overhead_mib,
        ]
        .into_iter()
        .flatten()
        .sum::<u64>()
    });
    supervisor.attribute_model_share(
        gpu,
        ShareReading {
            generation: process.generation,
            ready: process.ready,
            ram_used_mib,
            estimate_card_mib: on_card,
            estimate_ram_mib: split.and_then(|split| split.weights_ram_mib),
            ..ShareReading::default()
        },
    );
}

/// Whether the engine `backend` takes a share of the card by itself (the Share rule, vLLM's
/// `--gpu-memory-utilization`), so that its parts are no cap of the card's rise.
fn takes_a_share(backend: &str) -> bool {
    backend
        .parse::<crate::backend_kind::BackendKind>()
        .is_ok_and(|kind| {
            matches!(
                kind.capabilities().fit,
                crate::backend_kind::fit_rules::FitRule::Share(_)
            )
        })
}

/// What the board sample says for one point of the telemetry ring: the utilisation, the power and
/// the running energy counter. A sample that is not a board — the pending one, a board that could
/// not be read — says nothing, and each field stays the `null` the ring writes for an unknown.
pub(super) fn gpu_point(gpu: &GpuDto) -> GpuPoint {
    GpuPoint {
        util: gpu.gpu_utilization_pct(),
        power_w: gpu.power_draw_w(),
        energy_mj: gpu.energy_mj(),
    }
}

/// The launch whose last request an electricity checkpoint saves.
#[derive(Clone, Copy)]
pub(super) struct CheckpointTarget<'a> {
    pub(super) backend: Option<BackendKind>,
    pub(super) port: Option<Port>,
    pub(super) snapshot: &'a crate::performance::PerformanceSnapshot,
    pub(super) history: &'a ModelHistory,
}

impl ControlPlane {
    pub(super) fn observe_backend(
        &self,
        supervisor: &Arc<Mutex<Supervisor>>,
        gpu: &GpuCollector,
        probe: &ContextProbeManager,
    ) {
        // The scope of the mapping reading, taken before the board is asked: the artifact of the
        // row of the model that runs, and the directory it stands in.
        let files = self.model_files(supervisor);
        self.observe_with_gpu(
            supervisor,
            probe,
            Sensors {
                sample_gpu: move |model, approval| {
                    gpu.snapshot_dto(model, approval, files.as_ref())
                },
                read_energy_mj: crate::gpu::answer_energy_mj,
                fetch_slots: crate::backend_http::fetch_body,
            },
        );
    }

    /// The files of the model that runs, as the published list names them: `None` for a daemon with
    /// no model, for a remote row that names no artifact, and for a board naming a process the list
    /// has no row for. The scope is the row's own path, so the disk figure and the row's file size
    /// are said of the same files.
    pub(super) fn model_files(&self, supervisor: &Arc<Mutex<Supervisor>>) -> Option<ModelFiles> {
        let key = supervisor.try_lock_recover()?.current_model_key()?;
        ModelFiles::of_artifact(Path::new(&self.artifact_of(&key)?))
    }

    /// The artifact path the published model list carries for `key` — the row the person sees, not a
    /// second read of the catalog. The read guard is given back before the path leaves, so no lock is
    /// held across the board's reads (rule 2).
    fn artifact_of(&self, key: &str) -> Option<String> {
        let published = self.published.read_recover();
        published
            .models
            .models
            .iter()
            .find(|row| row.key == key)
            .and_then(|row| row.local_path.clone())
    }

    pub(super) fn observe_with_gpu(
        &self,
        supervisor: &Arc<Mutex<Supervisor>>,
        probe: &ContextProbeManager,
        sensors: Sensors<
            impl FnOnce(Option<Pid>, Option<Pid>) -> GpuDto,
            impl FnOnce() -> Option<u64>,
            impl FnOnce(Port, &'static str) -> Result<String, HttpError>,
        >,
    ) {
        self.publish_probe(probe);
        let process = {
            let Some(guard) = supervisor.try_lock_recover() else {
                return;
            };
            ObservedProcess::of(&guard)
        };
        self.host_cpu
            .lock_recover()
            .observe(process.generation, Instant::now());
        let mut reads = self.read_backend(&process, sensors);
        let host = (self.host_memory)();
        let Some(mut guard) = supervisor.try_lock_recover() else {
            return;
        };
        if !process.still_runs_in(&guard) {
            return;
        }
        let model_history = guard.performance.model_history();
        let recorded_peak = note_peak_vram(&process, &reads, &model_history);
        let mut published = self.published.write_recover();
        if !process.is_published(&published) {
            return;
        }
        attribute_share(
            &mut guard,
            &published,
            &process,
            &mut reads.gpu,
            host.used_mib,
        );
        let slot_speeds = self.track_requests(&mut published, &process, &reads);
        self.follow_request_history(&published, process.generation);
        self.account_energy(&mut published, &process, &reads, &model_history);
        self.follow_telemetry_history(&published, &process, &reads, slot_speeds);
        publish_reads(
            &mut published,
            reads,
            recorded_peak,
            self.ram_total_bytes,
            host.commit_free_mib,
        );
        self.observed
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// The reads of one pass. Only a loading model has I/O progress to report; it is read once
    /// per observation, before any lock is taken.
    fn read_backend(
        &self,
        process: &ObservedProcess,
        sensors: Sensors<
            impl FnOnce(Option<Pid>, Option<Pid>) -> GpuDto,
            impl FnOnce() -> Option<u64>,
            impl FnOnce(Port, &'static str) -> Result<String, HttpError>,
        >,
    ) -> BackendReads {
        let Sensors {
            sample_gpu,
            read_energy_mj,
            fetch_slots,
        } = sensors;
        let (slots, slots_error) = read_slots_of(process.backend, process.port, fetch_slots);
        let slots_sampled_at_ms = crate::clock::unix_ms();
        // Both running energy counters, read together while the slot sample is fresh: a request
        // of a second is timed against them, and the board's own sample may be a second old.
        let gpu_energy_mj = process.generation.and_then(|_| read_energy_mj());
        let (cpu_energy_j, cpu_epoch) = process.generation.map_or((None, None), |launch| {
            self.host_cpu.lock_recover().pricing_energy(launch)
        });
        let energy_read_at_ms = crate::clock::unix_ms();
        let mut gpu = sample_gpu(process.pids.0, process.pids.1);
        mark_borrowers(&mut gpu, &process.lease_owners);
        let loading = self.published.read_recover().status.weights_are_loading();
        let read_bytes = process
            .pids
            .0
            .filter(|_| loading)
            .and_then(crate::platform::process::io_read_bytes);
        let read_bytes_per_s = process
            .pids
            .0
            .zip(read_bytes)
            .and_then(|(pid, bytes)| self.load_progress.lock_recover().sample(pid, bytes));
        BackendReads {
            slots,
            slots_error,
            // For no backend this is `false`, where the llama default made it `true`: it cannot
            // matter, since `track_requests` also needs `process.generation`, which is `None`
            // whenever there is no backend (the session and the backend leave together).
            has_slots_endpoint: crate::backends::current_slots_path(process.backend).is_some(),
            slots_sampled_at_ms,
            gpu_energy_mj,
            cpu_energy_j,
            cpu_epoch,
            energy_read_at_ms,
            price: self.energy.facts().price,
            gpu,
            loading,
            read_bytes,
            read_bytes_per_s,
        }
    }

    /// Feeds the slots to the request tracker and publishes the requests it has finished. Only
    /// a backend with a slots endpoint has requests to infer; a failed read leaves the running
    /// ones alone, as it lists no slot to end them. Returns the speeds the slots show now.
    fn track_requests(
        &self,
        published: &mut PublishedSnapshot,
        process: &ObservedProcess,
        reads: &BackendReads,
    ) -> Live {
        let Some(generation) = process.generation.filter(|_| reads.has_slots_endpoint) else {
            return Live::default();
        };
        let mut tracker = self.llama_requests.lock_recover();
        tracker.observe(generation, &reads.slots, reads.slots_sampled_at_ms);
        set_recent_requests(&mut published.telemetry, &tracker.recent(generation));
        tracker.live()
    }

    /// Feeds the requests of the published telemetry into the ledger of the launch's finished
    /// requests: one record is kept once, and a range over more than the last few requests reads
    /// generation speeds out of it. Both sources pass here — the requests a backend reports of its
    /// own, and the ones the plane inferred from the slots. The list itself leaves on its own read
    /// (`GET /telemetry/requests`), so a cheap dashboard poll never carries it.
    fn follow_request_history(
        &self,
        published: &PublishedSnapshot,
        generation: Option<Generation>,
    ) {
        self.request_history
            .lock_recover()
            .observe(generation, &published.telemetry);
    }

    /// What the board and the package used while requests were in flight, and no other time.
    fn account_energy(
        &self,
        published: &mut PublishedSnapshot,
        process: &ObservedProcess,
        reads: &BackendReads,
        history: &ModelHistory,
    ) {
        let mut active = self.active_energy.lock_recover();
        active.sample_with_cpu_epoch(
            process.generation,
            Reading {
                t_ms: reads.energy_read_at_ms,
                gpu_mj: reads.gpu_energy_mj,
                cpu_j: reads.cpu_energy_j,
                cpu_epoch: reads.cpu_epoch,
            },
        );
        let Some(generation) = process.generation else {
            return;
        };
        active.account(&Window::from_telemetry(
            process.backend,
            &published.telemetry,
        ));
        active.observe_requests(process.backend, &published.telemetry);
        // An engine with no output figures of its own: the port's count stands in.
        if let Some(model) = published.status.model.as_deref() {
            active.observe_gateway_output(model, &published.status.request_telemetry);
        }
        let result =
            history.observe_electricity(generation, &active.electricity(), reads.energy_read_at_ms);
        let telemetry = &mut published.telemetry;
        publish_electricity_session(telemetry, &active);
        ElectricityHistoryDto {
            electricity_history: history.active_electricity(),
            electricity_history_error: result.err().as_ref().map(HistoryErrorDto::from),
        }
        .apply_to(telemetry);
        // The rate and the cost follow the evidence just republished, at the price of this pass.
        super::energy::decorate_telemetry(telemetry, reads.price.as_ref());
    }

    /// One sample of the published telemetry into the ring; with nothing to sample yet, the old
    /// process's samples go.
    fn follow_telemetry_history(
        &self,
        published: &PublishedSnapshot,
        process: &ObservedProcess,
        reads: &BackendReads,
        slot_speeds: Live,
    ) {
        let mut history = self.telemetry_history.lock_recover();
        let Some(sample) = telemetry::decode(&published.telemetry) else {
            history.follow(process.generation);
            return;
        };
        // A backend's own live speed first; llama.cpp has none, so its slots' progress stands in.
        let live = sample.live.or(slot_speeds);
        let observed = Observed {
            totals: &sample.totals,
            gpu: gpu_point(&reads.gpu),
            live,
        };
        history.observe(process.generation, crate::clock::unix_ms(), observed);
    }

    /// A model transition drains backend records before retiring its profile. Take the final
    /// counter reading here too, so its last request is saved before another launch resets it.
    pub(super) fn checkpoint_electricity(
        &self,
        target: CheckpointTarget<'_>,
        read_energy: impl FnOnce() -> Option<u64>,
        fetch_slots: impl FnOnce(Port, &'static str) -> Result<String, HttpError>,
    ) -> Result<(), crate::electricity::CheckpointError> {
        let CheckpointTarget {
            backend,
            port,
            snapshot,
            history,
        } = target;
        let Some(generation) = snapshot.lifecycle_generation else {
            return Ok(());
        };
        let mut telemetry = to_value(snapshot);
        if let (Some(port), Some(path)) = (port, crate::backends::current_slots_path(backend))
            && let Ok(body) = fetch_slots(port, path)
            && let Ok(slots) = serde_json::from_str::<Value>(&body)
        {
            let mut tracker = self.llama_requests.lock_recover();
            tracker.observe(generation, &slots, crate::clock::unix_ms());
            set_recent_requests(&mut telemetry, &tracker.recent(generation));
        }
        let (cpu_j, cpu_epoch) = {
            let mut cpu = self.host_cpu.lock_recover();
            cpu.observe(Some(generation), Instant::now());
            cpu.pricing_energy(generation)
        };
        let gpu_mj = read_energy();
        let now_ms = crate::clock::unix_ms();
        let mut active = self.active_energy.lock_recover();
        let reading = Reading {
            t_ms: now_ms,
            gpu_mj,
            cpu_j,
            cpu_epoch,
        };
        active.sample_with_cpu_epoch(Some(generation), reading);
        active.account(&Window::from_telemetry(backend, &telemetry));
        active.observe_requests(backend, &telemetry);
        history.observe_electricity(generation, &active.electricity(), now_ms)?;
        Ok(())
    }
}

#[cfg(test)]
mod share_tests {
    use super::takes_a_share;

    /// vLLM holds its share of the card (0.9 by default) whatever its parts are: capping its rise at
    /// the parts read 21.0 GB as the model and 10.1 as other programs on a card it held 29 GB of.
    #[test]
    fn only_an_engine_that_takes_a_share_of_the_card_is_not_capped_by_its_parts() {
        assert!(takes_a_share("vllm"));
        for backend in [
            "llama-cpp",
            "strata",
            "freetoken",
            "edge0",
            "no-such-engine",
        ] {
            assert!(!takes_a_share(backend), "{backend}");
        }
    }
}
