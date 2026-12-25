//! The supervisor owns the one model process of the daemon (and the approval sidecar): its state,
//! construction and accessors live here, and the work is split by responsibility into submodules
//! that each add an `impl Supervisor` block.
//!
//! `lifecycle` (unload, start, switch, restart, runtime-mode changes) is built on the launch
//! pipeline `start` and the teardown `stop`; `prepared` is what a worker route reads before it
//! takes the lock (the credentials of the launch, read before the old model stops); `recovery` holds fallback, the approval sidecar, crash
//! recovery and reaping, whose state is its own `RecoveryState` held as `Supervisor::recovery`
//! and whose record is the domain `RecoveryRecord`, which `views` turns into the `RecoveryDto`
//! of the wire; `lease` the GPU leases and the context-probe lease, whose state is its
//! own `LeaseState` held as `Supervisor::lease`; `hibernation` parking
//! and waking the model, whose state is its own `SleepState` held as `Supervisor::sleep`;
//! `performance` the sampling and history of the running model and the host-performance leases,
//! whose state is its own `PerformanceState` held as `Supervisor::performance`.
//! `managed` is the process and bookkeeping of one model, held once for the
//! primary and once for the sidecar. `host` holds the seams to the machine (processes, GPU, clock)
//! and `gateway_host` the inference gateway's host trait. `request_telemetry` builds the
//! `request_telemetry` key of the status. `views` are the documents published to
//! readers and `history` the model-history writers, whose recorded failure is the typed
//! `HistoryErrorState`; `events`, `error`, `crash_bundle` and
//! `process_logs` write the event log, name what an operation fails with, publish a crash as one
//! directory and watch a child's output.

use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::credentials::Keyring;
use crate::gpu::model_share::{LaunchBaseline, ModelShare, ShareReading};
use crate::launch::{LaunchCommand, LaunchRequest};
#[cfg(all(test, unix))]
use crate::launcher::{build_command, fallback_request};
use crate::model_history::{ModelHistory, history_path};
#[cfg(all(test, unix))]
use crate::performance::PreparedPerformanceSession;
use crate::platform::host::Host;
#[cfg(all(test, unix))]
use crate::platform::process::signal_pid;
use crate::platform::process::{Output, Scope, Teardown};
#[cfg(all(test, unix))]
use crate::process_lifecycle::{configure_process_group, spawn_backend};
use crate::protocol::gpu::GpuDto;
use crate::protocol::preflight::PreflightFacts;
use crate::protocol::status::TransitionPhase;
use crate::raw_logs::RawLogStore;
#[cfg(all(test, unix))]
use crate::raw_logs::{LogRole, LogSource, LogStream};
#[cfg(all(test, unix))]
use crate::readiness::{
    HttpTarget, LaunchReporter, StartupProgress, run_http_readiness_poll,
    spawn_http_readiness_watcher, validate_http_readiness_response,
};
pub(crate) use crate::readiness::{TransitionHandle, TransitionSnapshot};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventSeverity};
use crate::units::{Generation, Mib, Pid, Port};
pub(crate) use error::{SupervisorError, is_preflight_block, preflight_facts};
pub(crate) use events::EventSubject;
use events::LastEvent;
use host::system_host;
pub(crate) use kv_shapes::KvShapeReads;
pub(crate) use lease::ContextProbeLease;
use lease::LeaseState;
pub(crate) use lifecycle::SwitchAsk;
use managed::ManagedModel;
use performance::PerformanceState;
pub(crate) use preflight::{PreflightAsk, ask_for_switch};
pub(crate) use prepared::Credentials;
pub(crate) use start::LaunchAsk;
#[cfg(all(test, unix))]
use std::fs;
#[cfg(all(test, unix))]
use std::io::{BufRead, BufReader, Read};
#[cfg(all(test, unix))]
use std::net::TcpListener;
use std::path::{Path, PathBuf};
#[cfg(all(test, unix))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
#[cfg(all(test, unix))]
use tests::fake_host::FakeHost;
pub(crate) use views::ControlSnapshot;
use views::{ModelsCache, StatsCache};
#[cfg(unix)]
pub(crate) use writeback::SYNCHRONOUS_SAVE_WORDS;
#[cfg(unix)]
use writeback::WritebackNotes;

#[cfg(all(test, unix))]
pub(crate) const PRIMARY_LIFECYCLE_RESERVED_ERROR: &str =
    "primary lifecycle is reserved by an active context probe";
#[cfg(all(test, unix))]
pub(crate) const DAEMON_SHUTTING_DOWN_ERROR: &str = "daemon is shutting down";

/// What `Supervisor::shutdown` could not stop. Its text is what the daemon reports on exit.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StopFailure {
    #[error("stopping the model failed during shutdown: {0}")]
    Model(#[source] SupervisorError),
    #[error("stopping the approval sidecar failed during shutdown: {0}")]
    Approval(#[source] SupervisorError),
}

#[derive(Debug)]
pub(crate) struct Supervisor {
    config: Config,
    /// Counts the catalogs `replace_config` has installed; part of the key of
    /// the model list and statistics caches.
    config_generation: u64,
    /// The whole seconds since the Unix epoch of the moment the catalog this daemon runs on was
    /// loaded: taken by the constructor that installed it, and by every `replace_config` that
    /// installs a new one. It is the `created` every row of a published routing view carries:
    /// stable across requests, and a catalog reload is the only thing that moves it.
    catalog_loaded_at: u64,
    /// Counts the routing views this daemon has published. Every change of what the public
    /// inference port is told — a catalog reload, a launch, a switch, a stop, an unexpected exit —
    /// takes the next number, and the port's cache keeps the greater one, so a slow refresh can
    /// never restore knowledge of a state that is gone. Moved under the Supervisor lock alone,
    /// which is the lock every publisher holds.
    routing_version: std::sync::atomic::AtomicU64,
    models_cache: Mutex<Option<ModelsCache>>,
    stats_cache: Mutex<Option<StatsCache>>,
    /// The cache dimensions of the model files the rows of the list are sized from, read once per
    /// version of a file.
    kv_shapes: Arc<kv_shapes::ShapeMemo>,
    /// The processes, GPU and clock this supervisor runs on; a test substitutes a fake.
    host: Host,
    /// Where the credentials of a launch are read from: the system store, or a stand-in in a
    /// test.
    keyring: Keyring,
    /// The fake behind `host`, when the test constructor built it: the handle a test sets answers
    /// on and reads calls from.
    #[cfg(all(test, unix))]
    fake_host: Option<FakeHost>,
    /// Moves the availability window on demand, which the frozen test clock
    /// cannot: the entry is then stale because the key it is compared with
    /// changed, not because the test overwrote the stored key.
    #[cfg(all(test, unix))]
    availability_skew: std::sync::atomic::AtomicU64,
    /// The ports a test lets a launch take out of the window after a lingering first choice
    /// (`backend_port`); unset, a port no draw of the test pool handed out.
    #[cfg(all(test, unix))]
    port_filter: Option<backend_port::PortFilter>,
    /// The model the daemon serves, and what it knows about it.
    primary: ManagedModel,
    /// The approval sidecar next to the primary: the same bookkeeping, kept apart.
    approval: ManagedModel,
    current_preset: Option<String>,
    current_prompt_cache: Option<crate::prompt_cache::CacheLaunch>,
    /// The hibernation state: the admission gate, the gateway the model sits behind, the policy
    /// file, the conversation archive and what the current launch has shown about its
    /// conversations. `supervisor/hibernation.rs` owns it; its fields are private there.
    pub(crate) sleep: hibernation::SleepState,
    /// One outgoing parent write survives a cache-disabled worker launch/stop.
    pending_prompt_cache_write: Option<crate::prompt_cache::PendingCacheWrite>,
    /// The engine builds whose staged capture this run has told about
    /// (`supervisor/writeback.rs`): the note is said once per build per run. The staged capture is
    /// the Unix path, so the set is Unix's.
    #[cfg(unix)]
    writeback_notes: WritebackNotes,
    /// The `--mtp` folders this run has warned of (`supervisor/draft_layers.rs`), once each.
    draft_layer_notes: draft_layers::DraftLayerNotes,
    current_mode: Option<String>,
    /// The free card memory and the machine's memory in use read just before the primary's last
    /// spawn: what the observer measures the model's share against (`gpu::model_share`).
    launch_baseline: LaunchBaseline,
    /// The catalog's default port as the public port last listened for it: the port a launch
    /// closes once the catalog names another default (`inference_gateway::retire`).
    listened_default: Port,
    /// The share of the card and of system memory the running launch's load took, kept from its
    /// first ready reading; the observer writes it into each board it publishes.
    model_share: ModelShare,
    next_primary_process_generation: Generation,
    /// The performance state: the session that samples the running model, the history its
    /// observations go to, the profile they are filed under, the electricity checkpoint, the
    /// recorded history failure and the host-performance leases of the two sides.
    /// `supervisor/performance.rs` owns it; its fields are private there.
    pub(crate) performance: PerformanceState,
    /// The recovery state: the approval sidecar's last start and the last fallback recovery,
    /// the recovery `/status` publishes, how far the last start got past the stop of the model
    /// that served, and the staged release whose confirmation is still owed.
    /// `supervisor/recovery.rs` owns it; its fields are private there.
    pub(crate) recovery: recovery::RecoveryState,
    /// The GPU-lease state: who borrows the card, what a lease unloaded, the reload waiting for
    /// the card to settle, the device memory a stop left to come back, and the primary's
    /// lifecycle generation. `supervisor/lease.rs` owns it; its fields are private there.
    pub(crate) lease: LeaseState,
    last_event: LastEvent,
    events: Arc<Mutex<EventLog>>,
    raw_logs: Arc<Mutex<RawLogStore>>,
    log_dir: Option<PathBuf>,
    last_crash_log_dir: Option<PathBuf>,
    last_model_file: Option<PathBuf>,
    terminal_output: bool,
    shutting_down: bool,
    shutdown_signal: Option<Arc<AtomicBool>>,
    transition: TransitionHandle,
    /// The engine builds read from the catalog's runtimes. Shared with the control plane, which
    /// asks them to refresh on a catalog load (they are read on their own thread); the supervisor
    /// only reads them.
    builds: Arc<EngineBuilds>,
}

/// What a restart of the primary (a lease that ends, a probe that restores the model) starts
/// from: the command as it was built, because the decorations are applied again at every start.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PrimaryLaunchState {
    built: LaunchCommand,
    preset: String,
    mode: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct UnloadOutcome {
    pub unloaded_model: Option<String>,
    pub freed_mib: Option<Mib>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct SwitchOutcome {
    pub requested_model: String,
    pub active_model: String,
    pub fallback_cause: Option<String>,
    /// What the memory preflight found when it was not a fit: the line of a warning, or of a
    /// block the request overrode. Absent when the launch fit, was not judged or was not asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preflight: Option<String>,
    /// The same finding as the figures it rested on, as the reply's typed `preflight_facts`
    /// object: what the words state, in numbers. Absent exactly when `preflight` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preflight_facts: Option<PreflightFacts>,
}

impl Supervisor {
    #[cfg(all(test, unix))]
    pub(crate) fn new(config: Config, last_model_file: Option<PathBuf>) -> Self {
        Self::with_terminal_output(config, last_model_file, true)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_terminal_output(
        config: Config,
        last_model_file: Option<PathBuf>,
        terminal_output: bool,
    ) -> Self {
        // Behavioral fixtures exercise the same release gate without measuring the host GPU or
        // contending with unrelated telemetry fixtures: they run on a fake host (see
        // `FakeHost::default` for what it answers).
        let fake = FakeHost::default();
        let mut supervisor =
            Self::with_host(config, last_model_file, terminal_output, None, fake.host());
        supervisor.fake_host = Some(fake);
        supervisor
            .lease
            .set_blind_wait_for_test(Duration::from_millis(25));
        supervisor
    }

    /// A supervisor on the machine it runs on.
    pub(crate) fn with_terminal_output_and_log_dir(
        config: Config,
        last_model_file: Option<PathBuf>,
        terminal_output: bool,
        log_dir: Option<PathBuf>,
    ) -> Self {
        Self::with_host(
            config,
            last_model_file,
            terminal_output,
            log_dir,
            system_host(),
        )
    }

    /// A supervisor on `host`: the system's in a daemon, a fake in tests.
    pub(crate) fn with_host(
        config: Config,
        last_model_file: Option<PathBuf>,
        terminal_output: bool,
        log_dir: Option<PathBuf>,
        host: Host,
    ) -> Self {
        let model_history = ModelHistory::open(log_dir.as_deref().map(history_path));
        let hold = config.settings.performance_hold;
        let listened_default = config.settings.default_port;
        let raw_logs = match &log_dir {
            Some(log_dir) => RawLogStore::with_persistence(1000, log_dir.clone()),
            None => RawLogStore::new(1000),
        };
        Self {
            config,
            config_generation: 0,
            catalog_loaded_at: crate::clock::unix_seconds(),
            routing_version: std::sync::atomic::AtomicU64::new(
                crate::protocol::routing::UNPUBLISHED,
            ),
            models_cache: Mutex::new(None),
            stats_cache: Mutex::new(None),
            kv_shapes: Arc::default(),
            host,
            keyring: Keyring::default(),
            #[cfg(all(test, unix))]
            fake_host: None,
            #[cfg(all(test, unix))]
            availability_skew: std::sync::atomic::AtomicU64::new(0),
            #[cfg(all(test, unix))]
            port_filter: None,
            primary: ManagedModel::default(),
            approval: ManagedModel::default(),
            current_preset: None,
            current_prompt_cache: None,
            sleep: hibernation::SleepState::new(),
            pending_prompt_cache_write: None,
            #[cfg(unix)]
            writeback_notes: WritebackNotes::default(),
            draft_layer_notes: draft_layers::DraftLayerNotes::default(),
            current_mode: None,
            launch_baseline: LaunchBaseline::default(),
            listened_default,
            model_share: ModelShare::default(),
            next_primary_process_generation: Generation::from(1),
            performance: PerformanceState::new(model_history, hold),
            recovery: recovery::RecoveryState::new(),
            lease: LeaseState::new(),
            last_event: LastEvent::of(EventKind::Initialized),
            events: Arc::new(Mutex::new(EventLog::new(500))),
            raw_logs: Arc::new(Mutex::new(raw_logs)),
            log_dir,
            last_crash_log_dir: None,
            last_model_file,
            terminal_output,
            shutting_down: false,
            shutdown_signal: None,
            transition: Arc::new(Mutex::new(TransitionSnapshot {
                phase: TransitionPhase::Idle,
                ..TransitionSnapshot::default()
            })),
            builds: Arc::new(EngineBuilds::static_only()),
        }
    }

    /// How a model's process is torn down: as far as its scope reaches, and loud on the console
    /// only when this supervisor runs with terminal output.
    fn teardown_of(&self, scope: Scope) -> Teardown {
        Teardown {
            scope,
            output: if self.terminal_output {
                Output::Terminal
            } else {
                Output::Silent
            },
        }
    }

    pub(crate) fn event_log(&self) -> Arc<Mutex<EventLog>> {
        Arc::clone(&self.events)
    }

    /// The log directory the daemon keeps its logs, history and energy ledger below; `None` for
    /// a supervisor without one.
    pub(crate) fn log_dir(&self) -> Option<&Path> {
        self.log_dir.as_deref()
    }

    pub(crate) fn raw_log_store(&self) -> Arc<Mutex<RawLogStore>> {
        Arc::clone(&self.raw_logs)
    }

    pub(crate) fn disconnect_event_subscribers(&self) {
        self.events.lock_recover().disconnect_subscribers();
    }

    pub(crate) fn current_port(&self) -> Option<Port> {
        self.primary.backend_port
    }

    pub(crate) fn current_public_port(&self) -> Option<Port> {
        self.primary
            .launch
            .as_ref()
            .map(|command| command.port)
            .or(self.primary.backend_port)
    }

    pub(crate) fn current_backend(&self) -> Option<BackendKind> {
        self.primary.backend
    }

    pub(crate) fn startup_is_ready(&self) -> bool {
        self.primary
            .startup
            .as_ref()
            .map(|startup| startup.lock_recover().is_ready())
            .unwrap_or(false)
    }

    pub(crate) fn current_model_key(&self) -> Option<String> {
        self.primary.model.clone()
    }

    pub(crate) fn config_snapshot(&self) -> Config {
        self.config.clone()
    }

    /// Installs a catalog the control plane loaded. Every secret the running models kept was read
    /// for the catalog that is gone, so both sides forget theirs: the next start of either reads
    /// the keyring again, under the lock when it has nothing to stop.
    pub(crate) fn replace_config(&mut self, config: Config) -> Result<(), SupervisorError> {
        self.ensure_primary_lifecycle_available()?;
        self.config = config;
        self.config_generation = self.config_generation.saturating_add(1);
        // The new catalog was loaded now: every row of every view published from it carries this
        // second as its `created`, and nothing else moves that number.
        self.catalog_loaded_at = crate::clock::unix_seconds();
        self.forget_all_kept_secrets();
        self.forget_gone_model();
        // The published view is built from the catalog that is gone, so the new one goes out with
        // this install: the public port's knowledge of the models, their names and their roles
        // moves with the catalog, not with the next launch. The launch epoch does not move, and
        // this publish does: the version is what tells the two views apart.
        self.publish_routing_view();
        Ok(())
    }

    /// A row the new catalog no longer has is not remembered: neither by the gate, which
    /// would wake it and whose `remembered_model` the window's Start offers, nor by the last-model
    /// file a restart reads.
    fn forget_gone_model(&self) {
        let config = &self.config;
        self.sleep
            .admission()
            .forget_gone_target(|key| config.model(key).is_none());
        if self
            .last_model_file
            .as_deref()
            .is_some_and(|path| crate::last_model::names_a_gone_model(path, config))
        {
            self.forget_last_model_file();
        }
    }

    /// Forgets every secret the daemon kept: what each model slot holds, and what a stop parked
    /// for a restart that has not come — a lease reload, a sleep wake, a context probe's restore.
    /// Only three kinds of caller use this, and each of them is a point after which no start can
    /// be the restart of a launch that was: the catalog the secrets were read for is replaced, the
    /// daemon is going down, or a stop is asked to end a launch it did not stop itself (the manual
    /// unload of a model that is not running). Every other stop forgets on its own
    /// (`supervisor/stop.rs`); the stop whose caller restarts the model hands the secrets over.
    pub(super) fn forget_all_kept_secrets(&mut self) {
        self.primary.forget_kept_secrets();
        self.approval.forget_kept_secrets();
        self.lease.forget_parked_secrets();
        self.sleep.forget_parked_secrets();
    }

    pub(crate) fn set_shutdown_signal(&mut self, signal: Arc<AtomicBool>) {
        self.shutdown_signal = Some(signal);
    }

    pub(crate) fn request_shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.sleep.release_retention_protection();
        self.sleep.block(
            crate::hibernation::Phase::Shutdown,
            crate::hibernation::BlockReason::ShuttingDown,
            true,
        );
        if let Some(signal) = &self.shutdown_signal {
            signal.store(true, Ordering::Release);
        }
        self.recovery.end_recovery();
        self.last_event = LastEvent::of(EventKind::ShutdownRequested);
    }

    /// Stops the model and the approval sidecar and returns what could not be stopped. Each
    /// failure is also an event, but the event log is memory only and the daemon exits right
    /// after this call, so the caller is the one that makes the failures last.
    pub(crate) fn shutdown(&mut self) -> Vec<StopFailure> {
        self.request_shutdown();
        let mut failures = Vec::new();
        if let Err(error) = self.stop_child() {
            let failure = StopFailure::Model(error);
            self.record_stop_failure(&failure, self.primary.model.clone());
            failures.push(failure);
        }
        if let Err(error) = self.stop_approval_child() {
            let failure = StopFailure::Approval(error);
            self.record_stop_failure(&failure, self.approval.model.clone());
            failures.push(failure);
        }
        // The two plain stops above dropped what the launches they stopped kept. This drops what
        // an earlier stop parked for a restart the daemon is no longer going to make: a lease
        // reload, a sleep wake, a probe's restore. A stop that failed leaves a process running,
        // and the daemon exits right after this call, so forgetting is right on that path too.
        self.forget_all_kept_secrets();
        self.finish_prompt_cache_write(true);
        self.last_event = LastEvent::of(EventKind::Shutdown);
        failures
    }

    fn record_stop_failure(&self, failure: &StopFailure, model: Option<String>) {
        self.record_event(
            EventKind::ShutdownStopFailed,
            EventSeverity::Error,
            failure.to_string(),
            EventSubject::model(model),
        );
    }

    fn current_primary_launch_state(&self) -> Option<PrimaryLaunchState> {
        Some(PrimaryLaunchState {
            built: self.primary.built()?.clone(),
            preset: self.current_preset.clone()?,
            mode: self.current_mode.clone(),
        })
    }

    pub(crate) fn ensure_primary_lifecycle_available(&self) -> Result<(), SupervisorError> {
        self.ensure_daemon_active()?;
        if let Some(holder) = self.lease.lent_to() {
            return Err(SupervisorError::GpuLent { holder });
        }
        if self.lease.lifecycle_reserved() {
            return Err(SupervisorError::PrimaryLifecycleReserved);
        }
        Ok(())
    }

    /// Whether the daemon is shutting down: asked to by a request or by the signal it shares with
    /// the control plane.
    pub(crate) fn shutdown_requested(&self) -> bool {
        self.shutting_down
            || self
                .shutdown_signal
                .as_ref()
                .is_some_and(|signal| signal.load(Ordering::Acquire))
    }

    fn ensure_daemon_active(&self) -> Result<(), SupervisorError> {
        if self.shutdown_requested() {
            return Err(SupervisorError::ShuttingDown);
        }
        Ok(())
    }

    pub(crate) fn transition_handle(&self) -> TransitionHandle {
        Arc::clone(&self.transition)
    }

    /// The engine builds of this daemon: static ones (nothing probed) unless the daemon installed
    /// probing ones with [`Self::set_engine_builds`].
    pub(crate) fn engine_builds(&self) -> Arc<EngineBuilds> {
        Arc::clone(&self.builds)
    }

    /// Reads the credentials of every launch from `keyring` instead of the system store.
    #[cfg(all(test, unix))]
    pub(crate) fn use_keyring(&mut self, keyring: Keyring) {
        self.keyring = keyring;
    }

    /// Installs the builds the daemon probes into. Done once, before the control plane starts.
    pub(crate) fn set_engine_builds(&mut self, builds: Arc<EngineBuilds>) {
        self.builds = builds;
    }

    fn publish_phase(&self, phase: TransitionPhase) {
        self.transition.lock_recover().phase = phase;
    }

    pub(crate) fn current_pids(&self) -> (Option<Pid>, Option<Pid>) {
        (self.primary.pid(), self.approval.pid())
    }

    /// Writes the running model's share of the card and of system memory into `gpu`, measured
    /// against the baseline of the primary's last spawn (`gpu::model_share`).
    pub(crate) fn attribute_model_share(&mut self, gpu: &mut GpuDto, reading: ShareReading) {
        let reading = ShareReading {
            baseline: self.launch_baseline,
            ..reading
        };
        self.model_share.attribute(gpu, &reading);
    }

    /// Reads the baseline of the spawn that follows: the card's free memory through the host's GPU
    /// probe and the machine's memory in use. A reading that fails is `None`, never a zero. The
    /// card is asked only where the host lists no per-process device memory
    /// (`CARD_BASELINE_NEEDED`): elsewhere the board reports the share, and the helper call would
    /// only lengthen the start.
    fn read_launch_baseline(&mut self) {
        let ram_used_mib = crate::platform::machine::host_memory().and_then(|memory| {
            let available = memory.available_bytes?;
            Some(memory.total_bytes.saturating_sub(available) / (1024 * 1024))
        });
        let card_free_mib = crate::gpu::model_share::CARD_BASELINE_NEEDED
            .then(|| self.host.gpu.free_mib().ok().map(Mib::get))
            .flatten();
        self.launch_baseline = LaunchBaseline {
            card_free_mib,
            ram_used_mib,
        };
    }

    /// Records one stderr line of the model `qwen` (pid 42) in the raw logs.
    #[cfg(all(test, unix))]
    pub(crate) fn record_model_stderr_line_for_test(&self, line: &str) {
        let source = LogSource {
            role: LogRole::Model,
            stream: LogStream::Stderr,
            model: "qwen".to_string(),
            pid: Some(Pid::from(42)),
        };
        self.raw_logs.lock_recover().record(source, line);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_current_port_for_test(&mut self, port: Option<Port>) {
        self.primary.backend_port = port;
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_current_launch_for_test(&mut self, command: LaunchCommand) {
        self.primary.plan = Some(crate::launch::plan::LaunchPlan::from_built(
            &self.config,
            &self.builds,
            command.clone(),
            crate::launch::plan::LaunchRole::Primary,
        ));
        self.primary.launch = Some(command);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_current_backend_for_test(&mut self, backend: Option<BackendKind>) {
        self.primary.backend = backend;
        self.primary.label = backend.map(|backend| match backend {
            BackendKind::LlamaCpp => "raw turboquant".to_string(),
            BackendKind::Vllm => "vllm-nightly".to_string(),
            BackendKind::NInfer => "ninfer".to_string(),
            BackendKind::FreeToken => "freetoken".to_string(),
            BackendKind::Strata => "strata".to_string(),
            BackendKind::PolyStrata => "polystrata".to_string(),
            BackendKind::Edge0 => "edge0".to_string(),
            BackendKind::Basalt => "basalt".to_string(),
        });
    }

    /// The prompt cache of the launch the host runs, as `adopt_prompt_cache` keeps it: a host test
    /// that wants the **conversation** path of a preparation — the launch and caching decision, the
    /// parse of the body and the archive's live context — arms a conversation-supported launch
    /// here and names the port its slot is proven idle on.
    #[cfg(all(test, unix))]
    pub(crate) fn set_current_prompt_cache_for_test(
        &mut self,
        cache: Option<crate::prompt_cache::CacheLaunch>,
    ) {
        self.current_prompt_cache = cache;
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown();
        // A restore/teardown error may deliberately leave a child owned. Its
        // performance lease must not disappear just because the supervisor drops.
        // The lease is taken out of the performance state either way: a lease with a child is
        // retired into a watch on that process, and a lease with no child is dropped, which is
        // what releases the power-profile hold.
        let primary = self
            .primary
            .child
            .as_ref()
            .map(|child| Pid::from(child.id()));
        let primary_group = self.primary.scope() == Scope::Group;
        self.performance
            .retire_primary_lease(primary, primary_group);
        let sidecar = self
            .approval
            .child
            .as_ref()
            .map(|child| Pid::from(child.id()));
        let sidecar_group = self.approval.scope() == Scope::Group;
        self.performance
            .retire_sidecar_lease(sidecar, sidecar_group);
    }
}

/// A test's exit watchdog, stopped and joined when the value drops.
///
/// A watchdog that is never stopped keeps its supervisor, and the model that supervisor launched,
/// alive after the test returned: the model's start-up (`echo .. >> fake.log`) then races with the
/// removal of the test's `TempDir`, which can leave the directory behind, and a fallback policy
/// keeps relaunching a crashing script for the rest of the run. Bind it with `let _watchdog =`
/// after the supervisor: locals drop in reverse order, so the watchdog stops first, then the last
/// `Arc` drops and `Supervisor::drop` stops the model, then the `TempDir` goes.
#[cfg(all(test, unix))]
pub(crate) struct ExitWatchdog {
    shutdown_requested: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[cfg(all(test, unix))]
impl Drop for ExitWatchdog {
    fn drop(&mut self) {
        self.shutdown_requested.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            // best effort: a watchdog that panicked has already failed its test through the lock
            let _ = handle.join();
        }
    }
}

#[cfg(all(test, unix))]
pub(crate) fn spawn_exit_watchdog(
    supervisor: Arc<Mutex<Supervisor>>,
    interval: Duration,
) -> ExitWatchdog {
    let shutdown_requested = Arc::new(AtomicBool::new(false));
    let handle = spawn_exit_watchdog_until(supervisor, interval, Arc::clone(&shutdown_requested));
    ExitWatchdog {
        shutdown_requested,
        handle: Some(handle),
    }
}

pub(crate) fn spawn_exit_watchdog_until(
    supervisor: Arc<Mutex<Supervisor>>,
    interval: Duration,
    shutdown_requested: Arc<AtomicBool>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        while !shutdown_requested.load(Ordering::SeqCst) {
            std::thread::sleep(interval);
            if shutdown_requested.load(Ordering::SeqCst) {
                break;
            }
            // A lifecycle job that panicked while holding the lock poisons it;
            // the state behind it is still the only one the daemon has, and
            // stopping here would silently end exit recovery and the sidecar.
            let mut supervisor = supervisor.lock_recover();
            supervisor.recover_exited_model("watchdog");
            supervisor.maintain_gpu_lease("watchdog");
            supervisor.maintain_approval_sidecar("watchdog");
            supervisor.maintain_hibernation();
        }
    })
}

mod backend_port;
mod crash_bundle;
mod draft_layers;
mod error;
mod events;
mod failed_load;
mod gateway_host;
mod hibernation;
mod history;
mod host;
mod kv_shapes;
mod lease;
mod lifecycle;
mod managed;
mod model_loading;
mod performance;
mod preflight;
mod prepared;
mod process_logs;
mod recovery;
mod request_telemetry;
mod running_gate;
mod scope;
mod snapshot_refusal;
mod start;
mod start_refused;
mod stop;
mod views;
mod vision;
#[cfg(unix)]
mod writeback;

/// The tests of `gateway_host`, in a module beside it: that module is on the do-not-grow list of
/// `AGENTS.md`, so a change to these tests must not move the size of the module under test.
#[cfg(all(test, unix))]
mod gateway_host_tests;

#[cfg(test)]
mod last_event_tests;
#[cfg(test)]
mod remember_tests;
#[cfg(test)]
mod wake_refused_tests;

#[cfg(test)]
mod readiness_deadline_tests;

/// The tests of `writeback`, in a module beside it (the module is small; its tests read as their
/// own subject). The staged capture they speak of is the Unix path.
#[cfg(all(test, unix))]
mod writeback_tests;

#[cfg(all(test, unix))]
mod request_telemetry_tests;

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(all(test, unix))]
mod tests;
