//! Hibernation, admission and the conversation archive: the lifecycle code that parks a model
//! after it has been idle and wakes it again, the gateway the public inference traffic arrives
//! on, and the archive a wake restores a model's conversations from.
//!
//! `SleepState` is that state: the admission gate, the gateway's ports, the file the policy
//! is saved to, the conversation archive and its directory, and what the current launch has shown
//! about its conversations. It is held as `Supervisor::sleep` and its fields are private to this
//! file, and no code outside `impl SleepState` reads or writes one: a method that touches only
//! these fields is a method of `SleepState`; one that also touches the model, its preset, mode or
//! prompt cache, or the GPU leases stays on `Supervisor` and asks `SleepState` for what it needs
//! by name (`adopt_gateway`, `set_policy`, `reserve_sleep`, `begin_capture`,
//! `settle_archive_wake`, `begin_automatic_wake`). A reader in another file of `supervisor/` asks
//! through the same named operations, never a field. Start at [`SleepState`] and
//! `Supervisor::maintain_hibernation`.
//!
//! Hibernation stops the model and wakes that same model later, so the capture's stop hands the
//! launch's secrets to `SleepState::wake_secrets`, where the wake picks them up. Every way out
//! that does not wake (an unload, a wake that failed, a start of any model, a catalog reload)
//! drops them, and that start reads the keyring.

use super::events::{EventSubject, LastEvent};
use super::managed::KeptSecrets;
use super::{
    Arc, Duration, LaunchCommand, LaunchRequest, LockExt, PathBuf, PrimaryLaunchState, Supervisor,
    SupervisorError,
};
use crate::hibernation::{Hibernation, RestoreMode};
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::{
    ContextRequest, CountError, Counted, GatewayError, ParseCharge, ParseRoom,
};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::prompt_cache::CacheState;
use crate::protocol::status::StartupState;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Port;
use std::path::Path;

/// What the archive serves of one request: the launch its conversation belongs to, the identity
/// that conversation is keyed by, and the part of the gateway's body budget that identity is
/// charged to. The guard rides the answer the host hands the gateway, and the bytes leave
/// the budget with it — which is when the response has drained and the request's completion is
/// dropped, the last moment the request itself still holds that identity.
pub(crate) struct PreparedContext {
    pub(crate) launch: crate::prompt_cache::CacheLaunch,
    pub(crate) context: std::sync::Arc<crate::conversation_cache::RequestContext>,
    pub(crate) identity: Option<ParseCharge>,
}

pub(crate) type PreparedInference = Option<PreparedContext>;

/// The two ways a preparation of one request's conversation ends without an answer, kept apart
/// because they are answered apart:
///
/// * [`Self::NoRoom`] is the **gateway's own budget** refusing the room for the tree the host is
///   about to build. It carries the `GatewayError` the budget gives — the 503 with the body-budget
///   code and `Retry-After: 1` — and the host hands it to the client unchanged: the request is not
///   forwarded, nothing is parsed, and the endpoint's activity is left exactly as it was, because
///   a capacity that is soon free is not a lifecycle fact.
/// * [`Self::Lifecycle`] is the supervisor's own error, which the host turns into a conflict while
///   the request still owns the lifecycle and into an unavailability once it does not.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Preparation {
    /// The body budget has no room for the counted peak of a tree this host **will** build.
    #[error(transparent)]
    NoRoom(GatewayError),
    /// The lifecycle refused the preparation, for the words the supervisor gives.
    #[error(transparent)]
    Lifecycle(SupervisorError),
}

/// What the current launch has shown about its conversations. The four are set together when a
/// launch is adopted (`SleepState::begin_launch`); each is read where its own question is
/// asked.
#[derive(Debug)]
pub(crate) struct LaunchConversations {
    /// An inference request came through the gateway since the launch started.
    inference_admitted: bool,
    /// The launch went to a sleep capture whose native slot was proven empty: the wake has nothing
    /// to restore, so it needs no prepared export.
    captured_without_context: bool,
    /// The launch exports its conversations into the conversation archive.
    export_prepared: bool,
    /// The archive has seen the first readiness of this launch, so its wake is settled.
    readiness_checked: bool,
}

impl LaunchConversations {
    /// What a launch that has just been adopted starts from: nothing admitted, nothing captured,
    /// its export prepared as the launch asked, and its wake not yet settled.
    fn at_launch(export_prepared: bool) -> Self {
        Self {
            inference_admitted: false,
            captured_without_context: false,
            export_prepared,
            readiness_checked: false,
        }
    }

    /// What a supervisor that has never launched a model starts from: there is no wake of a launch
    /// for the archive to settle.
    fn idle() -> Self {
        Self {
            readiness_checked: true,
            ..Self::at_launch(false)
        }
    }
}

/// The hibernation state of one supervisor: the admission gate, the gateway the model sits behind,
/// the file its hibernation policy is saved to, the conversation archive and the directory it
/// accounts for, and the flags that say what the current launch has shown.
#[derive(Debug)]
pub(crate) struct SleepState {
    /// The admission gate and the idle lifecycle of the model (see `hibernation`).
    hibernation: Hibernation,
    /// The public and private ports of the gateway, once the daemon has bound one.
    gateway: Option<Arc<crate::inference_gateway::GatewayPorts>>,
    /// The file `set_hibernation_policy` saves a policy to.
    hibernation_policy_path: Option<PathBuf>,
    /// The archive of conversations the native prompt cache exports.
    conversation_cache: Option<crate::conversation_cache::ConversationCache>,
    /// The directory that archive accounts for.
    conversation_directory: Option<PathBuf>,
    /// Set while a wake starts the model, so that the start does not announce a launch of its own.
    automatic_wake: bool,
    /// Set while the hibernation stops the model, so that the stop keeps the native cache.
    hibernation_stop: bool,
    /// Whether the model slept before the first GPU lease took the card, so that the last one to
    /// end can take it back to sleep.
    lease_was_sleeping: bool,
    /// The archive asked for a native restore at the wake of the launch that started.
    archive_wake_pending: bool,
    /// What the current launch has shown about its conversations.
    conversations: LaunchConversations,
    /// Why quota enforcement is pending, in the words the status shows.
    retention_pending: Option<String>,
    /// The secrets the hibernation stop handed over for the wake of the model it parked. The wake
    /// moves them into its own launch; a sleep that ends any other way — an unload, a wake that
    /// failed, a start of any model, a catalog reload — drops them, and that start reads again.
    wake_secrets: Option<KeptSecrets>,
    /// The launch identities whose engine refused a conversation snapshot in this daemon's life:
    /// a next launch of the same command is not asked again (`snapshot_refusal`).
    snapshot_refusals: std::collections::BTreeSet<String>,
}

/// The archive's quota, as the policy states it.
fn archive_limits(policy: &HibernationPolicy) -> crate::conversation_cache::CacheLimits {
    crate::conversation_cache::CacheLimits {
        max_contexts: policy.max_contexts,
        max_bytes: policy.max_cache_bytes,
    }
}

/// What the archive reports, as the hibernation status publishes it: the counts it reads, the
/// state of the quota the retention allows, and the reason a quota that is not in force has. The
/// cache's own failure shows when the retention allows the quota.
fn archive_usage(
    cache: &crate::conversation_cache::ConversationCache,
    retention_pending: &Option<String>,
) -> crate::hibernation::ArchiveUsage {
    let usage = cache.usage();
    crate::hibernation::ArchiveUsage {
        contexts: u64::try_from(usage.contexts).unwrap_or(u64::MAX),
        bytes: usage.bytes,
        enforcement: Some(if retention_pending.is_some() {
            crate::hibernation::ArchiveEnforcement::Pending
        } else {
            crate::hibernation::ArchiveEnforcement::Enforced
        }),
        error: retention_pending.clone().or(usage.error),
    }
}

impl SleepState {
    /// The state of a fresh supervisor: hibernation off under the default policy, no gateway, no
    /// policy file, no archive and nothing pending.
    pub(super) fn new() -> Self {
        Self {
            hibernation: Hibernation::new(HibernationPolicy::default()),
            gateway: None,
            hibernation_policy_path: None,
            conversation_cache: None,
            conversation_directory: None,
            automatic_wake: false,
            hibernation_stop: false,
            lease_was_sleeping: false,
            archive_wake_pending: false,
            conversations: LaunchConversations::idle(),
            retention_pending: None,
            wake_secrets: None,
            snapshot_refusals: std::collections::BTreeSet::new(),
        }
    }

    /// Remember that the engine refused a snapshot of the launch with this identity.
    pub(super) fn remember_snapshot_refusal(&mut self, identity: &str) {
        self.snapshot_refusals.insert(identity.to_owned());
    }

    /// Whether the engine refused a snapshot of a launch with this identity before.
    pub(super) fn snapshot_refused(&self, identity: &str) -> bool {
        self.snapshot_refusals.contains(identity)
    }

    /// Park what the hibernation stop handed over for the wake of the model it parked.
    pub(super) fn park_wake_secrets(&mut self, kept: Option<KeptSecrets>) {
        self.wake_secrets = kept;
    }

    /// The secrets parked for the wake, moving into that wake's launch.
    pub(super) fn take_wake_secrets(&mut self) -> Option<KeptSecrets> {
        self.wake_secrets.take()
    }

    /// Forget what the hibernation stop parked for a wake that is not coming.
    pub(super) fn forget_parked_secrets(&mut self) {
        self.wake_secrets = None;
    }

    /// The gate a request is admitted through, as a handle the gateway keeps for its own
    /// thread: the same gate, not a second one, because its state is shared.
    pub(crate) fn admission(&self) -> Hibernation {
        self.hibernation.clone()
    }

    /// Adopt the launch that has just started: its conversations begin from `export_prepared`,
    /// with nothing admitted, nothing captured and its wake not yet settled.
    pub(crate) fn begin_launch(&mut self, export_prepared: bool) {
        self.conversations = LaunchConversations::at_launch(export_prepared);
    }

    /// The launch a restart wakes: the remembered target, when the model is asleep.
    pub(crate) fn sleeping_target(&self) -> Option<crate::hibernation::RememberedTarget> {
        if self.hibernation.phase() == crate::hibernation::Phase::Sleeping {
            self.hibernation.target()
        } else {
            None
        }
    }

    /// Point the archive at the policy's quota and record why it cannot enforce it.
    fn apply_archive_retention(&mut self, policy: &HibernationPolicy) {
        if self.retention_pending.is_none()
            && let Some(cache) = &mut self.conversation_cache
        {
            self.retention_pending = cache
                .set_limits(archive_limits(policy))
                .err()
                .map(|error| format!("policy persisted; quota enforcement pending: {error}"));
        }
        if let Some(reason) = &self.retention_pending {
            self.hibernation.set_blocked_reason(reason.clone());
        }
        self.update_conversation_usage();
    }

    /// Publish what the archive holds, with the enforcement the retention state allows.
    fn update_conversation_usage(&self) {
        if let Some(cache) = &self.conversation_cache {
            self.hibernation
                .usage(archive_usage(cache, &self.retention_pending));
        }
    }

    /// A request is over: let the archive record what it left. The epoch is the launch's, so a
    /// request that finishes after its launch is gone records nothing.
    pub(crate) fn complete_inference_context(
        &mut self,
        epoch: u64,
        launch: &crate::prompt_cache::CacheLaunch,
        context: &std::sync::Arc<crate::conversation_cache::RequestContext>,
    ) {
        if !self.hibernation.is_epoch(epoch) {
            return;
        }
        if let Some(cache) = &mut self.conversation_cache {
            cache.after_request(launch, context);
        }
    }

    /// The archive that accounts for `launch`'s export directory, created when it is missing. An
    /// archive of another directory is a phase bug and is refused.
    fn ensure_conversation_archive(
        &mut self,
        launch: &crate::prompt_cache::CacheLaunch,
    ) -> Result<(), SupervisorError> {
        if self
            .conversation_directory
            .as_ref()
            .is_some_and(|directory| directory != launch.cache_directory())
        {
            return Err(SupervisorError::ArchiveDirectoryChanged);
        }
        if self.conversation_cache.is_none() {
            let policy = self.hibernation.policy();
            self.conversation_directory = Some(launch.cache_directory().to_path_buf());
            self.conversation_cache = Some(crate::conversation_cache::ConversationCache::new(
                launch.cache_directory().to_path_buf(),
                archive_limits(&policy),
            ));
        }
        Ok(())
    }

    /// The conversation archive that `ensure_conversation_archive` has just created. Reaching a
    /// caller without one is a phase bug: it is reported as an error, not a panic on the thread
    /// that holds the Supervisor lock.
    pub(super) fn archive_mut(
        &mut self,
    ) -> Result<&mut crate::conversation_cache::ConversationCache, SupervisorError> {
        self.conversation_cache
            .as_mut()
            .ok_or(SupervisorError::ArchiveUninitialised)
    }

    /// Whether the daemon has bound the gateway the public inference traffic arrives on.
    pub(crate) fn has_gateway(&self) -> bool {
        self.gateway.is_some()
    }

    /// The gateway's ports, borrowed for the start that makes its public side listen; `None`
    /// before the daemon has bound one.
    pub(crate) fn gateway(&self) -> Option<&crate::inference_gateway::GatewayPorts> {
        self.gateway.as_deref()
    }

    /// Whether the hibernation policy is on.
    pub(crate) fn policy_enabled(&self) -> bool {
        self.hibernation.policy().enabled
    }

    /// The idle lifecycle, as the published status shows it.
    pub(crate) fn status(&self) -> crate::protocol::status::HibernationDto {
        self.hibernation.status()
    }

    /// The idle lifecycle: the phase a start, a lease or a wake reads before it acts.
    pub(crate) fn phase(&self) -> crate::hibernation::Phase {
        self.hibernation.phase()
    }

    /// What a wake would restart.
    pub(crate) fn target(&self) -> Option<crate::hibernation::RememberedTarget> {
        self.hibernation.target()
    }

    /// A start of its own is under way: the gate moves to Loading and remembers `target` as what
    /// a wake would restart, so the idle path does not act on the launch that is coming up.
    pub(crate) fn loading(&self, target: crate::hibernation::RememberedTarget) {
        self.hibernation.loading(target);
    }

    /// The engine of the launch that is about to spawn listens on `port`: the gateway forwards
    /// there from now on (see `hibernation::backend_port`).
    pub(crate) fn serve_from(&self, port: Port) {
        self.hibernation.serve_from(port);
    }

    /// Parks `target` on a gate nothing has touched: the first request starts it as a wake does.
    pub(crate) fn park(&self, target: crate::hibernation::RememberedTarget) -> bool {
        self.hibernation.park(target)
    }

    /// Parks `target` in place of a launch that ended before it became ready.
    pub(crate) fn park_after_failed_load(
        &self,
        target: crate::hibernation::RememberedTarget,
    ) -> bool {
        self.hibernation.park_after_failed_load(target)
    }

    /// Move to `phase` and block hibernation, clearing the remembered target when the stop that
    /// blocks it also forgets what a wake would restart.
    pub(crate) fn block(
        &self,
        phase: crate::hibernation::Phase,
        reason: crate::hibernation::BlockReason,
        clear_target: bool,
    ) {
        self.hibernation.block(phase, reason, clear_target);
    }

    /// The fence a manual unload asks for before it stops the model.
    pub(crate) fn reserve_manual_unload(
        &self,
    ) -> Result<
        crate::hibernation::ManualUnloadReservation,
        crate::hibernation::ManualUnloadRejection,
    > {
        self.hibernation.reserve_manual_unload()
    }

    /// Stop protecting the suspended conversations for retention, when there is an archive.
    pub(crate) fn release_retention_protection(&mut self) {
        if let Some(archive) = &mut self.conversation_cache {
            archive.protect_suspended_for_retention(false);
        }
    }

    /// The archive, for the wake that asks it what the launch has to restore.
    pub(crate) fn conversation_cache(
        &self,
    ) -> Option<&crate::conversation_cache::ConversationCache> {
        self.conversation_cache.as_ref()
    }

    /// The archive, for the stop that discards the live conversations of a model that is gone.
    pub(crate) fn conversation_cache_mut(
        &mut self,
    ) -> Option<&mut crate::conversation_cache::ConversationCache> {
        self.conversation_cache.as_mut()
    }

    /// Whether this start is the wake of a sleeping model.
    pub(crate) fn automatic_wake(&self) -> bool {
        self.automatic_wake
    }

    /// Whether this stop is the hibernation parking the model.
    pub(crate) fn hibernation_stop(&self) -> bool {
        self.hibernation_stop
    }

    /// Whether the launch went to a sleep capture with nothing to restore.
    pub(crate) fn captured_without_context(&self) -> bool {
        self.conversations.captured_without_context
    }

    /// Record what the first GPU lease found: `sleeping` when the model was asleep before it
    /// took the card, which is what lets the last one to end take it back to sleep.
    pub(crate) fn set_lease_was_sleeping(&mut self, sleeping: bool) {
        self.lease_was_sleeping = sleeping;
    }

    /// Record that the archive asked for a native restore at the wake that is starting: the
    /// first readiness of the launch fails the wake when it is set and no restore happened.
    pub(crate) fn set_archive_wake_pending(&mut self, required: bool) {
        self.archive_wake_pending = required;
    }

    // The operations of the lifecycle paths in this file. A `Supervisor` method that also touches
    // the model, its preset, mode or prompt cache, or the GPU leases, stays on `Supervisor` and
    // asks for what it needs here; the names say what happens, and a flag that only ever changes
    // with another one changes in the same operation. `impl SleepState` is the only code that
    // reads or writes a field of this state.

    /// The gateway the public inference traffic arrives on, with the policy that goes with it:
    /// the gate keeps `policy`, the archive is pointed at its quota, and `path` is the file the
    /// next policy is saved to. A policy the gate refuses leaves the gateway, the archive and the
    /// policy file as they were.
    fn adopt_gateway(
        &mut self,
        gateway: Arc<crate::inference_gateway::GatewayPorts>,
        policy: &HibernationPolicy,
        path: PathBuf,
    ) -> Result<(), SupervisorError> {
        self.set_policy(policy)?;
        self.apply_archive_retention(policy);
        self.hibernation_policy_path = Some(path);
        self.gateway = Some(gateway);
        Ok(())
    }

    /// The file a policy is saved to, once the gateway is configured. `None` is a supervisor with
    /// no gateway, which cannot accept a policy.
    fn policy_file(&self) -> Option<&Path> {
        self.hibernation_policy_path.as_deref()
    }

    /// Install the policy a request asked for. A policy the gate refuses is not installed.
    fn set_policy(&self, policy: &HibernationPolicy) -> Result<(), SupervisorError> {
        self.hibernation.set_policy(policy.clone())?;
        Ok(())
    }

    /// The gate's state, as the policy route replies with it.
    fn snapshot(&self) -> serde_json::Value {
        self.hibernation.snapshot()
    }

    /// The quota the installed policy states, in the form the archive takes.
    fn quota(&self) -> crate::conversation_cache::CacheLimits {
        archive_limits(&self.hibernation.policy())
    }

    /// Whether an archive is open.
    fn has_archive(&self) -> bool {
        self.conversation_cache.is_some()
    }

    /// The directory the open archive accounts for.
    fn archive_directory(&self) -> Option<&Path> {
        self.conversation_directory.as_deref()
    }

    /// Check `directory` as an archive and record what it shows: a directory that fails
    /// validation leaves the quota pending, which the status shows, and a good one clears a
    /// pending reason.
    fn record_quota_check(&mut self, directory: &Path) {
        self.retention_pending = crate::prompt_cache::validate_archive_directory(directory)
            .err()
            .map(|error| format!("quota enforcement pending: {error}"));
    }

    /// Whether the archive enforces the quota: nothing is pending.
    fn quota_enforced(&self) -> bool {
        self.retention_pending.is_none()
    }

    /// Ask the open archive whether a new quota fits its contents, when the quota is in force:
    /// a quota that cannot be applied is not saved to the policy file.
    fn preflight_quota(
        &self,
        limits: crate::conversation_cache::CacheLimits,
    ) -> Result<(), crate::prompt_cache::CacheError> {
        if self.quota_enforced()
            && let Some(cache) = &self.conversation_cache
        {
            cache.preflight_limits(limits)?;
        }
        Ok(())
    }

    /// Open the archive for `directory`, on the quota the installed policy states, and account
    /// for that directory.
    fn open_archive(&mut self, directory: PathBuf) {
        let limits = self.quota();
        self.conversation_directory = Some(directory.clone());
        self.conversation_cache = Some(crate::conversation_cache::ConversationCache::new(
            directory, limits,
        ));
    }

    /// Publish what `archive` holds, with the enforcement the retention state allows.
    fn publish_archive_usage(&self, archive: &crate::conversation_cache::ConversationCache) {
        self.hibernation
            .usage(archive_usage(archive, &self.retention_pending));
    }

    /// The launch's conversations are ready to be exported and restored: the quota is in force,
    /// the launch exports into the accounted directory, and its export is prepared.
    fn native_export_ready(&self, directory_matches: bool) -> bool {
        self.quota_enforced() && directory_matches && self.conversations.export_prepared
    }

    /// Whether the current launch exports its conversations into the archive.
    fn export_prepared(&self) -> bool {
        self.conversations.export_prepared
    }

    /// An inference request reached the backend: the launch has admitted inference, which is what
    /// a sleep capture may not treat as an empty slot.
    fn admit_inference(&mut self) {
        self.conversations.inference_admitted = true;
    }

    /// Whether the current launch has admitted an inference request.
    fn inference_admitted(&self) -> bool {
        self.conversations.inference_admitted
    }

    /// Whether the archive has seen the first readiness of the current launch, so its wake is
    /// settled and needs no second look.
    pub(super) fn wake_settled(&self) -> bool {
        self.conversations.readiness_checked
    }

    /// The first readiness of the launch: the archive accepts the wake of `launch`, the wake is
    /// settled, and the native restore the archive asked for is handed back. `restored` is what
    /// the launch's own startup reported about its prompt cache.
    fn settle_archive_wake(
        &mut self,
        launch: Option<&crate::prompt_cache::CacheLaunch>,
        restored: bool,
    ) -> bool {
        if let (Some(archive), Some(launch)) = (&mut self.conversation_cache, launch) {
            archive.accept_wake(launch, restored);
        }
        self.conversations.readiness_checked = true;
        std::mem::take(&mut self.archive_wake_pending)
    }

    /// A gate that can be woken: a sleeping model, or a wake already under way.
    fn can_wake(&self) -> bool {
        matches!(
            self.hibernation.phase(),
            crate::hibernation::Phase::Sleeping | crate::hibernation::Phase::Waking
        )
    }

    /// The wake starts the model: the gate moves to Waking and the start is marked as the wake's
    /// own, so that it does not announce a launch.
    fn begin_automatic_wake(&mut self) {
        self.hibernation.begin_wake();
        self.automatic_wake = true;
    }

    /// The wake was refused before it started anything (a measurement holds the card, loading is
    /// paused): the request that claimed it is answered, and the next one may claim it again.
    /// Without this the port says it is waking until something else starts or stops a model.
    fn give_back_wake(&self) {
        if self.hibernation.phase() == crate::hibernation::Phase::Waking {
            self.hibernation.return_to_sleep();
        }
    }

    /// The wake's start is over, successful or not: this start is no longer a wake of its own.
    fn end_automatic_wake(&mut self) {
        self.automatic_wake = false;
    }

    /// The model slept before the first GPU lease took the card: what lets the last lease to end
    /// take it back to sleep.
    fn slept_before_lease(&self) -> bool {
        self.lease_was_sleeping
    }

    /// The last lease ended and the model began that lease asleep: back to sleep, and the record
    /// of the lease is spent.
    fn return_to_sleep_after_lease(&mut self) {
        self.hibernation.return_to_sleep();
        self.lease_was_sleeping = false;
    }

    /// The stop that parks the model keeps the native cache, so the wake restores it.
    fn begin_hibernation_stop(&mut self) {
        self.hibernation_stop = true;
    }

    /// The parking stop is over.
    fn end_hibernation_stop(&mut self) {
        self.hibernation_stop = false;
    }

    /// The idle path asked for sleep and the gate allowed it: what a wake must restore.
    fn reserve_sleep(&self) -> Option<crate::hibernation::RememberedTarget> {
        self.hibernation.reserve_sleep()
    }

    /// The sleep capture of the launch starts: the capture has shown nothing about the launch's
    /// conversations yet.
    fn begin_capture(&mut self) {
        self.conversations.captured_without_context = false;
    }

    /// The capture failed: the gate records why, and the launch is not one that was captured with
    /// an empty slot.
    pub(super) fn capture_failed(&mut self, reason: String) {
        self.conversations.captured_without_context = false;
        self.hibernation.capture_failed(reason);
    }

    /// The capture completed and the gate moved to Sleeping. A capture the gate refuses leaves
    /// the launch not captured, which is what the status shows.
    /// Whether the sleep that has just parked the model kept its conversation.
    fn kept_conversation(&self, kept: bool) {
        self.hibernation.kept_conversation(kept);
    }

    fn finish_capture(&mut self) -> bool {
        if !self.hibernation.finish_capture() {
            self.conversations.captured_without_context = false;
            return false;
        }
        true
    }

    /// The capture found the native slot empty: the wake has nothing to restore and needs no
    /// prepared export.
    pub(super) fn mark_captured_without_context(&mut self) {
        self.conversations.captured_without_context = true;
    }

    /// The running model is ready: the gate calls the launch ready.
    fn mark_ready(&self) {
        self.hibernation.mark_ready();
    }

    /// A wake that cannot serve: the gate fails it, in the words the status shows. An explicit
    /// start is what comes next.
    fn wake_failed(&self, reason: String) {
        self.hibernation.wake_failed(reason);
    }

    /// The running launch passed its readiness deadline: the gate refuses it until it becomes
    /// ready after all, which `mark_ready` then accepts.
    fn startup_failed(&self) {
        self.hibernation.startup_failed();
    }

    /// Remember what a wake would restart: the launch that is running now, as the gateway and the
    /// archive's restore mode need it.
    pub(super) fn retarget(&self, target: crate::hibernation::RememberedTarget) {
        self.hibernation.retarget(target);
    }

    /// Why the gate must not sleep the model right now, in the words the status shows.
    fn set_blocked_reason(&self, reason: String) {
        self.hibernation.set_blocked_reason(reason);
    }

    /// A request the archive cannot account for: the gate blocks warm hibernation, in the words
    /// the status shows, until a validated generation request or an explicit launch.
    fn unknown_activity(&self, reason: String) {
        self.hibernation.unknown_activity(reason);
    }

    /// A generation request the archive can account for went through: the gate lifts the block
    /// that unknown activity set.
    fn confirm_known_activity(&self) {
        self.hibernation.confirm_known_activity();
    }

    /// The policy a fixture installed, and the archive it built: what a test reads back.
    #[cfg(all(test, unix))]
    pub(crate) fn policy(&self) -> HibernationPolicy {
        self.hibernation.policy()
    }

    /// Why quota enforcement is pending, for a test that asserts it is.
    #[cfg(all(test, unix))]
    pub(crate) fn retention_pending(&self) -> Option<&str> {
        self.retention_pending.as_deref()
    }

    /// A fixture's admission gate, on a clock it controls.
    #[cfg(all(test, unix))]
    pub(crate) fn set_admission_for_test(&mut self, admission: Hibernation) {
        self.hibernation = admission;
    }

    /// A fixture's policy file, and the archive it built with its directory.
    #[cfg(all(test, unix))]
    pub(crate) fn set_policy_path_for_test(&mut self, path: PathBuf) {
        self.hibernation_policy_path = Some(path);
    }

    /// A fixture's conversation archive, where a real launch would have opened one.
    #[cfg(all(test, unix))]
    pub(crate) fn set_archive_for_test(
        &mut self,
        archive: Option<crate::conversation_cache::ConversationCache>,
    ) {
        self.conversation_cache = archive;
    }

    /// The directory a fixture's archive accounts for.
    #[cfg(all(test, unix))]
    pub(crate) fn set_archive_directory_for_test(&mut self, directory: Option<PathBuf>) {
        self.conversation_directory = directory;
    }

    /// A fixture's way back to sleep after it stopped the model by hand.
    #[cfg(all(test, unix))]
    pub(crate) fn return_to_sleep_for_test(&self) {
        self.hibernation.return_to_sleep();
    }
}

impl Supervisor {
    /// The largest request body, in MiB, the catalog lets the public inference port read.
    pub(crate) fn gateway_max_body_mib(&self) -> u64 {
        self.config.settings.gateway_max_body_mib
    }

    /// The dwell, in seconds, the catalog gives the routed switch over a freshly ready model.
    pub(crate) fn gateway_switch_dwell_secs(&self) -> u64 {
        self.config.settings.gateway_switch_dwell_secs
    }

    /// How long the routed switch's host call may stand, in seconds
    /// (`[settings].gateway_switch_deadline_secs`).
    pub(crate) fn gateway_switch_deadline_secs(&self) -> u64 {
        self.config.settings.gateway_switch_deadline_secs
    }

    /// How the catalog says the public port guards itself (`[settings].gateway_auth`).
    pub(crate) fn gateway_auth(&self) -> crate::config::GatewayAuth {
        self.config.settings.gateway_auth
    }

    /// What the public port does with a name other than the model that runs
    /// (`[settings].gateway_routing`).
    pub(crate) fn gateway_routing(&self) -> crate::config::GatewayRouting {
        self.config.settings.gateway_routing
    }

    /// The names `gateway_allowed_hosts` adds to the `Host`/`Origin` rule.
    pub(crate) fn gateway_allowed_hosts(&self) -> Vec<String> {
        self.config.settings.gateway_allowed_hosts.clone()
    }

    /// The routed switches one minute may hold (`[settings].gateway_switch_max_per_minute`,
    /// R-M3-38); `0` is no limit.
    pub(crate) fn gateway_switch_max_per_minute(&self) -> u64 {
        self.config.settings.gateway_switch_max_per_minute
    }

    /// Point the supervisor at its gateway: `policy` is installed and its archive prepared,
    /// the policy is saved to `path`, and the gateway's public side must answer the listen host of
    /// the default model's launch. One gateway per daemon, from its start.
    pub(crate) fn configure_gateway(
        &mut self,
        gateway: Arc<crate::inference_gateway::GatewayPorts>,
        policy: &HibernationPolicy,
        path: PathBuf,
    ) -> Result<(), SupervisorError> {
        let request = LaunchRequest {
            model: self.config.settings.default_model.clone(),
            preset: self.config.settings.default_preset.clone(),
            port: Some(self.config.settings.default_port),
            extra_args: vec![],
        };
        let host = LaunchPlan::resolve(&self.config, &self.builds, &request, LaunchRole::Preview)
            .map(|plan| plan.facts().listen.public_host.clone())
            .unwrap_or_else(|_| "127.0.0.1".into());
        gateway.ensure_host(self.config.settings.default_port, &host)?;
        self.prepare_policy_archive(policy);
        self.sleep.adopt_gateway(gateway, policy, path)?;
        // The gateway's first publish, on the catalog the daemon starts on: every model named,
        // and the one that runs — nothing at a daemon's start — marked loaded.
        self.publish_routing_view();
        Ok(())
    }

    /// Publish this state of the daemon as the routing view of the gateway's leaf cache: the
    /// catalog knowledge the public inference port reads, which crosses the `GatewayHost` seam and
    /// never an import. A daemon with no gateway has nothing to publish. The publish carries the
    /// next version of the view, and the cache keeps the greater version it has ever seen: a
    /// publish never replaces a newer view with an older one. Call it once the state is in place,
    /// and not before: a launch that failed has nothing to publish.
    pub(crate) fn publish_routing_view(&self) {
        if let Some(gateway) = self.sleep.gateway() {
            gateway.publish_routing_view(self.routing_view());
        }
    }

    /// Install a policy a request asked for: validate it, preflight its quota, save it to the
    /// policy file, and apply it to the gate and the archive. The reply is the gate's snapshot, and
    /// a running launch is remembered again, because its restore mode follows the quota.
    pub(crate) fn set_hibernation_policy(
        &mut self,
        policy: &HibernationPolicy,
    ) -> Result<serde_json::Value, SupervisorError> {
        policy.validate()?;
        self.finish_prompt_cache_write(true);
        self.prepare_policy_archive(policy);
        self.sleep.preflight_quota(archive_limits(policy))?;
        let path = self
            .sleep
            .policy_file()
            .ok_or(SupervisorError::HibernationNotConfigured)?;
        policy.save(path)?;
        self.sleep.set_policy(policy)?;
        self.sleep.apply_archive_retention(policy);
        // The policy never stops or replaces the model that runs: the gate stands on its launch,
        // whatever an earlier step left it remembering.
        if !self.adopt_running_launch()
            && let (Some(built), Some(preset)) =
                (self.primary.built().cloned(), self.current_preset.clone())
        {
            self.remember_hibernation_launch(&built, &preset, self.current_mode.clone());
        }
        Ok(self.sleep.snapshot())
    }

    /// Open the archive a policy needs, on the directory the supervisor accounts (the accounted
    /// one, else the prompt-cache directory), and validate that directory as an archive. A
    /// directory that fails validation leaves the quota pending, which the status shows.
    fn prepare_policy_archive(&mut self, policy: &HibernationPolicy) {
        if !policy.enabled && !self.sleep.has_archive() {
            return;
        }
        let directory = self
            .sleep
            .archive_directory()
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let directory = &self.config.settings.prompt_cache_dir;
                if directory.is_absolute() {
                    directory.clone()
                } else {
                    std::env::current_dir().unwrap_or_default().join(directory)
                }
            });
        self.sleep.record_quota_check(&directory);
        if !self.sleep.quota_enforced() && !self.sleep.has_archive() {
            let cache =
                crate::conversation_cache::ConversationCache::new(directory, self.sleep.quota());
            self.sleep.publish_archive_usage(&cache);
            return;
        }
        if !self.sleep.has_archive() {
            self.sleep.open_archive(directory);
        }
        self.sleep.update_conversation_usage();
    }

    /// Remembers `command`, the command the model was built as, for a wake: the wake starts it
    /// like any other start, decorations included.
    pub(super) fn remember_hibernation_launch(
        &self,
        command: &LaunchCommand,
        preset: &str,
        mode: Option<String>,
    ) {
        let native = command.backend.capabilities().conversation_cache;
        let directory_matches = self.current_prompt_cache.as_ref().is_none_or(|cache| {
            self.sleep
                .archive_directory()
                .is_none_or(|directory| directory == cache.cache_directory())
        });
        let usable = self.sleep.native_export_ready(directory_matches)
            && self.current_prompt_cache.as_ref().is_some_and(|cache| {
                cache.conversation_supported()
                    && cache.preparation_error().is_none()
                    && !cache.snapshot_refusal().refused()
            });
        // A launch whose engine cannot export its conversation as this launch runs (several slots,
        // or an export the launch was not prepared for because the policy came on after it
        // started) sleeps like a backend without an exporter: the policy's `unsupported_backend`
        // decides, which by default unloads it and reloads it cold on the next request.
        let restore_mode = if native && usable {
            RestoreMode::NativeCache
        } else {
            RestoreMode::ColdReload
        };
        let target = crate::hibernation::RememberedTarget {
            command: command.clone(),
            preset: preset.into(),
            mode,
            public_port: command.port,
            restore_mode,
        };
        self.sleep.retarget(target);
    }

    /// The idle lifecycle at a maintenance tick: once the running model is ready, settle the
    /// archive's wake and let the gate call the launch ready; when its startup failed, refuse it,
    /// which leaves a launch that cannot serve visible until it becomes ready after all.
    pub(crate) fn refresh_hibernation_readiness(&mut self) {
        if !self.sleep.has_gateway() {
            return;
        }
        if self.startup_is_ready() && self.primary.is_running() {
            if self.sleep.wake_settled() || self.accept_archive_wake() {
                self.sleep.mark_ready();
            }
        } else if self.primary_startup_failed() {
            self.sleep.startup_failed();
        }
    }

    /// The first readiness of a launch: lets the archive accept the wake. False when the wake
    /// needed the native restore and it did not happen, which leaves the model not ready.
    fn accept_archive_wake(&mut self) -> bool {
        let restored = self.prompt_cache_restored();
        let required = self
            .sleep
            .settle_archive_wake(self.current_prompt_cache.as_ref(), restored);
        if required && !restored {
            self.sleep.wake_failed(
                "native conversation restoration failed; explicit recovery is required".into(),
            );
            return false;
        }
        if let Some(archive) = self.sleep.conversation_cache_mut() {
            archive.protect_suspended_for_retention(false);
        }
        true
    }

    /// Whether the launch's own startup reported the prompt cache restored.
    fn prompt_cache_restored(&self) -> bool {
        self.primary.startup.as_ref().is_some_and(|progress| {
            let snapshot = progress.lock_recover().snapshot();
            snapshot
                .prompt_cache
                .is_some_and(|cache| cache.state == CacheState::Restored)
        })
    }

    /// Whether the launch's startup is past its deadline, failed, or unavailable: the wake has
    /// nothing serving it.
    fn primary_startup_failed(&self) -> bool {
        self.primary.startup.as_ref().is_some_and(|progress| {
            let snapshot = progress.lock_recover().snapshot();
            snapshot.deadline_exceeded
                || matches!(
                    snapshot.state,
                    StartupState::Unavailable | StartupState::Failed
                )
        })
    }

    /// Wake a sleeping model: the gate must be Sleeping or Waking, and the remembered target is
    /// started like any other launch. The start is marked as the wake's own so that it does not
    /// announce a launch of its own, and a start that fails fails the wake.
    pub(crate) fn wake_hibernated(
        &mut self,
        target: crate::hibernation::RememberedTarget,
    ) -> Result<(), SupervisorError> {
        let allowed = self
            .ensure_model_loading_allowed()
            .and_then(|()| self.ensure_primary_lifecycle_available());
        if let Err(error) = allowed {
            self.sleep.give_back_wake();
            return Err(error);
        }
        if !self.sleep.can_wake() {
            return Err(SupervisorError::SleepingTargetLost);
        }
        // A gate that says asleep over a model that runs and is ready is stale: the wake stops
        // nothing, and the request is served by the model that runs.
        if self.adopt_running_launch() {
            return Ok(());
        }
        self.sleep.begin_automatic_wake();
        // The wake is the restart the hibernation stop named, so it carries what that stop handed
        // over. A wake that fails drops the value with this start.
        let carried = self.sleep.take_wake_secrets();
        let result = self.start_parked_launch(
            &PrimaryLaunchState {
                built: target.command,
                preset: target.preset,
                mode: target.mode,
            },
            EventKind::HibernationWake,
            carried,
        );
        self.sleep.end_automatic_wake();
        if let Err(error) = &result {
            self.sleep.wake_failed(error.to_string());
        }
        result
    }

    /// An inference request on its way to the backend: prove the native slot idle, open the
    /// archive, and prepare the request's context so that a wake can restore it. `None` is the
    /// request the archive does not serve — no gateway, the policy off, no prepared export, no
    /// restart-safe native identity, or a body the count refuses — and each of those last three
    /// blocks warm hibernation until a validated generation request or an explicit launch.
    ///
    /// The body is the client's, and so is the memory it stands to cost, **counted** from its own
    /// shape and not estimated from its length: the caller read the bytes once, built no tree, and
    /// hands the count in ([`ContextRequest::count`]). The room for the counted peak is
    /// taken **here, and only here**: the decision above — `conversation_launch_for_request`,
    /// and the idle, archive and export checks behind it — says whether this host will build a tree
    /// at all, and a request the archive does not serve is charged as the body it is and refused
    /// for no tree. A body the count **refuses** — not one JSON document, text behind the value
    /// included — is answered before the room, as a body the archive cannot parse: no room is
    /// asked, no parse runs, and the endpoint's activity is unknown (C-N1). A budget with no room
    /// for the counted peak of a tree that **is** to be built answers the client 503 with the
    /// body-budget code and `Retry-After: 1`: the request is not forwarded, this preparation is
    /// never reached past the room, and the endpoint's activity is not declared unknown.
    /// `room` holds the three parts of that peak, and this is the code that spends them:
    ///
    /// - the tree's part is moved into [`Self::prepare_request_context`], the one function that
    ///   parses the body, and is given back when it returns;
    /// - the completion's part rides the answer, and is given back when the response has drained
    ///   and the request's completion is dropped;
    /// - the archive's part rides the archive's live context, and is given back when that context
    ///   is replaced, retired, or discarded.
    ///
    /// A part the preparation never reaches is dropped with `room`, which is why the room lives and
    /// dies inside this call and is not handed out to it.
    pub(crate) fn prepare_inference_context(
        &mut self,
        request: &ContextRequest,
        counted: &Result<Counted, CountError>,
    ) -> Result<PreparedInference, Preparation> {
        // The host builds a tree for this request, or it builds none: the launch and the caching
        // facts decide first, and a request they turn away is charged nothing beside its body.
        let Some(launch) = self
            .conversation_launch_for_request()
            .map_err(Preparation::Lifecycle)?
        else {
            return Ok(None);
        };
        self.confirm_native_idle(&launch)
            .map_err(Preparation::Lifecycle)?;
        self.finish_prompt_cache_write(true);
        self.sleep
            .ensure_conversation_archive(&launch)
            .map_err(Preparation::Lifecycle)?;
        let archive = self.sleep.archive_mut().map_err(Preparation::Lifecycle)?;
        archive
            .confirm_native_idle(&launch)
            .map_err(|error| Preparation::Lifecycle(error.into()))?;
        // A body the count refused builds no tree at all: it is answered as a body the archive
        // cannot parse, takes no room and runs no parse (C-N1).
        let Ok(counted) = counted else {
            return self
                .block_warm_hibernation(
                    &launch,
                    "request has no restart-safe native prompt identity",
                )
                .map_err(Preparation::Lifecycle);
        };
        // **Will** build the tree: the room for its counted peak is taken before a byte of it
        // exists, and no room is the budget's own refusal, not the lifecycle's.
        let mut room = request.room(counted).map_err(Preparation::NoRoom)?;
        self.prepare_request_context(&launch, request, &mut room)
            .map_err(Preparation::Lifecycle)
    }

    /// The context of one request and the archive's preparation of it. The body is parsed inside
    /// [`crate::inference_gateway::charged`], which owns the tree's part of the counted peak for
    /// exactly the length of the parse, and gives it back before the archive is reached. The
    /// identity that outlives the tree is charged by the two parts handed on — the completion's,
    /// into the answer, and the archive's, into the live context.
    fn prepare_request_context(
        &mut self,
        launch: &crate::prompt_cache::CacheLaunch,
        request: &ContextRequest,
        room: &mut ParseRoom,
    ) -> Result<PreparedInference, SupervisorError> {
        let path = request.path.as_str();
        let body = request.body.as_ref();
        // The tree's room moves into the parse: it is taken before a node exists, the tree has no
        // scope outside the closure, and the room is given back when the closure returns — before
        // the archive is asked for anything over HTTP.
        let context = crate::inference_gateway::charged(room.tree(), || {
            crate::conversation_cache::RequestContext::from_request(
                path,
                request.conversation_id.as_deref(),
                body,
            )
        });
        if !is_generation_path(path) || is_stateful_request(body) || context.is_err() {
            return self.block_warm_hibernation(
                launch,
                "request has no restart-safe native prompt identity",
            );
        }
        // One copy of the identity, shared: the answer that rides the request's completion and the
        // archive's live context hold the **same** context, and a clone of the archive's `Active`
        // clones the pointer and not the chain.
        let context = std::sync::Arc::new(context?);
        self.sleep.confirm_known_activity();
        // The tree is gone and its room is given back; the archive is about to hold a live context
        // of its own. A test stands this step still to read the budget between the two (I-3).
        #[cfg(all(test, unix))]
        crate::testkit::stand_still_at_the_archive();
        let reserve = room.archive();
        let preparation =
            match self.with_archive(|archive| archive.prepare_context(launch, &context, reserve)) {
                Ok(preparation) => preparation,
                // A save or restore the archive could not do never refuses the request.
                Err(SupervisorError::Cache(error)) => return Ok(self.serve_without_archive(&error)),
                Err(error) => return Err(error),
            };
        self.sleep.update_conversation_usage();
        self.record_event(
            EventKind::ConversationPrepared,
            EventSeverity::Info,
            format!("state={} bytes={}", preparation.state, preparation.bytes),
            EventSubject::model(self.primary.model.clone()),
        );
        Ok(Some(PreparedContext {
            launch: launch.clone(),
            context,
            identity: room.completion(),
        }))
    }

    /// The request the archive cannot account for: the capture is left active, the usage is
    /// updated, and the endpoint's activity is declared unknown, which is what blocks automatic
    /// warm hibernation until a validated generation request or an explicit launch. The answer is
    /// the same `None` as always, and `why` is the words of this request's cause.
    fn block_warm_hibernation(
        &mut self,
        launch: &crate::prompt_cache::CacheLaunch,
        why: &str,
    ) -> Result<PreparedInference, SupervisorError> {
        self.with_archive(|archive| archive.capture_active(launch))?;
        self.sleep.update_conversation_usage();
        self.sleep.unknown_activity(format!(
            "{why}; HTTP is forwarded, automatic warm hibernation is blocked until a validated \
             generation request or explicit launch"
        ));
        Ok(None)
    }

    /// The prompt cache whose conversations an inference request may use, when the request is
    /// to be prepared at all: behind the gateway, with hibernation on, the export prepared and
    /// its directory the accounted one.
    fn conversation_launch_for_request(
        &mut self,
    ) -> Result<Option<crate::prompt_cache::CacheLaunch>, SupervisorError> {
        if !self.sleep.has_gateway() {
            return Ok(None);
        }
        self.ensure_primary_lifecycle_available()?;
        // Every request that reaches this point is admitted, whatever the preparation does with
        // it next: the policy off, a pending quota and a body the count refused are forwarded
        // too, and the warm-slot rules read this admission (`proven_empty_native_launch`). A
        // request the body budget then refuses is admitted as well; that over-count only keeps
        // a launch from being treated as never used, which is the safe side.
        self.sleep.admit_inference();
        if !self.sleep.policy_enabled() {
            if let Some(archive) = self.sleep.conversation_cache_mut() {
                archive.discard_live();
            }
            return Ok(None);
        }
        if !self.sleep.export_prepared() || !self.sleep.quota_enforced() {
            return Ok(None);
        }
        if self.current_prompt_cache.as_ref().is_some_and(|cache| {
            self.sleep
                .archive_directory()
                .is_some_and(|directory| directory != cache.cache_directory())
        }) {
            self.sleep.unknown_activity("effective native export directory differs from the globally accounted archive; warm hibernation is blocked".into());
            return Ok(None);
        }
        Ok(self.current_prompt_cache.clone().filter(|cache| {
            cache.conversation_supported()
                && cache.preparation_error().is_none()
                && !cache.snapshot_refusal().refused()
        }))
    }

    /// Prove the native slot idle before a request touches it: the engine's slots endpoint
    /// shows one slot that is not processing; a backend without slots answers the readiness probe
    /// named for a restore with its required fields. Anything else is a busy slot, or one whose
    /// idleness cannot be proven.
    fn confirm_native_idle(
        &self,
        launch: &crate::prompt_cache::CacheLaunch,
    ) -> Result<(), SupervisorError> {
        if !launch.conversation_supported() {
            return Err(SupervisorError::NativeSlotNotQualified);
        }
        let backend = self.primary.backend.ok_or(SupervisorError::BackendAbsent)?;
        let port = self
            .primary
            .backend_port
            .ok_or(SupervisorError::BackendPortAbsent)?;
        let capabilities = backend.capabilities();
        if let Some(path) = capabilities.slots_path {
            let body = idle_probe_body(port, path)?;
            let slots: serde_json::Value =
                serde_json::from_str(&body).map_err(SupervisorError::IdleProbeJson)?;
            let slots = slots
                .as_array()
                .filter(|slots| slots.len() == 1)
                .ok_or(SupervisorError::NativeSlotsNotProven)?;
            if slots[0]["id"].as_u64() != Some(0)
                || slots[0]["is_processing"].as_bool() != Some(false)
            {
                return Err(SupervisorError::NativeSlotBusy);
            }
            return Ok(());
        }
        if let Some(probe) = backend
            .spec()
            .readiness
            .http()
            .and_then(|readiness| readiness.restore_idle)
        {
            let body = idle_probe_body(port, probe.path)?;
            let value: serde_json::Value =
                serde_json::from_str(&body).map_err(SupervisorError::IdleProbeJson)?;
            if probe
                .required_json_bool_fields
                .iter()
                .all(|(name, expected)| value[*name].as_bool() == Some(*expected))
            {
                return Ok(());
            }
        }
        Err(SupervisorError::NativeIdleUnconfirmed)
    }

    /// Tag a completed legacy prompt-cache save as the model's own in the archive, so its
    /// conversations are not copied a second time. The event says what happened; the usage follows.
    pub(super) fn import_legacy_conversation(
        &mut self,
        model: &str,
        outcome: &crate::prompt_cache::PromptCacheOutcome,
    ) {
        let result = self
            .sleep
            .conversation_cache_mut()
            .map(|archive| archive.import_completed_legacy(model, outcome));
        match result {
            Some(Ok(true)) => self.record_event(
                EventKind::ConversationLegacyImport,
                EventSeverity::Info,
                "completed legacy state tagged without another copy".into(),
                EventSubject::model(Some(model.into())),
            ),
            Some(Err(error)) => self.record_event(
                EventKind::ConversationLegacyImport,
                EventSeverity::Warn,
                error.to_string(),
                EventSubject::model(Some(model.into())),
            ),
            _ => {}
        }
        self.sleep.update_conversation_usage();
    }
    /// Runs an operation of the conversation archive, then records what it warned about: a
    /// failure that came on top of the error it returned would otherwise be lost.
    pub(super) fn with_archive<T>(
        &mut self,
        operation: impl FnOnce(
            &mut crate::conversation_cache::ConversationCache,
        ) -> Result<T, crate::prompt_cache::CacheError>,
    ) -> Result<T, SupervisorError> {
        let result = operation(self.sleep.archive_mut()?);
        let warnings = self.sleep.archive_mut()?.take_warnings();
        for warning in warnings {
            self.record_event(
                EventKind::ConversationCaptureUnrecorded,
                EventSeverity::Warn,
                warning,
                EventSubject::model(self.primary.model.clone()),
            );
        }
        Ok(result?)
    }

    /// The launch that skipped its native cache because the slot held no saved state, with no
    /// inference admitted to it: the one sleep capture that has nothing to restore.
    fn proven_empty_native_launch(&self) -> bool {
        !self.sleep.inference_admitted()
            && self.primary.startup.as_ref().is_some_and(|progress| {
                progress
                    .lock_recover()
                    .snapshot()
                    .prompt_cache
                    .as_ref()
                    .is_some_and(|outcome| {
                        outcome.state == CacheState::Skipped
                            && outcome.detail.as_deref() == Some("no saved state")
                    })
            })
    }

    /// The idle lifecycle at a maintenance tick, behind the gateway only: settle a GPU lease
    /// that ended, refresh the wake's readiness, and when no approval sidecar, reservation or
    /// lease is active and the model has been idle, reserve sleep, capture what a wake must
    /// restore, stop the model and settle into sleep.
    pub(super) fn maintain_hibernation(&mut self) {
        if !self.sleep.has_gateway() {
            return;
        }
        self.settle_lease_hibernation();
        self.refresh_hibernation_readiness();
        if !self.primary.is_running()
            && matches!(
                self.sleep.phase(),
                crate::hibernation::Phase::Loaded | crate::hibernation::Phase::Loading
            )
        {
            self.sleep
                .wake_failed("owned backend exited; explicit start is required".into());
            return;
        }
        if self.approval.is_running()
            || self.lease.lifecycle_reserved()
            || !self.lease.leases_empty()
        {
            self.sleep.set_blocked_reason("approval, lifecycle reservation, or GPU lease is active; inference inactivity is not sufficient to unload".into());
            return;
        }
        let Some(target) = self.sleep.reserve_sleep() else {
            return;
        };
        self.sleep.begin_capture();
        if let Err(error) = self.capture_for_sleep(target.restore_mode) {
            // An engine that refused the snapshot, or a save this side could not keep, does not
            // keep the model awake: it sleeps cold, as the policy's `unsupported_backend` says.
            let after = self
                .sleep_cold_after_refusal(&target)
                .or_else(|| self.sleep_cold_after_failed_save(&target, &error));
            if let Some(after) = after {
                self.settle_refused_capture(after);
                return;
            }
            self.sleep.capture_failed(error.to_string());
            self.record_event(
                EventKind::HibernationBlocked,
                EventSeverity::Warn,
                error.to_string(),
                EventSubject::model(self.primary.model.clone()),
            );
            return;
        }
        self.sleep_after_capture(target);
    }

    /// A lease that ended while the model was not running: back to sleep if it began asleep,
    /// else a failed wake.
    fn settle_lease_hibernation(&mut self) {
        if self.sleep.phase() == crate::hibernation::Phase::Leased
            && self.lease.leases_empty()
            && !self.lease.resume_pending()
            && !self.primary.is_running()
        {
            if self.sleep.slept_before_lease() {
                self.sleep.return_to_sleep_after_lease();
            } else {
                // No wake of that model follows: an explicit start is required, and it reads.
                self.sleep.forget_parked_secrets();
                self.sleep.wake_failed(
                    "GPU lease resume was not completed; explicit start is required".into(),
                );
            }
        }
    }

    /// What must be saved before the model may sleep: a native cache is captured into the
    /// conversation archive, a cold reload needs nothing.
    fn capture_for_sleep(&mut self, restore_mode: RestoreMode) -> Result<(), SupervisorError> {
        self.finish_prompt_cache_write(true);
        if restore_mode == RestoreMode::NativeCache {
            self.capture_native_conversation()?;
        }
        Ok(())
    }

    /// Capture the live conversations of the running launch into the archive before it sleeps. A
    /// capture that finds no saved state is accepted only for a launch proven empty.
    fn capture_native_conversation(&mut self) -> Result<(), SupervisorError> {
        let launch = self
            .current_prompt_cache
            .clone()
            .ok_or(SupervisorError::NativeExporterMissing)?;
        self.confirm_native_idle(&launch)?;
        self.sleep.ensure_conversation_archive(&launch)?;
        self.sleep.archive_mut()?.confirm_native_idle(&launch)?;
        let capture = self.with_archive(|archive| archive.capture_active(&launch))?;
        self.sleep.update_conversation_usage();
        if capture.state == CacheState::Skipped {
            if !self.proven_empty_native_launch() {
                return Err(SupervisorError::NativeSlotNoIdentity);
            }
            self.sleep.mark_captured_without_context();
        }
        self.record_event(
            EventKind::ConversationCaptured,
            EventSeverity::Info,
            format!("state={} bytes={}", capture.state, capture.bytes),
            EventSubject::model(self.primary.model.clone()),
        );
        Ok(())
    }

    /// Stops the captured model and settles into sleep.
    pub(super) fn sleep_after_capture(&mut self, target: crate::hibernation::RememberedTarget) {
        if !self.sleep.finish_capture() {
            return;
        }
        let native = target.restore_mode == RestoreMode::NativeCache;
        self.sleep
            .kept_conversation(native && !self.sleep.captured_without_context());
        if native
            && !self.sleep.captured_without_context()
            && let Some(archive) = self.sleep.conversation_cache_mut()
        {
            archive.protect_suspended_for_retention(true);
        }
        if native {
            self.sleep.begin_hibernation_stop();
        }
        // The wake is the restart this stop promises, so it hands over what the launch kept; the
        // sidecar's secrets drop with the value, its watchdog starts a sidecar afresh.
        let stopped = self.stop_primary_and_approval_for_restart();
        self.sleep.end_hibernation_stop();
        match stopped {
            Ok(stopped) => self.sleep.park_wake_secrets(stopped.primary),
            Err(error) => {
                self.sleep.wake_failed(error.to_string());
                return;
            }
        }
        self.finish_prompt_cache_write(true);
        self.last_event = LastEvent::of(EventKind::ModelHibernated);
        self.record_event(
            EventKind::ModelHibernated,
            EventSeverity::Info,
            format!("restore_mode={}", target.restore_mode),
            EventSubject::model(Some(target.command.model_key)),
        );
    }
}

/// Whether `path` is one of the endpoints that generate text.
pub(super) fn is_generation_path(path: &str) -> bool {
    matches!(
        path,
        "/completion"
            | "/v1/completions"
            | "/v1/chat/completions"
            | "/v1/messages"
            | "/v1/responses"
    )
}

/// Whether the request body continues a stored response, which no restart-safe prompt identity
/// can cover. The name is **walked** out of the bytes and nothing is built on the way: no tree,
/// no key string, no table of members. A second parse of the client's body, charged or not, is
/// memory this preparation has no reason to spend.
pub(super) fn is_stateful_request(body: &[u8]) -> bool {
    std::str::from_utf8(body).is_ok_and(|text| {
        crate::launch::json_keys::value_at(text, "previous_response_id").is_some()
    })
}

/// What an idle probe of the native engine answers: `200` within two seconds, up to 1 MiB.
fn idle_probe_body(port: Port, path: &str) -> Result<String, SupervisorError> {
    crate::backend_http::fetch_body_with(
        port,
        path,
        &crate::http_lite::Limits::new(Duration::from_secs(2), 1024 * 1024),
    )
    .map_err(SupervisorError::IdleProbe)
}
