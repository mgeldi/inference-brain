//! The setup of a model folder, from the request to the chain, on a loopback hub: the plan is made
//! in the driver job, a folder that fails it fails the job with the code the window words and puts
//! nothing in the catalog, a plan that holds starts the chain at the engine, one setup runs at a
//! time, and a cancel stops it. The offer the chain takes the plan for is `pairs::folder_offer`'s
//! (`folder_offer_tests`); the doors here are recording ones.

use super::fake_hub_tests::{COMMIT, Fixture};
use super::folder_synthetic_tests::{MODEL, REPO, Synthetic};
use crate::product::pairs::{FolderSetupRequest, SetupDoor, SetupError};
use crate::product::types::{
    JobId, JobSnapshot, JobStage, JobStatus, ModelDraft, ProductAction, ProductSnapshot,
};
use crate::product::{PartState, ProductError};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// A door that records what the chain queues and answers it as a script says.
struct Recording {
    facts: ProductSnapshot,
    /// What a queued part does: it is refused, or it runs until it is cancelled.
    hangs: bool,
    cancelled: AtomicBool,
    queued: Mutex<Vec<ProductAction>>,
}

impl Recording {
    fn refusing(facts: ProductSnapshot) -> Arc<Self> {
        Arc::new(Self {
            facts,
            hangs: false,
            cancelled: AtomicBool::new(false),
            queued: Mutex::new(Vec::new()),
        })
    }

    fn hanging(facts: ProductSnapshot) -> Arc<Self> {
        Arc::new(Self {
            facts,
            hangs: true,
            cancelled: AtomicBool::new(false),
            queued: Mutex::new(Vec::new()),
        })
    }

    fn queued(&self) -> Vec<ProductAction> {
        self.queued.lock_recover().clone()
    }
}

impl SetupDoor for Recording {
    fn queue(&self, action: ProductAction) -> Result<JobId, SetupError> {
        self.queued.lock_recover().push(action);
        if self.hangs {
            return Ok("sub-1".to_owned());
        }
        Err(SetupError::Refused {
            words: "the door refuses".to_owned(),
        })
    }
    fn register(&self, _draft: &ModelDraft) -> Result<String, SetupError> {
        Err(SetupError::AlreadyRunning)
    }
    fn job(&self, id: &str) -> Option<JobSnapshot> {
        let status = if self.cancelled.load(Ordering::SeqCst) {
            JobStatus::Cancelled
        } else {
            JobStatus::Running
        };
        Some(JobSnapshot {
            id: id.to_owned(),
            label: "scripted".to_owned(),
            stage: JobStage::Downloading,
            status,
            progress: None,
            downloaded_bytes: 0,
            total_bytes: None,
            message: "working".to_owned(),
            log_path: std::path::PathBuf::new(),
            error: None,
            result: None,
            setup: None,
        })
    }
    fn cancel(&self, _id: &str) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    fn facts(&self) -> ProductSnapshot {
        self.facts.clone()
    }
    fn serving(&self) -> Option<String> {
        None
    }
    fn serving_draft_layers(&self) -> Option<bool> {
        None
    }
    fn pause(&self) {
        std::thread::yield_now();
    }
}

fn request() -> FolderSetupRequest {
    FolderSetupRequest {
        repo: REPO.to_owned(),
        revision: COMMIT.to_owned(),
    }
}

fn ended(fixture: &Fixture, id: &str) -> JobSnapshot {
    wait_until("the setup job ends", PATIENCE, || {
        fixture
            .service
            .job(id)
            .is_some_and(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running))
    });
    fixture.service.job(id).expect("the job")
}

#[test]
fn a_plan_that_holds_starts_the_chain_at_the_engine_and_the_log_names_what_was_left_out() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(64 << 30);
    let door = Recording::refusing(fixture.service.snapshot());

    let id = fixture
        .service
        .start_folder_setup(door.clone(), &request())
        .expect("the setup is started");
    let job = ended(&fixture, &id);

    // The engine is the first part, and it is asked for first: `FindInstallPlan` of Edge0.
    let queued = door.queued();
    assert!(
        matches!(queued.first(), Some(ProductAction::FindInstallPlan { backend, .. }) if backend == "edge0"),
        "{queued:?}"
    );
    assert_eq!(
        queued.len(),
        1,
        "the door refused it, so nothing more was asked"
    );
    let setup = job.setup.expect("the job shows the chain");
    assert_eq!(
        setup.pair, "edge0-test-nvfp4",
        "the key is the repository's name"
    );
    assert_eq!(setup.label, "Edge0-Test-NVFP4");
    assert!(
        matches!(setup.engine, PartState::Failed { .. }),
        "{:?}",
        setup.engine
    );
    assert_eq!(job.status, JobStatus::Failed);

    let log = std::fs::read_to_string(&job.log_path).expect("the setup's log");
    assert!(
        log.contains(&format!(
            "Folder {REPO} at commit {COMMIT}: 17 files of the model {MODEL}"
        )),
        "{log}"
    );
    assert!(
        log.contains("Left out of the download: .gitattributes, LICENSE, README.md,"),
        "{log}"
    );
}

#[test]
fn a_folder_the_plan_refuses_fails_the_job_with_its_code_and_adds_nothing() {
    let folder = Synthetic::nvfp4("edge0-999b-q3k");
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(64 << 30);
    let door = Recording::refusing(fixture.service.snapshot());
    let rows = fixture.service.snapshot().catalog.models.len();

    let id = fixture
        .service
        .start_folder_setup(door.clone(), &request())
        .expect("the setup is started");
    let job = ended(&fixture, &id);

    assert_eq!(job.status, JobStatus::Failed);
    let result = job.result.expect("a refusal names its code");
    assert_eq!(result["error_code"], "folder_model_unknown");
    assert_eq!(result["name"], "edge0-999b-q3k");
    assert!(
        door.queued().is_empty(),
        "the chain never began: no engine, no file"
    );
    assert!(job.setup.is_none(), "no part ran");
    assert_eq!(fixture.service.snapshot().catalog.models.len(), rows);
    assert!(
        !fixture.service.inner.paths.models.join("Edge0").exists(),
        "nothing was downloaded"
    );
}

#[test]
fn a_second_setup_is_refused_while_one_runs_and_a_cancel_ends_the_first_cancelled() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(64 << 30);
    let door = Recording::hanging(fixture.service.snapshot());

    let first = fixture
        .service
        .start_folder_setup(door.clone(), &request())
        .expect("the setup is started");
    wait_until("the chain asks for its first part", PATIENCE, || {
        !door.queued().is_empty()
    });

    let again = fixture.service.start_folder_setup(door.clone(), &request());
    assert!(
        matches!(
            again,
            Err(ProductError::PairSetup(SetupError::AlreadyRunning))
        ),
        "{again:?}"
    );

    fixture
        .service
        .cancel_job(&first)
        .expect("the job is cancelled");
    let job = ended(&fixture, &first);
    assert_eq!(job.status, JobStatus::Cancelled);
    assert_eq!(door.queued().len(), 1, "nothing was asked after the cancel");
    // the gate is open again; the next setup is waited for, so that its thread writes nothing
    // into the fixture's folder after the test has removed it
    let next = fixture
        .service
        .start_folder_setup(Recording::refusing(fixture.service.snapshot()), &request())
        .expect("the next setup may begin");
    ended(&fixture, &next);
}

#[test]
fn a_request_that_is_no_commit_makes_no_job() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(64 << 30);
    let door = Recording::refusing(fixture.service.snapshot());
    let before = fixture.service.snapshot().jobs.len();

    let refused = fixture.service.start_folder_setup(
        door,
        &FolderSetupRequest {
            repo: REPO.to_owned(),
            revision: "main".to_owned(),
        },
    );

    assert!(refused.is_err());
    assert_eq!(
        fixture.service.snapshot().jobs.len(),
        before,
        "no job was made"
    );
}
