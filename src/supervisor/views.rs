//! What the supervisor publishes to readers: the status, model list, statistics, runtime, event
//! and log documents, and the performance-observation hand-off. The projections only read the
//! supervisor's state, which stays private to the parent module and is reached through `super`.
//! The model list carries the catalog's `[roles]` table, and the routing view the public inference
//! port reads carries the same roles on the row each of them resolves to, with the mode it asks
//! for, the mode names the model can apply, and the mode the running launch is in: that view is
//! the only catalog knowledge that crosses the `GatewayHost` seam, and the port routes a role name
//! from it (R-7).
//! The observation hand-off (`begin_*` and `complete_*_observation`) reaps an exited child and
//! folds a telemetry snapshot into the model history through the writers in `history`; it lives
//! here beside the snapshots it consumes.

use super::history::HistoryErrorState;
use super::recovery::{RecoveryAction, RecoveryCause, RecoveryRecord};
use super::{KvShapeReads, Supervisor, SupervisorError};
use crate::backend_kind::BackendKind;
use crate::clock::saturating_ms;
use crate::config::{ModelConfig, ModelSource};
use crate::launch::argv::has_option;
use crate::launch::params::launch_params_json;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::projector::ProjectorBytes;
use crate::launch::slots::{ModelSlots, SlotShape};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::launcher::fit::draft::{DraftHead, draft_head_bytes};
use crate::launcher::fit::{LaunchFigures, launch_figures};
use crate::launcher::preflight::{LaunchFacts, projector_bytes};
use crate::model_history::PersistenceView;
use crate::model_profile::ProfileDescriptor;
use crate::performance::{
    PerformanceObservation, PerformanceObservationStart, PerformanceSession, PerformanceSnapshot,
};
use crate::protocol::history::{
    HistoryDto, HistoryErrorDto, HistoryStatus, ModelProfileHistoryDto, NoProfileHistoryDto,
    PerformanceHistoryDto, PersistenceDto, ProfileRefDto, ProfileSource, ProfiledHistoryDto,
};
use crate::protocol::models::{Availability, ModelRowDto, ModelsDto, RoleDto, SourceDto};
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use crate::protocol::runtime::{RuntimeDto, RuntimeServerDto, ServerState};
use crate::protocol::stats::StatsDto;
use crate::protocol::status::{
    ApprovalDto, ApprovalState, HolderDto, LeaseDto, LeaseResumeDto, ProcessState,
    RecoveryAction as WireRecoveryAction, RecoveryCause as WireRecoveryCause, RecoveryDto,
    StartupDto, StartupState, StatusDto,
};
use crate::protocol::{to_json, to_value};
use crate::raw_logs::RawLogSnapshot;
use crate::readiness::StartupProgress;
use crate::supervisor::kv_shapes::ArtifactFigures;
use crate::sync::LockExt;
use crate::telemetry::EventKind;
use crate::units::{Generation, Mib, Pid, Port};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
#[cfg(all(test, unix))]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Everything the model list and the statistics read that can change between
/// two calls. Both derive a launch profile per model, whose id hashes the size
/// and mtime of the weight files, hence the availability window in the key for
/// both. The history revision only moves when a recorded rate does, so the
/// persistence view (flushes), the launch (its process generation, which a
/// relaunch of the same model with other arguments advances without touching
/// the history) and the history error are keyed separately.
#[derive(Clone, Debug, PartialEq)]
struct ListingKey {
    config_generation: u64,
    history_revision: u64,
    availability_epoch: u64,
    persistence: PersistenceView,
    /// The running launch: model and process generation, `None` when stopped.
    running: Option<(Option<String>, Option<Generation>)>,
    history_error: Option<HistoryErrorState>,
}

#[derive(Debug)]
pub(super) struct ModelsCache {
    key: ListingKey,
    /// The list, as the daemon writes it.
    list: ModelsDto,
    /// The bytes of `list`, kept because the revision moves exactly when the bytes do.
    json: String,
    /// Moves only when a rebuild produced different bytes, so a client that
    /// holds the last value can skip the list while it stays the same. The
    /// first one of a process is the wall clock in milliseconds: a client that
    /// polled a previous daemon must not find its old number current again.
    revision: u64,
    #[cfg(all(test, unix))]
    builds: usize,
}

#[derive(Debug)]
pub(super) struct StatsCache {
    key: ListingKey,
    /// The statistics document without `generated_at_ms`, which is stamped on
    /// every read: a cached time would make old data look fresh.
    body: StatsDto,
    #[cfg(all(test, unix))]
    builds: usize,
}

/// What the supervisor publishes for the readers: every document a `GET` route serves from the
/// lifecycle state, built in one step, under the Supervisor lock, by `control_snapshot`. The
/// control plane keeps these as they are and serializes the one a route asks for; it fills the
/// three documents of its own (`gpu`, `host`, `context_probe`) and the keys of `telemetry` it
/// owns.
pub(crate) struct ControlSnapshot {
    pub(crate) status: StatusDto,
    pub(crate) models: ModelsDto,
    pub(crate) models_revision: u64,
    pub(crate) runtime: RuntimeDto,
    pub(crate) stats: StatsDto,
    /// The event log as it stood. The log's body type borrows the text of the log, so what
    /// outlives the call is its document.
    pub(crate) events: serde_json::Value,
    /// The session's `PerformanceSnapshot`, and what the history file holds of its electricity.
    /// The publisher and the observer add the keys of their own to it (`protocol::telemetry`).
    pub(crate) telemetry: serde_json::Value,
    /// The public inference port as the gateway last stood: address, port, auth mode, exposure
    /// (`protocol::gateway::GatewayDto`, the body of `GET /gateway`). The daemon's read of the
    /// gateway's leaf; no token rides it.
    pub(crate) gateway: crate::protocol::gateway::GatewayDto,
    /// What the port counted of the current local day, per name it routed, and its routed
    /// switches (`protocol::role_usage::RoleUsageDto`, the body of `GET /gateway/usage`).
    /// The daemon's read of the gateway's leaf; nothing of it is persisted.
    pub(crate) role_usage: crate::protocol::role_usage::RoleUsageDto,
}

/// A model's launch at the default preset, resolved once for a listing.
type DefaultPlan = Result<LaunchPlan, LaunchError>;

struct ModelAvailability {
    state: Availability,
    available: bool,
    artifact_available: bool,
    backend_executable: bool,
    local_path: Option<String>,
    /// What the row's local artifact says: its size on disk (for the VRAM estimate of a model
    /// that has never run and for the row's `artifact_bytes`), the cache dimensions of its model
    /// file and the split of its weights. The memoised read of the artifact (one pass per
    /// **version** of it, so a directory artifact is walked once per version and not once per
    /// availability epoch), asked **once** per row: the row build reuses it. All `None` for a
    /// remote model, for an artifact that is not there, and for a part of it that cannot be read.
    figures: ArtifactFigures,
}

#[derive(Clone, Copy)]
struct RuntimeServerState<'a> {
    running: bool,
    model: Option<&'a str>,
    preset: Option<&'a str>,
    backend: Option<&'a str>,
    mode: Option<&'a str>,
    model_pid: Option<Pid>,
    port: Option<Port>,
    launch: Option<&'a LaunchCommand>,
}

fn startup_dto(progress: &Arc<Mutex<StartupProgress>>) -> StartupDto {
    let snapshot = progress.lock_recover().snapshot();
    StartupDto {
        state: snapshot.state,
        elapsed_ms: saturating_ms(snapshot.elapsed_ms),
        main_loop_ms: snapshot.main_loop_ms.map(saturating_ms),
        slots_idle_ms: snapshot.slots_idle_ms.map(saturating_ms),
        ready_ms: snapshot.ready_ms.map(saturating_ms),
        last_marker: snapshot.last_marker,
        last_error: snapshot.last_error,
        deadline_exceeded: snapshot.deadline_exceeded,
        prompt_cache: snapshot
            .prompt_cache
            .as_ref()
            .map(crate::prompt_cache::PromptCacheOutcome::dto),
        progress: None,
    }
}

/// The `recovery` key of `/status`: what the supervisor recorded about a model that failed, as
/// the document the wire carries. The two words are mapped one by one, so a new kind of cause or
/// action of the domain enum is a compile error here. The wire's `unknown` is a client reading a
/// newer daemon; the supervisor never records it.
pub(super) fn recovery_dto(record: Option<RecoveryRecord>) -> Option<RecoveryDto> {
    let record = record?;
    Some(RecoveryDto {
        failed_model: record.failed_model,
        cause: match record.cause {
            RecoveryCause::StartFailure => WireRecoveryCause::StartFailure,
            RecoveryCause::UnexpectedExit => WireRecoveryCause::UnexpectedExit,
        },
        action: match record.action {
            RecoveryAction::StayedStopped => WireRecoveryAction::StayedStopped,
            RecoveryAction::Fallback => WireRecoveryAction::Fallback,
        },
        fallback_model: record.fallback_model,
    })
}

/// The `{"code","message"}` a history view's `error` carries, from a failure that names its own
/// code and text. Both kinds of failure — the history's and the telemetry session's — have this
/// one shape on the wire.
fn error_dto(code: &str, message: &str) -> HistoryErrorDto {
    HistoryErrorDto {
        code: Some(code.to_owned()),
        message: message.to_owned(),
    }
}

/// `launch_params_json` answers an object; the DTO keeps its fields.
fn launch_params(args: &[String]) -> Map<String, Value> {
    match launch_params_json(args) {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

/// One server of `/runtime`: the launch it runs, or the one it last ran.
fn runtime_server_dto(state: RuntimeServerState<'_>) -> RuntimeServerDto {
    let (program, args, launch_params) = match state.launch {
        Some(launch) => (
            Some(launch.program.display().to_string()),
            launch.args.clone(),
            launch_params(&launch.args),
        ),
        None => (None, Vec::new(), Map::new()),
    };
    RuntimeServerDto {
        state: if state.running {
            ServerState::Running
        } else {
            ServerState::Stopped
        },
        model: state.model.map(str::to_owned),
        preset: state.preset.map(str::to_owned),
        mode: state.mode.map(str::to_owned),
        backend: state.backend.map(str::to_owned),
        pid: state.model_pid,
        port: state.port,
        program,
        args,
        launch_params,
    }
}

#[cfg(all(test, unix))]
#[derive(Clone, Debug)]
pub(crate) struct PrimaryRuntimeTarget {
    pub port: Port,
    pub backend: BackendKind,
    pub(super) identity: crate::performance::PerformanceSessionIdentity,
}

/// The launch facts a `/models` row publishes: those of the default launch's plan, or, for a row
/// the adapter refuses, the ones read off the catalog entry.
struct RowFacts {
    slots: ModelSlots,
    shape: SlotShape,
    offloads_weights: bool,
}

/// What one state of the daemon says about the rows of its routing view: which model runs, what
/// its plan states about its slots, and which model the catalog calls the default.
struct RoutingLaunch<'a> {
    serving: Option<&'a str>,
    default: Option<&'a str>,
    plan: Option<&'a LaunchPlan>,
}

/// The aliases of a catalog row, in its spelling and order: the same split `config` resolves a
/// name with, so the public port and the catalog answer a name the same way.
fn routing_aliases(alias: &str) -> Vec<String> {
    crate::config::alias_names(alias)
        .map(str::to_owned)
        .collect()
}

/// The id a client sends for a model and its server reports it under: the one rule of
/// `backends::common::served_model_id`, with the key as the answer for a row whose aliases the
/// adapter would refuse. The view lists every model of the catalog: a row's name is not a
/// launch-time refusal, and a row that cannot be launched says so where the launch is asked for.
fn routing_served_id(model: Option<&ModelConfig>, aliases: &[String], key: &str) -> String {
    model
        .and_then(|model| crate::backends::common::served_model_id("routing view", model).ok())
        .map(str::to_owned)
        .or_else(|| aliases.first().cloned())
        .unwrap_or_else(|| key.to_owned())
}

/// The engine kind of a routing row: the kind of the catalog entry, else the word the model
/// document's row states for it. The two are the same word by construction (`model_row` writes
/// the row from the entry); the second is for a row whose entry a reload has just removed, and
/// `llama-cpp` is what a `backend_kind` the catalog does not name has always meant.
fn routing_engine(model: Option<&ModelConfig>, row: &ModelRowDto) -> BackendKind {
    model
        .map(ModelConfig::backend_kind)
        .or_else(|| row.backend_kind.parse().ok())
        .unwrap_or(BackendKind::LlamaCpp)
}

/// The context reported to clients of the public port. Basalt's total spans its split slots;
/// its launch plan already knows what fits one request, including the full-context option.
fn public_context(
    row: &ModelRowDto,
    engine: BackendKind,
    plan: Option<&LaunchPlan>,
) -> (u32, ModelSlots) {
    let slots = ModelSlots {
        parallel_slots: row.parallel_slots,
        slot_context: row.slot_context,
    };
    let kind = plan.map_or(engine, |plan| plan.built().backend);
    if matches!(
        kind.capabilities().slot_context,
        crate::backend_kind::capabilities::SlotContext::SplitOrReplicated { .. }
    ) {
        return plan.map_or_else(
            || (slots.slot_context.unwrap_or(row.context), slots),
            |plan| {
                (
                    plan.facts().window.request_ceiling.unwrap_or(0),
                    plan.facts().slots,
                )
            },
        );
    }
    (row.context, slots)
}

/// Whether the engine of `kind` lets a request name one chosen slot: the declaration a plan's
/// admission facts read, taken from the spec for a model that does not run.
fn slot_pin(kind: BackendKind) -> bool {
    kind.spec()
        .caps
        .parallel_slots
        .is_some_and(|capability| capability.pin)
}

impl Supervisor {
    fn lease_dto(&self) -> LeaseDto {
        let now = Instant::now();
        LeaseDto {
            holders: self
                .lease
                .holders()
                .iter()
                .map(|holder| HolderDto {
                    id: holder.id.clone(),
                    holder: holder.holder.clone(),
                    pid: holder.pid.get(),
                    reason: holder.reason.clone(),
                    since_ms: holder.since_ms,
                })
                .collect(),
            resume: self
                .lease
                .resume_view()
                .map(|(model, tracker)| LeaseResumeDto {
                    model: model.to_string(),
                    need_mib: tracker.need_mib().get(),
                    free_mib: tracker.last_free_mib().map(Mib::get),
                    stable_ms: saturating_ms(tracker.stable_for(now).as_millis()),
                }),
            restores: self.lease.restore_model().map(str::to_owned),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn status_json(&mut self) -> String {
        self.reap_exited_model("status");
        self.reap_exited_approval("status");
        to_json(&self.status_dto())
    }

    /// `/status` as a JSON value, for the tests that index into it.
    #[cfg(all(test, unix))]
    pub(super) fn status_value(&self) -> serde_json::Value {
        to_value(&self.status_dto())
    }

    /// `/status` as this supervisor knows it. The control plane fills in `configuration`,
    /// `transition` and `degraded` when it serves the document, and `startup.progress` while the
    /// model loads.
    pub(crate) fn status_dto(&self) -> StatusDto {
        let (current_pid, _) = self.current_pids();
        let startup = self.primary.startup.as_ref().map(startup_dto);
        let backend_unavailable = self.primary.is_running()
            && startup
                .as_ref()
                .is_some_and(|startup| startup.state == StartupState::Unavailable);
        StatusDto {
            state: if backend_unavailable {
                ProcessState::Crashed
            } else if self.primary.is_running() {
                ProcessState::Running
            } else {
                ProcessState::Stopped
            },
            model: self.primary.model.clone(),
            preset: self.current_preset.clone(),
            gateway_routing: self.sleep.gateway().map(|gateway| gateway.routing()),
            model_loading_paused: self.model_loading_paused(),
            refused_load: self.sleep.admission().refused_load(),
            draft_layers: self.primary.is_running()
                && (self.primary.launch.as_ref()).is_some_and(|command| {
                    has_option(&command.args, "--mtp") || has_option(&command.args, "--qwen4-mtp")
                }),
            port: self.current_public_port().map(Port::get),
            backend_port: self.primary.backend_port.map(Port::get),
            hibernation: self.sleep.status(),
            backend: self.primary.label.clone(),
            pid: current_pid.map(Pid::get),
            pid_start_time: current_pid.and_then(crate::platform::process::birth),
            process_generation: self.performance.process_generation().map(Generation::get),
            approval: self.approval_dto(),
            fallback_model: self.config.fallback_model_key().to_string(),
            recovery: recovery_dto(self.recovery.record()),
            lease: self.lease_dto(),
            last_event: if backend_unavailable {
                EventKind::BackendUnavailable.to_string()
            } else {
                self.last_event.to_string()
            },
            log_dir: self
                .log_dir
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            last_crash_log_dir: self
                .last_crash_log_dir
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            startup,
            request_telemetry: self.request_telemetry_dto(),
            configuration: None,
            transition: None,
            degraded: None,
        }
    }

    /// The public port as its gateway stands now: the `GET /gateway` read's source. No
    /// gateway — a daemon started without one — answers with the idle DTO. The gateway's
    /// `listeners` leaf is taken under the lifecycle lock (the order of `inference_gateway`'s
    /// header); the read asks no DNS and holds no guard past the statement.
    fn gateway_dto(&self) -> crate::protocol::gateway::GatewayDto {
        self.sleep
            .gateway()
            .map(|gateway| gateway.dto(Some(self.serving_public_port())))
            .unwrap_or_default()
    }

    /// The public port a client is shown: the one the running launch listens on, else the
    /// catalog's default port, which is the one a request to an idle daemon reaches.
    fn serving_public_port(&self) -> crate::units::Port {
        self.primary
            .launch
            .as_ref()
            .map_or(self.config.settings.default_port, |command| command.port)
    }

    /// Published reads must never reap, restore, stop, or recover a child. One key for both
    /// caches: the list and the statistics describe the same state.
    pub(crate) fn control_snapshot(&self) -> ControlSnapshot {
        let key = self.listing_key();
        let (models, models_revision) = self.models_and_revision(&key);
        ControlSnapshot {
            gateway: self.gateway_dto(),
            role_usage: self.role_usage_dto(),
            status: self.status_dto(),
            models,
            models_revision,
            runtime: self.runtime_dto(json!([]), None),
            events: to_value(&self.events.lock_recover().dto()),
            stats: self.stats(&key),
            telemetry: self.telemetry_value(),
        }
    }

    /// The `telemetry` document as the supervisor writes it: the session's snapshot of now, and
    /// what the history file holds of the launch's electricity. Every key the control plane and
    /// the observer add to it is typed (`protocol::telemetry`); the document is theirs to merge
    /// into, because which party writes a key first decides where it stands in it.
    fn telemetry_value(&self) -> Value {
        let snapshot = self
            .performance
            .session()
            .map(|session| session.snapshot(Instant::now()))
            .unwrap_or_else(PerformanceSnapshot::stopped);
        let mut telemetry = to_value(&snapshot);
        if let Some(electricity) = self.performance.history().active_electricity() {
            telemetry["electricity_history"] = to_value(&electricity);
        }
        telemetry
    }

    fn approval_dto(&self) -> ApprovalDto {
        if self.config.settings.approval_model.is_none() {
            return ApprovalDto {
                state: ApprovalState::Disabled,
                ..ApprovalDto::default()
            };
        }
        ApprovalDto {
            state: if self.approval.is_running() {
                ApprovalState::Running
            } else {
                ApprovalState::Stopped
            },
            model: self
                .approval
                .model
                .clone()
                .or_else(|| self.config.settings.approval_model.clone()),
            port: Some(
                self.approval
                    .backend_port
                    .unwrap_or(self.config.settings.approval_port)
                    .get(),
            ),
            backend: self.approval.label.clone(),
            pid: self.approval.child.as_ref().map(|child| child.id()),
            startup: self.approval.startup.as_ref().map(startup_dto),
        }
    }

    /// The model list as the daemon writes it, with its revision, served from a cache that is
    /// rebuilt only when `ListingKey` changes. Building it stats every model
    /// file and derives a launch profile per model, which the 250 ms publisher
    /// must not repeat. The revision moves exactly when the bytes do, and the
    /// pair is read in one step so it cannot straddle a rebuild.
    fn models_and_revision(&self, key: &ListingKey) -> (ModelsDto, u64) {
        self.with_models_cache(key, |cache| (cache.list.clone(), cache.revision))
    }

    #[cfg(all(test, unix))]
    pub(crate) fn models_json(&self) -> String {
        to_json(&self.models_and_revision(&self.listing_key()).0)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn models_revision(&self) -> u64 {
        self.models_and_revision(&self.listing_key()).1
    }

    /// The artifacts the next rebuild of the model list would read for their figures (the cache
    /// dimensions of a GGUF's metadata, several MiB for a large vocabulary, the tensor tables of
    /// every shard of a split GGUF, the walk of a vLLM or FreeToken directory), for a caller to
    /// read **with the Supervisor lock released** ([`KvShapeReads::run`]) before it takes the lock
    /// to build: the build then finds every artifact in the memo. They are the artifacts
    /// [`Supervisor::model_availability`] hands the build, so the read ahead is the read the
    /// build would make. Nothing when the cached list is current, so a publish that rebuilds
    /// nothing looks at no artifact.
    pub(crate) fn kv_shape_reads(&self) -> KvShapeReads {
        let key = self.listing_key();
        let current = self
            .models_cache
            .lock_recover()
            .as_ref()
            .is_some_and(|cache| cache.key == key);
        if current {
            return KvShapeReads::none(&self.kv_shapes);
        }
        KvShapeReads::of_artifacts(
            &self.kv_shapes,
            self.config
                .models
                .iter()
                .filter_map(|model| self.present_artifact(model)),
        )
    }

    /// Taken before a build: a change that lands in between leaves the entry
    /// one step behind (an extra rebuild), never the other way round.
    fn listing_key(&self) -> ListingKey {
        let availability_epoch = self.host.clock.availability_epoch();
        #[cfg(all(test, unix))]
        let availability_epoch =
            availability_epoch + self.availability_skew.load(Ordering::Relaxed);
        ListingKey {
            config_generation: self.config_generation,
            history_revision: self.performance.history().revision(),
            availability_epoch,
            persistence: self.performance.history().persistence(),
            running: self.primary.child.is_some().then(|| {
                (
                    self.primary.model.clone(),
                    self.performance.process_generation(),
                )
            }),
            history_error: self.performance.history_error(),
        }
    }

    fn with_models_cache<R>(&self, key: &ListingKey, read: impl FnOnce(&ModelsCache) -> R) -> R {
        let mut slot = self.models_cache.lock_recover();
        let cache = match slot.take() {
            Some(current) if current.key == *key => current,
            stale => self.rebuilt_models_cache(key, stale),
        };
        let value = read(&cache);
        *slot = Some(cache);
        value
    }

    /// The model list for `key`; the revision moves only when the bytes differ from `previous`.
    fn rebuilt_models_cache(&self, key: &ListingKey, previous: Option<ModelsCache>) -> ModelsCache {
        let list = self.models_dto();
        let json = to_json(&list);
        match previous {
            None => ModelsCache {
                key: key.clone(),
                list,
                json,
                revision: crate::clock::unix_ms(),
                #[cfg(all(test, unix))]
                builds: 1,
            },
            Some(previous) => ModelsCache {
                revision: if previous.json == json {
                    previous.revision
                } else {
                    previous.revision.saturating_add(1)
                },
                key: key.clone(),
                list,
                json,
                #[cfg(all(test, unix))]
                builds: previous.builds + 1,
            },
        }
    }

    #[cfg(all(test, unix))]
    pub(super) fn models_builds_for_test(&self) -> usize {
        self.models_cache
            .lock_recover()
            .as_ref()
            .map_or(0, |cache| cache.builds)
    }

    /// Makes the cached availability answers count as older than their TTL.
    #[cfg(all(test, unix))]
    pub(super) fn expire_availability_for_test(&self) {
        self.availability_skew.fetch_add(1, Ordering::Relaxed);
    }

    fn models_dto(&self) -> ModelsDto {
        ModelsDto {
            default_model: self.config.settings.default_model.clone(),
            history_persistence: PersistenceDto::from(&self.performance.history().persistence())
                .into(),
            models: self
                .config
                .models
                .iter()
                .map(|model| self.model_row(model))
                .collect(),
            // The catalog's `[roles]` table, as the merged catalog states it — a role of
            // the user catalog has replaced the shared one of the same name whole. The gateway
            // routes these names, and the document is where a client reads them.
            roles: self
                .config
                .roles
                .iter()
                .map(|(name, role)| {
                    (
                        name.clone(),
                        RoleDto {
                            model: role.model.clone(),
                            mode: role.mode.clone(),
                        },
                    )
                })
                .collect(),
            // Like each row's `fit`, the machine the verdicts are judged against is the control
            // plane's to write: the cached list reads no GPU.
            fit_machine: None,
        }
    }

    /// The plan of the launch `model` gets with the default preset. One per model for a listing:
    /// the row's facts and the history profile are read off the same plan. It resolves in memory
    /// (no file is read, no lock but the builds' leaf one is taken), so it may run per model
    /// under the Supervisor lock.
    fn default_plan(&self, model: &ModelConfig) -> DefaultPlan {
        let request = LaunchRequest {
            model: model.key.clone(),
            preset: self.config.settings.default_preset.clone(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(&self.config, &self.builds, &request, LaunchRole::Preview)
    }

    /// What `/models` publishes of the launch `model` gets with the default preset: the facts
    /// of that launch's plan. A model whose arguments the adapter refuses has no plan, and its
    /// row keeps the facts read off the catalog entry: the slots of `model_slots::for_model` and
    /// the offloads of the entry's own arguments.
    fn default_launch_facts(&self, model: &ModelConfig, plan: &DefaultPlan) -> RowFacts {
        plan.as_ref()
            .map(|plan| RowFacts {
                slots: plan.facts().slots,
                shape: plan.facts().shape,
                offloads_weights: plan.facts().offloads_weights,
            })
            .unwrap_or_else(|_| {
                let slots = crate::model_slots::for_model(&self.config, model);
                RowFacts {
                    slots,
                    shape: crate::model_slots::shape_for_model(&self.config, model, slots),
                    offloads_weights: crate::model_profile::offloads_weights(
                        model.backend_kind(),
                        &model.args,
                    ),
                }
            })
    }

    /// The estimate and the parts of it for the default launch `plan` of `model`, with the
    /// artifact `figures` of the row: the KV the plan keeps (the preflight's own footprint), its
    /// cache types over the dimensions of the model file, the split of the file's weights, and
    /// the projector its card holds, and `context` once for a model with no plan. The figures
    /// come from the one memoised read of the artifact per version of it (`kv_shapes`; the
    /// publisher has read it before the build, with the lock released:
    /// [`Supervisor::kv_shape_reads`]), which is also where the row's `artifact_bytes` comes from.
    fn launch_figures_of(
        &self,
        model: &ModelConfig,
        plan: &DefaultPlan,
        figures: &ArtifactFigures,
        facts: &RowFacts,
    ) -> LaunchFigures {
        let projector = plan
            .as_ref()
            .ok()
            .map_or(ProjectorBytes::Absent, projector_bytes);
        let draft_head = plan
            .as_ref()
            .ok()
            .map_or(DraftHead::Absent, draft_head_bytes);
        launch_figures(
            model.backend_kind(),
            figures.bytes,
            facts.offloads_weights,
            &LaunchFacts {
                native_table_bytes: figures.native_table_bytes,
                ..LaunchFacts::of_row(plan.as_ref().ok(), model.context, projector)
                    .with_shape(figures.shape)
                    .with_weights(figures.weights)
                    .with_draft_head(draft_head)
            },
        )
    }

    fn model_row(&self, model: &ModelConfig) -> ModelRowDto {
        let availability = self.model_availability(model);
        let plan = self.default_plan(model);
        let facts = self.default_launch_facts(model, &plan);
        let figures = self.launch_figures_of(model, &plan, &availability.figures, &facts);
        ModelRowDto {
            key: model.key.clone(),
            display_name: model.display_name.clone(),
            file: model.file.clone(),
            model_ref: model.model_ref.clone(),
            alias: model.alias.clone(),
            purpose: model.purpose.clone(),
            context: model.context,
            parallel_slots: facts.slots.parallel_slots,
            slot_context: facts.slots.slot_context,
            effective_slots: facts.shape.effective_slots,
            slot_policy: facts.shape.policy.map(|policy| policy.as_str().to_owned()),
            quant: model.quant.clone(),
            kv: model.kv.clone(),
            backend: model.backend.clone(),
            backend_kind: model.backend_kind().as_str().to_string(),
            engine_family: model.backend_kind().spec().family.as_str().to_string(),
            backend_runtime: model.backend_runtime.clone(),
            backend_program: self
                .config
                .backend_program(model)
                .ok()
                .map(|path| path.to_string_lossy().to_string()),
            prompt_cache_enabled: self.config.prompt_cache_enabled(model),
            hint: model.hint.clone(),
            traits: model.traits.clone(),
            capabilities: model.capabilities.clone(),
            vision: self.launch_reads_images(&model.key, plan.as_ref().ok()),
            routing_status: model.routing_status.clone(),
            preferred_roles: model.preferred_roles.clone(),
            task_horizons: model.task_horizons.clone(),
            architecture: model.architecture.clone(),
            active_parameters_b: model.active_parameters_b,
            total_parameters_b: availability.figures.total_parameters_b(),
            speed_tier: model.speed_tier.clone(),
            availability: availability.state,
            available: availability.available,
            // The archived state and the recorded origin of the row, as the catalog wrote them:
            // `null` on every row that has neither, which is every row of a catalog that never
            // archived a card. A row whose artifact came back under its archive keeps the state —
            // the owner has to say the card is a live model again.
            archived_at: model
                .archive
                .as_ref()
                .map(|archive| archive.archived_at.clone()),
            freed_bytes: model.archive.as_ref().map(|archive| archive.freed_bytes),
            source: model.source.as_ref().map(card_source),
            artifact_available: availability.artifact_available,
            backend_executable: availability.backend_executable,
            local_path: availability.local_path,
            artifact_bytes: availability.figures.bytes,
            offloads_weights: facts.offloads_weights,
            vram_estimate_mib: figures.estimate_mib,
            // The verdict on this row is the control plane's to write from the board of its own
            // publish: the cached list reads no GPU, and its bytes must not move with the load of
            // the card. The parts it compares with the card are the launch's, worked out here from
            // the plan.
            fit: None,
            fit_launch: figures.launch(),
            start_refused: super::start_refused::start_refused(availability.state, &plan),
            runtime_mode_profile: crate::runtime_modes::runtime_mode_profile(model)
                .map(|profile| profile.word().to_owned()),
            performance_history: self.model_history_view(model, &plan),
        }
    }

    /// The model the daemon runs, as a routing view has to state it: the primary's model, and
    /// only while its process is there. A child that exited, was reaped or was stopped leaves the
    /// identity to be cleared by the stop that found it; between the process going and the
    /// identity clearing, nothing is loaded, and a view that marked the dead model loaded would
    /// route a public port to a model that answers nobody.
    pub(crate) fn served_model_key(&self) -> Option<&str> {
        self.primary
            .is_running()
            .then_some(self.primary.model.as_deref())
            .flatten()
    }

    /// The next publish's version: every change of what a routing view describes takes the next
    /// number, and a gateway's cache keeps the greater one. This is moved only under the
    /// Supervisor lock, the lock every publisher holds, so the numbers order the publishes.
    fn next_routing_version(&self) -> u64 {
        self.routing_version
            .try_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |version| version.checked_add(1),
            )
            .map(|previous| previous + 1)
            .unwrap_or(u64::MAX)
    }

    /// The routing view of this state of the daemon: what the public inference port is told about
    /// the catalog, the only catalog knowledge that crosses the `GatewayHost` seam. The rows come
    /// out of the model list's cache, so a publish costs no listing work of its own; the names are
    /// the catalog's (`config` resolves a key, an alias and a role name, refuses a name two rows
    /// claim on those tiers, and lets a served id be shared by rows — a family name, routed by
    /// the port to the model that runs), the slot facts of the model that runs are those
    /// of the plan it runs under, and the view carries the second the catalog it is built from
    /// was loaded, which every row of the publish carries as its `created`.
    ///
    /// The view is built under the Supervisor lock, published into the gateway's leaf cache, and
    /// read from there, so what the port routes is what the daemon was doing when the lock last
    /// changed hands. Build it when that state is in place: a view of a launch that was never
    /// installed is knowledge of a launch that did not happen.
    pub(crate) fn routing_view(&self) -> Arc<RoutingView> {
        let serving = self.served_model_key();
        let launch = RoutingLaunch {
            serving,
            default: self
                .config
                .default_model()
                .ok()
                .map(|model| model.key.as_str()),
            plan: self
                .primary
                .plan
                .as_ref()
                .filter(|plan| Some(plan.built().model_key.as_str()) == serving),
        };
        let key = self.listing_key();
        Arc::new(RoutingView {
            version: self.next_routing_version(),
            epoch: Some(self.sleep.admission().epoch()),
            serving: serving.map(str::to_owned),
            default: launch.default.map(str::to_owned),
            created: self.catalog_loaded_at,
            models: self
                .models_and_revision(&key)
                .0
                .models
                .iter()
                // An archived row is not a model the port knows: its card is a reference, so it is
                // absent from the list a client reads (`GET /v1/models`), a request naming it is
                // answered as a name of no model in this routing mode, and the roles of that row
                // are no names at all. `/models` lists it — that is the control API's own document,
                // where a kept card is a fact an owner has to see.
                .filter(|row| row.availability != Availability::Archived)
                // A row that cannot start as it is set up (`ModelRowDto::start_refused`) is no
                // model a client can be served by, so the list does not offer it and a request
                // naming it is a name of no model; the one that runs stays, whatever its files do.
                .filter(|row| !row.start_refused || launch.serving == Some(row.key.as_str()))
                .map(|row| self.routing_row(row, &launch))
                .collect(),
        })
    }

    /// The roles that resolve to the model `key`: every `[roles]` entry whose model is this one,
    /// in name order, each with the mode it asks for. A role names its model by its exact key
    /// (`config` refuses a role whose model the catalog does not have), so an alias, a file or a
    /// reference of this model is not the name a role can carry. A role of the user catalog has
    /// replaced the shared one of the same name whole (`config::user_catalog` layers by key), and
    /// `config` answers the merged table: what the port is told is what the daemon runs on.
    fn roles_for(&self, key: &str) -> Vec<ModelRole> {
        self.config
            .roles_of(key)
            .into_iter()
            .map(|role| match role.mode.as_deref() {
                Some(mode) => ModelRole::asking(&role.name, mode),
                None => ModelRole::named(&role.name),
            })
            .collect()
    }

    /// The mode the launch that runs is in, as the port knows it: the label `set_mode_with`
    /// recorded, the mode a role asked for that a routed switch carried, or no mode at all. The
    /// row of the model that runs carries it, and every other row carries `None`: a model that
    /// does not run runs no mode.
    fn running_mode(&self, serving: bool) -> Option<String> {
        serving.then(|| self.current_mode.clone()).flatten()
    }

    /// One row of the routing view. The running launch states its own slots; every other model is
    /// listed as `/models` lists it, at the default preset, with the pinning its engine declares.
    /// The public row is not written here: it is **derived** from these facts
    /// ([`RoutingModel::public`]), so a private key of the catalog row has no field to be written
    /// into. The catalog's pool token is carried as a private marker (`worker_pool_tag`), and the
    /// public `worker_pool` is that token **and** the stated slots: neither alone (R-10).
    /// The token's own word is never a key, a value or a word of a public row.
    fn routing_row(&self, row: &ModelRowDto, launch: &RoutingLaunch<'_>) -> RoutingModel {
        let serving = launch.serving == Some(row.key.as_str());
        let plan = launch.plan.filter(|_| serving);
        let facts = plan.map(LaunchPlan::admission);
        let facts = facts.as_ref();
        let model = self.config.model(&row.key);
        let aliases = routing_aliases(&row.alias);
        let engine = routing_engine(model, row);
        let (context_window, slots) = public_context(row, engine, plan);
        RoutingModel {
            key: row.key.clone(),
            aliases: aliases.clone(),
            served_model_id: routing_served_id(model, &aliases, &row.key),
            roles: self.roles_for(&row.key),
            modes: model
                .map(crate::runtime_modes::applicable_mode_names)
                .unwrap_or_default(),
            mode: self.running_mode(serving),
            context_window,
            engine,
            parallel_slots: slots.parallel_slots,
            slot_context: slots.slot_context,
            effective_slots: facts.map_or(row.effective_slots, |facts| facts.effective_slots),
            slot_policy: facts.map_or(row.slot_policy.clone(), |facts| {
                facts.policy.map(|policy| policy.as_str().to_owned())
            }),
            pin: facts
                .map(|facts| facts.pin)
                .unwrap_or_else(|| model.is_some_and(|model| slot_pin(model.backend_kind()))),
            worker_pool_tag: model.is_some_and(crate::model_slots::is_worker_pool_entry),
            vision: row.vision,
            loaded: serving,
            is_default: launch.default == Some(row.key.as_str()),
        }
    }

    /// The statistics document. Like the model list it costs a file stat and a
    /// launch profile per model, so the body comes from a cache keyed on
    /// `ListingKey`; only `generated_at_ms` is stamped anew on every call.
    fn stats(&self, key: &ListingKey) -> StatsDto {
        let mut slot = self.stats_cache.lock_recover();
        if slot.as_ref().is_none_or(|cache| cache.key != *key) {
            #[cfg(all(test, unix))]
            let builds = slot.as_ref().map_or(0, |cache| cache.builds) + 1;
            *slot = Some(StatsCache {
                key: key.clone(),
                body: self.build_stats(key),
                #[cfg(all(test, unix))]
                builds,
            });
        }
        // The cache was filled above; the fallback only keeps this read total.
        let mut stats = slot
            .as_ref()
            .map_or_else(|| self.build_stats(key), |cache| cache.body.clone());
        stats.generated_at_ms = crate::clock::unix_ms();
        stats
    }

    #[cfg(all(test, unix))]
    pub(crate) fn stats_json(&self) -> String {
        to_json(&self.stats(&self.listing_key()))
    }

    #[cfg(all(test, unix))]
    pub(super) fn stats_builds_for_test(&self) -> usize {
        self.stats_cache
            .lock_recover()
            .as_ref()
            .map_or(0, |cache| cache.builds)
    }

    /// The history of each model is the one its row of the model list carries, so the statistics
    /// plan no launch of their own.
    fn build_stats(&self, key: &ListingKey) -> StatsDto {
        StatsDto::new(
            PersistenceDto::from(&self.performance.history().persistence()),
            self.with_models_cache(key, |cache| {
                let rows = cache.list.models.iter();
                rows.map(|row| row.performance_history.clone()).collect()
            }),
            self.performance
                .history()
                .all_profiles()
                .iter()
                .map(ModelProfileHistoryDto::from)
                .collect(),
            // The read stamps the clock, never the cache: a kept time would make old data look
            // fresh.
            0,
        )
    }

    /// The profile of the launch `plan` describes: its built command, so nothing a later stage
    /// adds can move it.
    pub(super) fn profile_for_plan(&self, plan: &LaunchPlan) -> Option<ProfileDescriptor> {
        plan.history_profile(&self.config)
    }

    /// What the speed history says of `model`, under the profile its view is read under.
    fn model_history_view(&self, model: &ModelConfig, plan: &DefaultPlan) -> PerformanceHistoryDto {
        let active = self.primary.is_running() && self.primary.model.as_deref() == Some(&model.key);
        let profile = match self.history_profile(active, plan) {
            Ok(profile) => profile,
            Err(error) => {
                return PerformanceHistoryDto::NoProfile(Box::new(NoProfileHistoryDto::new(
                    &model.key, &error,
                )));
            }
        };
        let history = self.performance.history().lookup(&model.key, &profile.id);
        let electricity = self
            .performance
            .history()
            .lookup_electricity(&model.key, &profile.id);
        let peak_vram_mib = self
            .performance
            .history()
            .peak_vram_mib(&model.key, &profile.id);
        let other_profiles = self
            .performance
            .history()
            .count_other_profiles(&model.key, &profile.id);
        let backend = if active {
            self.primary.backend.unwrap_or(model.backend_kind())
        } else {
            model.backend_kind()
        };
        let error = self.history_error_for(backend, active);
        let status = if error.is_some() {
            HistoryStatus::Unavailable
        } else if history.is_some() {
            HistoryStatus::Measured
        } else if other_profiles > 0 {
            HistoryStatus::ProfileChanged
        } else {
            HistoryStatus::Unmeasured
        };
        let history = if error.is_some() { None } else { history };
        PerformanceHistoryDto::Profiled(Box::new(ProfiledHistoryDto {
            model: model.key.clone(),
            status,
            profile: ProfileRefDto {
                id: profile.id,
                label: profile.label,
                source: if active {
                    ProfileSource::Active
                } else {
                    ProfileSource::ConfiguredDefault
                },
            },
            history: history.as_ref().map(HistoryDto::from),
            peak_vram_mib,
            electricity,
            electricity_rate: None,
            other_profiles: u64::try_from(other_profiles).unwrap_or(u64::MAX),
            error,
        }))
    }

    /// The profile a model's history is read under: the running launch's, or the one its
    /// default preset would launch with. The error is the text the row shows.
    fn history_profile(
        &self,
        active: bool,
        plan: &DefaultPlan,
    ) -> Result<ProfileDescriptor, String> {
        if active {
            return self
                .performance
                .profile()
                .ok_or_else(|| SupervisorError::ActiveProfileUnavailable.to_string());
        }
        let plan = plan.as_ref().map_err(ToString::to_string)?;
        self.profile_for_plan(plan)
            .ok_or_else(|| SupervisorError::ModelProfileUnavailable.to_string())
    }

    /// Why a model has no speed history to show: the backend measures none, or the running
    /// session cannot.
    fn history_error_for(&self, backend: BackendKind, active: bool) -> Option<HistoryErrorDto> {
        if backend.capabilities().telemetry.gap().is_some() {
            return Some(error_dto(
                "telemetry_unsupported_backend",
                "This backend does not expose supported speed measurements.",
            ));
        }
        if !active {
            return None;
        }
        self.performance
            .history_error()
            .map(|error| error.dto())
            .or_else(|| {
                self.performance
                    .session()
                    .and_then(PerformanceSession::unavailable_error)
                    .map(|error| error_dto(error.code(), &error.to_string()))
            })
    }

    /// The path of the artifact of `model` in the model directory, `None` for a model the backend
    /// fetches itself.
    fn local_artifact(&self, model: &ModelConfig) -> Option<PathBuf> {
        model.local_artifact(&self.config.settings.model_dir)
    }

    /// Whether the artifact `path` of `model` is there (`None`, a model with no local artifact,
    /// needs nothing).
    fn artifact_is_there(&self, model: &ModelConfig, path: Option<&Path>) -> bool {
        path.is_none_or(|path| {
            model
                .backend_kind()
                .artifact_available(model.model_ref.as_deref(), path)
        })
    }

    /// The local artifact of `model` when it is there: the key of the memo that reads it once per
    /// version, which the row build and the read ahead of it (`kv_shape_reads`) both ask.
    fn present_artifact(&self, model: &ModelConfig) -> Option<PathBuf> {
        let path = self.local_artifact(model);
        let there = self.artifact_is_there(model, path.as_deref());
        path.filter(|_| there)
    }

    fn model_availability(&self, model: &ModelConfig) -> ModelAvailability {
        let path = self.local_artifact(model);
        let local_artifact = path.is_some();
        let artifact_available = self.artifact_is_there(model, path.as_deref());
        let backend_executable = self
            .config
            .backend_program(model)
            .is_ok_and(|program| crate::platform::exec::is_executable_file(&program));
        let (state, available) = if model.is_archived() {
            // The card is kept and its data was deleted on purpose: the row is a reference, not a
            // problem to fix. Its artifact answers on its own whether the weights came back, which
            // is what "download again" and "Choose file…" end in.
            (Availability::Archived, false)
        } else if !artifact_available {
            (Availability::Missing, false)
        } else if !backend_executable {
            (Availability::BackendMissing, false)
        } else if !local_artifact {
            (Availability::Remote, true)
        } else {
            (Availability::Available, true)
        };
        // The size is read from the memo (`kv_shapes`), whose lock is never held across the
        // read and which performs one pass per **version** of the artifact: the walk of a
        // directory artifact (vLLM, FreeToken) and of a split GGUF's shards therefore does not
        // cost one per availability epoch. Every engine whose artifact is local states its
        // bytes; the fit's rules, not `weights_in_vram`, decide what the size means.
        let figures = path
            .as_ref()
            .filter(|_| artifact_available)
            .map_or_else(ArtifactFigures::default, |path| {
                self.kv_shapes.figures_of(path)
            });
        ModelAvailability {
            state,
            available,
            artifact_available,
            backend_executable,
            figures,
            // The row names its local artifact path whether or not it is there, as it always did:
            // a missing artifact is the fact the row reports.
            local_path: path.as_ref().map(|path| path.to_string_lossy().to_string()),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn runtime_json(&mut self, slots: &str, slots_error: Option<&str>) -> String {
        self.reap_exited_model("runtime");
        self.reap_exited_approval("runtime");
        to_json(&self.runtime_dto(Self::slots_value(slots), slots_error))
    }

    #[cfg(all(test, unix))]
    pub(crate) fn begin_runtime_observation(&mut self) -> Option<PrimaryRuntimeTarget> {
        self.reap_exited_model("runtime");
        self.current_runtime_target_unchecked()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn complete_runtime_observation(
        &mut self,
        target: &PrimaryRuntimeTarget,
        slots: &str,
        slots_error: Option<&str>,
    ) -> String {
        self.reap_exited_model("runtime");
        self.reap_exited_approval("runtime");
        if !self.runtime_target_matches(target) {
            return to_json(
                &self.runtime_dto(json!([]), Some("primary changed while polling slots")),
            );
        }
        to_json(&self.runtime_dto(Self::slots_value(slots), slots_error))
    }

    #[cfg(all(test, unix))]
    fn current_runtime_target_unchecked(&self) -> Option<PrimaryRuntimeTarget> {
        let child = self.primary.child.as_ref()?;
        let identity = self.performance.session()?.identity();
        if Pid::from(child.id()) != identity.pid
            || self.primary.model.as_deref() != Some(identity.model.as_str())
            || self.primary.backend_port != Some(identity.port)
        {
            return None;
        }
        Some(PrimaryRuntimeTarget {
            port: identity.port,
            backend: self.primary.backend?,
            identity: identity.clone(),
        })
    }

    #[cfg(all(test, unix))]
    fn runtime_target_matches(&self, expected: &PrimaryRuntimeTarget) -> bool {
        self.current_runtime_target_unchecked()
            .is_some_and(|current| {
                current.backend == expected.backend && current.identity == expected.identity
            })
    }

    /// The backend's slot list, as its answer said it; a body that is not JSON is no slots.
    #[cfg(all(test, unix))]
    fn slots_value(text: &str) -> Value {
        serde_json::from_str(text).unwrap_or_else(|_| json!([]))
    }

    /// The two servers of `/runtime` as the supervisor launched them. The slots the backend
    /// answers with come from the observer, which reads them outside this lock; a snapshot
    /// published without them says `[]`.
    fn runtime_dto(&self, slots: Value, slots_error: Option<&str>) -> RuntimeDto {
        let (model_pid, approval_pid) = self.current_pids();
        RuntimeDto {
            primary: runtime_server_dto(RuntimeServerState {
                running: self.primary.is_running(),
                model: self.primary.model.as_deref(),
                preset: self.current_preset.as_deref(),
                backend: self.primary.label.as_deref(),
                mode: self.current_mode.as_deref(),
                model_pid,
                port: self.primary.backend_port,
                launch: self.primary.launch.as_ref(),
            }),
            approval: runtime_server_dto(RuntimeServerState {
                running: self.approval.is_running(),
                model: self.approval.model.as_deref().or(self
                    .config
                    .settings
                    .approval_model
                    .as_deref()),
                preset: Some(&self.config.settings.approval_preset),
                backend: self.approval.label.as_deref(),
                mode: None,
                model_pid: approval_pid,
                port: self
                    .approval
                    .backend_port
                    .or(Some(self.config.settings.approval_port)),
                launch: self.approval.launch.as_ref(),
            }),
            slots,
            slots_error: slots_error.map(str::to_owned),
        }
    }

    /// Captures one process-bound request while the caller holds the
    /// supervisor mutex. The returned request owns everything needed for
    /// backend I/O, so polling can happen after the mutex is released.
    pub(crate) fn begin_performance_observation(&mut self) -> PerformanceObservationStart {
        self.reap_exited_model("telemetry");
        match (self.primary.child.as_ref(), self.performance.session_mut()) {
            (Some(_), Some(session)) => {
                let window = session.cache_window();
                session.begin_cached_observation(Instant::now(), window)
            }
            _ => PerformanceObservationStart::Ready(Box::new(PerformanceSnapshot::stopped())),
        }
    }

    /// Revalidates the primary after backend I/O and exposes only the current
    /// process snapshot. A late result from a stopped or replaced lifecycle is
    /// ignored by the session identity/ticket checks.
    pub(crate) fn complete_performance_observation(
        &mut self,
        observation: PerformanceObservation,
    ) -> PerformanceSnapshot {
        let Some(session) = self.performance.session_mut() else {
            return PerformanceSnapshot::stopped();
        };
        session.apply_observation(observation);
        let snapshot = session.snapshot(Instant::now());
        self.record_performance_history(&snapshot);
        // A process that exited by itself is a model that stopped, so the snapshot of a session
        // that ran on it is over. What that launch kept leaves the reap with it and drops here:
        // telemetry restarts nothing, so the next start of that model reads the keyring again.
        if self.reap_exited_model("telemetry").exited {
            PerformanceSnapshot::stopped()
        } else {
            snapshot
        }
    }

    pub(crate) fn events_json(&self) -> String {
        self.events.lock_recover().json()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn logs_json(&self) -> String {
        self.raw_logs_snapshot().json()
    }

    pub(crate) fn raw_logs_snapshot(&self) -> RawLogSnapshot {
        self.raw_logs.lock_recover().snapshot()
    }
}

/// The origin of a row as the model row states it: the record a card keeps of where its file came
/// from, so a client has the repository, the revision, the files and the digests to ask again. A row
/// that records no origin states no `source` key at all.
fn card_source(source: &ModelSource) -> SourceDto {
    SourceDto {
        repo: source.repo.clone(),
        revision: source.revision.clone(),
        files: source.files.clone(),
        sha256: source.sha256.clone(),
    }
}
