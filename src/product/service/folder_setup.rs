//! The setup of a model folder from the Hugging Face tab: the plan of the folder (`hf::folder_plan`)
//! made in the job's own thread, then the setup chain of the one-button pair over it
//! (`pairs::run_setup`), so that the engine, every file with its digest, the row and the start need
//! no code of their own.
//!
//! Start at [`ProductService::start_folder_setup`]. The request is the repository and the commit
//! the tab listed; it is checked for its shape before a job is made, and everything else (the
//! commit has moved, the licence, the room, the files) is the plan's, which runs inside the job so
//! that the window shows it run and a cancel stops it. The one-at-a-time gate is the pair setup's
//! (`driver`): a folder and a pair never run together.

use super::ProductService;
use super::driver::Settled;
use super::hf::folder_plan::{self, FolderPlan};
use super::hf::{HfError, Hub};
use crate::backend_kind::BackendKind;
use crate::product::ProductError;
use crate::product::archive::ToolLog;
use crate::product::jobs::JobHandle;
use crate::product::pairs::{FolderSetupRequest, SetupDoor, resolved_for, shipped_folder};
use crate::product::types::JobId;
use std::sync::Arc;

/// How many left-out names the setup's log lists; the job's result lists them all.
const NAMED_LEFT_OUT: usize = 20;

impl ProductService {
    /// Starts the setup of the folder `request` names over `door`, as a job of its own, and
    /// answers its id. A request that is no repository and no commit is refused here; a setup that
    /// already runs is refused (`SetupError::AlreadyRunning`).
    pub(crate) fn start_folder_setup(
        &self,
        door: Arc<dyn SetupDoor>,
        request: &FolderSetupRequest,
    ) -> Result<JobId, ProductError> {
        folder_plan::accept(request)?;
        let request = request.clone();
        let label = format!(
            "Set up {} with {}",
            request.repo,
            BackendKind::Edge0.as_str()
        );
        let service = self.clone();
        self.start_setup(door, &label, move |job, log| {
            service.resolve_folder(&request, job, log)
        })
    }

    /// What the folder is set up as: the plan, then the offer the chain takes it for.
    fn resolve_folder(
        &self,
        request: &FolderSetupRequest,
        job: &JobHandle,
        log: Option<&ToolLog>,
    ) -> Result<Settled, ProductError> {
        let hub = Hub::open(&self.inner.keyring, &self.inner.hf_endpoint)?.for_job(job);
        let plan = folder_plan::plan(&hub, &self.inner.paths, request, job)?;
        if let Some(log) = log {
            note_plan(log, &plan);
        }
        let resolved = resolved_for(
            &plan.repo,
            &plan.licence,
            &plan.files,
            shipped_folder(&plan.repo),
        )
        .ok_or_else(|| HfError::FolderIncomplete {
            repo: plan.repo.clone(),
            file: "experts.bin".to_owned(),
        })?;
        Ok(Settled {
            resolved,
            left_out: plan.left_out,
        })
    }
}

/// What the plan found, in the setup's log: the commit, the files and what was left out.
fn note_plan(log: &ToolLog, plan: &FolderPlan) {
    log.note(&format!(
        "Folder {} at commit {}: {} files of the model {} are checked",
        plan.repo,
        plan.revision,
        plan.files.len(),
        plan.model_name
    ));
    if plan.left_out.is_empty() {
        return;
    }
    let named: Vec<&str> = plan
        .left_out
        .iter()
        .take(NAMED_LEFT_OUT)
        .map(String::as_str)
        .collect();
    let more = plan.left_out.len().saturating_sub(named.len());
    let tail = if more == 0 {
        String::new()
    } else {
        format!(" and {more} more")
    };
    log.note(&format!(
        "Left out of the download: {}{tail}",
        named.join(", ")
    ));
}
