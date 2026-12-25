//! `ProductService`: the product operations the desktop GUI and the command line share, over one
//! data root (`ProductPaths`). Opening the service never starts a model. `open` makes the empty
//! catalog when `paths.catalog` is not there; `open_existing` makes none, for a front end whose
//! catalog is the daemon's own file, and the snapshot's `catalog_state` says the file is missing.
//! The catalog every action reads and writes is the one the service's binding names (`binding`): the
//! file of the open, and afterwards the file the owner moved the service to with `bind` — the
//! desktop core binds it to the catalog the daemon on its socket names, and the
//! snapshot's `paths.catalog`, `catalog_state` and `catalog` are that same file. A change is pinned
//! to the binding it was queued on and never written into another file (`binding`).
//!
//! Every change is a `ProductAction` handed to `dispatch`, which makes it a job (`jobs`) on a
//! thread of its own and returns the job id at once; the front end polls `snapshot`. The actions
//! are in `actions`, `runtime_actions` and `control_actions`; taking an engine of the catalog's own
//! `[backends.*]` blocks out of the configuration is `remove_configured`; the role table of the **user**
//! catalog is in `roles`, which never writes the catalog file named above, and the roles a removed
//! model leaves there are taken out by `orphan_roles`; the Hugging Face model
//! client is in `hf`, whose search and verified download hold no lock, touch no catalog and write
//! only into the product's own staging and models folders. A catalog that has
//! models is written only after the validator has accepted it as a candidate file (`save_catalog`;
//! by default
//! `InProcessValidator`, the library's own `doctor`); a catalog with no model is written as it is.
//!
//! The service can start an idle supervisor and then owns it: `shutdown_owned` asks it to stop and
//! kills its process group at the deadline. The lifecycle controls of a supervisor it only found
//! running are used when the user allowed it.
//!
//! Locks, outermost first: `pair_setup` (taken alone, for the start of one setup, with the job store's lock
//! inside it), `install_lock`, `operation_lock`, `state_lock`, `binding`, `snapshot`, `supervisor`.
//! `ranked_snapshot` takes the `snapshot` lock only to copy the snapshot out, and asks
//! `pairs::membw` (whose two locks it takes alone, never under one of the service's) and the
//! `model_serving` answer after that.
//! `operation_lock` serialises the actions that change disk state and the lifecycle requests, so it
//! is not held while an install downloads and unpacks: the install checks under it, stages without
//! it and checks again under it to publish. `install_lock` keeps two installs apart for all of
//! that. `state_lock` serialises the read-modify-write of `product-state.json` alone and is
//! held for a few file operations, so a setting kept in that file (the autostart flag, the opt-in
//! for offers) is written without waiting for an install. Every writer of the file takes it around
//! its read and its write, and nothing waits for the operation lock while holding it. The `binding`,
//! `snapshot` and supervisor-slot locks are short, and the slot's is never held while waiting for a
//! process. `bind`, `published` and `apply_refresh` take `binding` and then `snapshot`, and
//! everything they say about a file is read **before** either lock, so no lock spans a filesystem
//! call (`state_lock` is the exception by design: it exists to span the state file's read and
//! write).

use super::catalog_error::CatalogError;
use super::engine_facts::{FeedDocument, FeedError, ReleasesDocument};
use super::engine_recommendation::EngineRanking;
use super::error::RemoveFailed;
use super::jobs::JobStore;
use super::pairs;
use super::rankings::Rankings;
use super::storage;
use super::storage_error::StorageError;
use super::types::{
    GpuDevice, HardwareInventory, JobId, JobStage, PreflightCheck, PreflightReport, ProductAction,
    ProductPlatform, ProductSnapshot, RuntimeRegistration, ToolAvailability,
};
use super::{Cause, PairRecommendation, ProductError, ProductPaths, catalog};
use crate::clock;
use crate::config::{Config, ConfigError};
use crate::credentials::Keyring;
use crate::daemon_launch::{DaemonLaunch, daemon_command};
use crate::doctor::{self, DoctorError};
use crate::platform::fs::Mode;
use crate::platform::process::{OwnedProcess, Signal};
use crate::protocol::client::ControlClient;
use crate::protocol::status::StatusDto;
use crate::sync::LockExt;
use crate::units::Pid;
use std::collections::BTreeSet;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub trait CatalogValidator: Send + Sync {
    /// Validate the existing supervisor schema and inventory without starting inference. A
    /// refusal is the validator's own words, shown as it says them.
    fn validate(&self, candidate: &Path) -> Result<(), Cause>;
    fn preflight(
        &self,
        candidate: &Path,
        model: Option<&str>,
        strict: bool,
    ) -> Result<String, Cause> {
        // best effort: nothing is discarded, the default preflight ignores both options
        let _ = (model, strict);
        self.validate(candidate)?;
        Ok("Configuration and artifact inventory are valid.".into())
    }
}

/// Checks a candidate catalog with the library's own `doctor`, in this process: no `ib` has to
/// be installed, and what it reports is what `ib doctor` prints for the same file, for the daemon
/// whose places it names.
#[derive(Clone, Debug)]
pub struct InProcessValidator {
    /// The daemon this validator checks for: where it listens and logs, as the report names them.
    places: doctor::DaemonPlaces,
}

impl InProcessValidator {
    /// The validator of the daemon at the named places: the report names them.
    pub fn for_daemon(socket: PathBuf, log_dir: Option<PathBuf>) -> Self {
        Self {
            places: doctor::DaemonPlaces { socket, log_dir },
        }
    }

    /// The validator of the daemon this process would start when told none: the process's own
    /// defaults, which a test process with no explicit values is refused
    /// (`refuse_in_test_process` in the resolvers they come from).
    pub fn for_this_process() -> Self {
        Self {
            places: doctor::DaemonPlaces::of_this_process(),
        }
    }
}

impl CatalogValidator for InProcessValidator {
    fn validate(&self, candidate: &Path) -> Result<(), Cause> {
        self.run_doctor(candidate, None, false).map(|_| ())
    }
    fn preflight(
        &self,
        candidate: &Path,
        model: Option<&str>,
        strict: bool,
    ) -> Result<String, Cause> {
        self.run_doctor(candidate, model, strict)
    }
}

/// A failure of the checks `ib doctor` runs, as the desktop has always shown it: the trimmed
/// line `ib` prints to stderr, `error: ` included.
#[derive(Debug, thiserror::Error)]
enum DoctorFailure {
    #[error("{}", failure_line(.0))]
    Catalog(#[source] ConfigError),
    #[error("{}", failure_line(.0))]
    Report(#[source] DoctorError),
}

fn failure_line(error: &dyn Display) -> String {
    format!("error: {error}").trim().to_owned()
}

impl InProcessValidator {
    /// `ib doctor --inventory|--strict [model]` on `candidate`. The report is trimmed; a failure
    /// is the trimmed line `ib` prints to stderr, `error: ` included, which the desktop has
    /// always shown.
    fn run_doctor(
        &self,
        candidate: &Path,
        model: Option<&str>,
        strict: bool,
    ) -> Result<String, Cause> {
        let mode = if strict { "--strict" } else { "--inventory" };
        let args: Vec<String> = std::iter::once(mode)
            .chain(model)
            .map(str::to_owned)
            .collect();
        let config =
            Config::load(candidate).map_err(|error| Cause::new(DoctorFailure::Catalog(error)))?;
        let report = doctor::report(candidate, &config, &args, &self.places)
            .map_err(|error| Cause::new(DoctorFailure::Report(error)))?;
        Ok(report.trim().to_owned())
    }
}

#[derive(Clone)]
pub struct ProductService {
    inner: Arc<Inner>,
}

struct Inner {
    paths: ProductPaths,
    /// The catalog this service reads and edits, and where its roles go: `paths.catalog` at the
    /// open, and after that whatever its owner binds it to — the desktop core binds it to the
    /// catalog **the daemon on its socket names**. Every read of the catalog goes
    /// through it, and a change is pinned to the value it had when the change was queued
    /// (`binding`). A `Mutex` because the service is shared: a shell's window, its poller and its
    /// job threads all reach it.
    binding: Mutex<CatalogBinding>,
    control_binary: PathBuf,
    validator: Arc<dyn CatalogValidator>,
    jobs: JobStore,
    snapshot: Mutex<ProductSnapshot>,
    operation_lock: Mutex<()>,
    install_lock: Mutex<()>,
    /// Held around every read-modify-write of the state file (`lock_state`), so that two writers
    /// never lose each other's change, and by nothing else: it is short, and it is the only lock
    /// the opt-in for offers takes.
    state_lock: Mutex<()>,
    /// The idle supervisor this service started, if any. The lock is held only to change the
    /// slot, never while waiting for the process.
    supervisor: Mutex<OwnedSupervisor>,
    /// How long `shutdown_owned` waits for a supervisor that was asked to stop.
    stop_deadline: Duration,
    /// How long past `stop_deadline` a caller waits for a stop that another thread carries out.
    stop_margin: Duration,
    /// Where the Hugging Face hub is, for the product's model client: the hub over HTTPS in every
    /// build, and the loopback of a test that stands a hub on one (`service::hf`).
    hf_endpoint: hf::Endpoint,
    /// The store the optional Hugging Face token is read from. The supervisor's own reader, so one
    /// keyring policy serves both front ends; a test stands a table in.
    keyring: Keyring,
    /// The looks for a newer version of the app (`service::app_update`).
    app_updates: app_update::AppUpdates,
    /// The model files being downloaded right now: one download of one file at a time.
    downloads: hf::Downloads,
    /// What the Engines facts are read with (`engine_facts`): the files of the runtimes, the feed
    /// of releases and WSL. A leaf: it takes no lock of the service.
    engines: super::engine_facts::Sources,
    /// The three requests of a release check, run by the thread `release_check` owns and by
    /// `ProductService::check_engine_releases`: GitHub's API in every build, and what a test hands
    /// in (`with_release_check`), which is how no test asks the network. A leaf: it takes no lock.
    release_check: Arc<dyn Fn() -> Result<FeedDocument, FeedError> + Send + Sync>,
    /// The requests of the check of the release archives, run by the same thread: GitHub's API in
    /// every build, and what a test hands in (`with_archives_check`). A leaf: it takes no lock.
    archives_check: Arc<dyn Fn() -> Result<ReleasesDocument, FeedError> + Send + Sync>,
    /// The wall clock the age of the feed document is judged against: `clock::unix_ms`, or the one
    /// a test names (`with_release_clock`). A leaf: it reads no lock and no file.
    release_clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// The state of the checks of the release feeds (`service::engines`): the check that runs, the
    /// one that waits behind it, this hour's budget, the last refusal and the signal a caller that
    /// waits for the answer wakes on.
    release: ReleaseState,
    /// Whether `release_check` is a runner a **test** handed in: the only case in which a test
    /// process starts a check thread at all (`service::engines`).
    release_check_injected: bool,
    /// The directories the ranked snapshot's recommendations read, kept until they change
    /// (`ranked_snapshot`). A leaf: their own locks are taken to compare and store, never across a read.
    rankings: Rankings,
    /// This PC's system memory bandwidth, measured once per hardware fingerprint on a thread of its
    /// own and cached under the data root (`pairs::membw`): what `ranked_snapshot` asks for, and
    /// what `speed` uses in place of the assumed figure. A leaf: its two locks are taken alone.
    membw: pairs::membw::Job,
    /// The driver job of the one-button setup that runs, if any: one chain at a time (`driver`). Held
    /// while the job is made (the job store's lock is taken inside it, and nothing takes this one under
    /// the store's) and its thread started, never across a read of the disk.
    pair_setup: Mutex<Option<JobId>>,
    /// How the archive of an install reaches the stage: `None`, the download; a test puts its own
    /// bytes there (`with_archive_fetch`), the checksum and everything after it still the product's.
    archive_fetch: Option<super::archive::Fetch>,
    /// How a model that serves is told (`set_model_serving`, `devices`): the answer of an owner that
    /// has not said is yes. A leaf: the closure is copied out before it is called.
    model_serving: Mutex<devices::ModelServing>,
    /// Where `SetAutostart` writes its entry: the session's own directory when `None`, which is
    /// every build but a test's (`with_autostart_dir`).
    autostart_dir: Option<PathBuf>,
    /// Why the catalog could not be read again after the daemon reloaded it (`reread_catalog`), until
    /// it can: what the Engines facts say beside the loader's own refusal. A leaf lock.
    reread_error: Mutex<Option<String>>,
}

/// The one release check that is running, if any (`service::engines`): at most one at a time, and
/// the `id` says which one the thread that finishes is, so a check that ended cannot empty a slot a
/// newer one took.
#[derive(Default)]
enum ReleaseSlot {
    #[default]
    Idle,
    Running {
        id: u64,
        /// The running check's thread, owned while it runs (rule 6): the thread's guard releases
        /// the handle when the check ends, and a test joins it
        /// (`ProductService::wait_release_check`).
        handle: std::thread::JoinHandle<()>,
    },
}

/// The checks of one hour: when the first of them started and how many ran. GitHub answers sixty
/// unauthenticated API requests an hour to one address and a check that finds nothing new asks for
/// one per installed engine and one more, so the service starts a bounded number of them and says when the next may start.
#[derive(Default)]
struct ReleaseBudget {
    /// When the first check of the hour started, in Unix milliseconds; zero before the first one.
    since_ms: u64,
    /// How many checks started since then.
    used: usize,
}

/// The state of the checks of the release feeds (`service::engines`): what a request leaves behind,
/// what the facts read of the checks and what a caller that waits for the answer wakes on.
#[derive(Default)]
struct ReleaseState {
    /// The one release check that is running, if any: the flag that keeps a request from starting a
    /// second thread, and the handle of the thread. Held only to read or set the slot, never across
    /// the requests.
    slot: Mutex<ReleaseSlot>,
    /// Whether one more check waits behind the one that runs: what a request leaves behind while a
    /// thread is at work, so nine of them are at most two checks.
    pending: AtomicBool,
    /// The checks of this hour: when the first of them started and how many ran. A leaf lock.
    budget: Mutex<ReleaseBudget>,
    /// Woken when a check ends, for a caller that waits for the answer.
    idle: Condvar,
    /// The words of the last check that refused, for the facts. A leaf lock.
    refusal: Mutex<Option<String>>,
    /// The next id of a release check: the thread that finishes empties the slot only when the slot
    /// still names its own check.
    id: AtomicU64,
}

/// What a service reads of the Engines screen's world, made at the open of its data root.
struct EnginesReaders {
    sources: super::engine_facts::Sources,
    release_check: Arc<dyn Fn() -> Result<FeedDocument, FeedError> + Send + Sync>,
    archives_check: Arc<dyn Fn() -> Result<ReleasesDocument, FeedError> + Send + Sync>,
    release_check_injected: bool,
    release_clock: Arc<dyn Fn() -> u64 + Send + Sync>,
}

/// How long a stop waits for the supervisor: the same deadline as `app::daemon_child::QUIT_TIMEOUT`,
/// which says why it is a deadline and not a bound on the stop.
const STOP_DEADLINE: Duration = Duration::from_secs(150);

/// What a stop needs beyond its deadline: the control request that asks the supervisor to stop.
const STOP_MARGIN: Duration = Duration::from_secs(30);

/// How often a caller re-checks a stop that another thread is carrying out.
const STOP_POLL: Duration = Duration::from_millis(25);

/// How this service stands to the supervisor behind the control socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SupervisorLink {
    /// We started it: we may stop it, and its lifecycle controls are ours.
    Owned,
    /// It was already running: its lifecycle controls are ours only when the user said so.
    Attached { lifecycle_allowed: bool },
}

/// The supervisor this service started.
enum OwnedSupervisor {
    None,
    Running(OwnedProcess),
    /// `shutdown_owned` took the process out of the slot and is stopping it. The slot says so,
    /// so that the supervisor still counts as owned and a second stop waits for this one
    /// instead of reporting a supervisor that is still running as stopped.
    Stopping,
}

/// One stop of the owned supervisor: the process taken out of the slot, and the slot marked
/// `Stopping` until the stop is settled.
///
/// `finish` (the supervisor is gone) and `keep_owned` (it could not be stopped) settle the slot
/// and disarm the guard. A guard dropped while still armed means the stop path unwound, with
/// nobody left to settle the slot: the supervisor's process group is killed and reaped, so that
/// no supervisor outlives its only handle, and the slot is emptied instead of staying
/// `Stopping` for every later start and stop to wait on.
struct StopInProgress<'a> {
    service: &'a ProductService,
    /// The supervisor being stopped; `None` once the stop is settled.
    child: Option<OwnedProcess>,
}

impl StopInProgress<'_> {
    fn child_mut(&mut self) -> std::io::Result<&mut OwnedProcess> {
        self.child
            .as_mut()
            .ok_or_else(|| std::io::Error::other("the supervisor was already released"))
    }

    /// The stop ended with the supervisor gone.
    fn finish(mut self) {
        self.child = None;
        self.empty_slot();
    }

    /// The supervisor could not be stopped: it stays ours, so a later attempt can retry.
    fn keep_owned(mut self, error: ProductError) -> Result<(), ProductError> {
        if let Some(child) = self.child.take() {
            *self.service.inner.supervisor.lock_recover() = OwnedSupervisor::Running(child);
        }
        Err(error)
    }

    fn empty_slot(&self) {
        *self.service.inner.supervisor.lock_recover() = OwnedSupervisor::None;
        self.service.update_ownership(SupervisorLink::Attached {
            lifecycle_allowed: false,
        });
    }
}

impl Drop for StopInProgress<'_> {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // The group first, the leader if the group cannot be signalled; there is no retry from
        // here, so nothing is left running behind an emptied slot.
        child.kill_and_reap();
        self.empty_slot();
    }
}

/// The file an install leaves in the runtime directory it is publishing, from before the
/// directory gets its final name until the runtime is registered. It is the proof that a
/// directory found under a version's name is the unfinished work of an install, which is the only
/// kind of directory a later install removes.
const INSTALL_MARKER: &str = ".inference-brain-install";

/// What the marker says: which process was installing, as `pid` plus its start time (a pid alone
/// can be recycled).
#[derive(serde::Serialize, serde::Deserialize)]
struct InstallMarker {
    pid: Pid,
    birth: Option<u64>,
}

impl InstallMarker {
    fn current() -> Self {
        let pid = Pid::from(std::process::id());
        Self {
            pid,
            birth: crate::platform::process::birth(pid),
        }
    }

    fn write(&self, directory: &Path) -> Result<(), StorageError> {
        storage::write_json_atomic(&directory.join(INSTALL_MARKER), self)
    }

    /// The marker of `directory`; `None` when there is none, when it is not a plain file, or when
    /// it cannot be read: all of which mean "not provably ours".
    fn read(directory: &Path) -> Option<Self> {
        let path = directory.join(INSTALL_MARKER);
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Whether the installer that wrote it can still be working. This process is excluded: it
    /// holds the operation lock, so a marker of its own is what an earlier failed attempt left.
    fn installer_running(&self) -> bool {
        self.pid.get() != std::process::id() && crate::gpu_lease::holder_alive(self.pid, self.birth)
    }
}

/// The idle supervisor as the desktop GUI starts it: on the catalog the service edits, which its
/// owner may point at another file after the open (`set_catalog_path`).
///
/// # Errors
///
/// [`ProductError::SocketPath`] when the socket path is longer than the platform holds.
pub(crate) fn idle_supervisor_command(
    paths: &ProductPaths,
    catalog: &Path,
    control_binary: &Path,
) -> Result<Command, ProductError> {
    daemon_command(&DaemonLaunch {
        program: control_binary,
        config: catalog,
        socket: &paths.socket,
        last_model_file: &paths.state.with_file_name("last-model"),
        log_dir: &paths.logs,
        workdir: None,
        path_env: None,
    })
    .map_err(|source| ProductError::SocketPath(Cause::new(source)))
}

/// What `open_as` does about a catalog that is not there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnMissingCatalog {
    /// Make the empty catalog.
    Create,
    /// Make nothing: the snapshot says the catalog is missing.
    Leave,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct PersistedState {
    #[serde(default)]
    runtimes: Vec<RuntimeRegistration>,
    #[serde(default)]
    autostart_enabled: bool,
    /// The person's choice about offers of newer, untested engine versions
    /// (`ProductService::set_engine_offers`); without one they are listed. An
    /// `offer_untested_engines` key of an older release is no choice: it was written with every
    /// change of the file, off by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offer_newer_engines: Option<bool>,
    // A `shutdown_on_exit` key left in an older state file is ignored on read and dropped on the
    // next write: the supervisor this app started always stops when the app quits.
}

impl PersistedState {
    /// Whether newer, untested engine versions are offered: unless the person turned that off.
    fn offers_newer_engines(&self) -> bool {
        self.offer_newer_engines.unwrap_or(true)
    }
}

impl ProductService {
    pub fn open_default(control_binary: PathBuf) -> Result<Self, ProductError> {
        let paths = ProductPaths::default_for_user()?;
        Self::open(paths, control_binary)
    }

    /// Opens the service and makes the empty catalog when `paths.catalog` is not there: the first
    /// run of a front end that owns its catalog.
    pub fn open(paths: ProductPaths, control_binary: PathBuf) -> Result<Self, ProductError> {
        let validator =
            InProcessValidator::for_daemon(paths.socket.clone(), Some(paths.logs.clone()));
        Self::open_with_validator(paths, control_binary, Arc::new(validator))
    }

    /// Opens the service on a catalog that is somebody else's file (the desktop shell's: the one
    /// its daemon loads). A catalog that is not there is not made, nor is a directory for it: the
    /// snapshot says [`CatalogState::Missing`] with the path, and its `catalog` is an empty
    /// document.
    pub fn open_existing(
        paths: ProductPaths,
        control_binary: PathBuf,
    ) -> Result<Self, ProductError> {
        // The validator checks for the daemon this service manages, so the report names the
        // daemon's own places: the ones the caller named on the paths, never a resolution the
        // test process would not dare to make.
        let validator =
            InProcessValidator::for_daemon(paths.socket.clone(), Some(paths.logs.clone()));
        Self::open_as(
            paths,
            control_binary,
            Arc::new(validator),
            OnMissingCatalog::Leave,
            &HostFacts::of_this_system(),
        )
    }

    pub fn open_with_validator(
        paths: ProductPaths,
        control_binary: PathBuf,
        validator: Arc<dyn CatalogValidator>,
    ) -> Result<Self, ProductError> {
        Self::open_as(
            paths,
            control_binary,
            validator,
            OnMissingCatalog::Create,
            &HostFacts::of_this_system(),
        )
    }

    /// [`Self::open_with_validator`] for a test that names the host the inventory reads: the `PATH`
    /// its tools are searched for in, and the `sysfs` root and PCI id database the AMD and Intel
    /// cards are read from. Style rule 16: the code that reads a person's places takes them as a
    /// parameter, and a test hands a tree of its own, so no test reads the system's `sysfs` and
    /// none starts the `nvidia-smi` of the person's host.
    #[cfg(all(test, unix))]
    pub(crate) fn open_with_hardware(
        paths: ProductPaths,
        control_binary: PathBuf,
        validator: Arc<dyn CatalogValidator>,
        path: &std::ffi::OsStr,
        sysfs: SysfsRoots,
    ) -> Result<Self, ProductError> {
        Self::open_as(
            paths,
            control_binary,
            validator,
            OnMissingCatalog::Create,
            &HostFacts {
                path: path.to_os_string(),
                sysfs,
                adapters: Vec::new(),
            },
        )
    }

    fn open_as(
        paths: ProductPaths,
        control_binary: PathBuf,
        validator: Arc<dyn CatalogValidator>,
        on_missing: OnMissingCatalog,
        host: &HostFacts,
    ) -> Result<Self, ProductError> {
        Self::prepare_layout(&paths, on_missing)?;
        let raw = storage::read_or_empty(&paths.catalog)?;
        let state: PersistedState = storage::read_json_or(&paths.state)?;
        let binding = CatalogBinding::of(&paths.catalog);
        let engines = Self::engines_at(&paths);
        let hardware = inspect_hardware(host);
        let platform = ProductPlatform::current();
        let support = super::recipes::support_for_hardware(&platform, Some(&hardware));
        let snapshot = ProductSnapshot {
            catalog_state: catalog_state_of(&paths.catalog),
            paths: paths.clone(),
            catalog: catalog::document(&raw)?,
            runtimes: configured::shown(&binding, state.runtimes, &raw),
            hardware,
            support,
            jobs: Vec::new(),
            status: None,
            doctor: None,
            last_error: None,
            owns_supervisor: false,
            attached_lifecycle_allowed: false,
            autostart_enabled: state.autostart_enabled,
            autostart_issue: None,
            autostart_manual: None,
            engine_ranking: EngineRanking::default(),
            pairs: PairRecommendation::default(),
        };
        Ok(Self {
            inner: Arc::new(Inner {
                paths,
                binding: Mutex::new(binding),
                control_binary,
                validator,
                jobs: JobStore::default(),
                snapshot: Mutex::new(snapshot),
                operation_lock: Mutex::default(),
                install_lock: Mutex::default(),
                state_lock: Mutex::default(),
                supervisor: Mutex::new(OwnedSupervisor::None),
                stop_deadline: STOP_DEADLINE,
                stop_margin: STOP_MARGIN,
                hf_endpoint: hf::Endpoint::hub(),
                keyring: Keyring::default(),
                app_updates: app_update::AppUpdates::default(),
                downloads: hf::Downloads::default(),
                engines: engines.sources,
                release_check: engines.release_check,
                archives_check: engines.archives_check,
                release_check_injected: engines.release_check_injected,
                release_clock: engines.release_clock,
                release: ReleaseState::default(),
                rankings: Rankings::default(),
                membw: pairs::membw::Job::default(),
                pair_setup: Mutex::new(None),
                archive_fetch: None,
                model_serving: Mutex::new(devices::assume_serving()),
                autostart_dir: None,
                reread_error: Mutex::new(None),
            }),
        })
    }

    fn prepare_layout(
        paths: &ProductPaths,
        on_missing: OnMissingCatalog,
    ) -> Result<(), ProductError> {
        storage::ensure_private_layout(paths)?;
        if !paths.catalog.exists() && on_missing == OnMissingCatalog::Create {
            let empty = catalog::empty_catalog(&paths.models);
            storage::write_private(&paths.catalog, empty.as_bytes())?;
        }
        Ok(())
    }

    /// The Engines doors of a data root, made together because all three hang off it: the readers
    /// of the facts (`engine_facts`, over the files of the runtimes and the llama.cpp document
    /// under the root), the check of that feed (GitHub in a real build, refused in a test process,
    /// which hands in its own: `with_release_check`), and the clock its age is judged against.
    fn engines_at(paths: &ProductPaths) -> EnginesReaders {
        EnginesReaders {
            sources: super::engine_facts::Sources::system(paths),
            release_check: Arc::new(Self::production_release_check(paths.clone())),
            archives_check: Arc::new(Self::production_archives_check(paths.clone())),
            release_check_injected: false,
            release_clock: Arc::new(clock::unix_ms),
        }
    }

    /// Shorten the wait `shutdown_owned` gives a supervisor, so a test need not sit through the
    /// documented 150 seconds.
    #[cfg(all(test, unix))]
    pub(crate) fn with_stop_deadline(mut self, deadline: Duration) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .stop_deadline = deadline;
        self
    }

    /// Shorten the margin a caller waits past the deadline for another thread's stop.
    #[cfg(all(test, unix))]
    pub(crate) fn with_stop_margin(mut self, margin: Duration) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .stop_margin = margin;
        self
    }

    /// Fetch the archive of an install with `fetch` and not by a download: what a test hands in
    /// (the download is HTTPS only).
    #[cfg(test)]
    pub(super) fn with_archive_fetch(mut self, fetch: super::archive::Fetch) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .archive_fetch = Some(fetch);
        self
    }

    /// Send the "Start at login" entry to `dir` and not to the session's own: a test that toggles
    /// it must never write the real `~/.config/autostart` (the session's directory is refused in
    /// a test build, `platform::paths::session_autostart_dir`).
    #[cfg(all(test, unix))]
    pub(crate) fn with_autostart_dir(mut self, dir: PathBuf) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .autostart_dir = Some(dir);
        self
    }

    /// Make `child` the supervisor this service owns, as `start_supervisor` does once it answers.
    #[cfg(all(test, unix))]
    pub(crate) fn adopt_supervisor(&self, child: OwnedProcess) {
        *self.inner.supervisor.lock_recover() = OwnedSupervisor::Running(child);
        self.update_ownership(SupervisorLink::Owned);
    }

    /// Stand a hub on the loopback at `port`, so a model client's test reads the guard and drives a
    /// transfer with no network. The hub is the only place a production build points at; the doors
    /// to another base are gated with the Unix tests, the only users of either.
    #[cfg(test)]
    pub(crate) fn with_hub_endpoint(mut self, port: u16) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .hf_endpoint = hf::Endpoint::loopback(port);
        self
    }

    /// Stand a hub at `base`, judged by the **production** rule of the guard: a test that shows a
    /// plain-HTTP or a foreign address is stopped before a request leaves (gated with the Unix
    /// tests, the only users).
    #[cfg(test)]
    pub(crate) fn with_hub_base(mut self, base: &str) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .hf_endpoint = hf::Endpoint::for_test(base);
        self
    }

    /// The credentials a test stands in the operating system's store's place, for the model client's
    /// token door.
    #[cfg(test)]
    pub(crate) fn with_keyring(mut self, keyring: Keyring) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .keyring = keyring;
        self
    }

    /// A job of a test's own, to move as the work of an action moves its.
    #[cfg(test)]
    pub(crate) fn job_for_test(&self, label: &str, log: PathBuf) -> super::jobs::JobHandle {
        self.inner.jobs.create(label, log)
    }

    /// The jobs alone, without a copy of the rest of the snapshot.
    pub(crate) fn jobs_now(&self) -> Vec<super::JobSnapshot> {
        self.inner.jobs.snapshots()
    }

    pub fn snapshot(&self) -> ProductSnapshot {
        let mut snapshot = self.inner.snapshot.lock_recover().clone();
        snapshot.jobs = self.inner.jobs.snapshots();
        snapshot
    }

    /// [`ProductService::snapshot`] with `engine_ranking` filled: the order in which the engines
    /// are recommended for this PC, which the window reads (R2-1), and `pairs`, the model + engine
    /// pair. Separate because it reads the recipes directory (kept until the directory
    /// changes), which the many internal readers of the snapshot have no use for, and because it
    /// asks for this PC's own memory bandwidth (`system_bandwidth`), which the plain snapshot has
    /// no use for. No lock is held while it reads.
    pub fn ranked_snapshot(&self) -> ProductSnapshot {
        let mut snapshot = self.snapshot();
        let system_gbps = self.system_bandwidth(&snapshot.hardware);
        self.inner
            .rankings
            .fill(&mut snapshot, &self.inner.paths.root, system_gbps);
        snapshot
    }

    /// The bandwidth of this PC's system memory, GB/s, as `pairs::membw` has it: the figure this PC
    /// measured once for this hardware, a measurement started for hardware whose figure is not kept
    /// yet (never while a model serves, and never twice at once), and `None` — the figure `speed`
    /// assumes — for both. A test process measures nothing: its data root is a temporary directory,
    /// and the reading of half a gigabyte a pass has no place in a suite of unit tests.
    fn system_bandwidth(&self, hardware: &HardwareInventory) -> Option<f64> {
        if crate::platform::paths::is_test_process() {
            return None;
        }
        let serving = Arc::clone(&*self.inner.model_serving.lock_recover());
        self.inner
            .membw
            .bandwidth(&self.inner.paths.root, hardware, &|| serving())
    }

    /// Queues `action` as a job. The job is pinned to the binding the service has now: a change to
    /// the catalog is refused, not written, if the service has been moved by the time it writes.
    pub fn dispatch(&self, action: ProductAction) -> Result<JobId, ProductError> {
        self.dispatch_pinned(action, self.binding())
    }

    /// [`ProductService::dispatch`] for a change that was made for `pin`: the binding its owner
    /// looked at when it decided to queue it, which can already be a stale one.
    pub(crate) fn dispatch_pinned(
        &self,
        action: ProductAction,
        pin: CatalogBinding,
    ) -> Result<JobId, ProductError> {
        let label = action_label(&action);
        let log = self.job_log(&label);
        let handle = self.inner.jobs.create(label, log);
        let job_id = handle.id().to_owned();
        let service = self.clone();
        std::thread::Builder::new()
            .name(format!("ib-job-{}", &job_id[..job_id.len().min(24)]))
            .spawn(move || {
                handle.running(JobStage::Preflight, "Preparing operation");
                let result = service.run_pinned(action, &handle, &pin);
                service.settle(&handle, result);
            })
            .map_err(ProductError::StartOperation)?;
        Ok(job_id)
    }

    pub fn cancel_job(&self, id: &str) -> Result<(), ProductError> {
        self.inner.jobs.cancel(id)
    }

    pub fn owns_supervisor(&self) -> bool {
        self.inner.snapshot.lock_recover().owns_supervisor
    }

    /// Stop the supervisor this service started, and return only once it is stopped: after the
    /// supervisor exits on its own, or after its process group was killed at the deadline. A
    /// stop that another thread has under way is waited for, not skipped.
    pub fn shutdown_owned(&self) -> Result<(), ProductError> {
        let Some(mut stop) = self.take_for_stop()? else {
            self.update_ownership(SupervisorLink::Attached {
                lifecycle_allowed: false,
            });
            return Ok(());
        };
        // best effort: a supervisor that cannot be asked is handled by the deadline below
        let _ = self.control_request(
            "POST",
            "/shutdown",
            &serde_json::Value::Null,
            Duration::from_secs(15),
        );
        let deadline = Instant::now() + self.inner.stop_deadline;
        loop {
            match stop.child_mut().and_then(OwnedProcess::try_wait) {
                Ok(Some(_)) => break,
                Ok(None) => {}
                Err(error) => return stop.keep_owned(ProductError::WaitForSupervisor(error)),
            }
            if Instant::now() >= deadline {
                return self.terminate_overdue(stop);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        stop.finish();
        Ok(())
    }

    /// Take the running supervisor out of its slot and mark the slot `Stopping`. While another
    /// thread is stopping it, wait for that stop to end first; `None` means there is nothing
    /// (left) to stop.
    fn take_for_stop(&self) -> Result<Option<StopInProgress<'_>>, ProductError> {
        let give_up = self.stop_give_up_at();
        loop {
            let mut slot = self.inner.supervisor.lock_recover();
            match std::mem::replace(&mut *slot, OwnedSupervisor::Stopping) {
                OwnedSupervisor::Running(child) => {
                    return Ok(Some(StopInProgress {
                        service: self,
                        child: Some(child),
                    }));
                }
                OwnedSupervisor::None => {
                    *slot = OwnedSupervisor::None;
                    return Ok(None);
                }
                OwnedSupervisor::Stopping => {}
            }
            drop(slot);
            if Instant::now() >= give_up {
                return Err(ProductError::StopUnfinished);
            }
            std::thread::sleep(STOP_POLL);
        }
    }

    /// When a caller stops waiting for a stop that another thread carries out: that stop needs
    /// at most its control request plus the deadline.
    fn stop_give_up_at(&self) -> Instant {
        let wait = self
            .inner
            .stop_deadline
            .saturating_add(self.inner.stop_margin);
        let now = Instant::now();
        now.checked_add(wait).unwrap_or(now)
    }

    /// The supervisor ignored the shutdown request: kill its process group.
    fn terminate_overdue(&self, mut stop: StopInProgress<'_>) -> Result<(), ProductError> {
        if let Err(error) = stop
            .child_mut()
            .and_then(|child| child.signal(Signal::Kill))
        {
            return stop.keep_owned(ProductError::StopAfterTimeout(error));
        }
        // best effort: the group is dead; a wait that fails leaves a zombie until exit
        let _ = stop.child_mut().and_then(OwnedProcess::wait);
        stop.finish();
        Err(ProductError::SupervisorKilled {
            seconds: self.inner.stop_deadline.as_secs(),
        })
    }

    /// Wait for a stop that another thread is carrying out, so a new supervisor is not
    /// installed over a slot that is still being cleared. Gives up on the rule `take_for_stop`
    /// uses.
    fn wait_for_stop_in_progress(&self) -> Result<(), ProductError> {
        let give_up = self.stop_give_up_at();
        while self.slot_is(|slot| matches!(slot, OwnedSupervisor::Stopping)) {
            if Instant::now() >= give_up {
                return Err(ProductError::StopUnfinished);
            }
            std::thread::sleep(STOP_POLL);
        }
        Ok(())
    }

    /// Ask a question of the supervisor slot without holding its lock any longer than that.
    fn slot_is(&self, question: impl FnOnce(&OwnedSupervisor) -> bool) -> bool {
        let slot = self.inner.supervisor.lock_recover();
        question(&slot)
    }

    fn preflight(
        &self,
        model: Option<&str>,
        strict: bool,
    ) -> Result<PreflightReport, ProductError> {
        let raw = self.catalog_text()?;
        let parsed = catalog::document(&raw)?;
        if !parsed.configured {
            return Ok(PreflightReport {
                valid: false,
                checks: vec![PreflightCheck {
                    name: "model catalog".into(),
                    passed: false,
                    detail: "Add at least one model before checking or starting a runtime.".into(),
                }],
                output: "No model is configured yet.".into(),
                issues: Vec::new(),
            });
        }
        let candidate = self
            .inner
            .paths
            .staging
            .join(format!("preflight-{}.toml", std::process::id()));
        storage::write_private(&candidate, raw.as_bytes())?;
        let result = self.inner.validator.preflight(&candidate, model, strict);
        // best effort: the preflight copy is a scratch file
        let _ = std::fs::remove_file(&candidate);
        let (valid, output, issues) = match result {
            Ok(output) => (true, output, Vec::new()),
            // The rows of the strict verdict come from the typed error behind the words (PL1), so
            // that a German page words them in German.
            Err(error) => (false, error.to_string(), preflight::issues_of(error.get())),
        };
        let checks = vec![PreflightCheck {
            name: model.map_or("catalog".into(), |value| format!("model {value}")),
            passed: valid,
            detail: output.clone(),
        }];
        Ok(PreflightReport {
            valid,
            checks,
            output,
            issues,
        })
    }

    /// The text of the catalog the service is bound to, read fresh. A change reads the catalog it
    /// is pinned to through its `Operation` instead.
    fn catalog_text(&self) -> Result<String, ProductError> {
        Ok(storage::read_or_empty(&self.catalog_path())?)
    }

    fn persisted_state(&self) -> Result<PersistedState, ProductError> {
        Ok(storage::read_json_or(&self.inner.paths.state)?)
    }

    fn upsert_registration(&self, registration: RuntimeRegistration) -> Result<(), ProductError> {
        let _state = self.lock_state();
        let mut state = self.persisted_state()?;
        if let Some(existing) = state
            .runtimes
            .iter_mut()
            .find(|runtime| runtime.id == registration.id)
        {
            *existing = registration;
        } else {
            state.runtimes.push(registration);
        }
        state.runtimes.sort_by(|left, right| left.id.cmp(&right.id));
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.set_runtimes(state.runtimes);
        Ok(())
    }

    /// Tells the snapshot which runtimes the state file registers; it shows the catalog's own with
    /// them (`service::configured`).
    fn set_runtimes(&self, persisted: Vec<RuntimeRegistration>) {
        let runtimes = self.runtimes_for_state(persisted);
        self.inner.snapshot.lock_recover().runtimes = runtimes;
    }

    fn require_runtime(&self, id: &str) -> Result<(), ProductError> {
        if self
            .snapshot()
            .runtimes
            .iter()
            .any(|runtime| runtime.id == id)
        {
            Ok(())
        } else {
            Err(ProductError::RuntimeNotInstalled { id: id.to_owned() })
        }
    }

    /// The rows of the **effective** catalog that run on runtime `id`, in the order the catalog
    /// lists them: the row that names it, the row whose kind has it by default, and the rows of the
    /// user catalog and the machine overlay the daemon layers over the file — the catalog loaded the
    /// way the daemon loads it (`CatalogBinding::load_as_daemon`), so the answer is what would stop
    /// running. One rule for every kind of runtime (managed, adopted, and an engine of the
    /// configuration): a removal is refused for the rows the window cannot move. A text that does not
    /// load whole is read as its own file, the same fall-back `configured::defined` uses, so a
    /// refusal still names what the file states.
    fn models_on(&self, pin: &CatalogBinding, text: &str, id: &str) -> Vec<String> {
        match pin.load_as_daemon(text) {
            Ok(config) => config
                .models
                .iter()
                .filter(|model| model.backend_runtime == id)
                .map(|model| model.key.clone())
                .collect(),
            Err(_) => catalog::document(text)
                .map(|document| {
                    document
                        .models
                        .iter()
                        .filter(|model| model.runtime_id == id)
                        .map(|model| model.key.clone())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// Clears the way for `version_root`, the directory this install is about to create for the
    /// runtime `id`. A directory that is already there is removed only when it is provably the
    /// unfinished work of an earlier install: a real directory (not a link) directly inside the
    /// runtime's own directory, carrying the install marker of a process that is no longer
    /// running, and used by no registration or catalog entry. Anything else is left exactly as
    /// it is and the install stops, naming the path.
    fn clear_stale_version_root(&self, id: &str, version_root: &Path) -> Result<(), ProductError> {
        let Ok(metadata) = std::fs::symlink_metadata(version_root) else {
            return Ok(());
        };
        let path = || version_root.to_path_buf();
        if !metadata.is_dir() {
            return Err(ProductError::VersionDirectoryNotPlain { path: path() });
        }
        if self.runtime_dir_in_use(version_root)? {
            return Err(ProductError::VersionDirectoryInUse { path: path() });
        }
        // A path that cannot be resolved counts as "not directly inside", which refuses below.
        let expected = self
            .inner
            .paths
            .runtimes
            .canonicalize()
            .ok()
            .map(|runtimes| runtimes.join(id));
        let actual = version_root
            .parent()
            .and_then(|parent| parent.canonicalize().ok());
        if expected.is_none() || expected != actual {
            return Err(ProductError::VersionDirectoryMisplaced { path: path() });
        }
        let Some(marker) = InstallMarker::read(version_root) else {
            return Err(ProductError::VersionDirectoryUnmarked { path: path() });
        };
        if marker.installer_running() {
            return Err(ProductError::VersionDirectoryBusy {
                path: path(),
                pid: marker.pid.get(),
            });
        }
        // `remove_dir_all` unlinks a link it meets inside, it never follows one.
        std::fs::remove_dir_all(version_root).map_err(|source| {
            ProductError::VersionDirectoryStuck {
                path: path(),
                source,
            }
        })
    }

    /// Whether a registered runtime (current or previous revision) or a catalog backend uses
    /// `directory` or something inside it, by path and by canonical path. This is a second
    /// veto next to the install marker (a marker that outlived a registration must not make a
    /// used directory removable); it is not what makes a directory removable.
    fn runtime_dir_in_use(&self, directory: &Path) -> Result<bool, ProductError> {
        // best effort: a directory that cannot be resolved is compared as written
        let target = directory.canonicalize().ok();
        let same = |candidate: &Path| {
            candidate.starts_with(directory)
                || target.as_ref().is_some_and(|target| {
                    candidate
                        .canonicalize()
                        .is_ok_and(|resolved| resolved.starts_with(target))
                })
        };
        let registered = self.persisted_state()?.runtimes.iter().any(|runtime| {
            runtime.runtime_dir.as_deref().is_some_and(&same)
                || runtime
                    .previous
                    .iter()
                    .any(|revision| revision.runtime_dir.as_deref().is_some_and(&same))
        });
        if registered {
            return Ok(true);
        }
        let catalog = self
            .catalog_text()?
            .parse::<toml::Table>()
            .map_err(CatalogError::TomlSyntax)?;
        Ok(catalog
            .get("backends")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::map::Map::values)
            .any(|backend| {
                backend
                    .get("runtime_dir")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|path| same(Path::new(path)))
            }))
    }

    fn lock_operations(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner.operation_lock.lock_recover()
    }

    /// The guard of one read-modify-write of `product-state.json`: take it before the read and keep
    /// it past the write. Taken under the operation lock or without it, never the other way round.
    fn lock_state(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner.state_lock.lock_recover()
    }

    fn require_lifecycle_permission(&self) -> Result<(), ProductError> {
        let snapshot = self.inner.snapshot.lock_recover();
        if snapshot.status.is_some()
            && !snapshot.owns_supervisor
            && !snapshot.attached_lifecycle_allowed
        {
            Err(ProductError::ExternallyOwned)
        } else {
            Ok(())
        }
    }

    /// One request to the supervisor's control socket. A 2xx reply is its JSON, or
    /// `{"response": <text>}` when it is not JSON; any other reply is the `error` text it
    /// carries, or its JSON text.
    fn control_request(
        &self,
        method: &str,
        path: &str,
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, ProductError> {
        let client = ControlClient::new(&self.inner.paths.socket)
            .with_max_response_bytes(MAX_PROXIED_REPLY_BYTES);
        let reply = match (method, body.is_null()) {
            ("GET", _) => client.get_text(path, timeout),
            ("POST", true) => client.post_empty_text(path, timeout),
            ("POST", false) => client.post_text(path, body, timeout),
            _ => return Err(ProductError::MethodNotAllowed),
        };
        reply.map(|text| reply_value(&text)).map_err(control_error)
    }

    fn refresh_snapshot(&self) -> Result<(), ProductError> {
        let read = self.read_refresh()?;
        self.apply_refresh(read);
        Ok(())
    }

    fn refresh_cached_status(&self) {
        if let Some(status) = self.read_status() {
            self.inner.snapshot.lock_recover().status = Some(status);
        }
    }

    /// The supervisor's `/status` as the snapshot keeps it. The reply is read as the daemon's own
    /// type and written back, so a reply that is not JSON, or has a field of the wrong type,
    /// reads as no supervisor. That is all it guarantees: any JSON object decodes (to a status
    /// with every field at its default), and a word this build does not know is kept as
    /// `unknown`.
    fn read_status(&self) -> Option<serde_json::Value> {
        ControlClient::new(&self.inner.paths.socket)
            .with_max_response_bytes(MAX_PROXIED_REPLY_BYTES)
            .get::<StatusDto>("/status", Duration::from_secs(2))
            .ok()
            .map(|status| crate::protocol::to_value(&status))
    }

    fn update_ownership(&self, link: SupervisorLink) {
        let (owns, lifecycle_allowed) = match link {
            SupervisorLink::Owned => (true, true),
            SupervisorLink::Attached { lifecycle_allowed } => (false, lifecycle_allowed),
        };
        let mut snapshot = self.inner.snapshot.lock_recover();
        snapshot.owns_supervisor = owns;
        snapshot.attached_lifecycle_allowed = lifecycle_allowed;
    }

    fn set_error(&self, error: Option<String>) {
        self.inner.snapshot.lock_recover().last_error = error;
    }
}

/// Removes the install marker from `directory`, whose runtime is registered or has been
/// removed with its files kept. No marker is fine; one that cannot be removed is returned as text
/// for the job's result, never dropped.
fn forget_install_marker(directory: &Path) -> Option<String> {
    match std::fs::remove_file(directory.join(INSTALL_MARKER)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Some(format!(
            "could not remove the install marker in {}: {error}; a later install of this version stops until it is removed",
            directory.display()
        )),
        _ => None,
    }
}

/// Removes a directory an install created. One that is already gone is fine; one that cannot be
/// removed is returned, with the error that stopped it, for the job's result: never dropped.
fn cleanup_failure(directory: &Path) -> Option<RemoveFailed> {
    match std::fs::remove_dir_all(directory) {
        Err(source) if source.kind() != std::io::ErrorKind::NotFound => Some(RemoveFailed {
            directory: directory.to_path_buf(),
            source,
        }),
        _ => None,
    }
}

/// A job result message with its warnings, in the form the export action uses.
fn with_warnings(message: &str, warnings: &[String]) -> String {
    if warnings.is_empty() {
        message.to_string()
    } else {
        format!("{message}. Warning: {}", warnings.join("; "))
    }
}

fn action_label(action: &ProductAction) -> String {
    match action {
        ProductAction::Refresh => "Refresh status".into(),
        ProductAction::FindInstallPlan { backend, .. } => format!("Prepare {backend} recipe"),
        ProductAction::SearchModels { query } => format!("Search Hugging Face for {query}"),
        ProductAction::DownloadModel { repo, file, .. } => format!("Download {file} of {repo}"),
        ProductAction::DiscardDownload { repo, file, .. } => {
            format!("Discard the partial download {file} of {repo}")
        }
        ProductAction::PrepareModel { .. } => "Prepare model".into(),
        ProductAction::FetchPrepareNeeds { .. } => "Fetch what the preparation needs".into(),
        ProductAction::DownloadAppUpdate => "Download the app update".into(),
        ProductAction::SampleInference { model, .. } => format!("Sample inference: {model}"),
        ProductAction::Preflight { .. } => "Check configuration".into(),
        ProductAction::SaveCatalog { .. } | ProductAction::SaveSettings { .. } => {
            "Save configuration".into()
        }
        ProductAction::SavePreset { name, .. } => format!("Save preset {name}"),
        ProductAction::RegisterModel { draft }
        | ProductAction::RegisterBackendModel { draft, .. } => {
            format!("Register model {}", draft.key)
        }
        ProductAction::EditModel { key, .. } => format!("Edit model {key}"),
        ProductAction::ApplyProfileEdits(request) => {
            format!("Apply profile edits {}", request.key)
        }
        ProductAction::SetModelEngine { key, runtime } => {
            format!("Switch model {key} to runtime {runtime}")
        }
        ProductAction::MoveModels { from, to } => {
            format!("Move the models of runtime {from} to runtime {to}")
        }
        ProductAction::SetDefaultModel { key } => format!("Set default model {key}"),
        ProductAction::SetVision { key, on, .. } => {
            format!(
                "Switch images {} for model {key}",
                if *on { "on" } else { "off" }
            )
        }
        ProductAction::RemoveModel { key, .. } => format!("Remove model {key}"),
        ProductAction::ArchiveModel { key, .. } => format!("Archive model {key}"),
        ProductAction::ArchiveModels { keys } => {
            format!("Archive {} model cards", keys.len())
        }
        ProductAction::UnarchiveModel { key } => format!("Unarchive model {key}"),
        ProductAction::SetRole { name, model, .. } => format!("Set role {name} of model {model}"),
        ProductAction::ClearRole { name } => format!("Clear role {name}"),
        ProductAction::AdoptRuntime { registration } => {
            format!("Adopt {} runtime", registration.backend)
        }
        ProductAction::InstallRuntime { plan, .. } => format!("Install {}", plan.label),
        ProductAction::RollbackRuntime { id } => format!("Roll back runtime {id}"),
        ProductAction::RemoveRuntime { id, .. } => format!("Remove runtime {id}"),
        ProductAction::StoreCredential { name, .. } => format!("Store credential {name}"),
        ProductAction::RemoveCredential { name } => format!("Remove credential {name}"),
        ProductAction::SetAutostart { enabled } => format!("Set autostart {enabled}"),
        ProductAction::ExportCatalog { .. } => "Export catalog".into(),
        ProductAction::ExportDiagnostics { .. } => "Export diagnostics".into(),
        ProductAction::Control { command } => format!("Control: {command:?}"),
    }
}

fn job_slug(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .take(48)
        .collect()
}

/// The catalog `text` without the block of runtime `id`; `None` when it has none (the registration
/// is all that is left of the runtime, as after a crash between the two writes of an adoption), so
/// that nothing is to be written.
fn remove_backend_table(text: &str, id: &str) -> Result<Option<String>, CatalogError> {
    let mut root = text
        .parse::<toml::Table>()
        .map_err(CatalogError::TomlSyntax)?;
    let removed = root
        .get_mut("backends")
        .and_then(toml::Value::as_table_mut)
        .and_then(|backends| backends.remove(id));
    if removed.is_none() {
        return Ok(None);
    }
    toml::to_string_pretty(&root)
        .map(Some)
        .map_err(CatalogError::TomlWrite)
}

fn remove_artifact_explicitly(path: &Path) -> Result<(), ProductError> {
    let metadata =
        std::fs::symlink_metadata(path).map_err(|source| ProductError::InspectArtifact {
            path: path.to_path_buf(),
            source,
        })?;
    if metadata.file_type().is_symlink() {
        return Ok(std::fs::remove_file(path)?);
    }
    if metadata.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
    .map_err(|source| ProductError::DeleteArtifact {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes an export next to nothing that exists, atomically, create-only and in `mode`:
/// `Mode::Shared` for a portable catalog, which is made to be handed on, and `Mode::Private` for a
/// diagnostic package, which is not. `Ok(Some(warning))` means the file is in place and only flushing its folder to
/// disk failed: the export happened, and a retry would be refused because it is there.
fn write_export(path: &Path, bytes: &[u8], mode: Mode) -> Result<Option<String>, ProductError> {
    if path.exists() {
        return Err(ProductError::ExportExists {
            path: path.to_path_buf(),
        });
    }
    let parent = path.parent().ok_or(ProductError::ExportNoParent)?;
    if !parent.is_dir() {
        return Err(ProductError::ExportFolderMissing {
            path: parent.to_path_buf(),
        });
    }
    // Create-only: a file that appears at `path` between the check above and the rename is not
    // replaced, whoever made it.
    match crate::platform::fs::write_new_guarded(path, bytes, mode, |_| Ok(())) {
        Ok(()) => Ok(None),
        Err(error) if crate::platform::fs::was_published(&error) => Ok(Some(format!(
            "{} was written, but its folder could not be synchronized to disk: {error}",
            path.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(ProductError::ExportExists {
                path: path.to_path_buf(),
            })
        }
        Err(source) => Err(ProductError::WriteExport {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// The hardware inventory: the tools the `PATH` of `facts` holds, the cards of `nvidia-smi` **and**,
/// on Linux, the AMD and Intel cards below `sysfs` behind them, and the shape of the host. Nothing
/// is executed for the cards of the second kind: they are files (`product::gpu_sysfs`). A PC with
/// no other card lists the graphics of its processor when they own 4 GiB or more
/// (`product::processor_graphics`).
fn inspect_hardware(facts: &HostFacts) -> HardwareInventory {
    let tools = locate_tools(&facts.path);
    let found: BTreeSet<&Path> = tools
        .iter()
        .filter(|tool| tool.name == "nvidia-smi")
        .filter_map(|tool| tool.path.as_deref())
        .collect();
    let mut gpu = found
        .into_iter()
        .flat_map(query_gpus)
        .collect::<Vec<GpuDevice>>();
    gpu.extend(sysfs_cards(&facts.sysfs));
    gpu.extend(super::gpu_adapters::amd_cards(&facts.adapters));
    let listed = super::processor_graphics::settle(
        gpu,
        super::gpu_adapters::amd_processor_graphics(&facts.adapters),
    );
    let memory_bytes = crate::platform::machine::memory_total();
    let mut inventory = HardwareInventory {
        os: std::env::consts::OS.into(),
        architecture: std::env::consts::ARCH.into(),
        cpu_threads: std::thread::available_parallelism().map_or(1, usize::from),
        cpu_name: crate::platform::machine::cpu_name(),
        memory_bytes,
        tools,
        gpu: listed.gpu,
        processor_graphics: listed.processor_graphics,
        ..HardwareInventory::default()
    };
    if inventory.memory_bytes.is_none() {
        inventory
            .notes
            .push("Host memory could not be detected on this platform.".into());
    }
    inventory
}

/// Where the hardware inventory looks on this host: the `PATH` it searches for the tools, and the
/// places of the AMD and Intel cards. The production open takes the system's own; a test hands a
/// tree of its own (`ProductService::open_with_hardware`), because a test reads no `sysfs` of the
/// person's host and starts no `nvidia-smi` of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HostFacts {
    /// A `PATH` value: the directories the tools are looked for in.
    path: std::ffi::OsString,
    /// Where the kernel's cards are.
    sysfs: SysfsRoots,
    /// The display adapters the system lists, where it lists them as text.
    adapters: Vec<crate::platform::machine::DisplayAdapter>,
}

impl HostFacts {
    /// The places of this system.
    fn of_this_system() -> Self {
        Self {
            path: std::env::var_os("PATH").unwrap_or_default(),
            sysfs: SysfsRoots::of_this_system(),
            adapters: crate::platform::machine::display_adapters(),
        }
    }
}

/// Where the inventory reads the AMD and Intel cards of a Linux host: the DRM entries of `sysfs`
/// and the database of PCI names. The system's own places come from `platform::machine`, the module
/// that is allowed to name them (style rule 6); a test hands a tree of its own, and no test reads
/// the system's `sysfs` (`ProductService::open_with_hardware`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SysfsRoots {
    /// The kernel's DRM entries, one per card and one per connector. A system that serves no cards
    /// as files names an empty root here, and the reader of a root that is not there answers no
    /// card.
    drm: PathBuf,
    /// The database of PCI vendor and device names, newest place first: none on a system that
    /// ships none, which leaves a card the name made from the ids its own files stated.
    pci_ids: Vec<PathBuf>,
}

impl SysfsRoots {
    /// The places this system serves its cards from.
    #[cfg(target_os = "linux")]
    fn of_this_system() -> Self {
        Self {
            drm: crate::platform::machine::sysfs_drm_root().to_path_buf(),
            pci_ids: crate::platform::machine::pci_ids_paths()
                .into_iter()
                .map(PathBuf::from)
                .collect(),
        }
    }

    /// A system that serves no cards as files: no root, and no database beside one.
    #[cfg(not(target_os = "linux"))]
    fn of_this_system() -> Self {
        Self::default()
    }
}

/// The AMD and Intel cards below `sysfs`, named by the PCI id database beside them.
#[cfg(target_os = "linux")]
fn sysfs_cards(sysfs: &SysfsRoots) -> Vec<GpuDevice> {
    let ids: Vec<&Path> = sysfs.pci_ids.iter().map(PathBuf::as_path).collect();
    super::gpu_sysfs::read_cards(&sysfs.drm, &ids)
}

/// A system with no `sysfs` has no files of its AMD and Intel cards, and the inventory stays what
/// `nvidia-smi` reports: the roots of such a system name no directory (their own `of_this_system`
/// leaves them empty), and the reader of a root that is not there answers no card.
#[cfg(not(target_os = "linux"))]
fn sysfs_cards(sysfs: &SysfsRoots) -> Vec<GpuDevice> {
    let ids: Vec<&Path> = sysfs.pci_ids.iter().map(PathBuf::as_path).collect();
    super::gpu_sysfs::read_cards(&sysfs.drm, &ids)
}

/// The tools the product looks for on the host.
const TOOLS: [&str; 7] = [
    "nvidia-smi",
    "python3",
    "python",
    "uv",
    "git",
    "cmake",
    "ninja",
];

/// Each of [`TOOLS`] with the first file of that name in `path`, a `PATH` value. A program is a
/// file with the platform's executable suffix (`nvidia-smi.exe` on Windows).
fn locate_tools(path: &std::ffi::OsStr) -> Vec<ToolAvailability> {
    locate_tools_with(path, std::env::consts::EXE_SUFFIX)
}

/// [`locate_tools`] for programs whose files end in `suffix`.
fn locate_tools_with(path: &std::ffi::OsStr, suffix: &str) -> Vec<ToolAvailability> {
    TOOLS
        .into_iter()
        .map(|tool| ToolAvailability {
            name: tool.into(),
            path: std::env::split_paths(path)
                .map(|dir| dir.join(format!("{tool}{suffix}")))
                .find(|candidate| candidate.is_file()),
        })
        .collect()
}

/// The cards `nvidia-smi` at `program` lists; none when it cannot run or does not answer in time.
fn query_gpus(program: &Path) -> Vec<GpuDevice> {
    crate::gpu::inventory_csv(program).map_or_else(|_| Vec::new(), |csv| parse_gpu_rows(&csv))
}

/// One card per line of `nvidia-smi --format=csv,noheader,nounits` output: name, memory in MiB,
/// driver version, compute capability. A column that is missing (an older driver has no
/// `compute_cap`) or not a figure (`[N/A]`) reads as `None`; no figure is ever guessed.
fn parse_gpu_rows(csv: &str) -> Vec<GpuDevice> {
    csv.lines()
        .filter_map(|line| {
            let columns = line.split(',').map(str::trim).collect::<Vec<_>>();
            let name = columns.first()?;
            Some(GpuDevice {
                name: (*name).into(),
                memory_mib: columns.get(1).and_then(|value| value.parse().ok()),
                driver: columns.get(2).map(|value| (*value).into()),
                compute_cap: columns.get(3).and_then(|value| value.parse().ok()),
            })
        })
        .collect()
}

/// The most bytes of a supervisor reply the product proxies: the dashboard and telemetry are
/// larger than what the other clients of the control socket accept.
const MAX_PROXIED_REPLY_BYTES: usize = 16 * 1024 * 1024;

/// A reply body as the product shows it: its JSON, or `{"response": <text>}`.
fn reply_value(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|_| serde_json::json!({"response": text}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    #[cfg(unix)]
    use crate::platform::process::spawn_owned;
    use crate::testkit::TempDir;

    struct AcceptSchema;
    impl CatalogValidator for AcceptSchema {
        fn validate(&self, path: &Path) -> Result<(), Cause> {
            let text = std::fs::read_to_string(path).map_err(Cause::new)?;
            text.parse::<toml::Table>().map_err(Cause::new)?;
            Ok(())
        }
    }

    /// Two models whose weights and backend program do not exist: the inventory lists them and
    /// the strict check fails on them.
    fn catalog_without_weights(model_dir: &Path) -> String {
        let mut text = format!(
            r#"
[settings]
default_model = "primary"
fallback_model = "safe"
default_preset = "balanced"
default_port = 18081
model_dir = {model_dir:?}

[backends.llama-cpp]
kind = "llama-cpp"
program = "runtimes/llama-cpp/missing-server"
"#
        );
        for key in ["primary", "safe"] {
            text.push_str(&format!(
                r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#
            ));
        }
        text
    }

    #[test]
    fn first_run_is_empty_and_never_starts_a_model_or_supervisor() {
        let tmp = TempDir::new("product-first-run");
        let paths = super::super::ProductPaths::from_root(tmp.join("app"));
        let service = ProductService::open_with_validator(
            paths,
            "missing-control-for-test".into(),
            Arc::new(AcceptSchema),
        )
        .unwrap();
        let snapshot = service.snapshot();
        assert!(!snapshot.catalog.configured);
        assert!(snapshot.catalog.models.is_empty());
        assert!(snapshot.runtimes.is_empty());
        assert!(!service.owns_supervisor());
    }

    /// A service in `tmp` that treats `deadline` as the time a supervisor has to stop.
    #[cfg(unix)]
    pub(super) fn service_with_stop_deadline(tmp: &TempDir, deadline: Duration) -> ProductService {
        let paths = super::super::ProductPaths::from_root(tmp.join("app"));
        ProductService::open_with_validator(
            paths,
            "unused-control-binary".into(),
            Arc::new(AcceptSchema),
        )
        .unwrap()
        .with_stop_deadline(deadline)
    }

    /// Make `service` the owner of a supervisor that ignores TERM and parks a `sleep` child in
    /// its group, whose pid it writes to `marker`.
    #[cfg(unix)]
    pub(super) fn adopt_stubborn_supervisor(service: &ProductService, marker: &Path) -> u32 {
        let mut command = Command::new("sh");
        command.arg("-c").arg(format!(
            "trap '' TERM; sleep 60 & echo $! > {}; wait",
            marker.display()
        ));
        let child = spawn_owned(&mut command).unwrap();
        let pid = child.id();
        service.adopt_supervisor(child);
        pid.get()
    }

    #[cfg(unix)]
    pub(super) fn pid_from(path: &Path) -> u32 {
        crate::testkit::wait_for(
            "a process to report its pid",
            crate::testkit::PATIENCE,
            || std::fs::read_to_string(path).ok()?.trim().parse().ok(),
        )
    }

    /// Alive and not a zombie: a killed process nobody has reaped yet is gone.
    #[cfg(unix)]
    pub(super) fn is_running(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| !stat.contains(") Z "))
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_owned_does_not_hold_the_supervisor_lock_while_waiting() {
        let tmp = TempDir::new("product-stop-lock");
        let service = service_with_stop_deadline(&tmp, Duration::from_secs(2));
        adopt_stubborn_supervisor(&service, &tmp.join("sleeper.pid"));
        let stopping = {
            let service = service.clone();
            std::thread::spawn(move || service.shutdown_owned())
        };

        // The handle leaves the slot as the shutdown starts; taking the lock must not wait for
        // the supervisor to stop.
        let started = Instant::now();
        crate::testkit::wait_until(
            "shutdown_owned to take the supervisor",
            crate::testkit::PATIENCE,
            || service.slot_is(|slot| !matches!(slot, OwnedSupervisor::Running(_))),
        );
        assert!(
            started.elapsed() < Duration::from_secs(1) && !stopping.is_finished(),
            "the supervisor lock was held until the shutdown finished"
        );
        assert!(
            stopping.join().unwrap().is_err(),
            "the stubborn supervisor outlived the deadline"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_second_shutdown_waits_for_the_stop_in_progress() {
        let tmp = TempDir::new("product-stop-twice");
        let service = service_with_stop_deadline(&tmp, Duration::from_secs(1));
        let supervisor = adopt_stubborn_supervisor(&service, &tmp.join("sleeper.pid"));
        let first = {
            let service = service.clone();
            std::thread::spawn(move || service.shutdown_owned())
        };
        crate::testkit::wait_until(
            "the first stop to be under way",
            crate::testkit::PATIENCE,
            || service.slot_is(|slot| matches!(slot, OwnedSupervisor::Stopping)),
        );
        assert!(
            service.owns_supervisor(),
            "a supervisor being stopped is still ours"
        );

        // The slot is empty while the first stop waits, but the supervisor is still running:
        // reporting it stopped would let a quitting window exit with the daemon behind it.
        service.shutdown_owned().unwrap();

        assert!(
            !is_running(supervisor),
            "the second shutdown returned while the supervisor was still running"
        );
        assert!(
            first.join().unwrap().is_err(),
            "the first stop hit its deadline"
        );
        assert!(!service.owns_supervisor());
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_owned_timeout_terminates_the_whole_group() {
        let tmp = TempDir::new("product-stop-group");
        let service = service_with_stop_deadline(&tmp, Duration::from_millis(300));
        let marker = tmp.join("sleeper.pid");
        let supervisor = adopt_stubborn_supervisor(&service, &marker);
        let sleeper = pid_from(&marker);

        let error = service.shutdown_owned().unwrap_err();

        assert!(
            matches!(error, ProductError::SupervisorKilled { seconds: 0 }),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .ends_with("and was killed with its process group"),
            "{error}"
        );
        assert!(!is_running(supervisor), "the supervisor survived");
        crate::testkit::wait_until(
            "the supervisor's child to die with its group",
            crate::testkit::PATIENCE,
            || !is_running(sleeper),
        );
        assert!(!service.owns_supervisor());
        assert!(service.slot_is(|slot| matches!(slot, OwnedSupervisor::None)));
    }

    #[cfg(unix)]
    #[test]
    fn a_cancelled_supervisor_start_kills_the_whole_daemon_group() {
        let tmp = TempDir::new("product-start-cancel");
        let marker = tmp.join("sleeper.pid");
        let daemon = tmp.join("control-binary");
        crate::testkit::backend::write_fake_server(
            &daemon,
            &format!(
                "#!/usr/bin/env bash\nsleep 60 &\necho $! > {}\nwait\n",
                marker.display()
            ),
        );
        let paths = super::super::ProductPaths::from_root(tmp.join("app"));
        let service =
            ProductService::open_with_validator(paths, daemon, Arc::new(AcceptSchema)).unwrap();
        let job = service.inner.jobs.create("start", tmp.join("job.log"));
        let starting = {
            let (service, job) = (service.clone(), job.clone());
            std::thread::spawn(move || service.start_supervisor(&job))
        };
        let sleeper = pid_from(&marker);

        service.cancel_job(job.id()).unwrap();

        let cancelled = starting.join().unwrap().unwrap_err();
        assert!(cancelled.is_cancelled(), "{cancelled:?}");
        assert_eq!(cancelled.to_string(), "operation cancelled");
        crate::testkit::wait_until(
            "the daemon's child to die with its group",
            crate::testkit::PATIENCE,
            || !is_running(sleeper),
        );
        assert!(!service.owns_supervisor());
    }

    #[test]
    fn a_state_file_with_the_retired_shutdown_on_exit_key_still_opens() {
        let tmp = TempDir::new("product-old-state");
        let paths = super::super::ProductPaths::from_root(tmp.join("app"));
        storage::ensure_private_layout(&paths).unwrap();
        std::fs::write(
            &paths.state,
            r#"{"runtimes":[],"autostart_enabled":true,"shutdown_on_exit":true}"#,
        )
        .unwrap();

        let service =
            ProductService::open_with_validator(paths, "unused".into(), Arc::new(AcceptSchema))
                .unwrap();

        assert!(
            service.snapshot().autostart_enabled,
            "the other keys are kept"
        );
    }

    #[test]
    fn in_process_validator_matches_the_cli_report() {
        let dir = TempDir::new("in-process-validator");
        let catalog = dir.write("catalog.toml", catalog_without_weights(dir.path()));
        let config = Config::load(&catalog).unwrap();
        // A daemon in a place of the test's own: a test process never resolves the person's own.
        let places = doctor::DaemonPlaces::of_testkit();
        let validator = Arc::new(InProcessValidator::for_daemon(
            places.socket.clone(),
            places.log_dir.clone(),
        ));

        // `ib doctor --inventory` prints the report; the validator hands back the same text.
        let inventory = validator.preflight(&catalog, None, false).unwrap();
        let printed =
            crate::doctor::report(&catalog, &config, &["--inventory".to_owned()], &places).unwrap();
        assert_eq!(inventory, printed.trim());
        assert!(inventory.starts_with(&format!("CONFIG={}\n", catalog.display())));
        assert!(inventory.contains("\nFALLBACK_MODEL=safe\n"));
        validator.validate(&catalog).unwrap();

        // A failing check carries the text `ib doctor` prints after `error: `.
        let args = ["--strict".to_owned(), "primary".to_owned()];
        let cli_error = crate::doctor::report(&catalog, &config, &args, &places).unwrap_err();
        let strict = validator
            .preflight(&catalog, Some("primary"), true)
            .unwrap_err()
            .to_string();
        assert_eq!(strict, format!("error: {cli_error}"));
        assert!(strict.starts_with("error: doctor validation failed: primary: "));

        // An invalid catalog fails before any report, with the loader's text.
        let broken = dir.write("broken.toml", "[settings\n");
        let load_error = Config::load(&broken).unwrap_err();
        assert_eq!(
            validator.validate(&broken).unwrap_err().to_string(),
            format!("error: {load_error}").trim()
        );
    }
}

mod actions;
mod active_model;
mod app_update;
use active_model::status_active_model;
#[cfg(all(test, unix))]
mod archive_model_tests;
mod archiving;
pub(crate) use archiving::{tree_bytes, work_dirs_named};
mod autostart;
mod binding;
mod configured;
mod control_actions;
mod devices;
mod driver;
// `pub(super)` so `product` can re-export `HfError` the way it re-exports the other module errors.
mod diagnostics;
mod engines;
mod folder_setup;
pub(super) mod hf;
mod hibernation;
pub(super) mod move_models;
mod orphan_roles;
#[cfg(test)]
mod orphan_roles_tests;
mod poly_tokenizer;
mod preflight;
mod prepare_model;
mod profile_apply;
pub(super) mod refusal;
mod reinstall;
mod remove_configured;
mod remove_files;
#[cfg(test)]
mod remove_files_tests;
#[cfg(test)]
mod remove_reader_tests;
mod roles;
mod runtime_actions;
mod runtime_ids;
pub(super) mod sample;
pub(super) mod scrub;
mod set_engine;
mod source_plan;
mod start_check;
#[cfg(test)]
mod start_check_tests;
mod starter;
mod strata_component;
mod strata_glimmer;
mod strata_inkling;
mod strata_own;
mod strata_qwen4;
mod strata_qwen4_gguf;
mod strata_qwen4_main;
pub(crate) mod strata_setup;
mod tariff;
pub(super) mod vision;
#[cfg(test)]
mod vision_edge0_tests;
#[cfg(test)]
mod vision_tests;
use binding::catalog_state_of;
pub(crate) use binding::{CatalogBinding, UserCatalog};
use refusal::control_error;

#[cfg(all(test, unix))]
mod hardware_tests;

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod binding_tests;
#[cfg(all(test, unix))]
mod move_models_tests;
#[cfg(test)]
mod preflight_tests;
#[cfg(test)]
mod profile_apply_tests;
#[cfg(test)]
mod profile_edit_tests;
#[cfg(all(test, unix))]
mod set_engine_tests;

#[cfg(test)]
mod catalog_state_tests;
#[cfg(test)]
mod starter_tests;

#[cfg(test)]
mod service_tests;

#[cfg(all(test, unix))]
mod adopt_path_tests;
#[cfg(test)]
mod adopt_twice_tests;
#[cfg(all(test, unix))]
mod autostart_tests;
#[cfg(test)]
mod configured_tests;
#[cfg(test)]
mod driver_tests;
#[cfg(test)]
mod engines_tests;
#[cfg(test)]
mod model_file_taken_tests;
#[cfg(all(test, unix))]
mod readopt_tests;
#[cfg(all(test, unix))]
mod registered_quant_tests;

#[cfg(test)]
mod register_order_tests;
#[cfg(test)]
mod remove_configured_tests;
#[cfg(test)]
mod runtime_ids_tests;

#[cfg(all(test, unix))]
mod control_tests;
#[cfg(all(test, unix))]
mod hibernation_tests;
#[cfg(all(test, unix))]
mod tariff_tests;

#[cfg(test)]
mod refusal_tests;

#[cfg(all(test, unix))]
mod refusal_wire_tests;

#[cfg(all(test, unix))]
mod roles_tests;

#[cfg(all(test, unix))]
mod stop_tests;

#[cfg(all(test, unix))]
mod export_tests;

#[cfg(all(test, unix))]
mod multi_archive_tests;

#[cfg(all(test, unix))]
mod runtime_dir_install_tests;

#[cfg(test)]
mod first_run_catalog_tests;

#[cfg(all(test, unix))]
mod strata_managed_tests;

#[cfg(all(test, unix))]
mod diagnostics_tests;

#[cfg(all(test, unix))]
mod diagnostics_leak_tests;

#[cfg(all(test, unix))]
mod diagnostics_start_log_tests;

#[cfg(all(test, unix))]
mod diagnostics_corpus_tests;

#[cfg(test)]
mod scrub_tests;

/// The in-process validator of the tests: the daemon it checks for listens and logs in a
/// directory of the test's own, so a test process never resolves the person's own.
#[cfg(test)]
pub(crate) fn testkit_validator() -> Arc<InProcessValidator> {
    let places = doctor::DaemonPlaces::of_testkit();
    Arc::new(InProcessValidator::for_daemon(
        places.socket,
        places.log_dir,
    ))
}

#[cfg(test)]
mod scrub_values_tests;

#[cfg(test)]
mod build_beside_tests;

#[cfg(test)]
mod find_plan_tests;

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod source_plan_tests;

#[cfg(test)]
mod install_checks_devices_tests;
#[cfg(test)]
mod install_lock_tests;

#[cfg(test)]
mod record_devices_tests;

#[cfg(test)]
mod job_text_tests;

#[cfg(test)]
mod gpu_inventory_tests;

#[cfg(all(test, unix))]
mod python_live_tests;

#[cfg(all(test, unix))]
mod strata_live_tests;

#[cfg(all(test, unix))]
mod basalt_live_tests;
