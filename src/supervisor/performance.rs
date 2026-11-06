//! The performance state of the supervisor: the session that samples the running model, the
//! model history its observations are recorded in, the launch profile that history files them
//! under, the electricity checkpoint taken from a snapshot, the one history failure the clients
//! see, and the host-performance leases that keep the machine quiet around a launch.
//!
//! `PerformanceState` is that state, held as `Supervisor::performance` with its fields private
//! here. A method that touches only these fields is a method of `PerformanceState`; one that
//! also touches the model, its preset, mode or prompt cache, the event log, the hibernation state
//! or the shutdown flags stays on `Supervisor` and reaches them through `self.performance`
//! (`record_performance_history`, `checkpoint_electricity_history`,
//! `retire_performance_history`, `forget_reaped_primary`, `Supervisor::drop`). What happens to
//! this state happens by name: a launch is installed and cleared (`install_launch`,
//! `clear_launch`), and a power-profile lease is installed with its launch, then retired with its
//! process or parked while a prompt-cache write outlives it (`install_primary_lease`,
//! `retire_primary_lease`, `park_primary_lease`, `retire_parked_leases`,
//! `install_sidecar_lease`, `retire_sidecar_lease`). The end of a launch takes the lease out of
//! this state whether or not the stop found the process: a lease with no process is dropped, and
//! that drop releases the power-profile hold. The state that moves together moves in one
//! of those operations, and the plain methods below are readers for a caller that only reads.
//! Start at [`PerformanceState`] and `Supervisor::complete_performance_observation`.
//!
//! The history failure is a typed `HistoryErrorState` (`supervisor/history.rs`), not the JSON
//! document the clients read: the view in `views` turns it back into exactly those bytes.

use super::error::SupervisorError;
use super::history::HistoryErrorState;
use crate::config::HoldPolicy;
use crate::electricity::{ElectricityCheckpoint, ElectricityCheckpointFn};
use crate::host_performance::{HostPerformance, NoticeLevel, PerformanceLease};
use crate::model_history::ModelHistory;
use crate::model_profile::ProfileDescriptor;
use crate::performance::PerformanceSession;
use crate::platform::stdio::error_line;
use crate::units::{Generation, Pid};

/// The performance state of one supervisor: what samples the running model, where its
/// observations go, under which profile, the checkpoint of its electricity, the failure the
/// history last reported, and the power-profile leases of the two sides.
#[derive(Debug)]
pub(crate) struct PerformanceState {
    /// The session of the running model, `None` while nothing runs.
    performance_session: Option<PerformanceSession>,
    /// The checkpoint that writes a snapshot's electricity evidence into the history.
    electricity_checkpoint: Option<ElectricityCheckpoint>,
    /// The model speed history, opened from the daemon's log directory.
    model_history: ModelHistory,
    /// The profile of the running launch, the id its history is read under.
    performance_profile: Option<ProfileDescriptor>,
    /// The history failure the rows report, kept as the typed failure it was recorded from.
    history_error: Option<HistoryErrorState>,
    /// The machine's power profiles: every lease below is taken from them.
    host_performance: HostPerformance,
    /// The lease held for the running primary.
    primary_host_performance: Option<PerformanceLease>,
    /// The lease held for the running approval sidecar.
    approval_host_performance: Option<PerformanceLease>,
    /// Leases parked while a prompt-cache write outlives the process they were bound to:
    /// `(lease, process group, whether the group is a process group)`.
    cache_host_performance: Vec<(PerformanceLease, Pid, bool)>,
}

impl PerformanceState {
    /// The state of a fresh supervisor on the machine the daemon runs on: no session, no
    /// checkpoint, no profile, no failure and no lease, and the history `model_history`.
    pub(super) fn new(model_history: ModelHistory, hold: HoldPolicy) -> Self {
        Self {
            performance_session: None,
            electricity_checkpoint: None,
            model_history,
            performance_profile: None,
            history_error: None,
            host_performance: HostPerformance::host().with_policy(hold),
            primary_host_performance: None,
            approval_host_performance: None,
            cache_host_performance: Vec::new(),
        }
    }

    /// The process generation of the running launch, the part of the cache key that a relaunch of
    /// the same model with other arguments advances.
    pub(crate) fn process_generation(&self) -> Option<Generation> {
        self.performance_session
            .as_ref()
            .map(|session| session.identity().lifecycle_generation)
    }

    /// The history, as a reader outside the supervisor holds it: the daemon's collector flushes
    /// it, the control plane's observer and the electricity checkpoint read and write it. A reader
    /// inside `supervisor/` that only asks it a question takes [`Self::history`] instead.
    pub(crate) fn model_history(&self) -> ModelHistory {
        self.model_history.clone()
    }

    /// The history, borrowed, for a reader in `supervisor/` that asks it a question and keeps
    /// nothing of it.
    pub(super) fn history(&self) -> &ModelHistory {
        &self.model_history
    }

    /// The session of the running model.
    pub(super) fn session(&self) -> Option<&PerformanceSession> {
        self.performance_session.as_ref()
    }

    /// The session of the running model, to start an observation on.
    pub(super) fn session_mut(&mut self) -> Option<&mut PerformanceSession> {
        self.performance_session.as_mut()
    }

    /// The profile the running launch's history is read under.
    pub(super) fn profile(&self) -> Option<ProfileDescriptor> {
        self.performance_profile.clone()
    }

    /// The session of the launch that has just been installed, and the profile its history is
    /// read under. The two belong to one process: a caller installs them together here and clears
    /// them together in [`Self::clear_launch`], and nothing keeps one without the other.
    pub(super) fn install_launch(
        &mut self,
        session: PerformanceSession,
        profile: Option<ProfileDescriptor>,
    ) {
        self.performance_profile = profile;
        self.performance_session = Some(session);
    }

    /// The launch is over: no session is left to sample and no profile is left to read a history
    /// under. Both belong to the process that stopped, so a caller clears them together.
    pub(super) fn clear_launch(&mut self) {
        self.performance_session = None;
        self.performance_profile = None;
    }

    /// The recorded history failure, the one the rows report.
    pub(super) fn history_error(&self) -> Option<HistoryErrorState> {
        self.history_error.clone()
    }

    /// Remember `error`. True when it is a distinct failure, which the caller announces once.
    pub(super) fn set_history_error(&mut self, error: HistoryErrorState) -> bool {
        let distinct = self.history_error.as_ref() != Some(&error);
        self.history_error = Some(error);
        distinct
    }

    /// A save succeeded: there is no failure left to report.
    pub(super) fn clear_history_error(&mut self) {
        self.history_error = None;
    }

    /// Install the checkpoint that writes a snapshot's electricity evidence into the history.
    pub(crate) fn set_electricity_checkpoint(&mut self, checkpoint: ElectricityCheckpointFn) {
        self.electricity_checkpoint = Some(ElectricityCheckpoint(checkpoint));
    }

    /// The checkpoint to call for a snapshot, when one is installed.
    pub(super) fn electricity_checkpoint(&self) -> Option<ElectricityCheckpoint> {
        self.electricity_checkpoint.clone()
    }

    /// A power-profile lease for the next launch, held for as long as its process runs. A hold
    /// the PC would not give is no reason to refuse the launch unless the catalog requires it
    /// ([`HoldPolicy::Required`]): the lease is then a lease without a hold, and the one notice
    /// that says so is waiting in [`Self::host_performance_notices`]. A required hold that fails
    /// ends the launch in plain words; what the system said goes to the daemon log.
    pub(super) fn acquire_host_performance(&self) -> Result<PerformanceLease, SupervisorError> {
        self.host_performance.acquire().map_err(|cause| {
            error_line!(
                "[inference-brain] the required performance hold could not be taken: {cause}"
            );
            SupervisorError::PerformanceHoldRequired
        })
    }

    /// The power-profile changes to announce, each with what it tells, since the last read.
    pub(super) fn host_performance_notices(&self) -> Vec<(NoticeLevel, String)> {
        self.host_performance.notices()
    }

    /// The power-profile lease of the primary launch that has just been installed, bound to its
    /// process by the caller before it installs it.
    pub(super) fn install_primary_lease(&mut self, lease: PerformanceLease) {
        self.primary_host_performance = Some(lease);
    }

    /// The primary's launch is over: hand its power-profile lease back, bound to the process group
    /// it ran in. The lease leaves the state at this point in every case — a launch that took no
    /// lease has nothing to hand back, and a lease whose process the stop did not find is dropped
    /// here, which is what releases the power profile hold. Only a lease with a process to retire
    /// into keeps the hold until that process is gone ([`PerformanceLease::retire`]).
    pub(super) fn retire_primary_lease(&mut self, pid: Option<Pid>, group: bool) {
        if let Some(lease) = self.primary_host_performance.take()
            && let Some(pid) = pid
        {
            lease.retire(pid, group);
        }
    }

    /// The power-profile lease of the approval sidecar that has just been installed, bound to its
    /// process by the caller before it installs it.
    pub(super) fn install_sidecar_lease(&mut self, lease: PerformanceLease) {
        self.approval_host_performance = Some(lease);
    }

    /// The sidecar's launch is over: its lease leaves the state, retired with the process it bound
    /// when the stop found one and dropped when it did not ([`Self::retire_primary_lease`] for the
    /// rule).
    pub(super) fn retire_sidecar_lease(&mut self, pid: Option<Pid>, group: bool) {
        if let Some(lease) = self.approval_host_performance.take()
            && let Some(pid) = pid
        {
            lease.retire(pid, group);
        }
    }

    /// The primary's launch is over while a prompt-cache write outlives its process, so its lease
    /// cannot go back yet: park it, bound to that process group. The write's end retires what is
    /// parked ([`Self::retire_parked_leases`]). As in [`Self::retire_primary_lease`], the lease
    /// leaves the state either way: with no process the stop found there is nothing for the write
    /// to outlive, so the lease is dropped here and releases the hold.
    pub(super) fn park_primary_lease(&mut self, pid: Option<Pid>, group: bool) {
        if let Some(lease) = self.primary_host_performance.take()
            && let Some(pid) = pid
        {
            self.cache_host_performance.push((lease, pid, group));
        }
    }

    /// The parked leases, retired with the process groups they were bound to: the prompt-cache
    /// writes that outlived those processes have ended.
    pub(super) fn retire_parked_leases(&mut self) {
        for (lease, pid, group) in std::mem::take(&mut self.cache_host_performance) {
            lease.retire(pid, group);
        }
    }

    /// The power-profile provider a fixture answers from.
    #[cfg(all(test, unix))]
    pub(super) fn set_host_performance_for_test(&mut self, host_performance: HostPerformance) {
        let policy = self.host_performance.policy();
        self.host_performance = host_performance.with_policy(policy);
    }
}
