//! The recommended setup from the desktop's side: the door the chain runs through. The chain
//! itself, its state machine and its parts are `product::pairs::run_setup`, and its job and its one-at-a-time
//! rule are the service's (`ProductService::start_pair_setup`); this module only lends the chain the process
//! it runs in.
//!
//! **The chain runs in the shell, not in the window.** [`CoreDoor`] queues each part through
//! [`DesktopCore::dispatch`], so that a part passes the doors a window's own action passes: the
//! allow-list, `ensure_daemon` for the start, the catalog door and the starter catalog an install or
//! an adoption makes on a first run. The reads (the job, the facts, the model that serves) go to the
//! product service directly. The door holds the core **weakly**: a chain that held it would keep the
//! core, and so the daemon it owns, alive past the quit that is waiting for them; a core that is gone
//! fails the part with words.
//!
//! **One chain at a time.** A second request while the first has not ended is refused in words. The
//! window disables the button for as long as a driver job runs, so the refusal is for a second window or a
//! second press that raced the first.
//!
//! **A model folder** of the Hugging Face tab runs the same chain (`start_folder`): the service makes
//! the plan of the folder in the driver job and the offer the chain takes it for
//! (`ProductService::start_folder_setup`); this module lends the chain the same door.

use super::core::DesktopCore;
use super::error::DesktopError;
use crate::product::{
    FolderSetupRequest, JobId, JobSnapshot, ModelDraft, PairSetupRequest, ProductAction,
    ProductError, ProductService, ProductSnapshot, SetupDoor, SetupError,
};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How long the chain waits between two looks at the part that runs. A quarter of a second keeps the
/// bar of a download moving without a busy loop; the product snapshot the window reads moves at its
/// own, slower pace.
pub(crate) const SETUP_POLL: Duration = Duration::from_millis(250);

/// The process the chain runs in: its actions go through the core, its reads through the service.
pub(super) struct CoreDoor {
    core: Weak<DesktopCore>,
    service: ProductService,
}

impl CoreDoor {
    /// The door over `core`, held weakly, and its `service`.
    pub(super) fn of(core: &Arc<DesktopCore>, service: &ProductService) -> Self {
        Self {
            core: Arc::downgrade(core),
            service: service.clone(),
        }
    }
}

impl SetupDoor for CoreDoor {
    fn queue(&self, action: ProductAction) -> Result<JobId, SetupError> {
        let Some(core) = self.core.upgrade() else {
            return Err(SetupError::Refused {
                words: "the app is closing".to_owned(),
            });
        };
        core.dispatch(action).map_err(|error| SetupError::Refused {
            words: error.to_string(),
        })
    }

    fn register(&self, draft: &ModelDraft) -> Result<String, SetupError> {
        let Some(core) = self.core.upgrade() else {
            return Err(SetupError::Refused {
                words: "the app is closing".to_owned(),
            });
        };
        core.register_found_model(draft)
            .map_err(|error| SetupError::Refused {
                words: error.to_string(),
            })
    }

    fn job(&self, id: &str) -> Option<JobSnapshot> {
        self.service.job(id)
    }

    fn cancel(&self, id: &str) {
        // best effort: a job that has finished is the answer, and the chain looks at it next
        let _ = self.service.cancel_job(id);
    }

    fn facts(&self) -> ProductSnapshot {
        self.service.snapshot()
    }

    fn serving(&self) -> Option<String> {
        self.service.active_model()
    }

    fn serving_draft_layers(&self) -> Option<bool> {
        self.service.active_draft_layers()
    }

    fn pause(&self) {
        std::thread::sleep(SETUP_POLL);
    }
}

/// Starts the chain for `request` unless one runs, and answers the id of its driver job. The request
/// is checked against the candidate it names (an unknown id, a pair set up by hand, a memory outside
/// what the candidate offers, experts on a model with none) before anything is queued.
pub(crate) fn start(
    core: &Arc<DesktopCore>,
    service: &ProductService,
    request: &PairSetupRequest,
) -> Result<JobId, DesktopError> {
    fn refused(source: impl std::error::Error + Send + Sync + 'static) -> DesktopError {
        DesktopError::Product {
            source: DesktopError::cause(source),
        }
    }
    let resolved = service.resolve_pair(request).map_err(refused)?;
    let door = Arc::new(CoreDoor::of(core, service));
    let id = match service.start_pair_setup(door, resolved) {
        Ok(id) => id,
        Err(ProductError::PairSetup(SetupError::AlreadyRunning)) => {
            return Err(DesktopError::Refused {
                action: "setup_pair",
                reason: "a setup is already running",
            });
        }
        Err(other) => return Err(refused(other)),
    };
    core.poll_now();
    Ok(id)
}

/// Starts the setup of the model folder `request` names, unless a setup runs, and answers the id of
/// its driver job. The request is only checked for its shape here (a repository and a commit); the
/// plan (the commit has not moved, the licence, the files and their digests, the room) runs in the
/// job, so the window sees it and a cancel stops it. The chain after it is the pair setup's.
pub(crate) fn start_folder(
    core: &Arc<DesktopCore>,
    service: &ProductService,
    request: &FolderSetupRequest,
) -> Result<JobId, DesktopError> {
    let door = Arc::new(CoreDoor::of(core, service));
    let id = match service.start_folder_setup(door, request) {
        Ok(id) => id,
        Err(ProductError::PairSetup(SetupError::AlreadyRunning)) => {
            return Err(DesktopError::Refused {
                action: "setup_model_folder",
                reason: "a setup is already running",
            });
        }
        Err(other) => {
            return Err(DesktopError::Product {
                source: DesktopError::cause(other),
            });
        }
    };
    core.poll_now();
    Ok(id)
}
