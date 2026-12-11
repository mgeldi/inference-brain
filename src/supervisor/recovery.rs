//! What happens when a child does not do what was asked: the fallback model, the approval
//! sidecar, recovery after an unexpected exit, reaping an exited child and the crash bundle. The
//! events they write go through `Supervisor::record_event` (see `events`).
//!
//! `RecoveryState` is the state that is theirs: the two restart clocks, the recovery `/status`
//! publishes, how far the last start got past the stop of the model that served, and the staged
//! release whose confirmation is still owed. It is held as `Supervisor::recovery` and its fields
//! are private here: only `impl RecoveryState` reads or writes one. The lifecycle paths of this
//! file, and every other file of `supervisor/`, ask for what happens by name — an attempt is
//! noted and its own backoff gate reads it (`note_attempt`, `in_backoff`), an exit arms a
//! recovery, the gate asks whether one is owed, and the recovery is settled with what it did
//! (`arm`, `armed`, `recovered_by_fallback`, `recovered_by_staying_stopped`, `fell_back`), and an
//! unconfirmed stop owes a release (`stop_left_release_unconfirmed`, `host_group_resolved`,
//! `clear_unresolved_release`). What a supervisor records is the domain `RecoveryRecord`, not the
//! `RecoveryDto` the wire shows: `views` turns it into that document. Start at [`RecoveryState`]
//! and `Supervisor::recover_exited_model`.
//!
//! Reaping is a stop: the reap of a model that exited by itself takes its kept secrets out of the
//! slot and drops them, the default of a stop whose caller promises no restart. Nothing the exit
//! leads to carries a secret: the fallback that restarts that same model reads the store again,
//! before the stop of the launch it runs, because a process may have died precisely because its
//! credential was rotated or revoked. A stay-stopped recovery, a backoff, a fallback to another
//! model and a fallback that cannot start all read as well.

use super::events::{EventSubject, LastEvent};
use super::failed_load::FailedLoad;
use super::managed::StartedModel;
use super::start::{SpawnRequest, SpawnedLaunch};
use super::stop::{StagedReleaseObligation, termination_status};
use super::{Credentials, Supervisor, SupervisorError, SwitchOutcome};
use crate::config::RecoveryPolicy;
use crate::control_error::ControlError;
use crate::host_performance::NoticeLevel;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::launcher::fallback_request;
use crate::platform::process::{ExitState, Scope, exit_state};
use crate::platform::stdio::error_line;
use crate::process_lifecycle::try_reap_child;
use crate::protocol::status::{StartupState, TransitionPhase};
use crate::raw_logs::LogRole;
use crate::readiness::ReadinessWatcher;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Mib, Pid};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const APPROVAL_RESTART_BACKOFF: Duration = Duration::from_secs(30);

const MODEL_RECOVERY_BACKOFF: Duration = Duration::from_secs(30);

/// Why the primary failed, in the supervisor's words. `views` maps it to the `cause` word of the
/// `recovery` key; the wire's `unknown` is a client's reading of a newer daemon, never a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryCause {
    /// A start failed after the model that served had stopped; the fallback took its place.
    StartFailure,
    /// The model's process exited without being asked to.
    UnexpectedExit,
}

/// What reaping a model that exited by itself leaves for its caller: whether a process was reaped
/// at all. The reap is the stop of that launch, and no caller of the reap restarts it, so what
/// that launch kept leaves the slot with it and is dropped: the next start of that model, the
/// fallback of the recovery among them, reads the store again.
#[derive(Debug, Default)]
pub(super) struct Reaped {
    pub(super) exited: bool,
}

/// What the supervisor did about a model that failed. `views` maps it to the `action` word of the
/// `recovery` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryAction {
    /// The card was left free: nothing was started.
    StayedStopped,
    /// The fallback model started in the failed model's place.
    Fallback,
}

/// The last model that failed and what was done about it: the record the `recovery` key of
/// `/status` shows. [`super::views`] turns it into the document the wire carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecoveryRecord {
    pub(super) failed_model: String,
    pub(super) cause: RecoveryCause,
    pub(super) action: RecoveryAction,
    pub(super) fallback_model: Option<String>,
}

/// The recovery state of one supervisor: the approval sidecar's last start and the last fallback
/// recovery (the two backoff clocks), the recovery `/status` publishes, how far the last start
/// got past the stop of the model that served, and the staged release whose confirmation is still
/// owed.
#[derive(Debug)]
pub(crate) struct RecoveryState {
    /// When the approval sidecar was last started, for the restart backoff.
    approval_last_start_attempt: Option<Instant>,
    /// The primary exited unexpectedly and the recovery of that exit has not run.
    primary_recovery_pending: bool,
    /// When a fallback recovery last ran, for the recovery backoff.
    primary_last_recovery_attempt: Option<Instant>,
    /// What the last model that failed was, and what was done about it.
    record: Option<RecoveryRecord>,
    /// Set once the most recent start attempt has torn down the previous model. A failure
    /// before that point keeps the previous model serving; a failure after it leaves nothing
    /// running and nothing else recovers.
    start_passed_stop_point: bool,
    /// An uncertain staged release must not trigger another GPU load via fallback.
    unresolved_staged_release: Option<StagedReleaseObligation>,
}

/// Which of the two restart clocks an attempt starts: the watchdog's restart of the approval
/// sidecar, or the fallback recovery of a model that exited by itself. A clock is the state's, not
/// the caller's: an attempt is written where the caller starts one and read by the gate that
/// decides whether the next one may run, so the pair of them is one rule of this struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Attempt {
    /// The sidecar that runs next to a primary model.
    ApprovalRestart,
    /// The recovery of a model that exited by itself, into the fallback.
    FallbackRecovery,
}

impl RecoveryState {
    /// The state of a fresh supervisor: no attempt, nothing pending, nothing recorded, the start
    /// has not stopped anything, no release is owed.
    pub(super) fn new() -> Self {
        Self {
            approval_last_start_attempt: None,
            primary_recovery_pending: false,
            primary_last_recovery_attempt: None,
            record: None,
            start_passed_stop_point: false,
            unresolved_staged_release: None,
        }
    }

    /// An attempt of `clock` starts now: its backoff window begins here, and the gate
    /// [`Self::in_backoff`] of the same clock reads it.
    pub(super) fn note_attempt(&mut self, clock: Attempt, now: Instant) {
        match clock {
            Attempt::ApprovalRestart => self.approval_last_start_attempt = Some(now),
            Attempt::FallbackRecovery => self.primary_last_recovery_attempt = Some(now),
        }
    }

    /// True while an attempt of `clock` is too recent to start another, `window` being that
    /// clock's backoff. Nothing tried yet is not a backoff.
    pub(super) fn in_backoff(&self, clock: Attempt, window: Duration) -> bool {
        let attempt = match clock {
            Attempt::ApprovalRestart => self.approval_last_start_attempt,
            Attempt::FallbackRecovery => self.primary_last_recovery_attempt,
        };
        attempt.is_some_and(|attempt| attempt.elapsed() < window)
    }

    /// The recovery `/status` publishes, for the view and for a test.
    pub(super) fn record(&self) -> Option<RecoveryRecord> {
        self.record.clone()
    }

    /// Seed the record a test reads back through `/status`, every cause and action the wire has.
    /// Production records a recovery by name: [`Self::fell_back`],
    /// [`Self::recovered_by_fallback`], [`Self::recovered_by_staying_stopped`].
    #[cfg(all(test, unix))]
    pub(super) fn set_record(&mut self, record: RecoveryRecord) {
        self.record = Some(record);
    }

    /// A model serves on request, or nothing is loaded any more: the last failure is not
    /// the state's story.
    pub(super) fn clear_record(&mut self) {
        self.record = None;
    }

    /// The start of `failed_model` got past the stop point and the fallback serves in its place:
    /// a start failure that fell back is that record, with that cause and that action.
    pub(super) fn fell_back(&mut self, failed_model: String, fallback: String) {
        self.record = Some(RecoveryRecord {
            failed_model,
            cause: RecoveryCause::StartFailure,
            action: RecoveryAction::Fallback,
            fallback_model: Some(fallback),
        });
    }

    /// The recovery of a model that exited by itself ran and the fallback took its place: nothing
    /// is owed that exit any more, and this is the record `/status` shows of it.
    pub(super) fn recovered_by_fallback(&mut self, failed_model: String, fallback: String) {
        self.primary_recovery_pending = false;
        self.record = Some(RecoveryRecord {
            failed_model,
            cause: RecoveryCause::UnexpectedExit,
            action: RecoveryAction::Fallback,
            fallback_model: Some(fallback),
        });
    }

    /// The recovery of a model that exited by itself ran and the card was left free: nothing is
    /// owed that exit any more, and this is the record `/status` shows of it.
    pub(super) fn recovered_by_staying_stopped(&mut self, failed_model: String) {
        self.primary_recovery_pending = false;
        self.record = Some(RecoveryRecord {
            failed_model,
            cause: RecoveryCause::UnexpectedExit,
            action: RecoveryAction::StayedStopped,
            fallback_model: None,
        });
    }

    /// Nothing is owed a recovery: the start installed a model, or the daemon is going down.
    pub(super) fn end_recovery(&mut self) {
        self.primary_recovery_pending = false;
    }

    /// The primary exited by itself and the recovery of that exit has not run: a fallback, or a
    /// stay-stopped, is owed for it.
    pub(super) fn arm(&mut self) {
        self.primary_recovery_pending = true;
    }

    /// Whether a recovery is owed for an exit that has not been recovered yet.
    pub(super) fn armed(&self) -> bool {
        self.primary_recovery_pending
    }

    /// How far the last start got: true once it has torn down the model that served, so a
    /// failure now leaves nothing running.
    pub(super) fn passed_stop_point(&self) -> bool {
        self.start_passed_stop_point
    }

    /// The start has torn down the model that served.
    pub(super) fn mark_passed_stop_point(&mut self) {
        self.start_passed_stop_point = true;
    }

    /// A new launch is being admitted: its stop point is ahead of it, not behind it.
    pub(super) fn clear_passed_stop_point(&mut self) {
        self.start_passed_stop_point = false;
    }

    /// The staged release that is still owed its confirmation, for the gate that reconfirms it.
    pub(super) fn unresolved_release(&self) -> Option<StagedReleaseObligation> {
        self.unresolved_staged_release
    }

    /// Whether such a release is owed: while it is, no start may load the GPU again.
    pub(super) fn has_unresolved_release(&self) -> bool {
        self.unresolved_staged_release.is_some()
    }

    /// The host group of the owed release is gone: that half of its proof is in, and the release
    /// stays owed until the GPU half follows.
    pub(super) fn host_group_resolved(&mut self) {
        if let Some(obligation) = &mut self.unresolved_staged_release {
            obligation.mark_host_group_gone();
        }
    }

    /// The staged stop of the model that served is over and its release is not confirmed: the
    /// start is past its stop point, so a failure leaves nothing running, and the release of that
    /// stop is owed. Both belong to the one unfinished stop and move together.
    pub(super) fn stop_left_release_unconfirmed(&mut self, obligation: StagedReleaseObligation) {
        self.start_passed_stop_point = true;
        self.unresolved_staged_release = Some(obligation);
    }

    /// The release is confirmed, or there was none to confirm.
    pub(super) fn clear_unresolved_release(&mut self) {
        self.unresolved_staged_release = None;
    }
}

/// A child that exited without being asked to.
struct ExitedProcess<'a> {
    /// What noticed the exit (the watchdog, a request).
    source: &'a str,
    model: String,
    pid: Pid,
    /// How it ended, as the event log and the crash bundle word it.
    status: String,
    uptime_ms: u128,
}

/// How long a model has run, in milliseconds; zero when it never got as far as starting.
pub(super) fn uptime_ms(started_at: Option<Instant>) -> u128 {
    started_at
        .map(|started_at| started_at.elapsed().as_millis())
        .unwrap_or(0)
}

fn safe_path_component(input: &str) -> String {
    let safe = input
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    if safe.is_empty() {
        "unknown".to_string()
    } else {
        safe
    }
}

impl Supervisor {
    #[cfg(all(test, unix))]
    pub(crate) fn start_fallback(&mut self) -> Result<(), ControlError> {
        self.switch(fallback_request(&self.config), EventKind::FallbackStarted)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn select_fallback(&mut self) -> Result<(), ControlError> {
        self.select_fallback_outcome().map(|_| ())
    }

    /// Test shorthand for the `_with` form; production code names its credentials.
    #[cfg(all(test, unix))]
    pub(crate) fn select_fallback_outcome(&mut self) -> Result<SwitchOutcome, ControlError> {
        self.select_fallback_outcome_with(Credentials::BeforeStop)
    }

    /// [`Self::select_fallback_outcome`] with credentials the route read before the lock.
    pub(crate) fn select_fallback_outcome_with(
        &mut self,
        credentials: Credentials,
    ) -> Result<SwitchOutcome, ControlError> {
        let outcome = self.switch_outcome_with(
            fallback_request(&self.config),
            credentials,
            EventKind::FallbackStarted,
        )?;
        self.recovery.clear_record();
        Ok(outcome)
    }

    pub(crate) fn start_approval_sidecar(
        &mut self,
        event: EventKind,
    ) -> Result<(), SupervisorError> {
        self.ensure_daemon_active()?;
        self.ensure_model_loading_allowed()?;
        let Some(request) = self.approval_launch_request() else {
            return Ok(());
        };
        self.recovery
            .note_attempt(Attempt::ApprovalRestart, Instant::now());
        let plan = self.approval_plan(&request)?;
        let command = plan.command().clone();
        let mut host_performance = self.performance.acquire_host_performance()?;
        self.record_host_performance_notices(&EventSubject::model(
            self.config.settings.approval_model.clone(),
        ));
        self.reconfirm_staged_release()?;
        // The sidecar that comes back is the same model, so this stop hands the restart what its
        // launch kept: the stop parks it in the side's slot and this start moves it into its own
        // launch. A sidecar that is not running has nothing to hand over, and that start reads:
        // the first start of a sidecar, and one after its process died, read the keyring.
        self.stop_approval_child_for_restart()?;
        let carried = self.approval.take_parked();
        let SpawnedLaunch {
            child,
            startup,
            readiness,
            secrets,
        } = self.spawn_launch_command(SpawnRequest {
            plan: &plan,
            secrets: None,
            carried,
            preset: &request.preset,
            event_kind: event,
            log_role: LogRole::Approval,
            restore: None,
            host_performance: &host_performance,
        })?;
        let launch = command.clone();
        host_performance.bind_process(Pid::from(child.id()));
        self.approval.install(StartedModel {
            child,
            model: command.model_key,
            backend_port: command.port,
            backend: command.backend,
            label: command.backend_label,
            launch,
            secrets,
            startup,
            readiness,
            started_at: Instant::now(),
        });
        self.performance.install_sidecar_lease(host_performance);
        Ok(())
    }

    /// The plan of the approval sidecar for `request`, resolved from the catalog and checked: the
    /// program is an executable file and the artifacts exist. Nothing decorates a sidecar, so the
    /// plan needs no more than the request, and its command is the one that is spawned. The
    /// refusals are the launch's, in the order of [`LaunchPlan::resolve`] and [`LaunchPlan::check`],
    /// and come before anything is stopped.
    pub(super) fn approval_plan(&self, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
        let plan = LaunchPlan::resolve(&self.config, &self.builds, request, LaunchRole::Sidecar)?;
        plan.check(&self.config)?;
        Ok(plan)
    }

    pub(crate) fn maintain_approval_sidecar(&mut self, source: &str) {
        if self.shutdown_requested() {
            return;
        }
        self.reap_exited_approval(source);
        // The approval sidecar (legacy) only runs next to a primary model: an idle or
        // unloaded supervisor must not start anything on its own.
        if self.model_loading_paused()
            || !self.primary.is_running()
            || self.approval.is_running()
            || self.config.settings.approval_model.is_none()
        {
            return;
        }
        if self
            .recovery
            .in_backoff(Attempt::ApprovalRestart, APPROVAL_RESTART_BACKOFF)
        {
            return;
        }
        if let Err(error) = self.start_approval_sidecar(EventKind::ApprovalRestarted) {
            self.record_event(
                EventKind::ApprovalStartFailed,
                EventSeverity::Error,
                format!("approval sidecar start failed from {source}: {error}"),
                EventSubject::model(self.config.settings.approval_model.clone()),
            );
            if self.terminal_output {
                error_line!(
                    "[inference-brain] approval sidecar start failed from {source}: {error}"
                );
            }
        }
    }

    pub(crate) fn recover_exited_model(&mut self, source: &str) {
        self.record_host_performance_notices(
            &EventSubject::model(self.primary.model.clone()).with_pid(self.primary.pid()),
        );
        self.finish_prompt_cache_write(false);
        if self.shutdown_requested() {
            return;
        }
        // Read before the reap: a launch the gate still waits for never became ready.
        let failed_load = FailedLoad::of(self);
        self.end_primary_without_engine(source);
        self.reap_exited_model(source);
        if !self.recovery.armed() {
            // Nothing restarts the model that died, and the reap of it already dropped what its
            // launch kept.
            return;
        }
        if self.config.settings.recovery_on_unexpected_exit == RecoveryPolicy::StayStopped {
            self.stay_stopped_after_unexpected_exit(source);
        } else {
            // The fallback may be the model that died, and it reads its credential all the same:
            // this is no restart a stop promised, and the process died for a reason a rotated
            // credential answers.
            self.fall_back_after_unexpected_exit(source);
        }
        self.park_after_failed_load(failed_load);
    }

    /// Tells the event log what the power-profile hold has to say since it was last asked: a
    /// hold lost (an error), a launch that went ahead without one (a warning, once), a hold back.
    /// `subject` is whatever the notice is about.
    pub(super) fn record_host_performance_notices(&self, subject: &EventSubject) {
        for (level, message) in self.performance.host_performance_notices() {
            let (kind, severity) = match level {
                NoticeLevel::Lost => (EventKind::HostPerformanceLost, EventSeverity::Error),
                NoticeLevel::Degraded => (EventKind::HostPerformanceLost, EventSeverity::Warn),
                NoticeLevel::Restored => (EventKind::HostPerformanceRestored, EventSeverity::Info),
            };
            self.record_event(kind, severity, message, subject.clone());
        }
    }

    /// `fallback` recovery: switch to the fallback model, unless the last attempt was too recent.
    /// The switch reads the credential of the model it starts, under the lock and before the stop
    /// of its launch, as a route's switch does: what the launch that died kept went with the reap,
    /// so a fallback that is that model reads the credential the user rotated in the meantime, and
    /// a fallback that is another model reads its own.
    fn fall_back_after_unexpected_exit(&mut self, source: &str) {
        let failed_model = self
            .primary
            .model
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        let fallback_model = self
            .config
            .fallback_model()
            .map(|model| model.key.clone())
            .unwrap_or_else(|_| self.config.fallback_model_key().to_string());
        if self
            .recovery
            .in_backoff(Attempt::FallbackRecovery, MODEL_RECOVERY_BACKOFF)
        {
            self.last_event = LastEvent::of(EventKind::FallbackRecoveryBackoff);
            self.record_event(
                EventKind::FallbackRecoveryBackoff,
                EventSeverity::Warn,
                format!("fallback recovery delayed by backoff from {source}"),
                EventSubject::model(self.primary.model.clone()),
            );
            return;
        }
        self.recovery
            .note_attempt(Attempt::FallbackRecovery, Instant::now());
        let switched = self.switch(
            fallback_request(&self.config),
            EventKind::FallbackStartedAfterUnexpectedExit,
        );
        match switched {
            Ok(()) => self.record_fallback_started(source, failed_model, fallback_model),
            Err(error) => self.record_fallback_failed(source, &error),
        }
    }

    fn record_fallback_started(&mut self, source: &str, failed_model: String, fallback: String) {
        self.recovery.recovered_by_fallback(failed_model, fallback);
        self.record_event(
            EventKind::FallbackStartedAfterUnexpectedExit,
            EventSeverity::Info,
            format!("fallback restarted after unexpected model exit from {source}"),
            EventSubject::model(self.primary.model.clone()).with_pid(self.primary.pid()),
        );
    }

    /// The fallback start after an unexpected exit failed: nothing is serving, and no recovery
    /// restarts the model that died. Nothing to forget: the reap of that model dropped its kept
    /// secrets, and this start read the credential of the model it tried to start, so the next
    /// start of either reads the store again.
    fn record_fallback_failed(&mut self, source: &str, error: &ControlError) {
        self.last_event = LastEvent::because(EventKind::FallbackAfterUnexpectedExitFailed, error);
        self.record_event(
            EventKind::FallbackAfterUnexpectedExitFailed,
            EventSeverity::Error,
            format!("fallback restart after unexpected model exit failed from {source}: {error}"),
            EventSubject::model(self.primary.model.clone()),
        );
    }

    /// `stay_stopped` recovery: record what died, forget the secrets its launch kept, and leave the
    /// card free.
    fn stay_stopped_after_unexpected_exit(&mut self, source: &str) {
        let failed_model = self
            .primary
            .model
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        if let Err(error) = self.stop_approval_child() {
            self.record_event(
                EventKind::ApprovalStopFailed,
                EventSeverity::Warn,
                format!("approval sidecar stop after unexpected exit failed: {error}"),
                EventSubject::model(self.approval.model.clone()),
            );
        }
        self.recovery
            .recovered_by_staying_stopped(failed_model.clone());
        // Nothing restarts here: the policy says the model stays stopped and the sidecar went with
        // it. Nothing to forget: the plain stop of the sidecar above dropped its launch's secrets,
        // and the reap that led here dropped the ones of the model that died, so the next start of
        // either reads the store again.
        self.clear_primary_identity();
        self.publish_phase(TransitionPhase::Idle);
        // The engine's own reason for refusing the start, when it gave one, is what the status and
        // the event say after the exit.
        self.last_event = match self.start_refusal() {
            Some(reason) => {
                LastEvent::because(EventKind::ModelStayedStoppedAfterUnexpectedExit, reason)
            }
            None => LastEvent::of(EventKind::ModelStayedStoppedAfterUnexpectedExit),
        };
        self.record_event(
            EventKind::ModelStayedStoppedAfterUnexpectedExit,
            EventSeverity::Warn,
            format!(
                "{failed_model} stays stopped after an unexpected exit ({source}){}",
                self.refusal_suffix()
            ),
            EventSubject::model(Some(failed_model)),
        );
    }

    fn approval_launch_request(&self) -> Option<LaunchRequest> {
        Some(LaunchRequest {
            model: self.config.settings.approval_model.clone()?,
            preset: self.config.settings.approval_preset.clone(),
            port: Some(self.config.settings.approval_port),
            extra_args: Vec::new(),
        })
    }

    /// Reap a primary that exited by itself. The reap is the stop of that launch, and a reap
    /// promises no restart, so what that launch kept leaves the slot here and is dropped: the next
    /// start of that model, the fallback of the recovery above all, reads the store again.
    pub(super) fn reap_exited_model(&mut self, source: &str) -> Reaped {
        let Some(pid) = self
            .primary
            .child
            .as_ref()
            .filter(|child| matches!(exit_state(child), Ok(ExitState::Exited)))
            .map(|child| Pid::from(child.id()))
        else {
            return Reaped::default();
        };
        // A readable GPU that reports 0 MiB for a dead process is a valid "nothing
        // held" sample, not an unreadable one; only a failed probe is unknown.
        let sampled = self.host.gpu.release_sample(pid);
        let scope = self.primary.scope();
        let Some(status) = self
            .primary
            .child
            .as_mut()
            .and_then(|child| try_reap_child(child, scope).ok().flatten())
        else {
            return Reaped::default();
        };
        self.finish_unexpected_exit(
            &self.exited(source, pid, status.to_string()),
            sampled,
            scope,
        )
    }

    /// Ends a primary whose native engine is gone while its server still runs (`startup.state` is
    /// `unavailable`): such a server serves nothing and holds the backend port. Its whole process
    /// tree is torn down and the end is recorded as an unexpected exit, so the crash bundle keeps
    /// the lines that say why and the recovery policy applies.
    fn end_primary_without_engine(&mut self, source: &str) {
        let engine_gone = self.primary.startup.as_ref().is_some_and(|startup| {
            startup.lock_recover().snapshot().state == StartupState::Unavailable
        });
        if !engine_gone {
            return;
        }
        let Some(child) = self.primary.child.take() else {
            return;
        };
        let pid = Pid::from(child.id());
        let sampled = self.host.gpu.release_sample(pid);
        let scope = self.primary.scope();
        let teardown = self.teardown_of(scope);
        // The severity of a stop is not needed: the end is recorded as an unexpected exit, an
        // `error` event whose `status=` says when the reaper still owns the process.
        let (status, _) = termination_status(self.host.process.terminate(child, teardown));
        self.finish_unexpected_exit(&self.exited(source, pid, status), sampled, scope);
    }

    fn exited<'a>(&self, source: &'a str, pid: Pid, status: String) -> ExitedProcess<'a> {
        ExitedProcess {
            source,
            model: self
                .primary
                .model
                .clone()
                .unwrap_or_else(|| "unknown".to_string()),
            pid,
            status,
            uptime_ms: uptime_ms(self.primary.started_at),
        }
    }

    /// What every unexpected end of the primary does once its process is gone: the events, the
    /// crash bundle, the performance session and the recovery that follows.
    fn finish_unexpected_exit(
        &mut self,
        exit: &ExitedProcess<'_>,
        sampled: Option<(Mib, Mib)>,
        scope: Scope,
    ) -> Reaped {
        let pid = exit.pid;
        self.lease.record_pending_release(sampled);
        if let Some(startup) = &self.primary.startup {
            startup.lock_recover().cancel();
        }
        let readiness = self.primary.readiness.take();
        if let Some(readiness) = readiness.as_ref() {
            readiness.cancel();
        }
        self.publish_phase(TransitionPhase::Failed);
        self.last_event = LastEvent::because(
            EventKind::ModelExitedUnexpected,
            format!(
                "status={status} pid={pid}{reason}",
                status = exit.status,
                reason = self.refusal_suffix()
            ),
        );
        self.record_unexpected_exit(exit);
        // Clear the stale last-model file to prevent a crash loop on the next boot; a
        // model that stays stopped keeps it, since nothing relaunches it by itself.
        if self.config.settings.recovery_on_unexpected_exit == RecoveryPolicy::Fallback {
            self.forget_last_model_file();
        }
        // A request log is still there to be read after the process has gone.
        if self
            .primary
            .backend
            .is_some_and(|backend| backend.capabilities().telemetry.readable_after_exit())
        {
            self.checkpoint_performance_session();
        }
        self.retire_performance_history();
        self.forget_reaped_primary(readiness, pid, scope);
        Reaped { exited: true }
    }

    /// Drops what belonged to the reaped primary, the secrets of that launch with it, and arms the
    /// recovery of the exit. The death is the stop of that launch and no caller of the reap
    /// promises its restart, so the kept value goes here: a process may have died because its
    /// credential was rotated or revoked, and the recovery that starts that model again reads the
    /// store.
    fn forget_reaped_primary(
        &mut self,
        readiness: Option<ReadinessWatcher>,
        pid: Pid,
        scope: Scope,
    ) {
        self.primary.child = None;
        if let Some(readiness) = readiness {
            readiness.join();
        }
        self.primary.started_at = None;
        self.performance.clear_launch();
        self.primary.forget_launch();
        self.primary.forget_kept_secrets();
        self.current_prompt_cache = None;
        self.current_mode = None;
        self.recovery.arm();
        // The reaped process is a pid the lease can be watched against.
        self.performance
            .retire_primary_lease(Some(pid), scope == Scope::Group);
        // The reap is a publish point: the public port's view of this launch ends with its child,
        // before any decision about the recovery that follows. A fallback delayed by backoff, or
        // refused before it stops anything, leaves nothing running, and a cache that still named
        // the dead model as loaded forwards requests to a port nobody listens on and answers the
        // rest for a model that is gone. The identity is the recovery's to clear; the view follows
        // the child, and the child is reaped.
        self.publish_routing_view();
    }

    /// The console line and the events for a primary that exited by itself: the exit, and the
    /// crash bundle written for it.
    fn record_unexpected_exit(&mut self, exit: &ExitedProcess<'_>) {
        let ExitedProcess {
            source,
            model,
            pid,
            status,
            uptime_ms,
        } = exit;
        let reason = self.refusal_suffix();
        if self.terminal_output {
            error_line!(
                "[inference-brain] unexpected_model_exit source={source} model={model} pid={pid} uptime_ms={uptime_ms} status={status}{reason}"
            );
        }
        self.record_event(
            EventKind::ModelExitedUnexpected,
            EventSeverity::Error,
            format!(
                "unexpected exit source={source} model={model} pid={pid} status={status}{reason}"
            ),
            EventSubject::model(self.primary.model.clone())
                .with_pid(*pid)
                .with_duration(*uptime_ms),
        );
        match self.write_crash_bundle(exit) {
            Ok(Some(path)) => {
                self.last_crash_log_dir = Some(path.clone());
                self.record_event(
                    EventKind::CrashLogWritten,
                    EventSeverity::Info,
                    format!("crash log written path={}", path.display()),
                    EventSubject::model(self.primary.model.clone()).with_pid(*pid),
                );
            }
            Ok(None) => {}
            Err(error) => {
                self.record_event(
                    EventKind::CrashLogWriteFailed,
                    EventSeverity::Warn,
                    format!("crash log write failed: {error}"),
                    EventSubject::model(self.primary.model.clone()).with_pid(*pid),
                );
            }
        }
    }

    pub(super) fn reap_exited_approval(&mut self, source: &str) -> bool {
        let Some(pid) = self.approval.pid() else {
            return false;
        };
        let scope = self.approval.scope();
        let Some(status) = self
            .approval
            .child
            .as_mut()
            .and_then(|child| try_reap_child(child, scope).ok().flatten())
        else {
            return false;
        };
        let exit = ExitedProcess {
            source,
            model: self
                .approval
                .model
                .clone()
                .unwrap_or_else(|| "unknown".to_string()),
            pid,
            status: status.to_string(),
            uptime_ms: uptime_ms(self.approval.started_at),
        };
        let readiness = self.approval.readiness.take();
        if let Some(readiness) = readiness.as_ref() {
            readiness.cancel();
        }
        if let Some(startup) = &self.approval.startup {
            startup.lock_recover().cancel();
        }
        self.record_unexpected_approval_exit(&exit);
        self.approval.child = None;
        if let Some(readiness) = readiness {
            readiness.join();
        }
        self.approval.started_at = None;
        self.approval.startup = None;
        self.approval.forget_launch();
        // The death is the stop of this launch, so its secrets leave the slot with it, and what an
        // earlier stop parked for a sidecar that is no longer coming goes with them: a watchdog
        // that starts a sidecar after a death starts one that is not running, and that start
        // reads. Only a stop of a running sidecar hands its secrets to the restart that follows.
        self.approval.forget_kept_secrets();
        // The reaped process is a pid the lease can be watched against.
        self.performance
            .retire_sidecar_lease(Some(pid), scope == Scope::Group);
        true
    }

    fn record_unexpected_approval_exit(&self, exit: &ExitedProcess<'_>) {
        let ExitedProcess {
            source,
            model,
            pid,
            status,
            uptime_ms,
        } = exit;
        if self.terminal_output {
            error_line!(
                "[inference-brain] unexpected_approval_exit source={source} model={model} pid={pid} uptime_ms={uptime_ms} status={status}"
            );
        }
        self.record_event(
            EventKind::ApprovalExitedUnexpected,
            EventSeverity::Error,
            format!(
                "unexpected approval exit source={source} model={model} pid={pid} status={status}"
            ),
            EventSubject::model(self.approval.model.clone())
                .with_pid(*pid)
                .with_duration(*uptime_ms),
        );
    }

    fn write_crash_bundle(
        &self,
        exit: &ExitedProcess<'_>,
    ) -> Result<Option<PathBuf>, SupervisorError> {
        let Some(log_dir) = &self.log_dir else {
            return Ok(None);
        };
        let ExitedProcess {
            source,
            model,
            pid,
            status,
            uptime_ms,
        } = exit;
        let crash_dir = log_dir.join("crashes").join(format!(
            "{}-{}-pid{}",
            crate::clock::unix_ms(),
            safe_path_component(model),
            pid
        ));
        let metadata = serde_json::json!({
            "kind": "model_exited_unexpected",
            "timestamp_ms": crate::clock::unix_ms(),
            "source": source,
            "model": model,
            "pid": pid,
            "status": status.to_string(),
            "uptime_ms": crate::clock::saturating_ms(*uptime_ms),
        });
        let metadata_json =
            serde_json::to_string(&metadata).map_err(SupervisorError::CrashMetadata)?;
        let raw_logs = self.raw_logs_snapshot().json();
        let events = self.events_json();
        let files: [(&str, &[u8]); 3] = [
            ("metadata.json", metadata_json.as_bytes()),
            ("raw-logs.json", raw_logs.as_bytes()),
            ("events.json", events.as_bytes()),
        ];
        let sweep = super::crash_bundle::publish(&crash_dir, &files, |_| {}).map_err(|source| {
            SupervisorError::CrashBundle {
                dir: crash_dir.clone(),
                source,
            }
        })?;
        self.record_staging_sweep(&sweep, model, *pid);
        Ok(Some(crash_dir))
    }

    /// Puts what the sweep for stale crash-bundle staging directories did in the event log: a
    /// removal as info, what could not be removed as a warning. Nothing for a sweep that found
    /// nothing to do.
    fn record_staging_sweep(
        &self,
        sweep: &super::crash_bundle::SweepReport,
        model: &str,
        pid: Pid,
    ) {
        if sweep.removed > 0 {
            self.record_event(
                EventKind::CrashBundleStagingSwept,
                EventSeverity::Info,
                format!(
                    "removed {} stale crash bundle staging director{}",
                    sweep.removed,
                    if sweep.removed == 1 { "y" } else { "ies" }
                ),
                EventSubject::model(Some(model.to_string())).with_pid(pid),
            );
        }
        if !sweep.failures.is_empty() {
            self.record_event(
                EventKind::CrashBundleSweepFailed,
                EventSeverity::Warn,
                sweep.failures.join("; "),
                EventSubject::model(Some(model.to_string())).with_pid(pid),
            );
        }
    }
}
