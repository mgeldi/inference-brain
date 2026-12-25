//! GPU leases and the context-probe lease, and the state that is theirs. A GPU lease lends the
//! card to another process: the first one unloads the primary, the last one to end lets it reload
//! once the card has settled. The context-probe lease reserves the primary's lifecycle for one
//! probe that stops and restores it. Both reserve the lifecycle, so neither can be taken while the
//! other is held.
//!
//! `LeaseState` is that state: the lease book, what the first lease unloaded, the reload waiting
//! for the card to settle, the device memory a stop left to come back, and the primary's lifecycle
//! generation. It is held as `Supervisor::lease` and its fields are private here. A method that
//! touches only these fields is a method of `LeaseState`; one that also touches another group
//! stays on `Supervisor` and reaches them through `self.lease` (`acquire_gpu_lease`,
//! `maintain_gpu_lease_at`, the probe's stop and restore). A reader in another file of
//! `supervisor/` asks for what it needs through the small methods at the end of this file. Start
//! at [`LeaseState`] and `Supervisor::acquire_gpu_lease`.
//!
//! A lease and a probe stop the primary and restart that same model later, so their stops hand the
//! launch's secrets to the state that parks the restart: `UnloadedForLease` and `probe_secrets`
//! carry them, and every way out that does not restart (a reload cancelled or given up, a probe
//! released, a catalog reload) drops them.

use super::events::{EventSubject, LastEvent};
use super::managed::KeptSecrets;
use super::{PrimaryLaunchState, Supervisor, SupervisorError};
use crate::control_error::ControlError;
use crate::gpu::lease_holder::LeaseOwner;
use crate::gpu_lease::{
    LeaseBook, LeaseHolder, NewLease, ResumeBudget, ResumeDecision, ResumeTracker,
};
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Generation, Mib, Pid};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Held when the GPU cannot be sampled at stop time, so an unreadable GPU degrades to a
/// short pause rather than to no gate at all. Covers the ~3s a large context took to unwind
/// when measured, with margin.
const GPU_RELEASE_BLIND_WAIT: Duration = Duration::from_secs(5);

/// The model a GPU lease unloaded, kept so the last lease ending can bring it back: the launch to
/// restart, the model key, and the secrets the stop handed over for that restart. Cancelling the
/// reload, starting a model on request, a reload that gave up and a catalog reload drop the
/// secrets here; the reload that runs moves them into its launch.
#[derive(Debug)]
struct UnloadedForLease {
    state: PrimaryLaunchState,
    model: String,
    secrets: Option<KeptSecrets>,
}

/// The GPU-lease state of one supervisor: who borrows the card, what the first lease unloaded,
/// the reload that waits for the card to settle, the device memory the last stop left behind, and
/// the primary's lifecycle generation.
#[derive(Debug)]
pub(crate) struct LeaseState {
    /// Clients that currently borrow the GPU (see `gpu_lease`).
    gpu_leases: LeaseBook,
    /// What the first lease unloaded: launch state, model key, memory budget, and the secrets its
    /// stop handed over for the reload.
    lease_restore: Option<(UnloadedForLease, ResumeBudget)>,
    /// Waiting for the card to settle after the last lease ended.
    lease_resume: Option<(UnloadedForLease, ResumeTracker)>,
    /// The secrets the context probe's stop handed over for the primary it promised to restore.
    probe_secrets: Option<KeptSecrets>,
    /// Device memory the model just stopped was holding, and the free level at the
    /// moment it was stopped, until that memory comes back.
    /// `Some((free_at_stop, held))` when both were sampled, `Some(None)` when the GPU
    /// could not be read — which must not be mistaken for "nothing was held".
    pending_gpu_release: Option<Option<(Mib, Mib)>>,
    /// The card's free memory at which the stopped model's measured share is back
    /// (`gpu::settle`), for a stop that sampled no holding.
    release_enough: Option<Mib>,
    gpu_release_blind_wait: Duration,
    next_primary_lifecycle_generation: Generation,
    primary_lifecycle_generation: Option<Generation>,
}

impl LeaseState {
    /// The state of a fresh supervisor: no lease out, nothing unloaded, nothing waiting to come
    /// back, nothing to wait for.
    pub(super) fn new() -> Self {
        Self {
            gpu_leases: LeaseBook::default(),
            lease_restore: None,
            lease_resume: None,
            probe_secrets: None,
            pending_gpu_release: None,
            release_enough: None,
            gpu_release_blind_wait: GPU_RELEASE_BLIND_WAIT,
            next_primary_lifecycle_generation: Generation::from(1),
            primary_lifecycle_generation: None,
        }
    }

    /// Whether the card is in someone's hands other than the primary model's, or about to be: a
    /// GPU lease lends it, a context probe has reserved the primary's lifecycle and runs its own
    /// server, or the last lease is back and the model it took is waiting for the card to settle
    /// before it reloads (`lease_resume`: no process and no lease exist then, but one starts).
    pub(crate) fn gpu_in_use(&self) -> bool {
        !self.gpu_leases.is_empty()
            || self.primary_lifecycle_generation.is_some()
            || self.lease_resume.is_some()
    }

    /// Nobody borrows the card.
    pub(super) fn leases_empty(&self) -> bool {
        self.gpu_leases.is_empty()
    }

    /// Record `lease` in the book, timestamped `now_ms`, and return the id it is given: the
    /// holder, its process and its reason arrive with it, from the start that lends the card.
    fn acquire(&mut self, lease: NewLease, now_ms: u64) -> String {
        self.gpu_leases.acquire(lease, now_ms)
    }

    /// End one lease. True when the id was one of ours.
    fn release(&mut self, id: &str) -> bool {
        self.gpu_leases.release(id)
    }

    /// The owner takes the card back: every lease ends.
    fn revoke(&mut self) {
        self.gpu_leases.clear();
    }

    /// Remove and return every holder `alive` says is gone.
    fn drain_gone(&mut self, alive: impl Fn(Pid, Option<u64>) -> bool) -> Vec<LeaseHolder> {
        self.gpu_leases.drain_gone(alive)
    }

    /// The holders, as the published view lists them.
    pub(super) fn holders(&self) -> &[LeaseHolder] {
        self.gpu_leases.holders()
    }

    /// The borrowers and the processes their leases were taken under, for the board's attribution
    /// of the processes on the card to the lease that owns them (`gpu::lease_holder`). Copied out
    /// so that the check whether each is still its process runs with no lock held.
    pub(crate) fn owners(&self) -> Vec<LeaseOwner> {
        self.gpu_leases
            .holders()
            .iter()
            .map(|holder| LeaseOwner {
                holder: holder.holder.clone(),
                pid: holder.pid,
                start_time: holder.start_time,
            })
            .collect()
    }

    /// Who the card is lent to, when it is lent at all: the name a refused start names.
    pub(super) fn lent_to(&self) -> Option<String> {
        self.gpu_leases
            .first_holder()
            .map(|holder| holder.holder.clone())
    }

    /// Remember what the first lease unloaded, so the last one to end can bring it back.
    fn set_restore(&mut self, unloaded: UnloadedForLease, budget: ResumeBudget) {
        self.lease_restore = Some((unloaded, budget));
    }

    /// A reload still waiting for the card (the previous holder just returned it) is not
    /// dropped: it moves back behind this lease, so the model returns after the last one.
    fn park_resume_behind_lease(&mut self) {
        let Some((unloaded, tracker)) = self.lease_resume.take() else {
            return;
        };
        if self.lease_restore.is_none() {
            self.lease_restore = Some((unloaded, tracker.budget()));
        }
    }

    /// The last lease ended: the unload that was remembered becomes a reload that waits for the
    /// card to settle.
    fn arm_resume_if_last(&mut self, now: Instant) {
        if self.gpu_leases.is_empty()
            && let Some((unloaded, budget)) = self.lease_restore.take()
        {
            self.lease_resume = Some((unloaded, ResumeTracker::with_budget(budget, now)));
        }
    }

    /// The model the end of the last lease brings back, while leases run: the first lease's unload.
    pub(super) fn restore_model(&self) -> Option<&str> {
        self.lease_restore
            .as_ref()
            .map(|(unloaded, _)| unloaded.model.as_str())
    }

    /// A reload of the primary is on its way once the card settles.
    pub(super) fn resume_pending(&self) -> bool {
        self.lease_resume.is_some()
    }

    /// Feed the reload that waits its latest free-memory sample. None when nothing waits.
    fn observe_resume(&mut self, free: Mib, now: Instant) -> Option<ResumeDecision> {
        self.lease_resume
            .as_mut()
            .map(|(_, tracker)| tracker.observe(free, now))
    }

    /// The reload that waits, for the view that publishes how far the card has settled.
    pub(super) fn resume_view(&self) -> Option<(&str, &ResumeTracker)> {
        self.lease_resume
            .as_ref()
            .map(|(unloaded, tracker)| (unloaded.model.as_str(), tracker))
    }

    /// Take the reload that waits, to start the model now. It carries the secrets the stop handed
    /// over for it; a caller that starts no model drops them.
    fn take_resume(&mut self) -> Option<UnloadedForLease> {
        self.lease_resume.take().map(|(unloaded, _)| unloaded)
    }

    /// The user stopped the model: the reload that waits is cancelled, and the unload that was
    /// remembered with it, the secrets they carried with them. Returns the model whose reload was
    /// dropped, for the event saying so.
    pub(super) fn cancel_resume(&mut self) -> Option<String> {
        let cancelled = self.lease_resume.take();
        if cancelled.is_some() {
            self.lease_restore = None;
        }
        cancelled.map(|(unloaded, _)| unloaded.model)
    }

    /// A model started on request wins over a reload that is still waiting for the card, and over
    /// the secrets that reload carried.
    pub(super) fn clear_resume(&mut self) {
        self.lease_resume = None;
        self.lease_restore = None;
    }

    /// Forgets what a stop parked for a restart that has not come: the reload a lease waits for
    /// and the model a context probe stopped. The parked reloads themselves stay: a catalog reload
    /// forgets the secrets of the launches it replaced, it does not cancel a reload.
    pub(crate) fn forget_parked_secrets(&mut self) {
        if let Some((unloaded, _)) = self.lease_resume.as_mut() {
            unloaded.secrets = None;
        }
        if let Some((unloaded, _)) = self.lease_restore.as_mut() {
            unloaded.secrets = None;
        }
        self.probe_secrets = None;
    }

    /// Park what the probe's stop handed over for the primary it promised to restore.
    pub(super) fn park_probe_secrets(&mut self, kept: Option<KeptSecrets>) {
        self.probe_secrets = kept;
    }

    /// The secrets parked for the probe's restore, moving into that restore's launch.
    pub(super) fn take_probe_secrets(&mut self) -> Option<KeptSecrets> {
        self.probe_secrets.take()
    }

    /// The probe is not restoring the primary it stopped: drop what its stop parked.
    pub(super) fn forget_probe_secrets(&mut self) {
        self.probe_secrets = None;
    }

    /// The primary's lifecycle is reserved: a probe holds it, so no start, switch, unload or
    /// lease may take it.
    pub(super) fn lifecycle_reserved(&self) -> bool {
        self.primary_lifecycle_generation.is_some()
    }

    /// Reserve the primary's lifecycle and return its generation, which is what a probe lease
    /// carries to prove it is the one that holds the reservation.
    pub(super) fn reserve_lifecycle(&mut self) -> Generation {
        let generation = self.next_primary_lifecycle_generation;
        self.next_primary_lifecycle_generation =
            generation.checked_next().unwrap_or(Generation::from(1));
        self.primary_lifecycle_generation = Some(generation);
        generation
    }

    /// Hand the primary's lifecycle back.
    fn release_lifecycle(&mut self) {
        self.primary_lifecycle_generation = None;
    }

    /// Ok when `lease` carries the generation of the reservation that is current: the probe that
    /// holds the primary's lifecycle. `StaleContextProbeLease` when it carries another one, which
    /// is a probe that ended, was released, or never reserved.
    fn validate_probe(&self, lease: &ContextProbeLease) -> Result<(), SupervisorError> {
        if self.primary_lifecycle_generation != Some(lease.generation) {
            return Err(SupervisorError::StaleContextProbeLease);
        }
        Ok(())
    }

    /// The probe is done with the primary and is not going to restore it: end the reservation and
    /// drop what its stop parked for that restore.
    pub(crate) fn release_context_probe_lease(
        &mut self,
        lease: &ContextProbeLease,
    ) -> Result<(), SupervisorError> {
        self.validate_probe(lease)?;
        self.release_lifecycle();
        self.forget_probe_secrets();
        Ok(())
    }

    /// How long a start waits when the GPU could not be sampled at stop time.
    pub(super) fn blind_wait(&self) -> Duration {
        self.gpu_release_blind_wait
    }

    /// Record what the stop that just happened left for the next start to wait for: the sample
    /// of `gpu::release_sample`, where `None` means the GPU could not be read.
    pub(super) fn record_pending_release(&mut self, sampled: Option<(Mib, Mib)>) {
        self.pending_gpu_release = Some(sampled);
    }

    /// The release a start has to wait for, taken: `Some(Some((free_at_stop, held)))` when both
    /// were sampled, `Some(None)` when the GPU could not be read, `None` when nothing is owed.
    pub(super) fn take_pending_release(&mut self) -> Option<Option<(Mib, Mib)>> {
        self.pending_gpu_release.take()
    }

    pub(super) fn expect_release(&mut self, enough: Option<Mib>) {
        self.release_enough = enough;
    }

    pub(super) fn take_release_enough(&mut self) -> Option<Mib> {
        self.release_enough.take()
    }

    /// The same release gate, read without taking it: what a test asserts on after a stop.
    #[cfg(all(test, unix))]
    pub(super) fn pending_release(&self) -> Option<Option<(Mib, Mib)>> {
        self.pending_gpu_release
    }

    /// The memory that has to come back before the next start, when the GPU was readable.
    pub(super) fn release_target(&self) -> Option<(Mib, Mib)> {
        self.pending_gpu_release.flatten()
    }

    /// A fixture's shorter blind wait, so a test that exercises the gate does not sleep.
    #[cfg(all(test, unix))]
    pub(super) fn set_blind_wait_for_test(&mut self, wait: Duration) {
        self.gpu_release_blind_wait = wait;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextProbeLease {
    generation: Generation,
    pub(super) restore_state: Option<PrimaryLaunchState>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct LeaseGrant {
    pub lease_id: String,
    pub freed_mib: Mib,
}

impl Supervisor {
    /// Lend the GPU to `holder`: the first lease unloads the model and remembers it.
    /// Returns once the device memory is back (or nothing was loaded).
    pub(crate) fn acquire_gpu_lease(
        &mut self,
        holder: &str,
        pid: Pid,
        reason: Option<String>,
    ) -> Result<LeaseGrant, ControlError> {
        self.ensure_daemon_active()?;
        if self.lease.lifecycle_reserved() {
            return Err(SupervisorError::PrimaryLifecycleReserved.into());
        }
        if self.lease.leases_empty() {
            self.sleep
                .set_lease_was_sleeping(self.sleep.phase() == crate::hibernation::Phase::Sleeping);
        }
        self.sleep.block(
            crate::hibernation::Phase::Leased,
            crate::hibernation::BlockReason::GpuLeaseActive,
            false,
        );
        let mut freed_mib = Mib::from(0);
        if self.lease.leases_empty()
            && self.primary.is_running()
            && let (Some(state), Some(model)) = (
                self.current_primary_launch_state(),
                self.primary.model.clone(),
            )
        {
            let stopped = self
                .stop_primary_and_approval_for_restart()
                .map_err(ControlError::launch)?;
            freed_mib = stopped.freed.map_or(Mib::from(0), |(_, held)| held);
            let budget = ResumeBudget::new(freed_mib, stopped.freed.map(|(free, _)| free));
            // The reload this lease parks restarts the model that stop stopped, so it carries that
            // stop's secrets. The sidecar's drop with the value: its watchdog starts a sidecar
            // afresh, and that start reads.
            self.lease.set_restore(
                UnloadedForLease {
                    state,
                    model,
                    secrets: stopped.primary,
                },
                budget,
            );
        }
        // A reload still waiting for the card (the previous holder just returned it) is not
        // dropped: it moves back behind this lease, so the model returns after the last one.
        self.lease.park_resume_behind_lease();
        let start_time = crate::platform::process::birth(pid);
        let id = self.lease.acquire(
            NewLease {
                holder: holder.to_owned(),
                pid,
                start_time,
                reason,
            },
            crate::clock::unix_ms(),
        );
        self.last_event = LastEvent::of(EventKind::GpuLeaseAcquired);
        self.record_event(
            EventKind::GpuLeaseAcquired,
            EventSeverity::Info,
            format!("GPU lent to {holder} (pid {pid}), {freed_mib} MiB freed"),
            EventSubject::none().with_pid(pid),
        );
        Ok(LeaseGrant {
            lease_id: id,
            freed_mib,
        })
    }

    /// End one lease; the model comes back once the last one has ended and the card settled.
    pub(crate) fn release_gpu_lease(&mut self, id: &str) -> bool {
        let released = self.lease.release(id);
        if released {
            self.record_event(
                EventKind::GpuLeaseReleased,
                EventSeverity::Info,
                format!("lease {id} returned"),
                EventSubject::none(),
            );
            self.lease.arm_resume_if_last(Instant::now());
        }
        released
    }

    /// The owner takes the card back: every lease ends and the model reloads at once.
    pub(crate) fn revoke_gpu_leases(&mut self) -> Result<(), ControlError> {
        self.ensure_daemon_active()?;
        self.lease.revoke();
        self.record_event(
            EventKind::GpuLeaseRevoked,
            EventSeverity::Warn,
            "all GPU leases revoked".to_string(),
            EventSubject::none(),
        );
        self.lease.arm_resume_if_last(Instant::now());
        if self.model_loading_paused() {
            return Ok(());
        }
        if let Some(unloaded) = self.lease.take_resume() {
            self.resume_after_lease(unloaded)?;
        }
        Ok(())
    }

    fn resume_after_lease(&mut self, unloaded: UnloadedForLease) -> Result<(), SupervisorError> {
        let UnloadedForLease {
            state,
            model,
            secrets,
        } = unloaded;
        self.start_parked_launch(&state, EventKind::LeaseResumed, secrets)?;
        self.recovery.clear_record();
        self.record_event(
            EventKind::LeaseResumed,
            EventSeverity::Info,
            format!("{model} reloaded after the GPU came back"),
            EventSubject::model(Some(model)).with_pid(self.primary.pid()),
        );
        Ok(())
    }

    pub(crate) fn maintain_gpu_lease(&mut self, source: &str) {
        self.maintain_gpu_lease_at(source, Instant::now());
    }

    /// Watchdog tick: end the leases of holders that are gone, and reload the model once
    /// the card has settled after the last lease.
    pub(crate) fn maintain_gpu_lease_at(&mut self, source: &str, now: Instant) {
        if self.shutdown_requested() {
            return;
        }
        let process = Arc::clone(&self.host.process);
        for gone in self
            .lease
            .drain_gone(|pid, birth| process.holder_alive(pid, birth))
        {
            self.record_event(
                EventKind::LeaseHolderGone,
                EventSeverity::Warn,
                format!(
                    "{} (pid {}) ended without returning the GPU ({source})",
                    gone.holder, gone.pid
                ),
                EventSubject::none().with_pid(gone.pid),
            );
            self.lease.arm_resume_if_last(now);
        }
        if self.model_loading_paused() || !self.lease.resume_pending() {
            return;
        }
        let Ok(free) = self.host.gpu.free_mib() else {
            return;
        };
        // A reload waits, so the sample always reaches its tracker: the decision below is the
        // tracker's, never the absence of one.
        let Some(decision) = self.lease.observe_resume(free, now) else {
            return;
        };
        match decision {
            ResumeDecision::Wait => {}
            ResumeDecision::GiveUp => {
                // The reload that was coming is the only restart of that model this stop can
                // have, and it is not coming: `take_resume` moved the secrets it carried out of
                // the lease, and this arm drops them, as a stop that ends without a restart. The
                // next start of the model reads the store again.
                let Some(unloaded) = self.lease.take_resume() else {
                    return;
                };
                let model = unloaded.model;
                self.last_event = LastEvent::of(EventKind::LeaseResumeGaveUp);
                self.record_event(
                    EventKind::LeaseResumeGaveUp,
                    EventSeverity::Error,
                    format!("{model} not reloaded: the GPU did not settle within 30 min"),
                    EventSubject::model(Some(model)),
                );
            }
            ResumeDecision::Launch => {
                let Some(unloaded) = self.lease.take_resume() else {
                    return;
                };
                let model = unloaded.model.clone();
                if let Err(error) = self.resume_after_lease(unloaded) {
                    self.record_event(
                        EventKind::LeaseResumeFailed,
                        EventSeverity::Error,
                        format!("{model} could not be reloaded: {error}"),
                        EventSubject::model(Some(model)),
                    );
                }
            }
        }
    }

    pub(crate) fn acquire_context_probe_lease(
        &mut self,
    ) -> Result<ContextProbeLease, SupervisorError> {
        self.ensure_model_loading_allowed()?;
        self.ensure_primary_lifecycle_available()?;
        let generation = self.lease.reserve_lifecycle();
        Ok(ContextProbeLease {
            generation,
            restore_state: self.current_primary_launch_state(),
        })
    }

    /// Stop the primary for one probe. The probe is the caller that restores that same model, so
    /// this stop hands over what the launch kept: it is parked until the restore takes it, and a
    /// probe that releases without restoring drops it.
    pub(crate) fn stop_primary_for_probe(
        &mut self,
        lease: &ContextProbeLease,
    ) -> Result<(), SupervisorError> {
        self.lease.validate_probe(lease)?;
        self.ensure_daemon_active()?;
        let kept = self.stop_child_for_restart()?;
        self.lease.park_probe_secrets(kept);
        self.last_event = LastEvent::of(EventKind::ContextProbeStarted);
        Ok(())
    }

    pub(crate) fn restore_primary_after_probe(
        &mut self,
        lease: &ContextProbeLease,
    ) -> Result<(), SupervisorError> {
        self.lease.validate_probe(lease)?;
        if let Err(error) = self.ensure_daemon_active() {
            self.lease.release_lifecycle();
            return Err(error);
        }
        let result = match lease.restore_state.clone() {
            Some(state) => {
                let secrets = self.lease.take_probe_secrets();
                self.start_parked_launch(&state, EventKind::ContextProbeRestored, secrets)
            }
            None => Ok(()),
        };
        self.lease.release_lifecycle();
        self.lease.forget_probe_secrets();
        result
    }
}
