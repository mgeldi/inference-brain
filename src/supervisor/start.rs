//! Starting the primary: the pipeline from a launch request to a running child (reserve the
//! port, run the pre-start hooks, decorate the built command, prepare performance telemetry, spawn
//! and watch the child), and the spawn itself, which the approval sidecar shares.
//!
//! Every start enters with the command as it was built, whether it is a first start or a restart
//! (a lease that ends, a probe that restores the model, a wake from hibernation): it becomes a
//! `Primary` launch plan, and the plan decorates it (`LaunchPlan::decorate`). Nothing a start
//! adds to the arguments is kept for the next one except in that built command.
//!
//! A launch takes its secrets in this order (`Supervisor::launch_secrets`): the ones the caller
//! read before the lock, when they cover the credentials the command names; then the ones a stop
//! handed over for this launch (`LaunchAsk::carrying`), used only when they name this model and
//! cover those credentials; and only with neither, a read of the keyring under the lock. A restart
//! of a parked launch (`Supervisor::start_parked_launch`) carries what its stop parked.

#[cfg(unix)]
use super::SYNCHRONOUS_SAVE_WORDS;
use super::backend_port::refuse_answered;
use super::events::{EventSubject, LastEvent};
use super::managed::{KeptSecrets, StartedModel};
use super::process_logs::{LogWatcherContext, watch_child_output};
use super::{PreflightAsk, PrimaryLaunchState, Supervisor, SupervisorError};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::ReadinessSpec;
use crate::backends::adapter::{SpawnHost, TelemetryPrep, adapter};
use crate::credentials::SecretEnv;
use crate::host_performance::PerformanceLease;
use crate::inference_gateway::retire::replaced_default;
use crate::launch::plan::{DecorateCtx, LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchRequest};
use crate::launcher::{build_command, reader_template};
use crate::model_history::HistoryError;
use crate::model_profile::ProfileDescriptor;
use crate::performance::{PerformanceError, PerformanceSession, PerformanceSessionIdentity};
use crate::platform::stdio::error_line;
use crate::pre_start_hook::HookOutcome;
use crate::process_lifecycle::{
    BACKEND_OOM_SCORE_ADJ, backend_process, configure_process_group, spawn_backend_guarded,
};
use crate::prompt_cache::CacheError;
use crate::prompt_cache::CacheLaunch;
#[cfg(unix)]
use crate::prompt_cache::StagingError;
use crate::protocol::status::TransitionPhase;
use crate::raw_logs::{LogRole, LogStream};
use crate::readiness::{
    HttpTarget, LaunchReporter, ReadinessWatcher, StartupProgress, spawn_http_readiness_watcher,
    spawn_log_readiness_watcher,
};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Generation, Pid, Port};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) struct SpawnedLaunch {
    pub(super) child: Child,
    pub(super) startup: Arc<Mutex<StartupProgress>>,
    pub(super) readiness: Option<ReadinessWatcher>,
    /// The secrets the spawn put into the process. The install keeps them for the model, which is
    /// what lets a restart of it read no keyring (`ManagedModel::secrets`).
    pub(super) secrets: SecretEnv,
}

/// How long a launch waits for a port that looks taken before it refuses the model. A port is
/// often held only for a moment: a model that was just stopped, or a copy of a listening socket
/// in a process another thread forked while the check below held its listener (the copy lives
/// until that process execs). A port that is really taken stays taken for the whole wait.
pub(super) const PORT_PATIENCE: Duration = Duration::from_secs(1);
pub(super) const PORT_RECHECK: Duration = Duration::from_millis(5);

fn ensure_loopback_port_available(model: &str, port: Port) -> Result<(), SupervisorError> {
    ensure_loopback_port_available_within(model, port, PORT_PATIENCE)
}

/// Whether `127.0.0.1:port` can be bound, checked by binding it. A port that is in use is
/// checked again for up to `patience` before it is reported as taken.
///
/// Binding a listener and dropping it is not free of side effects: a process forked while the
/// listener exists inherits it, and the port stays busy until that process closes it. The launch
/// checks the port twice in a row, the second time after the old model has been stopped, so one
/// check could make the next one fail and send the switch to the fallback model.
pub(super) fn ensure_loopback_port_available_within(
    model: &str,
    port: Port,
    patience: Duration,
) -> Result<(), SupervisorError> {
    let deadline = Instant::now() + patience;
    loop {
        match TcpListener::bind(("127.0.0.1", port.get())) {
            Ok(listener) => {
                drop(listener);
                return Ok(());
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < deadline =>
            {
                std::thread::sleep(PORT_RECHECK);
            }
            Err(source) => {
                return Err(SupervisorError::PortUnavailable {
                    model: model.to_owned(),
                    port,
                    source,
                });
            }
        }
    }
}

/// When a launch reads the credentials of its model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadAt {
    /// Before the old model stops, so that a credential that cannot be read refuses the launch
    /// and the old model keeps serving.
    BeforeStop,
    /// When the child is spawned, under the lock like the rest of the start: the launches that
    /// start with nothing running (a lease that ends, a wake, a probe that restores the model, a
    /// fallback after a failed spawn) and `/stop`, which stops on purpose.
    Spawn,
}

/// What the caller asked for besides the command itself, carried from admission to install.
pub(crate) struct LaunchAsk {
    preset: String,
    mode: Option<String>,
    event: EventKind,
    read_at: ReadAt,
    /// The credentials the caller read before the lock. The launch uses them only when they are
    /// the secrets of exactly the credentials its command names; else it reads again.
    secrets: Option<SecretEnv>,
    /// The secrets a stop handed over for this launch: the launch pipeline takes them from the
    /// stop of the model it replaces, and a lease reload, a wake or a probe restore carries the
    /// ones its stop parked. They start only the model they were read for.
    carried: Option<KeptSecrets>,
    /// Whether the launch is judged against the memory of the machine before the old model stops.
    preflight: PreflightAsk,
}

impl LaunchAsk {
    /// A launch that reads its credentials before it stops the running model.
    pub(crate) fn new(preset: String, mode: Option<String>, event: EventKind) -> Self {
        Self {
            preset,
            mode,
            event,
            read_at: ReadAt::BeforeStop,
            secrets: None,
            carried: None,
            preflight: PreflightAsk::Skip,
        }
    }

    /// This launch reading its credentials at `read_at`.
    pub(super) fn reading_at(self, read_at: ReadAt) -> Self {
        Self { read_at, ..self }
    }

    /// This launch with the credentials read ahead of it.
    pub(super) fn with_secrets(self, secrets: Option<SecretEnv>) -> Self {
        Self { secrets, ..self }
    }

    /// This launch carrying the secrets a stop handed over for it — the stop of the model it
    /// restarts. A launch that restarts no model carries nothing.
    pub(super) fn carrying(self, carried: Option<KeptSecrets>) -> Self {
        Self { carried, ..self }
    }

    /// This launch judged against the memory of the machine as `preflight` says.
    pub(super) fn with_preflight(self, preflight: PreflightAsk) -> Self {
        Self { preflight, ..self }
    }

    /// Whether, and against what, the launch is judged.
    pub(super) fn preflight(&self) -> &PreflightAsk {
        &self.preflight
    }
}

/// A launch that stopped the previous model: the plan with its launch arguments settled, and
/// everything prepared for the spawn.
pub(super) struct PreparedLaunch {
    /// The plan of the launch: its command is what is launched (the built command with its
    /// decorations and its telemetry), its `built()` is what the next start of this model starts
    /// from.
    pub(super) plan: LaunchPlan,
    backend_port: Port,
    conversations: bool,
    /// The speed-history profile of the launch, from its plan's built command.
    pub(super) profile: Option<ProfileDescriptor>,
    process_generation: Generation,
    performance: TelemetryPrep,
    /// The prompt cache prepared against the plan decorated for it.
    pub(super) prompt_cache: Option<CacheLaunch>,
}

/// What preparing the prompt cache of a launch leaves for the launch's arguments.
pub(super) struct PreparedCache {
    pub(super) launch: Option<CacheLaunch>,
    /// The cache directory is unusable: take the options for it out of the launch (S4).
    pub(super) strip_slot_cache: bool,
    /// The directory a writeback is staged in (S5).
    pub(super) stage_dir: Option<PathBuf>,
}

/// What `Supervisor::spawn_launch_command` is asked to start.
pub(super) struct SpawnRequest<'a> {
    pub(super) plan: &'a LaunchPlan,
    /// The credentials the caller read for the plan before the stop, when it read any. The spawn
    /// uses them when they are the plan's; else the ones a stop handed over for this launch, of
    /// the model this spawn restarts; and only with neither does it read the keyring itself.
    pub(super) secrets: Option<SecretEnv>,
    /// What a stop handed over for this launch: the secrets of the launch of the model this spawn
    /// restarts. A start that restarts no model has nothing here.
    pub(super) carried: Option<KeptSecrets>,
    pub(super) preset: &'a str,
    pub(super) event_kind: EventKind,
    pub(super) log_role: LogRole,
    pub(super) restore: Option<&'a CacheLaunch>,
    pub(super) host_performance: &'a PerformanceLease,
}

impl Supervisor {
    pub(super) fn start_requested(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<(), SupervisorError> {
        let command = build_command(&self.config, &request)?;
        self.start_built_command(command, request.preset, None, event)
    }

    /// An internal start: its spawn reads its credentials, like the start that had nothing to
    /// stop, unless a stop handed over the secrets of the launch this launch restarts
    /// (`Self::launch_secrets`). `built` is the command as an adapter rendered it, never the
    /// arguments of a launch that ran: [`Self::start_plan`] decorates it again. Every caller passes
    /// what `build_command` made, or what the primary kept of it (`ManagedModel::built`, the
    /// plan's `built()`), because nothing else stores a command for a restart.
    pub(super) fn start_built_command(
        &mut self,
        built: LaunchCommand,
        preset: String,
        mode: Option<String>,
        event: EventKind,
    ) -> Result<(), SupervisorError> {
        self.start_parked_launch(
            &PrimaryLaunchState {
                built,
                preset,
                mode,
            },
            event,
            None,
        )
    }

    /// [`Self::start_built_command`] for the restart of a launch a stop parked: the GPU lease that
    /// reloaded the model, the wake of a model that went to sleep, the context probe that restores
    /// it. `state` is the launch the stop left behind to restart, and `carried` the secrets that
    /// stop handed over for it — from its own model, so `launch_secrets` lets no other launch use
    /// them. A restart whose stop forgot hands `None`, and this start reads.
    pub(super) fn start_parked_launch(
        &mut self,
        state: &PrimaryLaunchState,
        event: EventKind,
        carried: Option<KeptSecrets>,
    ) -> Result<(), SupervisorError> {
        let plan = LaunchPlan::from_built(
            &self.config,
            &self.builds,
            state.built.clone(),
            LaunchRole::Primary,
        );
        self.start_plan(
            &plan,
            LaunchAsk::new(state.preset.clone(), state.mode.clone(), event)
                .reading_at(ReadAt::Spawn)
                .carrying(carried),
        )
    }

    /// The launch pipeline: admit the plan, read its credentials unless the spawn does, bind the
    /// gateway, stop what runs, settle the port the engine listens on
    /// ([`Self::settle_backend_port`]), prepare the launch, spawn the child and install it as the
    /// primary. The plan is at `Built`.
    ///
    /// The last step tells the public inference port what the launch is: the view names the model
    /// that runs, the slot facts of the plan that runs, and the launch gate's epoch. A start that
    /// fails on any step above publishes nothing, which leaves the port answering from the launch
    /// that is still there — a refused launch has not touched the daemon.
    pub(super) fn start_plan(
        &mut self,
        plan: &LaunchPlan,
        mut ask: LaunchAsk,
    ) -> Result<(), SupervisorError> {
        let first_choice = self.admit_launch(plan)?;
        let secrets = self.read_before_stop(plan, &mut ask)?;
        self.bind_gateway(plan, first_choice)?;
        let host_performance = self.performance.acquire_host_performance()?;
        self.record_host_performance_notices(&EventSubject::model(Some(
            plan.built().model_key.clone(),
        )));
        // The stop of the model that ran hands its kept secrets to this launch, and only that
        // stop. A start with nothing running keeps what its caller parked for the restart that
        // stop promised (a lease reload, a wake, a probe restore).
        if let Some(kept) = self.replace_running_model(plan.built(), &ask)? {
            ask.carried = Some(kept);
        }
        // The old model is gone: the port its engine held may still linger, so this launch settles
        // the one it listens on.
        let backend_port = self
            .settle_backend_port(plan, first_choice)
            .map_err(|error| self.fail_transition(error))?;
        let prepared = self.prepare_launch(plan, backend_port)?;
        let spawned = self.spawn_primary(&prepared, &mut ask, secrets, &host_performance)?;
        self.install_primary(prepared, spawned, ask, host_performance);
        self.publish_routing_view();
        // A model serves again: an earlier unload is no longer the owner's last word.
        self.clear_manual_unload();
        Ok(())
    }

    /// The credentials of a launch that reads them before the old model stops: those the caller
    /// read ahead if they are the secrets of the credentials the plan's command names, else read
    /// now, under the lock. A launch that reads at the spawn reads nothing here. An error leaves
    /// the old model serving: nothing has stopped. The refusal of the read under the lock is
    /// therefore the class that **started no switch** (`CredentialBeforeStop`), and the routed
    /// switch that asked for this launch gives its place in the window back on it.
    fn read_before_stop(
        &self,
        plan: &LaunchPlan,
        ask: &mut LaunchAsk,
    ) -> Result<Option<SecretEnv>, SupervisorError> {
        if ask.read_at == ReadAt::Spawn {
            return Ok(None);
        }
        let ahead = ask
            .secrets
            .take()
            .filter(|secrets| secrets.covers(&plan.command().env));
        match ahead {
            Some(secrets) => Ok(Some(secrets)),
            None => Ok(Some(
                plan.materialize(&*self.keyring.start())
                    .map_err(SupervisorError::CredentialBeforeStop)?,
            )),
        }
    }

    /// Checks that the launch can start and returns the first choice of the port its backend will
    /// listen on. The refusals come here, before the credentials are read: the daemon is active,
    /// the program and artifacts are there, an earlier staged release is confirmed, and nothing
    /// answers on a new backend port (behind the gateway a port that only lingers is passed over
    /// after the stop, not refused). Nothing here changes what the daemon listens on (that is [`Self::bind_gateway`], after
    /// the read), so a launch that is refused leaves the daemon as it was.
    fn admit_launch(&mut self, plan: &LaunchPlan) -> Result<Port, SupervisorError> {
        self.ensure_model_loading_allowed()?;
        self.recovery.clear_passed_stop_point();
        // A launch is starting, so the model that went to sleep is not coming back on its own
        // wake: what that stop parked for the wake goes here. A wake has moved what it parked into
        // its own launch ask before this runs.
        self.sleep.forget_parked_secrets();
        self.ensure_daemon_active()?;
        plan.check(&self.config)?;
        self.reconfirm_staged_release()?;
        let command = plan.built();
        let backend_port = if self.sleep.has_gateway() {
            crate::inference_gateway::private_port(plan.facts().listen.public_port)?
        } else {
            command.port
        };
        // The currently owned primary port becomes available only after stop.
        // Other target ports can be checked without disturbing that process.
        if !self.primary.is_running() || self.primary.backend_port != Some(backend_port) {
            // Behind the gateway a port that only lingers is passed over after the stop; only one
            // something answers on is refused here, with the old model still serving.
            let checked = if self.sleep.has_gateway() {
                refuse_answered(&command.model_key, backend_port)
            } else {
                ensure_loopback_port_available(&command.model_key, backend_port)
            };
            checked
                .inspect_err(|refusal| self.record_start_refused(&command.model_key, refusal))?;
        }
        Ok(backend_port)
    }

    /// A start refused before it touched anything, because the engine's port is taken:
    /// the caller hears the refusal, and the event log keeps it too, because the window shows
    /// events and not the answer of a command line or of a wake a request asked for.
    fn record_start_refused(&self, model: &str, refusal: &SupervisorError) {
        self.record_event(
            EventKind::ModelStartRefused,
            EventSeverity::Warn,
            refusal.to_string(),
            EventSubject::model(Some(model.to_owned())),
        );
    }

    /// Behind the gateway, makes the public side of the launch listen. It rebinds the public
    /// listener when the launch moves it to another host or port, so it comes last among the
    /// admission steps: a launch refused for its credentials or a busy port has not touched it,
    /// and has told the public inference port nothing of its own — the view of the launch that
    /// runs goes out at the end of this pipeline, when the state it describes is in place.
    fn bind_gateway(
        &mut self,
        plan: &LaunchPlan,
        backend_port: Port,
    ) -> Result<(), SupervisorError> {
        if let Some(gateway) = self.sleep.gateway() {
            let listen = &plan.facts().listen;
            let bound = gateway.ensure_listen(listen)?;
            debug_assert_eq!(
                bound, backend_port,
                "the gateway's private port is a function of the public one"
            );
            // The new port stands: the listener of the default port the catalog no longer names
            // closes. A port a launch asked for itself, the new default and the port
            // of this launch all stay.
            let default = self.config.settings.default_port;
            let previous = std::mem::replace(&mut self.listened_default, default);
            if let Some(stale) = replaced_default(previous, default, listen.public_port) {
                gateway.retire_port(stale);
            }
        }
        Ok(())
    }

    /// Announces the transition, lets other tenants free the GPU, and tears down the model that
    /// runs now, up to the point where the device memory is back. That stop is a restart of the
    /// model this launch names, so it hands over what the launch it stopped kept, and the caller
    /// passes it to the spawn: only a launch of that same model uses it, so a switch to another
    /// model drops it and reads its own credentials.
    fn replace_running_model(
        &mut self,
        command: &LaunchCommand,
        ask: &LaunchAsk,
    ) -> Result<Option<KeptSecrets>, SupervisorError> {
        let generation = {
            let mut transition = self.transition.lock_recover();
            transition.generation = transition.generation.wrapping_add(1);
            transition.requested_model = Some(command.model_key.clone());
            transition.active_model = self.primary.model.clone();
            transition.error = None;
            transition.generation
        };
        // Tenants outside Inference Brain get to free the GPU while the old model still
        // serves; nothing here can fail or block the start beyond each timeout.
        self.run_pre_start_hooks(&command.model_key, generation, ask.event);
        if !self.sleep.automatic_wake() {
            self.sleep.loading(crate::hibernation::RememberedTarget {
                command: command.clone(),
                preset: ask.preset.clone(),
                mode: ask.mode.clone(),
                public_port: command.port,
                restore_mode: crate::hibernation::RestoreMode::None,
            });
        }
        let kept = match self.stop_child_for_restart() {
            Ok(kept) => kept,
            Err(error) => {
                // The model this start named never ran: the gate goes back to the one that still
                // serves, so a refused start is never what the port remembers.
                self.adopt_running_launch();
                return Err(SupervisorError::StopFailed(Box::new(error)));
            }
        };
        self.recovery.mark_passed_stop_point();
        // NInfer never prepares/maintains prompt-cache files. Its startup is
        // allowed to overlap the pending parent copy; a parent return waits.
        if self
            .config
            .model(&command.model_key)
            .is_some_and(|model| self.config.prompt_cache_enabled(model))
        {
            self.finish_prompt_cache_write(true);
        }
        self.await_gpu_release();
        // A start that is refused after the stop drops what the stop handed over: no spawn of this
        // model follows it.
        self.ensure_daemon_active().map(|()| kept)
    }

    /// Settles the launch arguments (conversation slots, metrics, prompt cache, telemetry) of a
    /// launch whose predecessor is gone.
    ///
    /// The plan is decorated twice from the same built command. The first pass has what the
    /// prompt cache is prepared against (the conversation slot path); the cache then decides what
    /// else the launch gets (the options to strip when its directory is unusable, the directory a
    /// writeback is staged in), and the second pass is the launch. The adapter's telemetry hook
    /// (S3: NInfer's request log) then prepares what the launch names and edits the decorated plan.
    ///
    /// The prompt cache is prepared before the telemetry, where it used to be prepared after it.
    /// Neither depends on the other: the hook of the only engine that has one (NInfer) keeps no
    /// prompt cache, and the engines that keep one (llama.cpp, Strata) have nothing to prepare for
    /// telemetry. The cache's identity ignores the options the hook adds either way.
    pub(super) fn prepare_launch(
        &mut self,
        plan: &LaunchPlan,
        backend_port: Port,
    ) -> Result<PreparedLaunch, SupervisorError> {
        let profile = self.profile_for_plan(plan);
        let process_generation = self.allocate_primary_process_generation()?;
        let conversations = self.launch_keeps_conversations(plan);
        let ask = DecorateCtx {
            conversation_dir: conversations.then(|| self.config.settings.prompt_cache_dir.clone()),
            ..DecorateCtx::default()
        };
        let cache = self.prepare_prompt_cache(&plan.decorate(&ask), conversations, backend_port)?;
        let decorated = plan.decorate(&DecorateCtx {
            strip_slot_cache: cache.strip_slot_cache,
            stage_dir: cache.stage_dir,
            ..ask
        });
        let mut launch = decorated;
        let mut performance = self.prepare_primary_performance(&mut launch);
        performance.ready_for_spawn(&mut launch);
        Ok(PreparedLaunch {
            plan: launch,
            backend_port,
            conversations,
            profile,
            process_generation,
            performance,
            prompt_cache: cache.launch,
        })
    }

    /// Whether the launch exports its conversations: only behind the gateway, with a wake or
    /// hibernation policy that needs them, on a backend that can, and only when the launch runs
    /// exactly one slot (the plan's one reading of that, as the conversation cache has it). A
    /// llama.cpp launch without `-np` runs four slots: it gets no slot-save path for the archive,
    /// and sleeping unloads it as the policy's `unsupported_backend` says.
    fn launch_keeps_conversations(&self, plan: &LaunchPlan) -> bool {
        self.sleep.has_gateway()
            && (self.sleep.policy_enabled() || self.sleep.automatic_wake())
            && plan.supports_conversations()
    }

    /// Prepares the prompt cache of the launch `plan` describes (the plan decorated with what the
    /// cache needs of the command, S0 to S2), and records what it decided about the launch's
    /// arguments. The plan is only read.
    pub(super) fn prepare_prompt_cache(
        &mut self,
        plan: &LaunchPlan,
        conversations: bool,
        backend_port: Port,
    ) -> Result<PreparedCache, SupervisorError> {
        let command = plan.command();
        let mut prompt_cache = if conversations {
            self.finish_prompt_cache_write(true);
            Some(crate::prompt_cache::prepare_conversations(
                self.config.prompt_cache_settings(),
                plan,
            ))
        } else {
            self.config
                .model(&command.model_key)
                .filter(|model| {
                    self.config.prompt_cache_enabled(model) && plan.supports_session_files()
                })
                .map(|_| crate::prompt_cache::prepare(self.config.prompt_cache_settings(), plan))
        };
        if let Some(cache) = &prompt_cache {
            self.apply_snapshot_refusal(cache);
        }
        let strip_slot_cache = prompt_cache
            .as_ref()
            .is_some_and(|cache| self.report_prompt_cache_preparation(command, cache));
        let stage_dir = prompt_cache
            .as_mut()
            .and_then(|cache| self.stage_prompt_cache_writeback(command, cache));
        if self.sleep.automatic_wake()
            && !self.sleep.captured_without_context()
            && let (Some(archive), Some(cache)) =
                (self.sleep.conversation_cache(), &mut prompt_cache)
        {
            let required = archive.configure_wake(cache)?;
            self.sleep.set_archive_wake_pending(required);
        }
        if let Some(cache) = &mut prompt_cache {
            cache.rebind_port(backend_port);
        }
        Ok(PreparedCache {
            launch: prompt_cache,
            strip_slot_cache,
            stage_dir,
        })
    }

    /// A cache that could not be prepared is recorded. True when the options the launch was given
    /// for it are to be taken out of the launch arguments.
    fn report_prompt_cache_preparation(
        &self,
        command: &LaunchCommand,
        cache: &CacheLaunch,
    ) -> bool {
        let Some(error) = cache.preparation_error() else {
            return false;
        };
        self.record_event(
            EventKind::PromptCacheUnavailable,
            EventSeverity::Warn,
            error.to_string(),
            EventSubject::model(Some(command.model_key.clone())),
        );
        cache.strips_slot_save_path()
    }

    /// Stages the writeback of the launch, if it asks for one and qualifies: the directory the
    /// capture is staged in. A launch that cannot is recorded and left without.
    fn stage_prompt_cache_writeback(
        &self,
        command: &LaunchCommand,
        cache: &mut CacheLaunch,
    ) -> Option<PathBuf> {
        if !self.config.settings.prompt_cache_writeback {
            return None;
        }
        match crate::prompt_cache::prepare_writeback(
            cache,
            command,
            &self.config.settings.prompt_cache_stage_dir,
        ) {
            Ok(stage_dir) => stage_dir,
            Err(error) => {
                self.record_writeback_declined(command, &error);
                None
            }
        }
    }

    /// What a declined staged capture is recorded as. The serializer revision of a Strata checkout
    /// is a fact **about that build**: the conversation memory is saved synchronously, nothing of
    /// the launch is broken and nothing is asked of the person. It is therefore an information
    /// event, said once per engine build per run, in the words that say what the build does
    /// (`supervisor/writeback.rs`); the staging's own sentence keeps its words for every log that
    /// prints the error itself. Any other reason is a launch that cannot stage, and is recorded as
    /// it always was: a warning in the staging's words.
    fn record_writeback_declined(&self, command: &LaunchCommand, error: &CacheError) {
        let subject = EventSubject::model(Some(command.model_key.clone()));
        #[cfg(unix)]
        if matches!(error, CacheError::Staging(StagingError::SerializerRevision)) {
            if self
                .writeback_notes
                .tell(&command.program.display().to_string())
            {
                self.record_event(
                    EventKind::PromptCacheWritebackUnavailable,
                    EventSeverity::Info,
                    SYNCHRONOUS_SAVE_WORDS.to_owned(),
                    subject,
                );
            }
            return;
        }
        self.record_event(
            EventKind::PromptCacheWritebackUnavailable,
            EventSeverity::Warn,
            error.to_string(),
            subject,
        );
    }

    /// The plan of the engine process of a launch: behind the gateway it listens on
    /// `backend_port` (the physical stage), otherwise on what the command says.
    pub(super) fn backend_plan(&self, plan: &LaunchPlan, backend_port: Port) -> LaunchPlan {
        if self.sleep.has_gateway() {
            plan.physical(backend_port)
        } else {
            plan.clone()
        }
    }

    /// Spawns the child of a prepared launch; a spawn that fails leaves the transition failed.
    /// The credentials of the spawn are what the caller read ahead, else what the stop of the
    /// model this launch restarts handed over (in `ask`), else the plan's own, read here.
    fn spawn_primary(
        &mut self,
        prepared: &PreparedLaunch,
        ask: &mut LaunchAsk,
        secrets: Option<SecretEnv>,
        host_performance: &PerformanceLease,
    ) -> Result<SpawnedLaunch, SupervisorError> {
        let backend = self.backend_plan(&prepared.plan, prepared.backend_port);
        self.publish_phase(TransitionPhase::Spawning);
        let carried = ask.carried.take();
        let spawned = self.spawn_launch_command(SpawnRequest {
            plan: &backend,
            secrets,
            carried,
            preset: &ask.preset,
            event_kind: EventKind::ModelStarted,
            log_role: LogRole::Model,
            restore: prepared.prompt_cache.as_ref(),
            host_performance,
        });
        spawned.map_err(|error| self.fail_transition(error))
    }

    /// A step of a launch after the old model stopped failed: the transition says so, and a
    /// daemon that is shutting down answers that instead.
    fn fail_transition(&self, error: SupervisorError) -> SupervisorError {
        let mut transition = self.transition.lock_recover();
        transition.phase = TransitionPhase::Failed;
        transition.error = Some(error.to_string());
        if self.shutdown_requested() {
            SupervisorError::ShuttingDown
        } else {
            error
        }
    }

    /// Makes the spawned child the primary: installs its performance session and profile, binds
    /// its power-profile lease to it, and records the launch.
    fn install_primary(
        &mut self,
        prepared: PreparedLaunch,
        spawned: SpawnedLaunch,
        ask: LaunchAsk,
        mut host_performance: PerformanceLease,
    ) {
        let PreparedLaunch {
            plan,
            backend_port,
            conversations,
            profile,
            process_generation,
            performance,
            prompt_cache,
        } = prepared;
        let TelemetryPrep {
            session,
            warning: telemetry_warning,
            guard: _spawn_guard,
            added_options: _,
        } = performance;
        let command = plan.command().clone();
        let SpawnedLaunch {
            child,
            startup,
            readiness,
            secrets,
        } = spawned;
        let (preset, mode, event) = (ask.preset, ask.mode, ask.event);
        let pid = Pid::from(child.id());
        let started_at = Instant::now();
        let performance_session = session.bind(PerformanceSessionIdentity {
            model: command.model_key.clone(),
            pid,
            port: backend_port,
            lifecycle_generation: process_generation,
            started_at,
        });
        let history_start_error = self.start_history_session(&performance_session, &profile);
        let launch = command.clone();
        self.current_mode = mode.clone();
        self.last_event = LastEvent::of(event);
        self.adopt_prompt_cache(prompt_cache, &command, pid, conversations);
        self.remember_hibernation_launch(plan.built(), &preset, mode);
        self.current_preset = Some(preset);
        self.performance
            .install_launch(performance_session, profile);
        host_performance.bind_process(pid);
        let started = StartedModel {
            child,
            model: command.model_key,
            backend_port,
            backend: command.backend,
            label: command.backend_label,
            launch,
            secrets,
            startup,
            readiness,
            started_at,
        };
        self.primary.install_launched(started, plan);
        self.performance.install_primary_lease(host_performance);
        self.recovery.end_recovery();
        self.report_install_warnings(history_start_error, telemetry_warning);
    }

    /// The failures of an installed launch that did not stop it: the model history that could
    /// not open a session, the telemetry that is unavailable and the draft layers the row names
    /// that the line leaves out.
    fn report_install_warnings(
        &mut self,
        history_error: Option<HistoryError>,
        telemetry_warning: Option<PerformanceError>,
    ) {
        if let Some(error) = history_error {
            self.record_history_error(error);
        }
        if let Some(error) = telemetry_warning {
            self.record_telemetry_warning(&error);
        }
        self.report_dropped_draft_layers();
    }

    /// Keeps the launch's prompt cache as the current one, with the process group it captures.
    fn adopt_prompt_cache(
        &mut self,
        mut prompt_cache: Option<CacheLaunch>,
        command: &LaunchCommand,
        pid: Pid,
        conversations: bool,
    ) {
        if let Some(cache) = &mut prompt_cache {
            let process_group = command.backend.capabilities().process_group;
            cache.set_capture_process_group(process_group.then_some(pid));
        }
        self.sleep.begin_launch(conversations);
        self.current_prompt_cache = prompt_cache;
    }

    fn record_telemetry_warning(&self, error: &PerformanceError) {
        self.record_event(
            EventKind::ModelTelemetryUnavailable,
            EventSeverity::Warn,
            format!("{}: {error}", error.code()),
            EventSubject::model(self.primary.model.clone()).with_pid(self.primary.pid()),
        );
    }

    /// Opens the model-history session of a launch; the error, if any, is the caller's to record
    /// once the launch is installed.
    fn start_history_session(
        &mut self,
        session: &PerformanceSession,
        profile: &Option<ProfileDescriptor>,
    ) -> Option<HistoryError> {
        self.performance.clear_history_error();
        profile.as_ref().and_then(|profile| {
            self.performance
                .history()
                .start_session(session.identity(), profile.clone())
                .err()
        })
    }

    /// Best effort by contract: every outcome is an event, none stops the start.
    fn run_pre_start_hooks(&self, model_key: &str, generation: u64, event: EventKind) {
        let reason = crate::pre_start_hook::reason_for_event(event);
        for report in crate::pre_start_hook::run_for_start(
            &self.config.settings.pre_start_hooks,
            model_key,
            generation,
            reason,
        ) {
            let (kind, severity, message) = pre_start_hook_event(&report, model_key, reason);
            self.record_event(
                kind,
                severity,
                message,
                EventSubject::model(Some(model_key.to_string()))
                    .with_duration(report.elapsed.as_millis()),
            );
        }
    }

    fn allocate_primary_process_generation(&mut self) -> Result<Generation, SupervisorError> {
        let generation = self.next_primary_process_generation;
        self.next_primary_process_generation = generation
            .checked_next()
            .ok_or(SupervisorError::ProcessGenerationExhausted)?;
        Ok(generation)
    }

    /// Prepares the telemetry of the launch of `plan` through the adapter of its engine: it may
    /// name files in the plan's command (NInfer's request log), which is why it is the last step
    /// before the spawn.
    pub(super) fn prepare_primary_performance(&self, plan: &mut LaunchPlan) -> TelemetryPrep {
        let host = SpawnHost {
            log_dir: self.log_dir.as_deref(),
        };
        adapter(plan.spec().kind).prepare_telemetry(plan, &host)
    }

    /// Starts the child: the process itself, the console and event announcement, the output
    /// watchers and the readiness watcher.
    pub(super) fn spawn_launch_command(
        &mut self,
        request: SpawnRequest<'_>,
    ) -> Result<SpawnedLaunch, SupervisorError> {
        let SpawnRequest {
            plan,
            secrets,
            carried,
            preset,
            event_kind,
            log_role,
            restore,
            host_performance,
        } = request;
        let command = plan.command();
        self.ensure_daemon_active()?;
        self.reconfirm_staged_release()?;
        ensure_loopback_port_available(&command.model_key, command.port)?;
        let secrets = self.launch_secrets(plan, secrets, carried)?;
        if log_role == LogRole::Model {
            self.read_launch_baseline();
        }
        let mut child = self.spawn_backend_process(plan, &secrets, host_performance)?;
        let child_pid = Pid::from(child.id());
        self.prefer_backend_as_oom_victim(command, child_pid);
        self.announce_started(command, preset, event_kind, child_pid);
        let startup = Arc::new(Mutex::new(StartupProgress::new_for_backend(
            command.backend,
        )));
        if log_role == LogRole::Model {
            self.publish_phase(TransitionPhase::Loading);
            self.transition.lock_recover().active_model = Some(command.model_key.clone());
            startup
                .lock_recover()
                .attach_transition(Arc::clone(&self.transition));
        }
        let reporter = LaunchReporter {
            model: command.model_key.clone(),
            progress: Arc::clone(&startup),
            events: Arc::clone(&self.events),
            terminal_output: self.terminal_output,
        };
        watch_child_output(
            &mut child,
            &LogWatcherContext {
                stream: LogStream::Stdout,
                role: log_role,
                pid: Some(child_pid),
                raw_logs: Arc::clone(&self.raw_logs),
                reporter,
                restore: restore.cloned(),
            },
        );
        // After the announcement, so that the log reads "started" and then where it runs, and after
        // the output watchers, so that nothing the backend says waits for the manager's answer.
        self.place_backend_in_scope(command, child_pid);
        let readiness = self.spawn_readiness_watcher(command, &startup, restore);
        Ok(SpawnedLaunch {
            child,
            startup,
            readiness,
            secrets,
        })
    }

    /// The secrets of a spawn: those read ahead of the lock, when they are the credentials this
    /// plan names; else the ones a stop handed over for this launch, and only when they belong to
    /// the model this plan starts and cover its credentials (`KeptSecrets::into_secrets_for`); and
    /// only when there are neither, this plan's credentials read from the keyring here, under the
    /// Supervisor lock like the rest of the start, within one bounded budget
    /// (`credentials::SECRET_TOOL_TIMEOUT`). A start with nothing carried is the normal case, not
    /// an exception: every stop forgets what its launch kept, so a start reads again unless a stop
    /// named the restart that follows. What one model read never starts another one, and a value
    /// handed to a start that does not use it is dropped.
    fn launch_secrets(
        &self,
        plan: &LaunchPlan,
        ahead: Option<SecretEnv>,
        carried: Option<KeptSecrets>,
    ) -> Result<SecretEnv, SupervisorError> {
        let env = &plan.command().env;
        if let Some(secrets) = ahead.filter(|secrets| secrets.covers(env)) {
            return Ok(secrets);
        }
        if let Some(kept) =
            carried.and_then(|kept| kept.into_secrets_for(plan.built().model_key.as_str(), env))
        {
            return Ok(kept);
        }
        Ok(plan.materialize(&*self.keyring.start())?)
    }

    /// The backend process, in its own process group when the backend wants one, with the
    /// command's environment resolved (`backend_process`) and its output piped. `secrets` are the
    /// ones [`Self::launch_secrets`] settled on for this spawn: the plan's own, so a marker is
    /// always replaced by the value read for it.
    fn spawn_backend_process(
        &self,
        plan: &LaunchPlan,
        secrets: &SecretEnv,
        host_performance: &PerformanceLease,
    ) -> Result<Child, SupervisorError> {
        let command = plan.command();
        // The engine's launch template names the reader this start needs; the lock of the start
        // holds until the child is spawned (`launcher::reader_template`).
        reader_template::apply(&self.config, command)?;
        let mut process = backend_process(command, secrets)?;
        process
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(log_dir) = &self.log_dir {
            process.env("INFERENCE_BRAIN_LOG_DIR", log_dir);
        }
        configure_process_group(&mut process, command.backend);
        spawn_backend_guarded(
            process,
            self.shutdown_signal.clone(),
            host_performance.clone(),
        )
        .map_err(|source| SupervisorError::Spawn {
            program: command.program.clone(),
            source,
        })
    }

    /// Makes the backend the kernel's first choice when memory runs out, ahead of the daemon that
    /// supervises it (`BACKEND_OOM_SCORE_ADJ`). A refusal (the host has no such control, or the
    /// process is already gone) is an event, never a failed start.
    fn prefer_backend_as_oom_victim(&self, command: &LaunchCommand, pid: Pid) {
        let Err(error) = self
            .host
            .process
            .set_oom_score_adj(pid, BACKEND_OOM_SCORE_ADJ)
        else {
            return;
        };
        self.record_event(
            EventKind::OomScoreAdjFailed,
            EventSeverity::Warn,
            format!(
                "could not set oom_score_adj {BACKEND_OOM_SCORE_ADJ} on {} (pid {pid}): {error}",
                command.model_key
            ),
            EventSubject::model(Some(command.model_key.clone())).with_pid(pid),
        );
    }

    fn announce_started(
        &self,
        command: &LaunchCommand,
        preset: &str,
        event_kind: EventKind,
        child_pid: Pid,
    ) {
        if self.terminal_output {
            error_line!(
                "[inference-brain] started model={} preset={} port={} pid={}",
                command.model_key,
                preset,
                command.port,
                child_pid
            );
        }
        self.record_event(
            event_kind,
            EventSeverity::Info,
            format!(
                "started model={} preset={} port={} pid={}",
                command.model_key, preset, command.port, child_pid
            ),
            EventSubject::model(Some(command.model_key.clone())).with_pid(child_pid),
        );
    }

    /// How long the start of `backend`'s launch of `model_key` may take: the model's own
    /// `readiness_timeout_ms`, else the settings', else the default its spec declares (the
    /// timeout of its HTTP readiness, or of its log markers).
    pub(super) fn readiness_deadline(&self, backend: BackendKind, model_key: &str) -> Duration {
        let default = backend.spec().readiness.timeout();
        self.config.model(model_key).map_or(default, |model| {
            self.config.readiness_timeout(model, default)
        })
    }

    /// The HTTP readiness poll of a backend that serves one, else the watcher of its log.
    fn spawn_readiness_watcher(
        &self,
        command: &LaunchCommand,
        startup: &Arc<Mutex<StartupProgress>>,
        restore: Option<&CacheLaunch>,
    ) -> Option<ReadinessWatcher> {
        let timeout = self.readiness_deadline(command.backend, &command.model_key);
        let mut readiness = match command.backend.spec().readiness {
            ReadinessSpec::Http(readiness) => readiness,
            ReadinessSpec::Log(_) => {
                return Some(spawn_log_readiness_watcher(
                    timeout,
                    command.model_key.clone(),
                    Arc::clone(startup),
                    Arc::clone(&self.events),
                ));
            }
        };
        readiness.timeout = timeout;
        Some(spawn_http_readiness_watcher(
            HttpTarget {
                port: command.port,
                readiness,
            },
            LaunchReporter {
                model: command.model_key.clone(),
                progress: Arc::clone(startup),
                events: Arc::clone(&self.events),
                terminal_output: self.terminal_output,
            },
            restore.cloned(),
        ))
    }
}

/// The event kind, severity and message for what a pre-start hook did.
pub(super) fn pre_start_hook_event(
    report: &crate::pre_start_hook::HookReport,
    model_key: &str,
    reason: &str,
) -> (EventKind, EventSeverity, String) {
    let name = &report.name;
    match &report.outcome {
        HookOutcome::Released { status } => (
            EventKind::PreStartHook,
            EventSeverity::Info,
            format!("{name}: HTTP {status} before starting {model_key} ({reason})"),
        ),
        HookOutcome::NotRunning => (
            EventKind::PreStartHook,
            EventSeverity::Info,
            format!(
                "{name}: not running (connection refused) before starting {model_key} ({reason})"
            ),
        ),
        HookOutcome::Failed(error) => (
            EventKind::PreStartHookFailed,
            EventSeverity::Warn,
            format!("{name}: {error}; starting {model_key} anyway ({reason})"),
        ),
    }
}
