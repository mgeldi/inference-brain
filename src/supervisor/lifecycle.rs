//! The operations that change which model the supervisor runs: unload, start, switch, restart
//! and runtime-mode changes. Each one reserves the primary lifecycle, then stops and starts
//! children through the stop and start paths. The switch step is one [`SwitchAsk`], and its
//! `mode` rides the [`LaunchAsk`](crate::supervisor::LaunchAsk) into the install: the install,
//! the routing view it publishes, the hibernation target and the wake that restores it all name
//! the pair the request asked for.

use super::events::{EventSubject, LastEvent};
use super::{
    Credentials, LaunchAsk, PreflightAsk, Supervisor, SupervisorError, SwitchOutcome, UnloadOutcome,
};
use crate::control_error::ControlError;
use crate::credentials::SecretEnv;
use crate::hibernation::{RememberedTarget, RestoreMode};
use crate::last_model::{UnloadMark, initial_launch_request};
use crate::launch::LaunchRequest;
use crate::launch::plan::LaunchPlan;
use crate::launcher::fallback_request;
use crate::runtime_modes::{
    ModeLaunch, preserve_thinking_from_args, preset_mode_launch_for_model_with_preserve,
    supports_runtime_modes,
};
use crate::telemetry::{EventKind, EventSeverity};

/// What one lifecycle switch asks for: the model to launch (`request`), when its credentials are
/// read (`credentials`), whether the launch is judged against the memory of the machine before
/// anything stops (`preflight`), the event the start records (`event`), and the **runtime mode**
/// the launch runs in (`mode`).
///
/// The mode is part of the ask from the first step, and rides the [`LaunchAsk`] into
/// `install_primary`: the install writes it into `current_mode`, into the routing view
/// it publishes for the launch, and into the hibernation target a wake restores. A mode assigned
/// **after** the launch was published leaves the view, the remembered target and the wake each
/// telling something else than the launch that runs: the port then fences and re-switches a model
/// that is already right, and the wake of a launch that slept in a mode comes back with none of
/// it. `set_mode_with` has always carried its label this way; a routed switch's ask does the same.
pub(crate) struct SwitchAsk {
    pub(crate) request: LaunchRequest,
    pub(crate) credentials: Credentials,
    pub(crate) preflight: PreflightAsk,
    pub(crate) event: EventKind,
    pub(crate) mode: Option<String>,
}

impl Supervisor {
    /// A daemon started with `--idle` loads nothing until it is asked to.
    pub(crate) fn record_idle_start(&mut self) {
        self.last_event = LastEvent::of(EventKind::DaemonStartedIdle);
        self.record_event(
            EventKind::DaemonStartedIdle,
            EventSeverity::Info,
            "daemon started without a model".to_string(),
            EventSubject::none(),
        );
    }

    /// An idle daemon's endpoint answers for `request` without loading it: the plan is checked
    /// and parked on the gate, and the first request on its port starts it as a wake starts a
    /// sleeping model (credentials are read at that spawn). Nothing is parked without a gateway,
    /// for a request the catalog cannot plan, or over a gate that is not untouched; the endpoint
    /// then refuses as before.
    pub(crate) fn park_idle(&self, request: &LaunchRequest) -> bool {
        self.parked_target(request)
            .is_some_and(|target| self.sleep.park(target))
    }

    /// [`Self::park_idle`], and when the catalog cannot plan `request` — a default row that cannot
    /// start as it is set up, such as an Edge0 folder without its files or a Strata row without its
    /// pack, kept by an update — the fallback model in its place, as a start that failed parks it
    /// (`failed_load`): a request that names no model then loads a model that starts.
    pub(crate) fn park_idle_or_fallback(&self, request: &LaunchRequest) -> bool {
        if self.park_idle(request) {
            return true;
        }
        let unplannable = self.sleep.has_gateway() && self.parked_target(request).is_none();
        unplannable && self.park_idle(&fallback_request(&self.config))
    }

    /// The target an endpoint parks for `request`: its plan checked, nothing loaded, restored by a
    /// cold reload. `None` without a gateway or for a request the catalog cannot plan.
    pub(super) fn parked_target(
        &self,
        request: &LaunchRequest,
    ) -> Option<crate::hibernation::RememberedTarget> {
        if !self.sleep.has_gateway() {
            return None;
        }
        let (plan, _) = self.plan_for(request, Credentials::AtSpawn).ok()?;
        let command = plan.built().clone();
        Some(crate::hibernation::RememberedTarget {
            public_port: command.port,
            command,
            preset: request.preset.clone(),
            mode: None,
            restore_mode: crate::hibernation::RestoreMode::ColdReload,
        })
    }

    pub(crate) fn reserve_manual_unload_admission(
        &self,
    ) -> Result<
        crate::hibernation::ManualUnloadReservation,
        crate::hibernation::ManualUnloadRejection,
    > {
        if self.primary.is_running() && !self.sleep.has_gateway() {
            return Err(crate::hibernation::ManualUnloadRejection::ActivityUnknown);
        }
        self.sleep.reserve_manual_unload()
    }

    /// Stop the model and leave it parked for the next request. The unload mark suppresses an
    /// eager launch on daemon restart. A wake reads its own credentials.
    pub(crate) fn unload_outcome(&mut self) -> Result<UnloadOutcome, ControlError> {
        let target = self.sleep.target();
        let outcome = self.unload_model()?;
        self.mark_manual_unload(UnloadMark::Parked);
        if let Some(target) = self.unloaded_target(target)
            && self.sleep.admission().park_after_unload(target)
        {
            self.publish_routing_view();
        }
        Ok(outcome)
    }

    /// The ownership-checked unload relinquishes the model until an operator starts one.
    pub(crate) fn unload_if_current_outcome(&mut self) -> Result<UnloadOutcome, ControlError> {
        let outcome = self.unload_model()?;
        self.mark_manual_unload(UnloadMark::Held);
        Ok(outcome)
    }

    fn unloaded_target(&self, prior: Option<RememberedTarget>) -> Option<RememberedTarget> {
        if !self.sleep.has_gateway() {
            return None;
        }
        if let Some(mut target) = prior {
            target.restore_mode = RestoreMode::ColdReload;
            return Some(target);
        }
        let (request, _) = initial_launch_request(&self.config, self.last_model_file.as_deref());
        self.parked_target(&request)
            .or_else(|| self.parked_target(&fallback_request(&self.config)))
    }

    /// The unload itself, up to the point where the card is free again.
    fn unload_model(&mut self) -> Result<UnloadOutcome, ControlError> {
        self.ensure_primary_lifecycle_available()?;
        self.sleep.release_retention_protection();
        self.sleep.block(
            crate::hibernation::Phase::Stopped,
            crate::hibernation::BlockReason::ManuallyUnloaded,
            true,
        );
        // "Stop" also cancels a reload that is waiting for the card to settle.
        if let Some(model) = self.lease.cancel_resume() {
            self.record_event(
                EventKind::LeaseResumeCancelled,
                EventSeverity::Info,
                format!("reload of {model} cancelled on request"),
                EventSubject::model(Some(model)),
            );
        }
        let unloaded_model = self.primary.child.as_ref().and(self.primary.model.clone());
        if unloaded_model.is_none() {
            // Nothing runs: the model is asleep after a cache capture, or its process is gone. The
            // block above cleared the current wake and the cancel above took a reload that was
            // waiting for the card. The slots are empty already, so this drops the credentials
            // the prior stop left parked.
            self.forget_all_kept_secrets();
            return Ok(UnloadOutcome {
                unloaded_model: None,
                freed_mib: None,
            });
        }
        let freed_mib = self
            .stop_primary_and_approval()
            .map_err(ControlError::launch)?
            .freed
            .map(|(_, held)| held);
        // The plain stop above is the end of both launches: what they kept went with it, so the
        // next start of either model reads the store again. This also drops credentials from a
        // prior wake, lease resume or probe reload. A stop that failed keeps the live launch's
        // credentials.
        self.forget_all_kept_secrets();
        self.recovery.clear_record();
        self.last_event = LastEvent::of(EventKind::ModelUnloaded);
        self.record_event(
            EventKind::ModelUnloaded,
            EventSeverity::Info,
            "model unloaded without booting a fallback".to_string(),
            EventSubject::model(unloaded_model.clone()),
        );
        Ok(UnloadOutcome {
            unloaded_model,
            freed_mib,
        })
    }

    /// Load `request` unless a model already serves; a running model is left alone.
    pub(crate) fn start_outcome(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        if self.primary.is_running()
            && let Some(model) = self.primary.model.clone()
        {
            self.ensure_primary_lifecycle_available()?;
            return Ok(SwitchOutcome {
                requested_model: model.clone(),
                active_model: model,
                fallback_cause: None,
                preflight: None,
                preflight_facts: None,
            });
        }
        if self.sleep.phase() == crate::hibernation::Phase::Sleeping
            && let Some(target) = self.sleep.target()
        {
            self.ensure_model_loading_allowed()?;
            let model = target.command.model_key.clone();
            self.wake_hibernated(target).map_err(ControlError::launch)?;
            return Ok(SwitchOutcome {
                requested_model: model.clone(),
                active_model: model,
                fallback_cause: None,
                preflight: None,
                preflight_facts: None,
            });
        }
        let outcome = self.switch_outcome(request, event)?;
        self.recovery.clear_record();
        Ok(outcome)
    }

    /// Forget which model was serving once none is: status then reads stopped, no model. The
    /// public inference port is told the same, in the same step: a view that still marked the
    /// model that went loaded would route requests to a launch that answers nobody, and an
    /// unexpected exit moves nothing of the launch gate.
    pub(super) fn clear_primary_identity(&mut self) {
        self.primary.model = None;
        self.current_preset = None;
        self.primary.backend_port = None;
        self.primary.backend = None;
        self.primary.label = None;
        self.publish_routing_view();
    }

    pub(crate) fn switch(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<(), ControlError> {
        self.switch_outcome(request, event).map(|_| ())
    }

    pub(crate) fn switch_outcome(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_outcome_with(request, Credentials::BeforeStop, event)
    }

    /// A switch whose credentials the caller knows about: read ahead of the lock
    /// (`Credentials::Prepared`), to be read under it before the old model stops
    /// (`BeforeStop`), or to be read by the spawn after it (`AtSpawn`).
    pub(crate) fn switch_outcome_with(
        &mut self,
        request: LaunchRequest,
        credentials: Credentials,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_outcome_checked(request, credentials, PreflightAsk::Skip, event)
    }

    /// [`Self::switch_outcome_with`] for a switch that asks to be judged against the memory of
    /// the machine (`preflight`): the verdict comes before anything stops.
    pub(crate) fn switch_outcome_checked(
        &mut self,
        request: LaunchRequest,
        credentials: Credentials,
        preflight: PreflightAsk,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_outcome_ask(SwitchAsk {
            request,
            credentials,
            preflight,
            event,
            mode: None,
        })
    }

    /// [`Self::switch_outcome_checked`] as one [`SwitchAsk`]: the entry the gateway's routed switch
    /// goes through, because its ask carries a mode.
    pub(crate) fn switch_outcome_ask(
        &mut self,
        ask: SwitchAsk,
    ) -> Result<SwitchOutcome, ControlError> {
        self.ensure_model_loading_allowed()?;
        self.ensure_primary_lifecycle_available()?;
        let outcome = self.switch_outcome_unleased(ask)?;
        // A model started on request wins over a reload still waiting for the card.
        self.lease.clear_resume();
        Ok(outcome)
    }

    fn switch_outcome_unleased(&mut self, ask: SwitchAsk) -> Result<SwitchOutcome, ControlError> {
        let SwitchAsk {
            request,
            credentials,
            preflight,
            event,
            mode,
        } = ask;
        let read_at = credentials.read_at();
        let (plan, secrets) = self
            .plan_for(&request, credentials)
            .map_err(ControlError::request_validation)?;
        let launch = LaunchAsk::new(request.preset, mode, event)
            .reading_at(read_at)
            .with_preflight(preflight);
        self.switch_prepared(&plan, secrets, launch)
    }

    /// Switches to the launch of `plan`, a plan at `Built` that has passed its checks, with the
    /// credentials the caller read ahead of the lock if it did (`secrets`). The one entry the
    /// worker routes share; the gateway's switch will use it too.
    ///
    /// The credentials are read before anything stops, and a credential that cannot be read is
    /// an error with the old model still serving. After the old model is gone, any failure
    /// selects the fallback.
    pub(crate) fn switch_prepared(
        &mut self,
        plan: &LaunchPlan,
        secrets: Option<SecretEnv>,
        ask: LaunchAsk,
    ) -> Result<SwitchOutcome, ControlError> {
        self.ensure_model_loading_allowed()?;
        let requested_key = plan.built().model_key.clone();
        // Before anything stops: a launch that cannot fit leaves the old model serving.
        let finding = self.preflight_launch(plan, ask.preflight())?;
        let preflight = finding.as_ref().map(|finding| finding.line.clone());
        let preflight_facts = finding.map(|finding| finding.facts);
        match self.start_plan(plan, ask.with_secrets(secrets)) {
            Ok(()) => Ok(SwitchOutcome {
                requested_model: requested_key.clone(),
                active_model: requested_key,
                fallback_cause: None,
                preflight,
                preflight_facts,
            }),
            // Before the old model is stopped a failure keeps it serving: that is
            // the "invalid switch keeps the PID" contract, and a fallback would
            // only replace a healthy model. After it, nothing is running and no
            // watchdog recovers, so any failure selects the fallback, whether the
            // spawn failed or a port or generation conflict surfaced first.
            Err(error) if self.recovery.has_unresolved_release() => {
                self.recovery.clear_record();
                Err(error.into())
            }
            Err(error) if self.recovery.passed_stop_point() => {
                self.ensure_daemon_active()?;
                let fallback = fallback_request(&self.config);
                let fallback_key = self
                    .config
                    .model(&fallback.model)
                    .map(|model| model.key.clone())
                    .unwrap_or_else(|| fallback.model.clone());
                if requested_key == fallback_key {
                    self.recovery.clear_record();
                    return Err(error.into());
                }
                let cause = error.to_string();
                self.last_event = LastEvent::because(EventKind::SwitchFailedFallback, &cause);
                // An internal start: nothing runs now, so it reads its credentials when it
                // spawns, under the lock.
                if let Err(fallback_error) =
                    self.start_requested(fallback, EventKind::FallbackAfterFailure)
                {
                    self.recovery.clear_record();
                    self.ensure_daemon_active()?;
                    return Err(ControlError::launch(SupervisorError::FallbackFailed {
                        error: Box::new(error),
                        fallback: Box::new(fallback_error),
                    }));
                }
                self.recovery
                    .fell_back(requested_key.clone(), fallback_key.clone());
                Ok(SwitchOutcome {
                    requested_model: requested_key,
                    active_model: fallback_key,
                    fallback_cause: Some(cause),
                    preflight,
                    preflight_facts,
                })
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Test shorthand for the `_with` form; production code names its credentials.
    #[cfg(all(test, unix))]
    pub(crate) fn switch_selected_model_outcome(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_selected_model_outcome_with(request, Credentials::BeforeStop, event)
    }

    /// [`Self::switch_selected_model_outcome`] with credentials the route read before the lock.
    #[cfg(all(test, unix))]
    pub(crate) fn switch_selected_model_outcome_with(
        &mut self,
        request: LaunchRequest,
        credentials: Credentials,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_selected_model_outcome_checked(request, credentials, PreflightAsk::Skip, event)
    }

    /// [`Self::switch_selected_model_outcome_with`] judged against the memory the route
    /// measured before the lock (`preflight`).
    pub(crate) fn switch_selected_model_outcome_checked(
        &mut self,
        request: LaunchRequest,
        credentials: Credentials,
        preflight: PreflightAsk,
        event: EventKind,
    ) -> Result<SwitchOutcome, ControlError> {
        self.switch_selected_model_ask(SwitchAsk {
            request,
            credentials,
            preflight,
            event,
            mode: None,
        })
    }

    /// The worker's switch, with the whole of what the step asks for ( [`SwitchAsk`] ): the
    /// recovery record is cleared for a launch that landed, which is what the control route's
    /// answer and the gateway's switch share.
    pub(crate) fn switch_selected_model_ask(
        &mut self,
        ask: SwitchAsk,
    ) -> Result<SwitchOutcome, ControlError> {
        let outcome = self.switch_outcome_ask(ask)?;
        if outcome.fallback_cause.is_none() {
            self.recovery.clear_record();
        }
        Ok(outcome)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn switch_selected_model(
        &mut self,
        request: LaunchRequest,
        event: EventKind,
    ) -> Result<Option<String>, ControlError> {
        let requested_key = self
            .config
            .model(&request.model)
            .map(|model| model.key.clone());
        self.switch(request, event)?;
        let selected = match (&requested_key, &self.primary.model) {
            (Some(requested_key), Some(current_model)) if requested_key == current_model => {
                Some(current_model.clone())
            }
            _ => None,
        };
        if selected.is_some() {
            self.recovery.clear_record();
        }
        Ok(selected)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn stop_to_fallback(&mut self) -> Result<(), ControlError> {
        self.stop_to_fallback_outcome().map(|_| ())
    }

    /// `/stop`: the model stops on purpose and the fallback comes up in its place. The fallback
    /// reads its credentials at the spawn, after the stop, so that a credential it cannot read
    /// never keeps the model the caller asked to stop.
    pub(crate) fn stop_to_fallback_outcome(&mut self) -> Result<SwitchOutcome, ControlError> {
        let request = fallback_request(&self.config);
        let outcome =
            self.switch_outcome_with(request, Credentials::AtSpawn, EventKind::FallbackStarted)?;
        self.recovery.clear_record();
        self.forget_last_model_file();
        self.last_event = LastEvent::of(EventKind::FallbackStartedAfterStop);
        Ok(outcome)
    }

    /// Leaves the mark that the owner unloaded the model on purpose, beside the last-model file. A
    /// mark that cannot be written is a daemon event: the model would come back after a restart.
    fn mark_manual_unload(&self, mark: UnloadMark) {
        let Some(path) = &self.last_model_file else {
            return;
        };
        if let Err(error) = crate::last_model::mark_unloaded(path, mark) {
            self.record_event(
                EventKind::LastModelWriteFailed,
                EventSeverity::Warn,
                error.to_string(),
                EventSubject::none(),
            );
        }
    }

    /// Takes the owner's unload mark away: a model was started, which is the owner's last word now.
    pub(super) fn clear_manual_unload(&self) {
        let Some(path) = &self.last_model_file else {
            return;
        };
        if let Err(error) = crate::last_model::clear_unloaded(path) {
            self.record_event(
                EventKind::LastModelRemoveFailed,
                EventSeverity::Warn,
                format!("remove unload mark of {}: {error}", path.display()),
                EventSubject::model(self.primary.model.clone()),
            );
        }
    }

    /// Writes `model` as the one the next daemon start parks or loads: the model that serves now.
    /// The control routes (`POST /switch`, `POST /start`) wrote it before; a switch a client's
    /// request routed did not, so a restart of the daemon parked the model that served before it.
    /// A file that cannot be written is a daemon event, not a failed switch.
    pub(crate) fn remember_served_model(&self, model: &str) {
        let Some(path) = &self.last_model_file else {
            return;
        };
        if let Err(error) = crate::last_model::remember_last_model(path, model) {
            self.record_event(
                EventKind::LastModelWriteFailed,
                EventSeverity::Warn,
                error.to_string(),
                EventSubject::model(Some(model.to_owned())),
            );
        }
    }

    /// Removes the remembered model so the next daemon start does not load it again. A file that
    /// cannot be removed is a daemon event: the old model would come back after a restart.
    pub(crate) fn forget_last_model_file(&self) {
        let Some(path) = self.last_model_file.clone() else {
            return;
        };
        if let Err(error) = crate::last_model::forget_last_model(&path) {
            self.record_event(
                EventKind::LastModelRemoveFailed,
                EventSeverity::Warn,
                format!("remove remembered model {}: {error}", path.display()),
                EventSubject::model(self.primary.model.clone()),
            );
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn restart(&mut self) -> Result<(), ControlError> {
        self.restart_outcome().map(|_| ())
    }

    /// Test shorthand for the `_with` form; production code names its credentials.
    #[cfg(all(test, unix))]
    pub(crate) fn restart_outcome(&mut self) -> Result<SwitchOutcome, ControlError> {
        self.restart_outcome_with(Credentials::BeforeStop)
    }

    /// [`Self::restart_outcome`] with credentials the route read before the lock.
    pub(crate) fn restart_outcome_with(
        &mut self,
        credentials: Credentials,
    ) -> Result<SwitchOutcome, ControlError> {
        self.ensure_model_loading_allowed()?;
        self.ensure_primary_lifecycle_available()?;
        if let Some(target) = self.sleeping_target() {
            let model = target.command.model_key.clone();
            self.wake_hibernated(target).map_err(ControlError::launch)?;
            return Ok(SwitchOutcome {
                requested_model: model.clone(),
                active_model: model,
                fallback_cause: None,
                preflight: None,
                preflight_facts: None,
            });
        }
        self.switch_outcome_with(self.relaunch_request(), credentials, EventKind::Restarted)
    }

    /// The launch a restart starts, or `None` when the restart wakes a sleeping model instead.
    pub(crate) fn restart_request(&self) -> Option<LaunchRequest> {
        self.sleeping_target()
            .is_none()
            .then(|| self.relaunch_request())
    }

    fn sleeping_target(&self) -> Option<crate::hibernation::RememberedTarget> {
        self.sleep.sleeping_target()
    }

    /// The model that runs, with its preset and port, else the fallback.
    fn relaunch_request(&self) -> LaunchRequest {
        let Some(model) = &self.primary.model else {
            return fallback_request(&self.config);
        };
        LaunchRequest {
            model: model.clone(),
            preset: self
                .current_preset
                .clone()
                .unwrap_or_else(|| self.config.settings.default_preset.clone()),
            port: self.primary.launch.as_ref().map(|command| command.port),
            extra_args: Vec::new(),
        }
    }

    /// The launch of `/fallback`.
    pub(crate) fn fallback_launch_request(&self) -> LaunchRequest {
        fallback_request(&self.config)
    }

    /// Test shorthand for [`Self::set_mode_with`]; production code names its credentials.
    #[cfg(all(test, unix))]
    pub(crate) fn set_mode(&mut self, mode: ModeLaunch) -> Result<(), SupervisorError> {
        self.set_mode_with(mode, Credentials::BeforeStop)
    }

    /// Restarts the running model under another runtime mode, with credentials the route read
    /// before the lock.
    pub(crate) fn set_mode_with(
        &mut self,
        mode: ModeLaunch,
        credentials: Credentials,
    ) -> Result<(), SupervisorError> {
        self.ensure_model_loading_allowed()?;
        self.ensure_primary_lifecycle_available()?;
        let (request, label) = self.mode_request(mode)?;
        let (plan, secrets) = self.plan_for(&request, credentials)?;
        let ask = LaunchAsk::new(request.preset, Some(label.clone()), EventKind::ModeChanged);
        self.start_plan(&plan, ask.with_secrets(secrets))?;
        self.current_mode = Some(label);
        Ok(())
    }

    /// The launch that changing the running model to `mode` starts, and the label of the mode it
    /// ends up in. Reads state and nothing else, so a worker route can ask for it under a short
    /// lock and read the credentials of the launch without one.
    pub(crate) fn mode_request(
        &self,
        mode: ModeLaunch,
    ) -> Result<(LaunchRequest, String), SupervisorError> {
        let model = self
            .primary
            .model
            .clone()
            .ok_or(SupervisorError::ModeNeedsRunningModel)?;
        let configured_model =
            self.config
                .model(&model)
                .ok_or_else(|| SupervisorError::ModelNotConfigured {
                    model: model.clone(),
                })?;
        if !configured_model.backend_kind().capabilities().restart_modes {
            return Err(SupervisorError::ModeBackendUnsupported {
                backend: configured_model.backend_kind().as_str(),
                model,
            });
        }
        if !supports_runtime_modes(configured_model) {
            return Err(SupervisorError::ModeModelUnsupported { model });
        }
        let mode = if mode.label == "manual" {
            mode
        } else {
            let preserve_thinking = mode
                .preserve_thinking
                .or_else(|| {
                    self.primary
                        .launch
                        .as_ref()
                        .and_then(|launch| preserve_thinking_from_args(&launch.args))
                })
                .or_else(|| preserve_thinking_from_args(&configured_model.args))
                .unwrap_or(true);
            preset_mode_launch_for_model_with_preserve(
                configured_model,
                &mode.label,
                preserve_thinking,
            )?
        };
        let request = LaunchRequest {
            model,
            preset: self
                .current_preset
                .clone()
                .unwrap_or_else(|| self.config.settings.default_preset.clone()),
            port: self.primary.launch.as_ref().map(|command| command.port),
            extra_args: mode.args,
        };
        Ok((request, mode.label))
    }
}
