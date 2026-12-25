//! Stopping a child: waiting for the device memory to come back, terminating the process group,
//! the staged release that keeps an unconfirmed release authoritative across retries, the
//! prompt-cache save and the performance checkpoint taken on the way down.
//!
//! Every stop takes the secrets of the launch it stops out of its [`ManagedModel`] slot, and the
//! default is to drop them. Only a stop whose name says a restart of that model follows hands them
//! on: `stop_child_for_restart` returns them to the caller,
//! `stop_primary_and_approval_for_restart` returns them in [`StoppedLaunch`], and
//! `stop_approval_child_for_restart` parks them in the sidecar's slot
//! (`ManagedModel::parked`) for the sidecar's next start to take. A stop entry that names no
//! restart forgets, so a stop path added later cannot keep a resolved secret by forgetting to ask.

use super::error::UnconfirmedRelease;
use super::events::EventSubject;
use super::managed::KeptSecrets;
use super::{Supervisor, SupervisorError};
use crate::gpu::ReleaseWait;
use crate::performance::PerformanceError;
use crate::platform::host::GpuError;
use crate::platform::process::{Scope, Termination};
use crate::platform::stdio::error_line;
use crate::process_lifecycle::Workers;
use crate::prompt_cache::CacheState;
use crate::protocol::status::TransitionPhase;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Mib, Pid, Port};
use std::process::Child;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a switch waits for the outgoing model's device memory before giving up and
/// starting anyway. Generous because teardown time scales with the allocation — a 27 GiB
/// FreeToken context takes longer to unwind than a small llama.cpp one — and because the
/// cost of waiting is zero when the memory is already back.
const GPU_RELEASE_DEADLINE: Duration = Duration::from_secs(60);
/// Poll interval while waiting. Short enough that a fast release costs nothing measurable.
const GPU_RELEASE_POLL: Duration = Duration::from_millis(100);
/// How long the card's free memory has to be still before a stop whose holding the board does not
/// report is taken as released. The stop has already waited for the process tree to be
/// gone; the driver may still hand the memory back a moment later, so the quiet time is a
/// margin over that, and the blind wait bounds the whole of it.
const GPU_SETTLE_QUIET: Duration = Duration::from_millis(2000);
/// How long the workers a stopped model started outside its process group get, after the stop and
/// their SIGTERM, to follow the model before they are killed (and up to a second more to be seen
/// gone). The same two seconds as the model's own SIGTERM grace (`process_lifecycle`), but its own
/// clock: it starts when the terminate returns, and on the native path (Strata, PolyStrata), where
/// the leader exits on the backend's own shutdown and the terminate sends no signal, it is the only
/// grace the workers get. Nothing is waited for when none of them runs.
pub(super) const WORKER_GRACE: Duration = Duration::from_secs(2);

/// Proof from the stopped launch remains authoritative across retries. A later
/// request cannot turn an unconfirmed release into "nothing was held" merely
/// because the child and the transient pending sample were already cleared.
#[derive(Clone, Copy, Debug)]
pub(super) struct StagedReleaseObligation {
    gpu_baseline: Option<(Mib, Mib)>,
    gpu_confirmed: bool,
    unresolved_host_group: Option<Pid>,
}

impl StagedReleaseObligation {
    /// One half of the proof is in: the process group the stop left behind is gone. What remains
    /// owed is the GPU half, which the release gate confirms in its own step.
    pub(super) fn mark_host_group_gone(&mut self) {
        self.unresolved_host_group = None;
    }
}

/// What the caller of a stop asks for the secrets the stopped launch kept (`ManagedModel::secrets`).
/// This is the type system's answer to "does a restart of this model follow?": a stop is entered
/// through a plain entry, which means [`Self::Forget`], or through one whose name names the
/// restart, which means [`Self::RestartFollows`]. A caller cannot get the carry-over by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StopIntent {
    /// The end of the launch: what its start kept is dropped, so the next start of that model
    /// reads the keyring again.
    Forget,
    /// A start of this same model follows: the stop hands what the launch kept to that restart, by
    /// returning it to the caller or parking it where the restart looks.
    RestartFollows,
}

/// What a stop hands back: the pre-stop (free, primary-held) MiB sample of the primary, when the
/// GPU was readable, and the secrets the primary's launch kept. The secrets are `Some` only for a
/// stop entered through a name that says a restart of that model follows; a caller that restarts
/// nothing drops this value, and with it the secrets.
#[derive(Debug, Default)]
pub(crate) struct StoppedLaunch {
    pub(crate) freed: Option<(Mib, Mib)>,
    pub(super) primary: Option<KeptSecrets>,
}

/// The status text and event severity a stop records for how its teardown ended. An exit status
/// is worded as the reap of a child that exited by itself words it (`exit status: 1`), so every
/// `status=` of the event log and of a crash bundle reads the same.
pub(super) fn termination_status(termination: Termination) -> (String, EventSeverity) {
    match termination {
        Termination::Exited(status) => (status.to_string(), EventSeverity::Info),
        Termination::Reaping { reason } => (
            format!("unreaped ({reason}); background reaper owns it"),
            EventSeverity::Warn,
        ),
    }
}

/// One backend body for the final sample of a session, bounded by a short deadline.
fn fetch_final_sample(port: Port, path: &str) -> Result<String, PerformanceError> {
    crate::backend_http::fetch_body_quickly(port, path)
        .map_err(|error| PerformanceError::FinalSampleFailed(error.to_string()))
}

impl Supervisor {
    /// Stop the primary (and a legacy approval sidecar) and wait until its device memory
    /// is back. This is the end of both launches: what their starts kept is dropped here, so the
    /// next start of either model reads the keyring again. Returns the pre-stop (free,
    /// primary-held) MiB sample, when readable.
    pub(crate) fn stop_primary_and_approval(&mut self) -> Result<StoppedLaunch, SupervisorError> {
        self.stop_primary_and_approval_with(StopIntent::Forget)
    }

    /// [`Self::stop_primary_and_approval`] for a caller that restarts the primary it stops: the
    /// GPU lease that lends the card and the hibernation capture that parks the model. What the
    /// primary's launch kept comes back in [`StoppedLaunch`] for that restart, and for nobody
    /// else. The sidecar is not the model that restarts — its watchdog starts a sidecar afresh —
    /// so its launch ends here on both paths.
    pub(crate) fn stop_primary_and_approval_for_restart(
        &mut self,
    ) -> Result<StoppedLaunch, SupervisorError> {
        self.stop_primary_and_approval_with(StopIntent::RestartFollows)
    }

    fn stop_primary_and_approval_with(
        &mut self,
        intent: StopIntent,
    ) -> Result<StoppedLaunch, SupervisorError> {
        let freed = self
            .primary
            .child
            .as_ref()
            .and_then(|child| self.host.gpu.release_sample(Pid::from(child.id())));
        let primary = self.stop_child_with(intent)?;
        self.stop_approval_child()?;
        self.await_gpu_release();
        self.clear_primary_identity();
        self.publish_phase(TransitionPhase::Idle);
        Ok(StoppedLaunch { freed, primary })
    }

    /// Wait for the previous model's device memory before launching the next one.
    ///
    /// `stop_child` returns once the process Inference Brain spawned has been reaped, which is
    /// earlier than the driver reclaiming its allocation — and for a backend that serves
    /// from a subprocess (FreeToken's scheduler), the holder is not even the reaped pid.
    /// Starting into that window makes the incoming model read the outgoing one's memory as
    /// resident. NInfer checks free device memory before loading weights and exits, which
    /// trips the fallback path and presents as a crash of the model that did nothing wrong.
    ///
    /// Observed once: a FreeToken -> NInfer delegation switch, `model_stopped` and
    /// `model_started` 0.0s apart, then `model weights require 23255174144 bytes of device
    /// memory, but only 5182521344 bytes are free` 598 ms later.
    ///
    /// This never fails a switch. A stuck holder or an unreadable GPU is recorded and the
    /// start proceeds, because refusing to start is worse than starting into pressure.
    pub(super) fn await_gpu_release(&mut self) -> bool {
        let gpu = Arc::clone(&self.host.gpu);
        self.await_gpu_release_with(move || gpu.free_mib())
    }

    pub(super) fn await_gpu_release_with(
        &mut self,
        sample: impl FnMut() -> Result<Mib, GpuError>,
    ) -> bool {
        let enough = self.lease.take_release_enough();
        let Some(sampled) = self.lease.take_pending_release() else {
            return true;
        };
        self.publish_phase(TransitionPhase::ReleasingGpu);
        let Some((free_at_stop, held)) = sampled else {
            // No figure of what the model held: the board lists its processes with no memory
            // (`nvidia-smi` under WDDM, on every Windows PC), or could not be read at the stop.
            // Treating that as "nothing was held" is what silently disables this gate, so the
            // card's own free memory is watched until it is still; only a card that
            // cannot be read now either holds the blind wait and says so.
            self.await_unattributed_release(enough, sample);
            return false;
        };
        let outcome = crate::gpu::wait_for_memory_return(
            ReleaseWait {
                baseline_free_mib: free_at_stop,
                held_mib: held,
                deadline: GPU_RELEASE_DEADLINE,
                poll: GPU_RELEASE_POLL,
            },
            sample,
            std::thread::sleep,
            {
                let origin = Instant::now();
                move || origin.elapsed()
            },
        );
        let confirmed = matches!(
            &outcome,
            crate::gpu::GpuRelease::NothingHeld | crate::gpu::GpuRelease::Returned(_)
        );
        self.record_gpu_release(&outcome, held);
        confirmed
    }

    /// The release of a stop that sampled no holding: the card's free memory, read now, is
    /// waited for until it has been still for [`GPU_SETTLE_QUIET`], or until it reached `enough`,
    /// bounded by the blind wait. The
    /// board's silence about per-process memory is a platform fact, so the settle is an `info`
    /// event and no warning; a card that cannot be read now is the blind wait and its warning.
    fn await_unattributed_release(
        &self,
        enough: Option<Mib>,
        sample: impl FnMut() -> Result<Mib, GpuError>,
    ) {
        let outcome = crate::gpu::settle::wait_for_memory_settle(
            crate::gpu::settle::SettleWait {
                quiet: GPU_SETTLE_QUIET,
                poll: GPU_RELEASE_POLL,
                deadline: self.lease.blind_wait(),
                enough,
            },
            sample,
            std::thread::sleep,
            {
                let origin = Instant::now();
                move || origin.elapsed()
            },
        );
        let waited = match outcome {
            crate::gpu::GpuRelease::Returned(waited) | crate::gpu::GpuRelease::TimedOut(waited) => {
                waited
            }
            crate::gpu::GpuRelease::NothingHeld | crate::gpu::GpuRelease::Unavailable => {
                self.wait_blind(|waited| {
                    format!(
                        "device memory could not be sampled at stop; waited {waited} ms before starting"
                    )
                });
                return;
            }
        };
        self.record_event(
            EventKind::GpuMemoryReleased,
            EventSeverity::Info,
            format!(
                "device memory settled after {} ms; the card reports no memory for the stopped model's processes",
                waited.as_millis()
            ),
            EventSubject::model(self.primary.model.clone()).with_duration(waited.as_millis()),
        );
    }

    /// Holds for the blind wait and records that the release could not be confirmed; `describe`
    /// gets the wait in milliseconds.
    fn wait_blind(&self, describe: impl FnOnce(u128) -> String) {
        let blind = self.lease.blind_wait();
        let waited = blind.as_millis();
        std::thread::sleep(blind);
        self.record_event(
            EventKind::GpuMemoryReleaseUnknown,
            EventSeverity::Warn,
            describe(waited),
            EventSubject::model(self.primary.model.clone()).with_duration(waited),
        );
    }

    fn record_gpu_release(&self, outcome: &crate::gpu::GpuRelease, held: Mib) {
        let (kind, severity, message, waited) = match outcome {
            crate::gpu::GpuRelease::NothingHeld => return,
            crate::gpu::GpuRelease::Unavailable => {
                // Losing the probe after observing held memory is uncertainty,
                // not evidence that the allocation has returned to the driver.
                self.wait_blind(|waited| {
                    format!(
                        "device memory release probe unavailable after observing {held} MiB held; waited {waited} ms before starting"
                    )
                });
                return;
            }
            crate::gpu::GpuRelease::Returned(waited) => (
                EventKind::GpuMemoryReleased,
                EventSeverity::Info,
                format!(
                    "{held} MiB of device memory came back after {} ms",
                    waited.as_millis()
                ),
                waited,
            ),
            crate::gpu::GpuRelease::TimedOut(waited) => (
                EventKind::GpuMemoryReleaseTimeout,
                EventSeverity::Warn,
                format!(
                    "{held} MiB of device memory had not come back after {} ms; release remains unconfirmed",
                    waited.as_millis()
                ),
                waited,
            ),
        };
        self.record_event(
            kind,
            severity,
            message,
            EventSubject::model(self.primary.model.clone()).with_duration(waited.as_millis()),
        );
    }

    /// Stop the primary: the end of its launch, so what its start kept is dropped here and the
    /// next start of the model reads the keyring again.
    pub(super) fn stop_child(&mut self) -> Result<(), SupervisorError> {
        self.stop_child_with(StopIntent::Forget)?;
        Ok(())
    }

    /// [`Self::stop_child`] for a caller that starts this same model next: the launch pipeline that
    /// replaces a running model, the context probe that stops it. The kept secrets come back for
    /// that start, and for nobody else.
    pub(super) fn stop_child_for_restart(
        &mut self,
    ) -> Result<Option<KeptSecrets>, SupervisorError> {
        self.stop_child_with(StopIntent::RestartFollows)
    }

    fn stop_child_with(
        &mut self,
        intent: StopIntent,
    ) -> Result<Option<KeptSecrets>, SupervisorError> {
        if self.primary.is_running()
            && self
                .primary
                .backend
                .is_some_and(|backend| backend.capabilities().telemetry.times_requests())
        {
            self.checkpoint_performance_session();
        }
        self.publish_phase(TransitionPhase::SavingCache);
        let pre_capture_gpu_sample = self.pre_capture_gpu_sample();
        let staged_cache = if self.sleep.hibernation_stop() {
            None
        } else {
            self.save_prompt_cache(pre_capture_gpu_sample)
        };
        self.wait_for_cache_restore()?;
        self.publish_phase(TransitionPhase::Stopping);
        let readiness = self.primary.readiness.take();
        if let Some(readiness) = readiness.as_ref() {
            readiness.cancel();
        }
        let mut released_native = false;
        let mut stopped_group = None;
        if let Some(child) = self.primary.child.take() {
            let pid = Pid::from(child.id());
            stopped_group = Some(pid);
            // Sample before terminating: once the process is signalled its allocation
            // disappears from the process list long before the driver reclaims it, so this
            // is the only moment the amount is knowable.
            let sampled = if staged_cache.is_some() {
                // A staged capture was admitted only with a known original
                // baseline; do not replace that proof after capture/unload.
                pre_capture_gpu_sample
            } else {
                self.host.gpu.release_sample(pid)
            };
            released_native = self.terminate_primary_child(child, sampled);
        }
        if let Some(readiness) = readiness {
            readiness.join();
        }
        self.clear_stopped_primary();
        // The launch is gone, so its secrets leave the slot with it. Only a caller that names the
        // restart of this model gets the value; the `else` is the default and drops it.
        let kept = self.primary.take_kept();
        let carried = if intent == StopIntent::RestartFollows {
            kept
        } else {
            None
        };
        let result = match staged_cache {
            Some(staged) => self.finish_staged_stop(staged, released_native, stopped_group),
            None => Ok(()),
        };
        self.retire_stopped_primary_lease(stopped_group);
        result.map(|()| carried)
    }

    /// The device memory the primary holds, sampled before the prompt cache is captured, when a
    /// staged capture will need it as its baseline.
    fn pre_capture_gpu_sample(&self) -> Option<(Mib, Mib)> {
        let staged_writeback = self.startup_is_ready()
            && self
                .current_prompt_cache
                .as_ref()
                .is_some_and(crate::prompt_cache::CacheLaunch::stages_writeback);
        if !staged_writeback {
            return None;
        }
        self.primary
            .child
            .as_ref()
            .and_then(|child| self.host.gpu.release_sample(Pid::from(child.id())))
    }

    /// A claimed restore owns this port until its request has completed. Never let a detached
    /// old restore send into a replacement process. This wait is the last way a stop can fail,
    /// so nothing irreversible happens before it: the model keeps serving on overrun, with its
    /// startup and readiness watcher intact. The pending check and the cancel share one lock so
    /// no restore can be claimed between them.
    fn wait_for_cache_restore(&self) -> Result<(), SupervisorError> {
        let Some(startup) = &self.primary.startup else {
            return Ok(());
        };
        let timeout = self
            .current_prompt_cache
            .as_ref()
            .map(|cache| cache.timeout())
            .unwrap_or(Duration::ZERO)
            + Duration::from_secs(1);
        let deadline = Instant::now() + timeout;
        loop {
            let mut state = startup.lock_recover();
            if !state.cache_restore_pending() {
                state.cancel();
                return Ok(());
            }
            drop(state);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let error = SupervisorError::CacheRestoreUnfinished;
                let mut transition = self.transition.lock_recover();
                transition.phase = TransitionPhase::Failed;
                transition.error = Some(error.to_string());
                return Err(error);
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }

    /// Terminates the primary's process, natively first when the backend can shut itself down,
    /// and records the stop. Returns whether the native shutdown released the backend.
    fn terminate_primary_child(&mut self, child: Child, sampled: Option<(Mib, Mib)>) -> bool {
        let pid = Pid::from(child.id());
        let started_at = Instant::now();
        let enough = sampled.is_none().then(|| self.free_after_release());
        self.lease.expect_release(enough.flatten());
        let teardown = self.teardown_of(self.primary.scope());
        // The workers the backend put into process groups of their own are noted before it is
        // asked to shut down: once its leader has exited nothing links them to it.
        let workers = Workers::note(pid, teardown.scope);
        let released_native = self.shut_down_natively(pid);
        // A child Inference Brain SIGKILLed is stopped whether or not its exit has been
        // collected yet; the reaper collects a late one, and the GPU release wait
        // below covers memory it is still unwinding.
        let (status, severity) = termination_status(self.host.process.terminate(child, teardown));
        workers.end(Instant::now() + WORKER_GRACE);
        if self.terminal_output {
            error_line!(
                "[inference-brain] stopped pid={} elapsed_ms={} status={}",
                pid,
                started_at.elapsed().as_millis(),
                status
            );
        }
        let held_note = match sampled {
            Some((_, held)) => format!(" gpu_held_mib={held}"),
            None => " gpu_held_mib=unknown".to_string(),
        };
        self.record_event(
            EventKind::ModelStopped,
            severity,
            format!("stopped pid={pid} status={status}{held_note}"),
            EventSubject::model(self.primary.model.clone())
                .with_pid(pid)
                .with_duration(started_at.elapsed().as_millis()),
        );
        // Reaping the process we spawned is not the same as the driver handing back its
        // device memory. The next start has to wait for it; see await_gpu_release.
        self.lease.record_pending_release(sampled);
        released_native
    }

    /// The card's free memory once nine tenths of what the running model was measured to hold are
    /// back, read before it is stopped; `None` when nothing was measured or the card is not read.
    fn free_after_release(&self) -> Option<Mib> {
        let held = self
            .model_share
            .measured_card_mib(self.performance.process_generation())?;
        let free = self.host.gpu.free_mib().ok()?;
        Some(Mib::from(free.get().saturating_add(held.get() / 10 * 9)))
    }

    /// Asks the backend to shut itself down. True when it did, which makes the process group
    /// teardown that follows a formality.
    fn shut_down_natively(&self, pid: Pid) -> bool {
        let backend = self.primary.launched().map(|plan| {
            let port = self.primary.backend_port.unwrap_or(plan.command().port);
            self.backend_plan(plan, port)
        });
        let Some(report) = backend
            .as_ref()
            .and_then(crate::backend_shutdown::shutdown_launch)
        else {
            return false;
        };
        let released = report.result.is_ok();
        self.record_event(
            EventKind::BackendShutdown,
            if released {
                EventSeverity::Info
            } else {
                EventSeverity::Warn
            },
            match report.result {
                Ok(status) => format!("native shutdown: {status}"),
                Err(error) => {
                    format!("native shutdown failed; terminating owned process group: {error}")
                }
            },
            EventSubject::model(self.primary.model.clone())
                .with_pid(pid)
                .with_duration(report.elapsed.as_millis()),
        );
        released
    }

    /// Forgets the stopped primary's process-bound state: performance session, launch and cache.
    fn clear_stopped_primary(&mut self) {
        // A request log is still there to be read after the process has gone.
        if self
            .primary
            .backend
            .is_some_and(|backend| backend.capabilities().telemetry.readable_after_exit())
        {
            self.checkpoint_performance_session();
        }
        self.retire_performance_history();
        self.primary.started_at = None;
        self.performance.clear_launch();
        let automatic_wake = self.sleep.automatic_wake();
        if !self.sleep.hibernation_stop()
            && let Some(archive) = self.sleep.conversation_cache_mut()
        {
            archive.discard_live();
            if !automatic_wake {
                archive.protect_suspended_for_retention(false);
            }
        }
        self.primary.forget_launch();
        self.current_prompt_cache = None;
        self.current_mode = None;
    }

    /// Hands the stopped primary's host-performance lease back, or parks it while a prompt-cache
    /// write that outlives the process is pending. The lease leaves the performance state in every
    /// case, including the one where the stop found no process: what is taken with no process to
    /// retire into is dropped, and that drop is what releases the power-profile hold.
    fn retire_stopped_primary_lease(&mut self, stopped_group: Option<Pid>) {
        let group = self.primary.scope() == Scope::Group;
        if self.pending_prompt_cache_write.is_some() {
            self.performance.park_primary_lease(stopped_group, group);
        } else {
            self.performance.retire_primary_lease(stopped_group, group);
        }
    }

    pub(super) fn reconfirm_staged_release(&mut self) -> Result<(), SupervisorError> {
        let Some(obligation) = self.recovery.unresolved_release() else {
            return Ok(());
        };
        let failure = |reason| SupervisorError::StagedReleaseUnconfirmed { reason };
        if let Some(group) = obligation.unresolved_host_group {
            if !crate::prompt_cache::backend_group_gone(group) {
                return Err(failure(UnconfirmedRelease::HostGroupAlive));
            }
            // The stored obligation gives up the host-group half here. This `Copy` local keeps the
            // value it was read with, which the old code patched to `None`; nothing below reads
            // `unresolved_host_group`, only `gpu_confirmed` and `gpu_baseline`.
            self.recovery.host_group_resolved();
        }
        if !obligation.gpu_confirmed {
            let Some(baseline) = obligation.gpu_baseline else {
                // Production capture selects synchronous SAVE if this proof
                // was missing before capture. Never invent a release baseline.
                return Err(failure(UnconfirmedRelease::NoGpuBaseline));
            };
            self.lease.record_pending_release(Some(baseline));
            if !self.await_gpu_release() {
                return Err(failure(UnconfirmedRelease::GpuNotConfirmed));
            }
        }
        self.recovery.clear_unresolved_release();
        self.record_event(
            EventKind::PromptCacheReleaseReconfirmed,
            EventSeverity::Info,
            "previous staged launch released host and GPU state; retries may start".into(),
            EventSubject::model(self.primary.model.clone()),
        );
        Ok(())
    }

    pub(super) fn finish_staged_stop(
        &mut self,
        staged: crate::prompt_cache::StagedCacheSave,
        released_native: bool,
        stopped_group: Option<Pid>,
    ) -> Result<(), SupervisorError> {
        let original_gpu_sample = self.lease.release_target();
        let gpu_confirmed = self.await_gpu_release();
        let host_confirmed =
            released_native || stopped_group.is_none_or(crate::prompt_cache::backend_group_gone);
        if gpu_confirmed && host_confirmed {
            self.pending_prompt_cache_write = Some(staged.start());
            return Ok(());
        }
        self.recovery
            .stop_left_release_unconfirmed(StagedReleaseObligation {
                gpu_baseline: original_gpu_sample,
                gpu_confirmed,
                unresolved_host_group: if host_confirmed { None } else { stopped_group },
            });
        let model = self.primary.model.clone().unwrap_or_default();
        if host_confirmed {
            // Capture is already complete. Preserve its fresh state durably,
            // but do not load an incoming model into unconfirmed GPU release.
            let outcome = staged.start().finish(false);
            self.import_legacy_conversation(&model, &outcome);
            self.record_prompt_cache_event(EventKind::PromptCacheSaved, &model, &outcome);
        } else {
            self.record_prompt_cache_event(
                EventKind::PromptCacheSaved,
                &model,
                &crate::prompt_cache::PromptCacheOutcome {
                    state: CacheState::Failed,
                    bytes: 0,
                    duration_ms: 0,
                    detail: Some(
                        "native host release unconfirmed; previous durable parent retained".into(),
                    ),
                },
            );
        }
        let error = SupervisorError::StagedStopUnconfirmed;
        self.publish_phase(TransitionPhase::Failed);
        self.transition.lock_recover().error = Some(error.to_string());
        self.record_event(
            EventKind::PromptCacheReleaseUnconfirmed,
            EventSeverity::Error,
            error.to_string(),
            EventSubject::model(Some(model)),
        );
        Err(error)
    }

    /// Whether the prompt cache ("keep the conversation on a switch") is on for `model_key`. The
    /// launch's cache may be prepared for the sleep's conversations alone (its settings then say
    /// enabled whatever the setting is), and a save asked of an engine started without a slot path
    /// is refused and was logged as a conversation that could not be kept.
    fn saves_on_switch(&self, model_key: &str) -> bool {
        (self.config.model(model_key)).is_some_and(|model| self.config.prompt_cache_enabled(model))
    }

    /// Save the outgoing model's slot state while it is still serving. Only a
    /// model that reached ready has a slot worth keeping, and only backends with
    /// the prompt-cache capability write one. Every failure is recorded and
    /// ignored: the switch matters more than the cache.
    fn save_prompt_cache(
        &mut self,
        pre_capture_gpu_sample: Option<(Mib, Mib)>,
    ) -> Option<crate::prompt_cache::StagedCacheSave> {
        // Preserve the running launch identity and settings across catalog reloads.
        let (Some(model_key), Some(cache)) = (
            self.primary.model.clone(),
            self.current_prompt_cache.clone(),
        ) else {
            return None;
        };
        self.primary.child.as_ref()?;
        if !self.startup_is_ready() || !self.saves_on_switch(&model_key) {
            return None;
        }

        self.finish_prompt_cache_write(true);
        let legacy_failure = self
            .sleep
            .conversation_cache_mut()
            .and_then(|archive| archive.remember_legacy(&cache).err());
        if let Some(error) = legacy_failure {
            self.record_event(
                EventKind::ConversationLegacyImport,
                EventSeverity::Warn,
                error.to_string(),
                EventSubject::model(Some(model_key.clone())),
            );
        }
        match crate::prompt_cache::capture_launch(&cache, pre_capture_gpu_sample) {
            crate::prompt_cache::Capture::Complete(outcome) => {
                self.learn_snapshot_refusal(&cache);
                self.import_legacy_conversation(&model_key, &outcome);
                self.record_prompt_cache_event(EventKind::PromptCacheSaved, &model_key, &outcome);
                None
            }
            crate::prompt_cache::Capture::Staged(staged) => {
                self.record_prompt_cache_event(
                    EventKind::PromptCacheStaged,
                    &model_key,
                    &staged.outcome(),
                );
                Some(staged)
            }
        }
    }

    pub(super) fn finish_prompt_cache_write(&mut self, wait: bool) {
        if self
            .pending_prompt_cache_write
            .as_ref()
            .is_some_and(|pending| wait || pending.finished())
            && let Some(pending) = self.pending_prompt_cache_write.take()
        {
            let model = pending.model_key.clone();
            let outcome = pending.finish(self.shutting_down);
            self.import_legacy_conversation(&model, &outcome);
            self.record_prompt_cache_event(EventKind::PromptCacheSaved, &model, &outcome);
            self.performance.retire_parked_leases();
        }
    }

    pub(super) fn record_prompt_cache_event(
        &self,
        kind: EventKind,
        model_key: &str,
        outcome: &crate::prompt_cache::PromptCacheOutcome,
    ) {
        // A cache that is off by design says nothing at every switch: not configured, or the
        // launch states several slots (documented in `hibernation.md`).
        let off_by_design = matches!(
            outcome.detail.as_deref(),
            Some(
                "disabled"
                    | crate::prompt_cache::SEVERAL_SLOTS
                    | crate::prompt_cache::SNAPSHOT_REFUSED
            )
        );
        if outcome.state == CacheState::Skipped && off_by_design {
            return;
        }
        let detail = outcome
            .detail
            .as_ref()
            .map(|detail| format!(" detail={detail}"))
            .unwrap_or_default();
        self.record_event(
            kind,
            if outcome.is_failure() {
                EventSeverity::Warn
            } else {
                EventSeverity::Info
            },
            format!(
                "{} state={} bytes={} elapsed_ms={}{detail}",
                model_key, outcome.state, outcome.bytes, outcome.duration_ms
            ),
            EventSubject::model(Some(model_key.to_string())).with_duration(outcome.duration_ms),
        );
    }

    /// Normal sampling runs outside the supervisor lock. An exclusive model
    /// transition takes one additional best-effort checkpoint before disposing
    /// of cumulative counters. HTTP is deadline-bound; JSONL reads have their
    /// usual per-poll byte limit plus a bounded drain after the writer stops.
    pub(super) fn checkpoint_performance_session(&mut self) {
        let started = Instant::now();
        for _ in 0..5 {
            let Some(session) = self.performance.session_mut() else {
                return;
            };
            let observation = session.begin_observation().observe(fetch_final_sample);
            session.apply_observation(observation);
            let snapshot = session.snapshot(Instant::now());
            let more = snapshot.available && !snapshot.stale && session.has_pending_log_bytes();
            self.record_performance_history(&snapshot);
            self.checkpoint_electricity_history(&snapshot);
            if !more || started.elapsed() >= Duration::from_millis(250) {
                break;
            }
        }
    }

    pub(super) fn retire_performance_history(&mut self) {
        if let Some(session) = self.performance.session() {
            let identity = session.identity().clone();
            let snapshot = session.snapshot(Instant::now());
            self.record_performance_history(&snapshot);
            self.checkpoint_electricity_history(&snapshot);
            self.performance.history().finish_session(&identity);
        }
    }

    /// Stop the approval sidecar: the end of its launch, so what its start kept is dropped here
    /// and the next start of that sidecar reads the keyring again.
    pub(super) fn stop_approval_child(&mut self) -> Result<(), SupervisorError> {
        self.stop_approval_child_with(StopIntent::Forget)
    }

    /// [`Self::stop_approval_child`] for the caller that starts the same sidecar next (the
    /// watchdog's restart of a running sidecar, `/stop` of the sidecar): the kept secrets are
    /// parked in the side's slot (`ManagedModel::parked`), where that start finds them and moves
    /// them into its own launch.
    pub(super) fn stop_approval_child_for_restart(&mut self) -> Result<(), SupervisorError> {
        self.stop_approval_child_with(StopIntent::RestartFollows)
    }

    fn stop_approval_child_with(&mut self, intent: StopIntent) -> Result<(), SupervisorError> {
        let stopped_pid = self.approval.pid();
        let readiness = self.approval.readiness.take();
        if let Some(readiness) = readiness.as_ref() {
            readiness.cancel();
        }
        if let Some(child) = self.approval.child.take() {
            let pid = Pid::from(child.id());
            let started_at = Instant::now();
            let teardown = self.teardown_of(self.approval.scope());
            let (status, severity) =
                termination_status(self.host.process.terminate(child, teardown));
            if self.terminal_output {
                error_line!(
                    "[inference-brain] stopped approval pid={} elapsed_ms={} status={}",
                    pid,
                    started_at.elapsed().as_millis(),
                    status
                );
            }
            self.record_event(
                EventKind::ApprovalStopped,
                severity,
                format!("stopped approval pid={pid} status={status}"),
                EventSubject::model(self.approval.model.clone())
                    .with_pid(pid)
                    .with_duration(started_at.elapsed().as_millis()),
            );
        }
        if let Some(readiness) = readiness {
            readiness.join();
        }
        self.approval.started_at = None;
        self.approval.startup = None;
        self.approval.forget_launch();
        // The sidecar's launch is gone. A plain stop drops its secrets and what an earlier stop
        // parked; a stop that says the same sidecar starts next parks what its launch kept in the
        // side's slot, where that start takes them into its own launch, and leaves what an earlier
        // stop of the same intent parked for that same start.
        let kept = self.approval.take_kept();
        match (intent, kept) {
            (StopIntent::RestartFollows, Some(kept)) => self.approval.park_kept(kept),
            (StopIntent::RestartFollows, None) => {}
            (StopIntent::Forget, _) => self.approval.forget_kept_secrets(),
        }
        // The lease leaves the state with or without a process: the take, not the pid, is what
        // releases the power-profile hold (see `PerformanceState::retire_sidecar_lease`).
        self.performance
            .retire_sidecar_lease(stopped_pid, self.approval.scope() == Scope::Group);
        Ok(())
    }
}
