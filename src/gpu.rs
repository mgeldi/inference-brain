//! The GPU as the daemon sees it: the telemetry sample behind `GET /gpu` and the `gpu` part of
//! `/dashboard`, and the questions the lifecycle asks around stopping a model.
//!
//! Sampling: `GpuCollector::snapshot_dto` returns the board's utilisation, memory, temperature and
//! power as the `protocol` DTO, and `snapshot_json` the text of it; with NVML the sample also has
//! clocks, throttle reasons and the processes holding device memory. NVML
//! (`platform::gpu::nvml`) is tried first on Unix and `nvidia-smi` second (`collect_with`). Windows
//! always uses the bounded helper to isolate driver faults from the daemon. A sample up to
//! one second old is served again, and the collector holds its lock across a collection so that
//! concurrent callers wait for one read. When neither source answers the result is an "unavailable"
//! DTO, not an error.
//!
//! Memory: `free_mib`, `compute_apps` and `family_gpu_mib` run `nvidia-smi` with a longer budget
//! (`PATIENT_TIMEOUT`): a timeout would read as "nothing is held" while the driver tears a
//! context down. What a model holds is what its whole family holds (`in_model_family`): its
//! process group and every descendant, because a backend's workers may sit in groups of their own.
//! A process of the family that is listed with no figure (`[N/A]`, WDDM) makes that holding
//! unknown (`family_holding`), never zero.
//! `wait_for_memory_return` blocks until a stopped model's memory has come back (its comment says
//! why) and never fails a switch. Every `nvidia-smi` run is one budget for queue, fork and run
//! (`run_helper_with_spawner`) on the platform's bounded runner. The board also answers where the
//! model's processes hold their memory in the machine: `model_rss_mib` is not the driver's figure
//! but the kernel's, read for the pid the board names
//! (`platform::machine::backend_resident_mib`), and computed again for every answer as the
//! device-memory attribution is. Beside it, `model_mapped_mib` and `model_disk_only_mib` say how
//! much of the model's own files the backend has mapped, and how much of that stands on the disk
//! and is read when the engine touches it: read of `smaps` at most every `MAPPING_TTL`, because the
//! kernel's walk of a 78 GiB mapping is the dearest read this document asks for and the figure
//! moves on the scale of minutes.
//!
//! Locks: `cached` is held across a collection, so that concurrent callers wait for one
//! `nvidia-smi`. The mapping lock is taken and given back on its own: never under `cached`, and
//! never across the read of `smaps` (rule 2).

use crate::platform::gpu::nvml::{self, NvmlSample};
use crate::platform::host::{CardMemory, GpuError, GpuProbe};
use crate::platform::machine::ModelFiles;
use crate::platform::process::{OwnedProcess, output_too_large};
use crate::protocol::gpu::{GpuBoardDto, GpuDto, GpuProcessDto, GpuUnavailableDto};
use crate::protocol::to_json;
use crate::sync::LockExt;
use crate::units::{Mib, Pid, saturating_u32};
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct GpuRow {
    index: u32,
    name: String,
    gpu_utilization_pct: u32,
    memory_utilization_pct: u32,
    memory_total_mib: u32,
    memory_used_mib: u32,
    memory_free_mib: u32,
    temperature_c: u32,
    power_draw_w: f64,
    power_limit_w: f64,
    // Optional driver metrics; older nvidia-smi versions may omit clocks and throttle reasons.
    graphics_clock_mhz: Option<u32>,
    memory_clock_mhz: Option<u32>,
    throttle_mask: Option<u64>,
    energy_mj: Option<u64>,
}

#[derive(Clone)]
struct ProcessRow {
    pid: Pid,
    used_memory_mib: u32,
}

/// Where a sample came from. Only NVML sees graphics clients as well as compute ones, so only
/// its samples publish a `processes` list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SampleSource {
    Nvml,
    NvidiaSmi,
}

#[derive(Clone)]
struct GpuSample {
    gpu: GpuRow,
    apps: Vec<ProcessRow>,
    source: SampleSource,
}

impl From<NvmlSample> for GpuSample {
    fn from(sample: NvmlSample) -> Self {
        let mib = |value: Mib| saturating_u32(value.get());
        Self {
            gpu: GpuRow {
                index: sample.index,
                name: sample.name,
                gpu_utilization_pct: sample.gpu_util,
                memory_utilization_pct: sample.mem_util,
                memory_total_mib: mib(sample.mem_total_mib),
                memory_used_mib: mib(sample.mem_used_mib),
                memory_free_mib: mib(sample.mem_free_mib),
                temperature_c: sample.temperature_c,
                power_draw_w: sample.power_draw_w,
                power_limit_w: sample.power_limit_w,
                graphics_clock_mhz: sample.graphics_clock_mhz,
                memory_clock_mhz: sample.memory_clock_mhz,
                throttle_mask: sample.throttle_mask,
                energy_mj: sample.energy_mj,
            },
            apps: sample
                .processes
                .into_iter()
                .map(|(pid, used)| ProcessRow {
                    pid,
                    used_memory_mib: mib(used),
                })
                .collect(),
            source: SampleSource::Nvml,
        }
    }
}

struct CachedGpuSnapshot {
    collected_at: Instant,
    sample: GpuSample,
}

/// The most a reading of the model's mapped files is served again: the kernel's walk of a 78 GiB
/// mapping is the dearest read this document asks for, and a model's mapping does not move while it
/// runs. The resident system memory (`model_rss_mib`) is read for every answer; this one is not, and
/// `docs/control-api.md` says so beside the two keys.
const MAPPING_TTL: Duration = Duration::from_secs(5);

/// The two figures of the model's mapped files, in MiB, as the document writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModelMappingMib {
    /// `model_mapped_mib`: the size of the model's files the backend has mapped.
    mapped: u32,
    /// `model_disk_only_mib`: what of that is not in RAM now, and is read from the disk when the
    /// engine touches it.
    disk_only: u32,
}

/// What one mapping reading is about: the model's process and the files of its row. The reading is
/// the answer for that model, never for the next one the board names.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MappingKey {
    pid: Pid,
    files: ModelFiles,
}

/// One mapping reading, with the moment it was taken.
struct CachedMapping {
    taken_at: Instant,
    key: MappingKey,
    figures: ModelMappingMib,
}

/// The cached reading, when it is of the same model and no older than [`MAPPING_TTL`]. The age is
/// measured from `at`, so a test states the moment it asks at.
fn fresh_mapping(
    cached: &Option<CachedMapping>,
    key: &MappingKey,
    at: Instant,
) -> Option<ModelMappingMib> {
    let cached = cached.as_ref()?;
    let age = at.checked_duration_since(cached.taken_at)?;
    (cached.key == *key && age <= MAPPING_TTL).then_some(cached.figures)
}

pub(crate) struct GpuCollector {
    cached: Mutex<Option<CachedGpuSnapshot>>,
    /// The mapping reading of the model's files, at most [`MAPPING_TTL`] old. A lock of its own,
    /// never taken under `cached` and never across the read of `smaps` (see the module header).
    mapping: Mutex<Option<CachedMapping>>,
}

impl GpuCollector {
    pub(crate) fn new() -> Self {
        Self {
            cached: Mutex::new(None),
            mapping: Mutex::new(None),
        }
    }

    /// The board as the collector last sampled it, with the memory of `model_pid` and
    /// `approval_pid` attributed and the model's mapped files (`files`) read beside them: the
    /// cached sample when it is under a second old (and its `cached` key says so), a new collection
    /// otherwise.
    pub(crate) fn snapshot_dto(
        &self,
        model_pid: Option<Pid>,
        approval_pid: Option<Pid>,
        files: Option<&ModelFiles>,
    ) -> GpuDto {
        let mapping = self.mapping_figures(model_pid, files);
        // Hold the lock across collection so concurrent callers wait for one
        // nvidia-smi run and then reuse its cached sample.
        let mut cached = self.cached.lock_recover();
        if let Some(sample) = fresh_cached_dto(&cached, model_pid, approval_pid, mapping) {
            return sample;
        }

        match collect_sample() {
            Ok(sample) => {
                let dto = sample_dto(&sample, model_pid, approval_pid, false, mapping);
                *cached = Some(CachedGpuSnapshot {
                    collected_at: Instant::now(),
                    sample,
                });
                dto
            }
            Err(error) => unavailable_dto(&error.to_string()),
        }
    }

    /// The two figures of the model's mapped files, read at most every [`MAPPING_TTL`]: a reading of
    /// the same model that is fresh is served again, and a new one is read with no lock held and put
    /// in after. `None` — a `null` in the document — for a board with no model, for a row that names
    /// no artifact, and for a host that cannot say: no `smaps`, no permission, a system that is not
    /// Linux. Never a guess and never a part of a reading.
    fn mapping_figures(
        &self,
        pid: Option<Pid>,
        files: Option<&ModelFiles>,
    ) -> Option<ModelMappingMib> {
        let key = MappingKey {
            pid: pid?,
            files: files?.clone(),
        };
        let hit = {
            let cached = self.mapping.lock_recover();
            fresh_mapping(&cached, &key, Instant::now())
        };
        if hit.is_some() {
            return hit;
        }
        let read = crate::platform::machine::backend_model_mapping(key.pid, &key.files)?;
        let figures = ModelMappingMib {
            mapped: saturating_u32(read.mapped.get()),
            disk_only: saturating_u32(read.disk_only.get()),
        };
        *self.mapping.lock_recover() = Some(CachedMapping {
            taken_at: Instant::now(),
            key,
            figures,
        });
        Some(figures)
    }

    /// [`Self::snapshot_dto`] as the text `GET /gpu` serves.
    pub(crate) fn snapshot_json(
        &self,
        model_pid: Option<Pid>,
        approval_pid: Option<Pid>,
        files: Option<&ModelFiles>,
    ) -> String {
        to_json(&self.snapshot_dto(model_pid, approval_pid, files))
    }
}

/// The board's running energy counter, read now. `snapshot_json` serves a sample up to a
/// second old, too coarse to time a request of a second against. `None` without NVML.
pub(crate) fn energy_mj() -> Option<u64> {
    nvml::handle()?.energy_mj()
}

/// The counter a model's answers are timed against: [`energy_mj`], and on Windows, which has no
/// NVML path at all, one bounded `nvidia-smi` read of it. Without it no answer of a model was ever
/// measured there and the energy page had no average per model (WIN-145). Only the reads of a
/// running model ask for it; the ledger's second-by-second meter keeps [`energy_mj`] and works the
/// board out of its power where there is no counter, so an idle daemon spawns nothing more.
pub(crate) fn answer_energy_mj() -> Option<u64> {
    if !cfg!(windows) || nvml::handle().is_some() {
        return energy_mj();
    }
    // A driver that refused the counter in the board query is not asked for it again.
    if !energy_counter_known() {
        return None;
    }
    let answer = run_nvidia_smi(&[
        "--query-gpu=total_energy_consumption",
        "--format=csv,noheader,nounits",
    ]);
    if matches!(answer, Err(GpuError::Failed(_))) {
        BOARD_QUERY.fetch_max(1, Ordering::Relaxed);
    }
    answer.ok()?.lines().next()?.trim().parse().ok()
}

/// The cached sample, while it is under a second old. The memory attribution is computed again
/// for it, as for a fresh one.
fn fresh_cached_dto(
    cached: &Option<CachedGpuSnapshot>,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    mapping: Option<ModelMappingMib>,
) -> Option<GpuDto> {
    let cached = cached.as_ref()?;
    (cached.collected_at.elapsed() < Duration::from_secs(1))
        .then(|| sample_dto(&cached.sample, model_pid, approval_pid, true, mapping))
}

/// NVML when it is available and answers, the nvidia-smi spawns otherwise.
fn collect_sample() -> Result<GpuSample, GpuError> {
    collect_with(
        || nvml::handle().ok_or(GpuError::NvmlUnavailable)?.sample(),
        collect_sample_with_nvidia_smi,
    )
}

fn collect_with(
    nvml_sample: impl FnOnce() -> Result<NvmlSample, GpuError>,
    nvidia_smi_sample: impl FnOnce() -> Result<GpuSample, GpuError>,
) -> Result<GpuSample, GpuError> {
    // A failing NVML read (a lost GPU, a driver reload) is not worth reporting on its own:
    // nvidia-smi is asked next and its error, if any, is the one the caller sees.
    match nvml_sample() {
        Ok(sample) => Ok(sample.into()),
        Err(_) => nvidia_smi_sample(),
    }
}

/// The board through `nvidia-smi`, the path of every Windows PC (no NVML there). The full query
/// ends with the running energy counter (`total_energy_consumption`, mJ since the driver loaded),
/// which NVML gives the Linux path: without it no answer of a model is measured. A driver refuses a
/// whole query for one field it does not know (621.14 knows the clocks and not the counter), so the
/// queries are asked from the fullest down and the first that answers is kept for the process:
/// each field a driver lacks costs that field alone, and a sample spawns one board query.
fn collect_sample_with_nvidia_smi() -> Result<GpuSample, GpuError> {
    let gpu = board_query()?;
    let apps = run_nvidia_smi(&[
        "--query-compute-apps=pid,used_gpu_memory",
        "--format=csv,noheader,nounits",
    ])?;
    sample_from_outputs(Ok(gpu), Ok(apps))
}

/// The board queries, fullest first: with the energy counter, without it, and the fields every
/// driver knows. A row of the shorter ones leaves the missing columns unknown.
const BOARD_QUERIES: [&str; 3] = [
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit,clocks.current.graphics,clocks.current.memory,clocks_event_reasons.active,total_energy_consumption",
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit,clocks.current.graphics,clocks.current.memory,clocks_event_reasons.active",
    "--query-gpu=index,name,utilization.gpu,utilization.memory,memory.total,memory.used,memory.free,temperature.gpu,power.draw,power.limit",
];

/// The first of [`BOARD_QUERIES`] this process's driver answered; the fullest until one is refused.
static BOARD_QUERY: AtomicUsize = AtomicUsize::new(0);

/// The board's line, asked with the fullest query the driver answers. A refusal (an exit status:
/// an unknown field) moves to the next query for good; a timeout or a missing program is the
/// caller's error.
fn board_query() -> Result<String, GpuError> {
    board_query_with(&BOARD_QUERY, |query| {
        run_nvidia_smi(&[query, "--format=csv,noheader,nounits"])
    })
}

/// [`board_query`] on the level `kept` and the runner `ask`, which a test names.
fn board_query_with(
    kept: &AtomicUsize,
    mut ask: impl FnMut(&str) -> Result<String, GpuError>,
) -> Result<String, GpuError> {
    loop {
        let level = kept.load(Ordering::Relaxed).min(BOARD_QUERIES.len() - 1);
        match ask(BOARD_QUERIES[level]) {
            Err(GpuError::Failed(_)) if level + 1 < BOARD_QUERIES.len() => {
                kept.store(level + 1, Ordering::Relaxed);
            }
            answer => return answer,
        }
    }
}

/// Whether the driver may know the energy counter: no board query without it has had to be asked.
fn energy_counter_known() -> bool {
    BOARD_QUERY.load(Ordering::Relaxed) == 0
}

#[cfg(test)]
thread_local! {
    static HOST_NVIDIA_SMI_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often the calling thread has asked the host's `nvidia-smi` for anything. A test whose
/// fixtures are meant to stub every GPU read compares it before and after: the count of one
/// thread cannot be moved by the tests running beside it.
#[cfg(all(test, unix))]
pub(crate) fn host_nvidia_smi_spawns() -> usize {
    HOST_NVIDIA_SMI_SPAWNS.with(std::cell::Cell::get)
}

fn run_nvidia_smi(args: &[&str]) -> Result<String, GpuError> {
    run_nvidia_smi_with_timeout(args, Duration::from_millis(1000))
}

/// `nvidia-smi` with a longer timeout, for the switch gate.
///
/// The 1s budget is right for telemetry, where a slow sample is better dropped than waited
/// on. It is wrong here: the driver is busy tearing down a multi-gigabyte context exactly
/// when this runs, and a timeout is indistinguishable from "nothing is held", which silently
/// disables the gate.
fn run_nvidia_smi_patient(args: &[&str]) -> Result<String, GpuError> {
    run_nvidia_smi_with_timeout(args, PATIENT_TIMEOUT)
}

/// The budget of an `nvidia-smi` call made while the driver may be busy tearing a context down.
const PATIENT_TIMEOUT: Duration = Duration::from_millis(4000);

fn run_nvidia_smi_with_timeout(args: &[&str], timeout: Duration) -> Result<String, GpuError> {
    run_nvidia_smi_at(OsStr::new("nvidia-smi"), args, timeout)
}

/// How long the one look at the installed cards may take. A driver that has not been asked
/// since boot needs seconds to answer; past this the host reports no cards.
const INVENTORY_TIMEOUT: Duration = Duration::from_secs(10);

/// The query of the inventory: name, total memory in MiB, driver version and compute capability.
const INVENTORY_QUERY: &str = "--query-gpu=name,memory.total,driver_version,compute_cap";

/// The query for a driver that does not know `compute_cap`: it refuses the whole line with an
/// error, so the inventory asks again without the column.
const INVENTORY_QUERY_WITHOUT_CAPABILITY: &str = "--query-gpu=name,memory.total,driver_version";

/// The cards the `nvidia-smi` at `program` lists, as its `csv,noheader,nounits` text with the
/// name, total memory in MiB, driver version and compute capability of each: for the one-time
/// inventory of the host, which names the executable it found. Bounded like every other
/// `nvidia-smi` call.
///
/// A driver that has no `compute_cap` column fails the query; that one failure (an exit status,
/// not a timeout or a missing program) is answered by the same query without the column, whose
/// rows are one column shorter. The reader of the rows takes a missing column as not stated. Each
/// question has its own `INVENTORY_TIMEOUT`, so the call takes twice that at most, and a refused
/// field answers at once.
pub(crate) fn inventory_csv(program: &Path) -> Result<String, GpuError> {
    let ask = |query: &str| {
        run_nvidia_smi_at(
            program.as_os_str(),
            &[query, "--format=csv,noheader,nounits"],
            INVENTORY_TIMEOUT,
        )
    };
    match ask(INVENTORY_QUERY) {
        Err(GpuError::Failed(_)) => ask(INVENTORY_QUERY_WITHOUT_CAPABILITY),
        answer => answer,
    }
}

fn run_nvidia_smi_at(
    program: &OsStr,
    args: &[&str],
    timeout: Duration,
) -> Result<String, GpuError> {
    static PENDING: Mutex<Option<OwnedProcess>> = Mutex::new(None);
    #[cfg(test)]
    HOST_NVIDIA_SMI_SPAWNS.with(|spawns| spawns.set(spawns.get() + 1));
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    run_helper_with_timeout(command, timeout, &PENDING)
}

fn run_helper_with_timeout(
    command: Command,
    timeout: Duration,
    pending: &Mutex<Option<OwnedProcess>>,
) -> Result<String, GpuError> {
    run_helper_with_spawner(command, timeout, pending, |command, deadline| {
        crate::process_lifecycle::spawn_backend_before(command, None, deadline)
    })
}

/// [`run_helper_with_timeout`] with the spawn named. `spawn` forks the helper and has to give
/// up at the deadline it is handed, because queueing and the fork share the helper's budget. The
/// helper then runs under the platform's bounded runner
/// (`OwnedProcess::wait_with_output_within`), which collects its output up to 1 MiB a stream and
/// kills its group at the deadline.
fn run_helper_with_spawner(
    command: Command,
    timeout: Duration,
    pending: &Mutex<Option<OwnedProcess>>,
    spawn: impl FnOnce(Command, Instant) -> std::io::Result<std::process::Child>,
) -> Result<String, GpuError> {
    // Queue admission, fork/exec and the run consume one total budget.
    let budget = Budget::new(timeout);
    let mut pending = take_pending(pending, budget)?;
    let mut process = OwnedProcess::adopt(spawn_helper(command, budget, spawn)?);
    let result = process
        .wait_with_output_within(&[], budget.remaining())
        .map_err(|error| budget.run_error(error))
        .and_then(|output| helper_result(output.status, output.stdout, &output.stderr));
    if !matches!(process.try_wait(), Ok(Some(_))) {
        // The runner killed it but its exit did not come within the runner's short look (it can
        // outlive SIGKILL in uninterruptible sleep). Future calls reap it non-blockingly before
        // allowing a new helper.
        *pending = Some(process);
    }
    result
}

/// The one total time a helper run may take.
#[derive(Clone, Copy)]
struct Budget {
    deadline: Instant,
    timeout: Duration,
}

impl Budget {
    fn new(timeout: Duration) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            timeout,
        }
    }

    fn timed_out(self) -> GpuError {
        GpuError::TimedOut {
            timeout: self.timeout,
        }
    }

    /// What is left of the budget.
    fn remaining(self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// An error once the budget is spent.
    fn check(self) -> Result<(), GpuError> {
        if self.remaining().is_zero() {
            Err(self.timed_out())
        } else {
            Ok(())
        }
    }

    /// A short sleep, within the budget; an error when none is left.
    fn pause(self) -> Result<(), GpuError> {
        let remaining = self.remaining();
        if remaining.is_zero() {
            return Err(self.timed_out());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
        Ok(())
    }

    /// What the runner's failure means for the caller of the helper.
    fn run_error(self, error: std::io::Error) -> GpuError {
        if error.kind() == std::io::ErrorKind::TimedOut {
            self.timed_out()
        } else if output_too_large(&error) {
            GpuError::ResponseTooLarge
        } else {
            GpuError::Wait(error)
        }
    }
}

/// Takes the slot that holds the helper the last call had to abandon, and reaps that helper.
/// Short telemetry contention must not disable the memory release gate, so the lock is waited
/// for within the budget; at most one killed helper is retained until it can be reaped.
fn take_pending(
    pending: &Mutex<Option<OwnedProcess>>,
    budget: Budget,
) -> Result<std::sync::MutexGuard<'_, Option<OwnedProcess>>, GpuError> {
    let mut pending = loop {
        budget.check()?;
        match pending.try_lock_recover() {
            Some(guard) => break guard,
            None => budget.pause()?,
        }
    };
    while let Some(process) = pending.as_mut() {
        match process.try_wait() {
            Ok(Some(_)) => *pending = None,
            Ok(None) => budget.pause()?,
            Err(error) => return Err(GpuError::ReapPrevious(error)),
        }
    }
    Ok(pending)
}

/// Forks the helper with both output streams piped, in a process group of its own.
fn spawn_helper(
    mut command: Command,
    budget: Budget,
    spawn: impl FnOnce(Command, Instant) -> std::io::Result<std::process::Child>,
) -> Result<std::process::Child, GpuError> {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;

    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    spawn(command, budget.deadline).map_err(|error| {
        if error.kind() == std::io::ErrorKind::TimedOut {
            budget.timed_out()
        } else {
            GpuError::Spawn(error)
        }
    })
}

/// What a helper that has exited made: its output, or, when it failed, what it said on stderr.
fn helper_result(
    status: std::process::ExitStatus,
    output: Vec<u8>,
    errors: &[u8],
) -> Result<String, GpuError> {
    if status.success() {
        String::from_utf8(output).map_err(GpuError::Utf8)
    } else {
        Err(GpuError::Failed(
            String::from_utf8_lossy(errors).trim().to_string(),
        ))
    }
}

#[cfg(all(test, unix))]
fn snapshot_dto_from_outputs(
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    gpu_output: Result<String, GpuError>,
    apps_output: Result<String, GpuError>,
) -> GpuDto {
    match sample_from_outputs(gpu_output, apps_output) {
        Ok(sample) => sample_dto(&sample, model_pid, approval_pid, false, None),
        Err(error) => unavailable_dto(&error.to_string()),
    }
}

#[cfg(all(test, unix))]
fn snapshot_json_from_outputs(
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    gpu_output: Result<String, GpuError>,
    apps_output: Result<String, GpuError>,
) -> String {
    to_json(&snapshot_dto_from_outputs(
        model_pid,
        approval_pid,
        gpu_output,
        apps_output,
    ))
}

fn sample_from_outputs(
    gpu_output: Result<String, GpuError>,
    apps_output: Result<String, GpuError>,
) -> Result<GpuSample, GpuError> {
    let gpu_output = gpu_output?;
    let gpu = parse_gpu_sample(&gpu_output)?;
    let apps_output = apps_output?;
    Ok(GpuSample {
        gpu,
        apps: parse_process_rows(&apps_output),
        source: SampleSource::NvidiaSmi,
    })
}

fn sample_dto(
    sample: &GpuSample,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    cached: bool,
    mapping: Option<ModelMappingMib>,
) -> GpuDto {
    let gpu = &sample.gpu;
    let apps = &sample.apps;
    GpuDto::Board(Box::new(GpuBoardDto {
        available: true,
        cached,
        index: gpu.index,
        name: gpu.name.clone(),
        gpu_utilization_pct: gpu.gpu_utilization_pct,
        memory_utilization_pct: gpu.memory_utilization_pct,
        memory_total_mib: gpu.memory_total_mib,
        memory_used_mib: gpu.memory_used_mib,
        memory_free_mib: gpu.memory_free_mib,
        temperature_c: gpu.temperature_c,
        power_draw_w: gpu.power_draw_w,
        power_limit_w: gpu.power_limit_w,
        model_pid,
        model_memory_mib: memory_for_pid(apps, model_pid),
        model_rss_mib: model_rss_mib(model_pid),
        model_mapped_mib: mapping.map(|read| read.mapped),
        model_disk_only_mib: mapping.map(|read| read.disk_only),
        approval_pid,
        approval_memory_mib: memory_for_pid(apps, approval_pid),
        graphics_clock_mhz: gpu.graphics_clock_mhz,
        memory_clock_mhz: gpu.memory_clock_mhz,
        throttle: gpu.throttle_mask.map(nvml::throttle_reasons),
        energy_mj: gpu.energy_mj,
        processes: (sample.source == SampleSource::Nvml).then(|| processes_dto(apps, model_pid)),
    }))
}

/// What the model's processes hold in system memory, for the `model_rss_mib` key: read of the
/// kernel beside the device memory the board reports, and `None` (a `null` in the document) when
/// there is no model on the board or the host cannot say. Computed again for a cached sample, as
/// the device-memory attribution is: the reading is the moment's, the board's is a second old.
fn model_rss_mib(model_pid: Option<Pid>) -> Option<u32> {
    crate::platform::machine::backend_resident_mib(model_pid?).map(|mib| saturating_u32(mib.get()))
}

/// Every process holding device memory, largest first, for the `processes` key.
fn processes_dto(rows: &[ProcessRow], model_pid: Option<Pid>) -> Vec<GpuProcessDto> {
    let mut rows: Vec<&ProcessRow> = rows.iter().collect();
    rows.sort_by_key(|row| (std::cmp::Reverse(row.used_memory_mib), row.pid));
    rows.into_iter()
        .map(|row| GpuProcessDto {
            pid: row.pid,
            name: process_name(row.pid),
            used_mib: row.used_memory_mib,
            is_model: model_pid.is_some_and(|root| in_model_family(row.pid, root)),
            lease_holder: None,
        })
        .collect()
}

/// The name of `pid`, or `?` when it is gone or unreadable.
fn process_name(pid: Pid) -> String {
    crate::platform::process::name(pid).unwrap_or_else(|| "?".to_string())
}

/// The board of an NVML `sample` as the control plane serves it, with every key an NVML board can
/// report. A test that needs the shape of an available board has no GPU to ask, and no model whose
/// files the kernel could name: the two mapping keys stand `null`, as they do for a board the
/// collector has no scope to read.
#[cfg(all(test, unix))]
pub(crate) fn nvml_snapshot_dto(
    sample: NvmlSample,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
) -> GpuDto {
    sample_dto(&sample.into(), model_pid, approval_pid, false, None)
}

fn unavailable_dto(error: &str) -> GpuDto {
    GpuDto::Unavailable(GpuUnavailableDto::new(error))
}

fn parse_gpu_sample(output: &str) -> Result<GpuRow, GpuError> {
    let mut lines = output.lines().filter(|line| !line.trim().is_empty());
    let Some(line) = lines.next() else {
        return Err(GpuError::NoRows);
    };
    parse_gpu_row(line).ok_or(GpuError::MalformedRow)
}

fn parse_gpu_row(line: &str) -> Option<GpuRow> {
    let cols = split_csv_row(line);
    if cols.len() < 10 {
        return None;
    }
    Some(GpuRow {
        index: parse_u32(cols[0])?,
        name: cols[1].to_string(),
        gpu_utilization_pct: parse_u32(cols[2])?,
        memory_utilization_pct: parse_u32(cols[3])?,
        memory_total_mib: parse_u32(cols[4])?,
        memory_used_mib: parse_u32(cols[5])?,
        memory_free_mib: parse_u32(cols[6])?,
        temperature_c: temperature_c(cols[7])?,
        power_draw_w: parse_f64(cols[8])?,
        power_limit_w: parse_f64(cols[9])?,
        graphics_clock_mhz: cols.get(10).and_then(|value| parse_u32(value)),
        memory_clock_mhz: cols.get(11).and_then(|value| parse_u32(value)),
        throttle_mask: cols
            .get(12)
            .and_then(|value| u64::from_str_radix(value.trim_start_matches("0x"), 16).ok()),
        energy_mj: cols
            .get(13)
            .and_then(|value| value.trim().parse::<u64>().ok()),
    })
}

fn parse_process_rows(output: &str) -> Vec<ProcessRow> {
    output
        .lines()
        .filter_map(|line| {
            let cols = split_csv_row(line);
            if cols.len() < 2 {
                return None;
            }
            Some(ProcessRow {
                pid: Pid::from(parse_u32(cols[0])?),
                used_memory_mib: parse_u32(cols[1])?,
            })
        })
        .collect()
}

fn split_csv_row(row: &str) -> Vec<&str> {
    row.split(',').map(str::trim).collect()
}

fn parse_u32(value: &str) -> Option<u32> {
    value.parse().ok()
}

/// Recent Windows drivers report fractional Celsius; the existing telemetry contract uses whole degrees.
fn temperature_c(value: &str) -> Option<u32> {
    let degrees = value.parse::<f64>().ok()?;
    if !degrees.is_finite() || degrees < 0.0 {
        return None;
    }
    format!("{degrees:.0}").parse().ok()
}

fn parse_f64(value: &str) -> Option<f64> {
    value.parse().ok()
}

/// Device memory of `pid` and of everything it started, `None` when none of them holds any.
///
/// The model's own PID is often not the holder: a backend serves from a scheduler or worker
/// subprocess, so the allocation belongs to a child, in the process group of the model or in one
/// of its own (see [`in_model_family`]). What the model holds is what all of them hold.
fn memory_for_pid(rows: &[ProcessRow], pid: Option<Pid>) -> Option<u32> {
    let pid = pid?;
    memory_of(rows.iter().filter(|row| in_model_family(row.pid, pid)))
}

/// Sum of `members`' device memory; `None` for no rows at all, which is "unknown", not zero.
fn memory_of<'a>(members: impl Iterator<Item = &'a ProcessRow>) -> Option<u32> {
    members
        .map(|row| row.used_memory_mib)
        .reduce(u32::saturating_add)
}

/// Whether `pid` is the model `root` itself or belongs to it: a member of the process group `root`
/// leads, or a descendant of it wherever its own group is. The first is not enough: Strata's
/// workers put themselves into process groups of their own, and the group alone sees none of their
/// device memory (`platform::process::in_family`).
fn in_model_family(pid: Pid, root: Pid) -> bool {
    crate::platform::process::in_family(pid, root)
}

/// Outcome of waiting for a stopped model's device memory to come back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GpuRelease {
    /// The stopped model held no device memory, so there was nothing to wait for.
    NothingHeld,
    /// The memory came back after this long.
    Returned(Duration),
    /// Still missing when the deadline expired; the caller proceeds anyway.
    TimedOut(Duration),
    /// The GPU could not be sampled; the caller must not block on it.
    Unavailable,
}

/// The `nvidia-smi` of the host: the program every measurement of the lifecycle asks.
const NVIDIA_SMI: &str = "nvidia-smi";

/// `(pid, used MiB)` for every process currently holding device memory, asked of the `nvidia-smi`
/// at `program`.
fn compute_apps(program: &OsStr) -> Result<Vec<(Pid, Option<Mib>)>, GpuError> {
    let out = run_nvidia_smi_at(
        program,
        &[
            "--query-compute-apps=pid,used_gpu_memory",
            "--format=csv,noheader,nounits",
        ],
        PATIENT_TIMEOUT,
    )?;
    Ok(parse_compute_apps(&out))
}

/// The compute processes `nvidia-smi` lists, each with its device memory, `None` where it gives no
/// figure (`[N/A]`: under WDDM the driver names the process and not its memory).
pub(crate) fn parse_compute_apps(text: &str) -> Vec<(Pid, Option<Mib>)> {
    text.lines()
        .filter_map(|line| {
            let (pid, used) = line.split_once(',')?;
            let pid = Pid::from(pid.trim().parse::<u32>().ok()?);
            Some((pid, used.trim().parse::<u64>().ok().map(Mib::from)))
        })
        .collect()
}

/// Free device memory in MiB.
pub(crate) fn free_mib() -> Result<Mib, GpuError> {
    free_mib_at(OsStr::new(NVIDIA_SMI))
}

/// [`free_mib`] asked of the `nvidia-smi` at `program`.
fn free_mib_at(program: &OsStr) -> Result<Mib, GpuError> {
    let out = run_nvidia_smi_at(
        program,
        &["--query-gpu=memory.free", "--format=csv,noheader,nounits"],
        PATIENT_TIMEOUT,
    )?;
    out.lines()
        .next()
        .and_then(|line| line.trim().parse::<u64>().ok())
        .map(Mib::from)
        .ok_or(GpuError::NoFreeValue)
}

/// Total and free device memory of the first card.
pub(crate) fn memory_mib() -> Result<CardMemory, GpuError> {
    let out = run_nvidia_smi_patient(&[
        "--query-gpu=memory.total,memory.free",
        "--format=csv,noheader,nounits",
    ])?;
    parse_card_memory(&out)
}

/// The first row of `nvidia-smi --query-gpu=memory.total,memory.free --format=csv,noheader,nounits`.
fn parse_card_memory(out: &str) -> Result<CardMemory, GpuError> {
    let row = out.lines().next().ok_or(GpuError::NoRows)?;
    let (total, free) = row
        .split_once(',')
        .and_then(|(total, free)| {
            Some((
                total.trim().parse::<u64>().ok()?,
                free.trim().parse::<u64>().ok()?,
            ))
        })
        .ok_or(GpuError::MalformedRow)?;
    Ok(CardMemory {
        total: Mib::from(total),
        free: Mib::from(free),
    })
}

/// Device memory held by the model `root` and everything it started, in MiB.
///
/// The model's own PID is often not the holder: FreeToken serves from a scheduler subprocess in
/// the model's group, and Strata from workers that put themselves into groups of their own, so
/// the allocation belongs to a descendant (see [`in_model_family`]).
fn family_gpu_mib(program: &OsStr, root: Pid) -> Result<Option<Mib>, GpuError> {
    Ok(family_holding(&compute_apps(program)?, root))
}

/// What the model `root` and its family hold, `None` when a process of the family is listed with
/// no figure: that holding is unknown, not zero. Read as zero, it made the start's memory check
/// judge a switch against the free memory alone, as if the running model stayed (WIN-106).
pub(crate) fn family_holding(listed: &[(Pid, Option<Mib>)], root: Pid) -> Option<Mib> {
    if listed
        .iter()
        .any(|(pid, used)| used.is_none() && in_model_family(*pid, root))
    {
        return None;
    }
    let apps: Vec<(Pid, Mib)> = listed
        .iter()
        .filter_map(|(pid, used)| used.map(|used| (*pid, used)))
        .collect();
    Some(held_by_family(&apps, root))
}

/// What the `apps` that belong to the model `root` hold together.
pub(crate) fn held_by_family(apps: &[(Pid, Mib)], root: Pid) -> Mib {
    Mib::from(
        apps.iter()
            .filter(|(pid, _)| in_model_family(*pid, root))
            .map(|(_, used)| used.get())
            .sum::<u64>(),
    )
}

/// The host's GPU, read through `nvidia-smi`: the `platform::host::GpuProbe` of a daemon.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SystemGpuProbe;

impl GpuProbe for SystemGpuProbe {
    fn free_mib(&self) -> Result<Mib, GpuError> {
        free_mib()
    }

    fn memory_mib(&self) -> Result<CardMemory, GpuError> {
        memory_mib()
    }

    fn release_sample(&self, pid: Pid) -> Option<(Mib, Mib)> {
        release_sample_at(OsStr::new(NVIDIA_SMI), pid)
    }
}

/// The `(free, held)` MiB of the card and of the model `root` and its family, asked of the
/// `nvidia-smi` at `program`; `None` when either cannot be read.
fn release_sample_at(program: &OsStr, root: Pid) -> Option<(Mib, Mib)> {
    family_gpu_mib(program, root)
        .ok()
        .flatten()
        .zip(free_mib_at(program).ok())
        .map(|(held, free)| (free, held))
}

/// What a wait for a stopped model's device memory is waiting for: free memory to rise from
/// `baseline_free_mib` by roughly the `held_mib` the model held, checked every `poll` until
/// `deadline`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReleaseWait {
    pub(crate) baseline_free_mib: Mib,
    pub(crate) held_mib: Mib,
    pub(crate) deadline: Duration,
    pub(crate) poll: Duration,
}

/// Block until `held` MiB of device memory has come back, or `deadline` elapses.
///
/// Stopping a model and starting the next one are not the same instant, and the obvious
/// signals both lie. `terminate_child` reaps the process Inference Brain spawned, but for a
/// multi-process backend the allocation belongs to a subprocess; and that subprocess leaves
/// `nvidia-smi`'s process list **before** the driver reclaims its memory. Measured on this
/// box for a 22.8 GiB FreeToken: the holder was gone from the process list at t=0.03s while
/// free memory was unchanged, stayed flat for over a second, and only came back at t=3.3s.
///
/// So neither "the process is gone" nor "free memory stopped rising" is usable. What is
/// usable is the amount the outgoing model was holding, sampled before it was stopped: wait
/// for free memory to rise by approximately that much. That is self-calibrating — a small
/// model waits briefly, a large one waits longer — and needs no tuned threshold.
///
/// Two exits, because "90% came back" can legitimately never happen. The driver may keep
/// more than a tenth, or another process — a desktop compositor, a browser — can take some
/// of the freed memory before this loop sees it. Waiting the full deadline in that case
/// turns a 3s pause into a minute on every switch. So a plateau also counts: once at least
/// half the memory is back AND free has not risen for `STALL_POLLS` consecutive samples,
/// release has happened and settled.
///
/// The half-back guard is what makes the plateau safe. In the measured teardown free sat
/// flat at 7275 MiB for over a second BEFORE releasing — a plateau — but that was only
/// 128 MiB above baseline, nowhere near half of the 22814 MiB held, so it is not mistaken
/// for completion.
///
/// Never blocks on an unreadable GPU, and never fails a switch: a caller that cannot start
/// is worse than one that starts into pressure and says so.
pub(crate) fn wait_for_memory_return(
    wait: ReleaseWait,
    mut sample_free: impl FnMut() -> Result<Mib, GpuError>,
    mut sleep: impl FnMut(Duration),
    mut now: impl FnMut() -> Duration,
) -> GpuRelease {
    let ReleaseWait {
        baseline_free_mib,
        held_mib,
        deadline,
        poll,
    } = wait;
    let (baseline_free_mib, held_mib) = (baseline_free_mib.get(), held_mib.get());
    if held_mib == 0 {
        return GpuRelease::NothingHeld;
    }
    /// Consecutive non-increasing samples that count as "the driver has finished".
    const STALL_POLLS: u32 = 10;
    let target = baseline_free_mib.saturating_add(held_mib / 10 * 9);
    let settled_floor = baseline_free_mib.saturating_add(held_mib / 2);
    let started = now();
    let mut best = 0u64;
    let mut stalled = 0u32;
    loop {
        match sample_free().map(Mib::get) {
            Err(_) => return GpuRelease::Unavailable,
            Ok(free) if free >= target => {
                return GpuRelease::Returned(now().saturating_sub(started));
            }
            Ok(free) => {
                if free > best {
                    best = free;
                    stalled = 0;
                } else {
                    stalled += 1;
                }
                if best >= settled_floor && stalled >= STALL_POLLS {
                    return GpuRelease::Returned(now().saturating_sub(started));
                }
            }
        }
        let elapsed = now().saturating_sub(started);
        if elapsed >= deadline {
            return GpuRelease::TimedOut(elapsed);
        }
        sleep(poll);
    }
}

pub(crate) mod lease_holder;

#[cfg(test)]
mod card_memory_tests;
#[cfg(test)]
mod smi_tests;

#[cfg(all(test, unix))]
mod family_tests;

#[cfg(all(test, unix))]
mod inventory_tests;

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(all(test, unix))]
mod wire_tests;

#[cfg(all(test, unix))]
mod tests {
    use crate::testkit::{PATIENCE, wait_for};

    #[test]
    fn gpu_helpers_wait_for_a_competing_sample_within_their_budget() {
        let pending = std::sync::Mutex::new(None);
        std::thread::scope(|scope| {
            let guard = pending.lock_recover();
            let (started, waiting) = std::sync::mpsc::sync_channel(1);
            let pending = &pending;
            let sample = scope.spawn(move || {
                let mut command = std::process::Command::new("/bin/echo");
                command.arg("11000");
                started.send(()).unwrap();
                super::run_helper_with_timeout(command, std::time::Duration::from_secs(1), pending)
            });
            waiting.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(guard);
            assert_eq!(sample.join().unwrap().unwrap().trim(), "11000");
        });
    }

    #[test]
    fn gpu_helpers_count_queue_time_in_the_execution_deadline() {
        let pending = std::sync::Mutex::new(None);
        std::thread::scope(|scope| {
            let guard = pending.lock_recover();
            let (started, waiting) = std::sync::mpsc::sync_channel(1);
            let pending = &pending;
            let sample = scope.spawn(move || {
                let mut command = std::process::Command::new("/bin/sleep");
                command.arg("0.08");
                started.send(()).unwrap();
                super::run_helper_with_timeout(
                    command,
                    std::time::Duration::from_millis(100),
                    pending,
                )
            });
            waiting.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(guard);
            assert!(matches!(
                sample.join().unwrap(),
                Err(GpuError::TimedOut { .. })
            ));
        });
    }

    #[test]
    fn gpu_helpers_time_out_while_waiting_for_a_competing_sample() {
        let pending = std::sync::Mutex::new(None);
        let _guard = pending.lock_recover();
        let start = std::time::Instant::now();
        let error = super::run_helper_with_timeout(
            std::process::Command::new("/bin/true"),
            std::time::Duration::from_millis(40),
            &pending,
        )
        .unwrap_err();
        assert!(matches!(error, GpuError::TimedOut { .. }), "{error}");
        assert!(start.elapsed() >= std::time::Duration::from_millis(30));
        assert!(start.elapsed() < std::time::Duration::from_millis(200));
    }

    /// The helper's timeout covers the fork as well: the caller must give up at the deadline and
    /// not when a slow fork ends. The fork is a fake on a worker of this test's own, so nothing
    /// shared is held up. The timeout is above the worker's 250 ms refusal margin (below it the
    /// request is refused before any fork); the channel proves the fork was reached.
    #[test]
    fn gpu_helpers_include_spawn_in_the_total_deadline() {
        let timeout = Duration::from_millis(600);
        let fork_delay = Duration::from_millis(1200);
        let (forking, forked) = std::sync::mpsc::channel();
        let spawner = crate::process_lifecycle::PrivateSpawner::forking_with(move |_command| {
            // best effort: the test only looks at the channel after the helper has returned
            let _ = forking.send(());
            std::thread::sleep(fork_delay);
            Err(std::io::Error::other("the slow fork ended"))
        });
        let pending = std::sync::Mutex::new(None);

        let start = Instant::now();
        let result = super::run_helper_with_spawner(
            std::process::Command::new("/bin/true"),
            timeout,
            &pending,
            |command, deadline| spawner.spawn_before(command, deadline),
        );
        let elapsed = start.elapsed();

        assert!(
            matches!(result, Err(GpuError::TimedOut { .. })),
            "{result:?}"
        );
        assert!(
            elapsed < fork_delay,
            "the helper waited {elapsed:?} for a fork that takes {fork_delay:?}"
        );
        assert!(
            forked.try_recv().is_ok(),
            "the fork was never reached, so the deadline was not what ended the call"
        );
    }

    #[test]
    fn gpu_helpers_obey_deadlines_and_are_reaped_before_replacement() {
        let pending = std::sync::Mutex::new(None);
        let mut stalled = std::process::Command::new("/bin/sleep");
        stalled.arg("60");
        let start = std::time::Instant::now();
        let result =
            super::run_helper_with_timeout(stalled, std::time::Duration::from_millis(30), &pending);
        assert!(matches!(result, Err(GpuError::TimedOut { .. })));
        assert!(start.elapsed() < std::time::Duration::from_millis(250));
        let output = wait_for("the terminated GPU helper to be reaped", PATIENCE, || {
            let mut quick = std::process::Command::new("/bin/echo");
            quick.arg("sample");
            match super::run_helper_with_timeout(quick, std::time::Duration::from_secs(1), &pending)
            {
                Ok(output) => Some(output),
                Err(error) => {
                    assert!(matches!(error, GpuError::ReapPrevious(_)), "{error}");
                    None
                }
            }
        });
        assert_eq!(output.trim(), "sample");
    }

    #[test]
    fn gpu_helpers_refuse_more_than_a_mebibyte_of_output() {
        let pending = std::sync::Mutex::new(None);
        let mut flood = std::process::Command::new("/bin/head");
        flood.args(["-c", "2000000", "/dev/zero"]);

        let result =
            super::run_helper_with_timeout(flood, std::time::Duration::from_secs(10), &pending);

        assert!(
            matches!(result, Err(GpuError::ResponseTooLarge)),
            "{result:?}"
        );
    }

    #[test]
    fn gpu_helpers_drain_stdout_and_stderr_without_pipe_deadlock() {
        let pending = std::sync::Mutex::new(None);
        let mut noisy = std::process::Command::new("/bin/sh");
        noisy.args([
            "-c",
            "i=0; while [ $i -lt 3000 ]; do echo sample; echo diagnostic >&2; i=$((i+1)); done",
        ]);
        let output =
            super::run_helper_with_timeout(noisy, std::time::Duration::from_secs(3), &pending)
                .unwrap();
        assert_eq!(output.lines().count(), 3000);
    }

    use super::*;

    #[test]
    fn gpu_snapshot_json_parses_gpu_and_process_rows() {
        let gpu = "0, NVIDIA GeForce RTX 5090, 99, 24, 32607, 29664, 2446, 67, 462.84, 600.00\n";
        let apps = "83206, 1006\n83440, 25530\n";

        let json = snapshot_json_from_outputs(
            Some(Pid::from(83440)),
            Some(Pid::from(83206)),
            Ok(gpu.to_string()),
            Ok(apps.to_string()),
        );

        assert!(json.contains("\"available\":true"));
        assert!(json.contains("\"name\":\"NVIDIA GeForce RTX 5090\""));
        assert!(json.contains("\"memory_total_mib\":32607"));
        assert!(json.contains("\"memory_used_mib\":29664"));
        assert!(json.contains("\"gpu_utilization_pct\":99"));
        assert!(json.contains("\"model_memory_mib\":25530"));
        assert!(json.contains("\"approval_memory_mib\":1006"));
    }

    #[test]
    fn gpu_snapshot_json_reports_unavailable_compute_app_errors() {
        let gpu = "0, NVIDIA GeForce RTX 5090, 99, 24, 32607, 29664, 2446, 67, 462.84, 600.00\n";

        let json = snapshot_json_from_outputs(
            Some(Pid::from(83440)),
            Some(Pid::from(83206)),
            Ok(gpu.to_string()),
            Err(GpuError::Failed("compute apps failed".into())),
        );

        assert!(json.contains("\"available\":false"));
        assert!(json.contains("\"error\":\"nvidia-smi failed: compute apps failed\""));
    }

    #[test]
    fn gpu_snapshot_json_distinguishes_empty_and_malformed_gpu_rows() {
        let empty = snapshot_json_from_outputs(None, None, Ok(String::new()), Ok(String::new()));
        let malformed = snapshot_json_from_outputs(
            None,
            None,
            Ok("not a gpu row\n".to_string()),
            Ok(String::new()),
        );

        assert!(empty.contains("\"error\":\"no GPU rows reported\""));
        assert!(malformed.contains("\"error\":\"malformed GPU row reported\""));
    }

    #[test]
    fn gpu_snapshot_json_uses_null_for_unknown_pid_memory() {
        let gpu = "0, NVIDIA GeForce RTX 5090, 99, 24, 32607, 29664, 2446, 67, 462.84, 600.00\n";
        let apps = "83206, 1006\n";

        let json = snapshot_json_from_outputs(
            None,
            Some(Pid::from(83440)),
            Ok(gpu.to_string()),
            Ok(apps.to_string()),
        );

        assert!(json.contains("\"model_pid\":null"));
        assert!(json.contains("\"model_memory_mib\":null"));
        assert!(json.contains("\"approval_pid\":83440"));
        assert!(json.contains("\"approval_memory_mib\":null"));
    }

    #[test]
    fn gpu_snapshot_json_recomputes_attribution_from_cached_sample() {
        let collector = GpuCollector::new();
        let gpu = parse_gpu_row(
            "0, NVIDIA GeForce RTX 5090, 99, 24, 32607, 29664, 2446, 67, 462.84, 600.00",
        )
        .unwrap();
        *collector.cached.lock_recover() = Some(CachedGpuSnapshot {
            collected_at: Instant::now(),
            sample: GpuSample {
                gpu,
                apps: vec![
                    ProcessRow {
                        pid: Pid::from(83206),
                        used_memory_mib: 1006,
                    },
                    ProcessRow {
                        pid: Pid::from(83440),
                        used_memory_mib: 25530,
                    },
                ],
                source: SampleSource::NvidiaSmi,
            },
        });

        let json = collector.snapshot_json(Some(Pid::from(83206)), Some(Pid::from(83440)), None);

        assert!(json.contains("\"cached\":true"));
        assert!(json.contains("\"model_pid\":83206"));
        assert!(json.contains("\"model_memory_mib\":1006"));
        assert!(json.contains("\"approval_pid\":83440"));
        assert!(json.contains("\"approval_memory_mib\":25530"));
    }

    #[test]
    fn gpu_snapshot_json_reports_unavailable_command_errors() {
        let json = snapshot_json_from_outputs(
            Some(Pid::from(83440)),
            Some(Pid::from(83206)),
            Err(GpuError::Failed("exit status 9".into())),
            Ok(String::new()),
        );

        assert!(json.contains("\"available\":false"));
        assert!(json.contains("\"error\":\"nvidia-smi failed: exit status 9\""));
    }

    #[test]
    fn gpu_collector_reuses_one_second_cache() {
        let collector = GpuCollector::new();
        *collector.cached.lock_recover() = Some(CachedGpuSnapshot {
            collected_at: Instant::now(),
            sample: GpuSample {
                gpu: parse_gpu_row(
                    "0, NVIDIA GeForce RTX 5090, 99, 24, 32607, 29664, 2446, 67, 462.84, 600.00",
                )
                .unwrap(),
                apps: Vec::new(),
                source: SampleSource::NvidiaSmi,
            },
        });

        let json = collector.snapshot_json(Some(Pid::from(1)), Some(Pid::from(2)), None);

        assert!(json.contains("\"available\":true"));
        assert!(json.contains("\"cached\":true"));
    }

    #[test]
    fn release_gate_does_nothing_when_the_stopped_model_held_no_device_memory() {
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(7000),
                held_mib: Mib::from(0),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || panic!("must not sample when nothing was held"),
            |_| panic!("must not sleep"),
            || Duration::ZERO,
        );
        assert_eq!(outcome, GpuRelease::NothingHeld);
    }

    #[test]
    fn release_gate_waits_for_the_memory_and_not_for_the_process() {
        // Replays the measured shape: free memory stays flat while the holder is already
        // gone from the process list, then returns in one step.
        let clock = std::cell::Cell::new(Duration::ZERO);
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(7147),
                held_mib: Mib::from(22814),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(500),
            },
            || {
                Ok(if clock.get() >= Duration::from_millis(3000) {
                    Mib::from(29589)
                } else {
                    Mib::from(7275)
                })
            },
            |d| clock.set(clock.get() + d),
            || clock.get(),
        );
        assert_eq!(outcome, GpuRelease::Returned(Duration::from_millis(3000)));
    }

    #[test]
    fn release_gate_accepts_ninety_percent_so_a_compositor_taking_some_does_not_hang_it() {
        let clock = std::cell::Cell::new(Duration::ZERO);
        // 90% of 20000 is 18000, so 5000 + 18000 = 23000 is enough even though the full
        // 25000 never comes back.
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || Ok(Mib::from(23_100)),
            |d| clock.set(clock.get() + d),
            || clock.get(),
        );
        assert!(matches!(outcome, GpuRelease::Returned(_)));
    }

    #[test]
    fn release_gate_settles_when_most_came_back_and_something_else_took_the_rest() {
        // The browser grabs 3 GiB while the model is tearing down, so the 90% target is
        // never reached. Waiting the full deadline here would cost a minute per switch.
        let clock = std::cell::Cell::new(Duration::ZERO);
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || {
                Ok(if clock.get() >= Duration::from_millis(500) {
                    Mib::from(21_000)
                } else {
                    Mib::from(5000)
                })
            },
            |d| clock.set(clock.get() + d),
            || clock.get(),
        );
        // 21000 is past the 15000 half-back floor but short of the 23000 target, so it
        // exits on the plateau rather than on the deadline.
        match outcome {
            GpuRelease::Returned(waited) => assert!(
                waited < Duration::from_secs(5),
                "settled exit must not take the deadline, took {waited:?}"
            ),
            other => panic!("expected a settled return, got {other:?}"),
        }
    }

    #[test]
    fn release_gate_does_not_mistake_the_pre_release_plateau_for_completion() {
        // Replays the measured shape exactly: free is FLAT at 7275 for over a second before
        // the driver releases. That plateau is only 128 MiB above baseline, so the half-back
        // floor must reject it.
        let clock = std::cell::Cell::new(Duration::ZERO);
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(7147),
                held_mib: Mib::from(22814),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || {
                Ok(if clock.get() >= Duration::from_millis(3000) {
                    Mib::from(29_589)
                } else {
                    Mib::from(7275)
                })
            },
            |d| clock.set(clock.get() + d),
            || clock.get(),
        );
        assert_eq!(
            outcome,
            GpuRelease::Returned(Duration::from_millis(3000)),
            "the flat pre-release period must not count as settled"
        );
    }

    #[test]
    fn release_gate_gives_up_at_the_deadline_instead_of_blocking_forever() {
        let clock = std::cell::Cell::new(Duration::ZERO);
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_millis(400),
                poll: Duration::from_millis(100),
            },
            || Ok(Mib::from(5000)),
            |d| clock.set(clock.get() + d),
            || clock.get(),
        );
        assert!(matches!(outcome, GpuRelease::TimedOut(_)));
    }

    #[test]
    fn release_gate_does_not_block_when_the_gpu_cannot_be_sampled() {
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || Err(GpuError::Failed("nvidia-smi missing".to_string())),
            |_| panic!("must not sleep when the GPU is unreadable"),
            || Duration::ZERO,
        );
        assert_eq!(outcome, GpuRelease::Unavailable);
    }

    #[test]
    fn instant_arithmetic_never_panics_near_the_clock_origin() {
        // A clock that reads later when the window opens than it does afterwards (stepped back, or
        // a monotonic clock that has just started): the elapsed time is zero, not a panic.
        let reads = std::cell::RefCell::new(
            vec![
                Duration::from_secs(3),
                Duration::ZERO,
                Duration::from_secs(1),
                Duration::from_secs(4),
            ]
            .into_iter(),
        );
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_secs(1),
                poll: Duration::from_millis(100),
            },
            || Ok(Mib::from(5000)),
            |_| {},
            || reads.borrow_mut().next().unwrap_or(Duration::from_secs(4)),
        );
        // started = 3 s; the reads at 0 s and 1 s are before it (elapsed 0), the read at 4 s is 1 s
        // after it, which is the deadline.
        assert_eq!(outcome, GpuRelease::TimedOut(Duration::from_secs(1)));

        // The memory is back at once while the clock reads earlier than it did at the start.
        let reads =
            std::cell::RefCell::new(vec![Duration::from_secs(9), Duration::ZERO].into_iter());
        let outcome = wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: Mib::from(5000),
                held_mib: Mib::from(20000),
                deadline: Duration::from_secs(60),
                poll: Duration::from_millis(100),
            },
            || Ok(Mib::from(25000)),
            |_| {},
            || reads.borrow_mut().next().unwrap_or(Duration::ZERO),
        );
        assert_eq!(outcome, GpuRelease::Returned(Duration::ZERO));

        // The same holds for the instants the polling loops start from.
        let near_origin = crate::clock::instant_ago(Duration::MAX);
        assert!(near_origin.elapsed() < Duration::from_secs(5));
    }

    /// `nvidia-smi` is on the search path.
    fn driver_installed() -> bool {
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|directory| directory.join("nvidia-smi").is_file())
        })
    }

    #[test]
    fn system_gpu_probe_reports_an_error_without_a_driver() {
        if driver_installed() {
            return crate::testkit::skip("this host has a GPU driver, so the probe would answer");
        }

        let error = SystemGpuProbe.free_mib().unwrap_err();

        assert!(matches!(error, GpuError::Spawn(_)), "{error}");
        assert_eq!(
            SystemGpuProbe.release_sample(Pid::from(std::process::id())),
            None
        );
    }
}

#[cfg(all(test, unix))]
mod gpu_fields_tests {
    use super::*;
    use serde_json::Value;

    fn sample_with_extras() -> GpuSample {
        GpuSample {
            gpu: GpuRow {
                index: 0,
                name: "GPU".into(),
                gpu_utilization_pct: 97,
                memory_utilization_pct: 60,
                memory_total_mib: 32607,
                memory_used_mib: 29725,
                memory_free_mib: 2882,
                temperature_c: 61,
                power_draw_w: 478.2,
                power_limit_w: 480.0,
                graphics_clock_mhz: Some(2512),
                memory_clock_mhz: Some(16801),
                throttle_mask: Some(0x4),
                energy_mj: Some(123_456_789),
            },
            apps: vec![
                ProcessRow {
                    pid: Pid::from(std::process::id()),
                    used_memory_mib: 27900,
                },
                ProcessRow {
                    pid: Pid::from(1),
                    used_memory_mib: 526,
                },
            ],
            source: SampleSource::Nvml,
        }
    }

    fn fallback_sample() -> GpuSample {
        GpuSample {
            gpu: parse_gpu_row(
                "0, NVIDIA GeForce RTX 5090, 25, 3, 32607, 2290, 30317, 40, 26.1, 480.00",
            )
            .unwrap(),
            apps: Vec::new(),
            source: SampleSource::NvidiaSmi,
        }
    }

    fn json_of(sample: &GpuSample, model_pid: Option<Pid>) -> Value {
        serde_json::from_str(&to_json(&sample_dto(sample, model_pid, None, false, None))).unwrap()
    }

    /// Two idle children in one process group, the second one not the group leader.
    struct GroupOfSleepers(Vec<std::process::Child>);

    impl GroupOfSleepers {
        fn spawn() -> Self {
            use std::os::unix::process::CommandExt;
            let mut leader = std::process::Command::new("/bin/sleep");
            leader.arg("30").process_group(0);
            let leader = leader.spawn().unwrap();
            let mut member = std::process::Command::new("/bin/sleep");
            member
                .arg("30")
                .process_group(i32::try_from(leader.id()).unwrap());
            let member = member.spawn().unwrap();
            Self(vec![leader, member])
        }

        fn leader(&self) -> Pid {
            Pid::from(self.0[0].id())
        }

        fn member(&self) -> Pid {
            Pid::from(self.0[1].id())
        }
    }

    impl Drop for GroupOfSleepers {
        fn drop(&mut self) {
            for child in &mut self.0 {
                crate::platform::process::kill_and_reap(child);
            }
        }
    }

    #[test]
    fn nvml_sample_json_carries_clocks_throttle_energy_and_processes() {
        let v = json_of(&sample_with_extras(), Some(Pid::from(std::process::id())));
        assert_eq!(v["graphics_clock_mhz"], 2512);
        assert_eq!(v["memory_clock_mhz"], 16801);
        assert_eq!(v["throttle"], serde_json::json!(["power_cap"]));
        assert_eq!(v["energy_mj"], 123_456_789u64);
        let procs = v["processes"].as_array().unwrap();
        assert_eq!(procs[0]["used_mib"], 27900);
        assert_eq!(procs[0]["is_model"], true);
        assert!(!procs[0]["name"].as_str().unwrap().is_empty());
        assert_eq!(procs[1]["is_model"], false);
    }

    /// The board also names what the model's processes hold in system memory (F7): the platform's
    /// reading of the backend, and `null` while no model runs.
    #[test]
    fn the_board_carries_the_model_s_resident_system_memory() {
        let v = json_of(&sample_with_extras(), Some(Pid::from(std::process::id())));
        let held = v["model_rss_mib"].as_u64();
        assert!(
            held.is_some_and(|mib| mib > 0),
            "a live process holds system memory: {v}"
        );
        assert!(
            json_of(&sample_with_extras(), None)["model_rss_mib"].is_null(),
            "a board with no model on it reports no memory of a model"
        );
    }

    #[test]
    fn new_keys_come_after_the_existing_ones() {
        let v = json_of(&sample_with_extras(), None);
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        let position = |key: &str| keys.iter().position(|k| *k == key).unwrap();
        assert!(position("approval_memory_mib") < position("graphics_clock_mhz"));
        assert!(position("graphics_clock_mhz") < position("processes"));
        assert_eq!(*keys.last().unwrap(), "processes");
    }

    #[test]
    fn processes_are_sorted_by_memory_and_unreadable_names_are_a_question_mark() {
        let mut sample = sample_with_extras();
        sample.apps = vec![
            ProcessRow {
                pid: Pid::from(u32::MAX),
                used_memory_mib: 900,
            },
            ProcessRow {
                pid: Pid::from(std::process::id()),
                used_memory_mib: 5000,
            },
        ];
        let v = json_of(&sample, None);
        let procs = v["processes"].as_array().unwrap();
        assert_eq!(procs[0]["used_mib"], 5000);
        assert_eq!(procs[1]["pid"], u32::MAX);
        assert_eq!(procs[1]["name"], "?");
    }

    #[test]
    fn absent_optional_readings_are_absent_keys() {
        let mut sample = sample_with_extras();
        sample.gpu.graphics_clock_mhz = None;
        sample.gpu.memory_clock_mhz = None;
        sample.gpu.throttle_mask = None;
        sample.gpu.energy_mj = None;
        let v = json_of(&sample, None);
        for key in [
            "graphics_clock_mhz",
            "memory_clock_mhz",
            "throttle",
            "energy_mj",
        ] {
            assert!(v.get(key).is_none(), "{key} must be absent when unknown");
        }
        assert!(v.get("processes").is_some());
    }

    #[test]
    fn an_idle_throttle_mask_is_an_empty_list_not_an_absent_key() {
        let mut sample = sample_with_extras();
        sample.gpu.throttle_mask = Some(0);
        assert_eq!(json_of(&sample, None)["throttle"], serde_json::json!([]));
    }

    #[test]
    fn nvidia_smi_fallback_json_omits_the_new_fields() {
        // existing 10-column CSV path, unchanged output keys
        let json = snapshot_json_from_outputs(
            None,
            None,
            Ok("0, NVIDIA GeForce RTX 5090, 25, 3, 32607, 2290, 30317, 40, 26.1, 480.00\n".into()),
            Ok(String::new()),
        );
        let v: Value = serde_json::from_str(&json).unwrap();
        for key in [
            "graphics_clock_mhz",
            "memory_clock_mhz",
            "throttle",
            "energy_mj",
            "processes",
        ] {
            assert!(
                v.get(key).is_none(),
                "{key} must be absent on the fallback path"
            );
        }
    }

    #[test]
    fn nvml_error_falls_back_to_nvidia_smi_path() {
        let calls = std::cell::Cell::new(0);
        let sample = collect_with(
            || {
                Err(GpuError::NvmlCall {
                    call: "nvmlDeviceGetName",
                    code: 15,
                })
            },
            || {
                calls.set(calls.get() + 1);
                Ok(fallback_sample())
            },
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(sample.unwrap().source, SampleSource::NvidiaSmi);
    }

    #[test]
    fn a_working_nvml_sample_never_spawns_nvidia_smi() {
        let sample = collect_with(
            || {
                Ok(crate::platform::gpu::nvml::NvmlSample::from_parts(
                    0,
                    crate::platform::gpu::nvml::Readings::for_tests(),
                ))
            },
            || panic!("nvidia-smi must not run when NVML answered"),
        );
        let sample = sample.unwrap();
        assert_eq!(sample.source, SampleSource::Nvml);
        assert_eq!(sample.gpu.memory_total_mib, 32607);
        assert_eq!(sample.gpu.energy_mj, Some(123_456_789));
        assert_eq!(sample.apps.len(), 2);
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU; run with --ignored on the target machine"]
    fn live_snapshot_lists_clocks_energy_and_vram_holders() {
        let json = GpuCollector::new().snapshot_json(None, None, None);
        println!("{json}");
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["available"], true);
        for key in ["graphics_clock_mhz", "memory_clock_mhz", "energy_mj"] {
            assert!(v[key].is_number(), "{key} missing in {json}");
        }
        assert!(v["throttle"].is_array(), "throttle missing in {json}");
        let holders = v["processes"].as_array().expect("processes missing");
        assert!(!holders.is_empty(), "a desktop session holds VRAM: {json}");
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU; run with --ignored on the target machine"]
    fn live_nvml_memory_agrees_with_nvidia_smi() {
        let nvml =
            crate::platform::gpu::nvml::handle().expect("NVML present on the target machine");
        let sample = nvml.sample().unwrap();
        let smi = run_nvidia_smi(&[
            "--query-gpu=memory.total,memory.used,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .unwrap();
        let cols: Vec<u64> = smi
            .trim()
            .split(',')
            .map(|col| col.trim().parse().unwrap())
            .collect();
        println!(
            "nvml total/used/free = {}/{}/{}, nvidia-smi = {}/{}/{}",
            sample.mem_total_mib,
            sample.mem_used_mib,
            sample.mem_free_mib,
            cols[0],
            cols[1],
            cols[2]
        );
        // Other processes can allocate between the two reads; the reserved part alone is ~400.
        assert_eq!(sample.mem_total_mib, Mib::from(cols[0]));
        assert!(
            sample.mem_used_mib.get().abs_diff(cols[1]) <= 64,
            "used differs"
        );
        assert!(
            sample.mem_free_mib.get().abs_diff(cols[2]) <= 64,
            "free differs"
        );
    }

    #[test]
    fn model_memory_is_the_exact_pid_when_it_holds_memory() {
        let rows = [
            ProcessRow {
                pid: Pid::from(5),
                used_memory_mib: 300,
            },
            ProcessRow {
                pid: Pid::from(6),
                used_memory_mib: 9000,
            },
        ];
        assert_eq!(memory_for_pid(&rows, Some(Pid::from(5))), Some(300));
        assert_eq!(memory_for_pid(&rows, None), None);
    }

    #[test]
    fn model_memory_sums_the_process_group_when_the_pid_itself_holds_none() {
        let group = GroupOfSleepers::spawn();
        let rows = [
            ProcessRow {
                pid: group.member(),
                used_memory_mib: 24000,
            },
            ProcessRow {
                pid: Pid::from(std::process::id()),
                used_memory_mib: 700,
            },
        ];
        assert_eq!(memory_for_pid(&rows, Some(group.leader())), Some(24000));

        let mut sample = sample_with_extras();
        sample.apps = rows.to_vec();
        let v = json_of(&sample, Some(group.leader()));
        assert_eq!(v["model_memory_mib"], 24000);
        let procs = v["processes"].as_array().unwrap();
        assert_eq!(procs[0]["pid"], group.member().get());
        assert_eq!(procs[0]["is_model"], true);
        assert_eq!(procs[1]["is_model"], false);
    }
}
