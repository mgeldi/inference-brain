//! The driver job of the one-button setup: what the service lends the chain
//! (`pairs::run_setup`), which a process other than the service runs (the desktop core).
//!
//! The chain is a composition of the service's own actions, so its job is a job of the store like
//! any other, with a thread of its own: [`ProductService::start_pair_setup`] makes the job, starts
//! the thread and settles the job the way `dispatch_pinned` settles an action's. One chain runs at a time:
//! a second request while the job of the first has not settled is refused (`SetupError::AlreadyRunning`),
//! whichever front end asks. The thread ends
//! when the chain's last part settles, or when it is cancelled (`cancel_job` sets the flag the chain
//! looks at between two looks at its sub-job). Reading one job and the model that runs are here too,
//! so that the process that drives the chain needs no whole-snapshot clone for either.

use super::actions::ActionResult;
use super::{CatalogBinding, ProductService, status_active_model};
use crate::product::ProductError;
use crate::product::archive::ToolLog;
use crate::product::jobs::JobHandle;
use crate::product::pairs::{
    PairSetupRequest, Resolved, SetupDoor, SetupError, engines_of, run_setup, validate_setup,
};
use crate::product::types::{JobId, JobSnapshot, JobStage, JobStatus, ModelDraft};
use crate::sync::LockExt;
use std::path::PathBuf;
use std::sync::Arc;

/// A driver job that is failed if its thread ends without settling it (a panic in the chain), so that the
/// job does not stay running for ever, which would shut the gate of `start_pair_setup` until the app
/// restarts.
struct Unsettled(Option<JobHandle>);

impl Unsettled {
    fn of(handle: &JobHandle) -> Self {
        Self(Some(handle.clone()))
    }

    /// The job is settled by the caller: nothing is left to fail.
    fn settled(mut self) {
        self.0 = None;
    }
}

impl Drop for Unsettled {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let error = SetupError::Failed {
                words: "the setup stopped unexpectedly".to_owned(),
            };
            handle.fail(&error.into());
        }
    }
}

impl ProductService {
    /// The job `id` as it stands now, or `None` when the store has forgotten it.
    pub(crate) fn job(&self, id: &str) -> Option<JobSnapshot> {
        self.inner.jobs.get(id)
    }

    /// The catalog key of the model the daemon serves or loads, as the cached status says.
    pub(crate) fn active_model(&self) -> Option<String> {
        let snapshot = self.inner.snapshot.lock_recover();
        status_active_model(snapshot.status.as_ref()).map(str::to_owned)
    }

    /// Whether the launch that serves loads draft layers of their own, as `/status` says it.
    pub(crate) fn active_draft_layers(&self) -> Option<bool> {
        let snapshot = self.inner.snapshot.lock_recover();
        super::active_model::status_draft_layers(snapshot.status.as_ref())
    }

    /// The candidate a request names among the shipped and the machine's own, checked for the place
    /// and the memory (context) it asks.
    pub(crate) fn resolve_pair(&self, request: &PairSetupRequest) -> Result<Resolved, SetupError> {
        let offers = self.inner.rankings.offers(&self.inner.paths.root);
        let engines = engines_of(&self.ranked_snapshot());
        validate_setup(request, &offers, &engines)
    }

    /// Registers the model file the setup found in the models folder as a row that replaces none: the
    /// key is numbered under the catalog's write lock against the effective catalog as it stands then
    /// (`hf::write_numbered`). Answers the key the row was written under, which is the one to start.
    pub(crate) fn register_found_model(
        &self,
        pin: &CatalogBinding,
        draft: &ModelDraft,
    ) -> Result<String, ProductError> {
        super::hf::write_numbered(self, pin, draft)
    }

    /// Starts the chain for `resolved` over `door`, as a job of its own, and answers its id. The job
    /// shows the three parts (`JobSnapshot::setup`); cancelling it cancels the part that runs.
    pub(crate) fn start_pair_setup(
        &self,
        door: Arc<dyn SetupDoor>,
        resolved: Resolved,
    ) -> Result<JobId, ProductError> {
        let mut running = self.inner.pair_setup.lock_recover();
        let busy = running
            .as_deref()
            .and_then(|id| self.inner.jobs.get(id))
            .is_some_and(|job| matches!(job.status, JobStatus::Queued | JobStatus::Running));
        if busy {
            return Err(SetupError::AlreadyRunning.into());
        }
        let label = format!("Set up {} with {}", resolved.label(), resolved.engine());
        let handle = self.inner.jobs.create(label.clone(), self.job_log(&label));
        let id = handle.id().to_owned();
        let spare = handle.clone();
        let service = self.clone();
        // The thread is not joined: it ends when the chain's last part settles, or when it is cancelled
        // (the job's flag). A chain that panics fails its job (`Unsettled`), so the gate above opens again.
        let spawned = std::thread::Builder::new()
            .name("ib-pair-setup".into())
            .spawn(move || {
                let unsettled = Unsettled::of(&handle);
                handle.running(JobStage::Preflight, "Preparing the setup");
                // The sub-jobs keep their own logs; this one is the setup's, created so that the path
                // the job names exists, and it says why the setup failed: the window's failure
                // sentence sends the person to the logs.
                // best effort: a setup without a log still runs
                let log = ToolLog::open(&handle).ok();
                if let Some(log) = &log {
                    log.note("Setup started");
                }
                let result = run_setup(door.as_ref(), &resolved, &handle);
                if let (Some(log), Err(error)) = (&log, &result) {
                    log.note(&format!("Setup failed: {error}"));
                }
                unsettled.settled();
                service.settle(&handle, result);
            });
        if let Err(error) = spawned {
            let error = ProductError::StartOperation(error);
            // a job whose thread could not be started must not stay queued for ever
            spare.fail(&error);
            return Err(error);
        }
        *running = Some(id.clone());
        Ok(id)
    }

    /// The log file of a job labelled `label`.
    pub(super) fn job_log(&self, label: &str) -> PathBuf {
        self.inner
            .paths
            .logs
            .join("jobs")
            .join(format!("{}.log", super::job_slug(label)))
    }

    /// Ends `handle` with the result of its action: succeeded, or failed (cancelled when the person
    /// cancelled it), with the error remembered as the service's last. The cached status is read
    /// again, because a job may have changed what the daemon serves.
    pub(super) fn settle(&self, handle: &JobHandle, result: ActionResult) {
        match result {
            Ok((value, message)) => handle.succeed(value, message),
            Err(error) => {
                self.set_error(Some(error.to_string()));
                handle.fail(&error);
            }
        }
        self.refresh_cached_status();
    }
}
