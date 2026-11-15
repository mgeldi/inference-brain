//! The driver job of the one-button setup (`driver`): a chain that panics ends its job failed, so the gate
//! that allows one setup at a time opens again and the window is not left waiting on a job nobody runs.

use super::*;
use crate::product::pairs::{PairSetupRequest, SetupDoor, SetupError};
use crate::product::types::{
    JobId, JobSnapshot, JobStatus, ModelDraft, ProductAction, ProductSnapshot,
};
use crate::product::{PlacementKind, ProductPaths};
use crate::testkit::{PATIENCE, TempDir, wait_until};

/// A door whose first look at the facts panics, as a chain that has a bug does.
struct Panicking;

impl SetupDoor for Panicking {
    fn queue(&self, _action: ProductAction) -> Result<JobId, SetupError> {
        Err(SetupError::AlreadyRunning)
    }
    fn register(&self, _draft: &ModelDraft) -> Result<String, SetupError> {
        Err(SetupError::AlreadyRunning)
    }
    fn job(&self, _id: &str) -> Option<JobSnapshot> {
        None
    }
    fn cancel(&self, _id: &str) {}
    fn facts(&self) -> ProductSnapshot {
        panic!("a chain with a bug");
    }
    fn serving(&self) -> Option<String> {
        None
    }
    fn serving_draft_layers(&self) -> Option<bool> {
        None
    }
    fn pause(&self) {}
}

fn service_in(temp: &TempDir) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    ProductService::open(paths, "unused-control-binary".into()).expect("a service")
}

fn request() -> PairSetupRequest {
    PairSetupRequest {
        id: "qwen3-4b".to_owned(),
        context: 8_192,
        placement: PlacementKind::Card,
    }
}

#[test]
fn the_log_a_setup_job_names_exists_once_the_setup_has_begun() {
    let temp = TempDir::new("driver-log");
    let service = service_in(&temp);
    let resolved = service.resolve_pair(&request()).expect("a shipped pair");

    let id = service
        .start_pair_setup(Arc::new(Panicking), resolved)
        .expect("the chain is started");

    wait_until("the job ends", PATIENCE, || {
        service
            .job(&id)
            .is_some_and(|job| job.status == JobStatus::Failed)
    });
    let log = service.job(&id).expect("the job").log_path;
    assert!(log.starts_with(temp.join("app")), "{log:?}");
    assert_eq!(
        std::fs::read_to_string(&log).expect("the log exists"),
        "== Setup started
"
    );
}

/// A door that reads this service's facts and refuses every job it is asked to queue, as a setup
/// whose download cannot start does.
struct Refusing(ProductSnapshot);

impl SetupDoor for Refusing {
    fn queue(&self, _action: ProductAction) -> Result<JobId, SetupError> {
        Err(SetupError::AlreadyRunning)
    }
    fn register(&self, _draft: &ModelDraft) -> Result<String, SetupError> {
        Err(SetupError::AlreadyRunning)
    }
    fn job(&self, _id: &str) -> Option<JobSnapshot> {
        None
    }
    fn cancel(&self, _id: &str) {}
    fn facts(&self) -> ProductSnapshot {
        self.0.clone()
    }
    fn serving(&self) -> Option<String> {
        None
    }
    fn serving_draft_layers(&self) -> Option<bool> {
        None
    }
    fn pause(&self) {}
}

#[test]
fn the_log_of_a_setup_that_fails_says_why() {
    // The window says "Details stehen in den Logs"; the log said only that the setup had started.
    let temp = TempDir::new("driver-log-failed");
    let service = service_in(&temp);
    let resolved = service.resolve_pair(&request()).expect("a shipped pair");

    let id = service
        .start_pair_setup(Arc::new(Refusing(service.snapshot())), resolved)
        .expect("the chain is started");

    wait_until("the job ends", PATIENCE, || {
        service
            .job(&id)
            .is_some_and(|job| job.status == JobStatus::Failed)
    });
    let job = service.job(&id).expect("the job");
    let error = job.error.expect("a failed job names its error");
    let log = std::fs::read_to_string(&job.log_path).expect("the log exists");
    assert!(log.starts_with("== Setup started\n"), "{log}");
    assert!(log.contains(&format!("Setup failed: {error}")), "{log}");
}

#[test]
fn a_chain_that_panics_fails_its_job_and_the_next_setup_may_begin() {
    let temp = TempDir::new("driver-panic");
    let service = service_in(&temp);
    let resolved = service
        .resolve_pair(&request())
        .expect("a shipped pair is one the product can set up");

    let first = service
        .start_pair_setup(Arc::new(Panicking), resolved.clone())
        .expect("the chain is started");

    wait_until("the job of the chain that panicked ends", PATIENCE, || {
        service
            .job(&first)
            .is_some_and(|job| job.status == JobStatus::Failed)
    });
    let job = service.job(&first).expect("the job");
    assert_eq!(job.error.as_deref(), Some("the setup stopped unexpectedly"));
    let second = service
        .start_pair_setup(Arc::new(Panicking), resolved)
        .expect("the gate is open again, not shut until the app restarts");
    // The second chain writes its log too: it ends before the folder goes.
    wait_until("the job of the second chain ends", PATIENCE, || {
        service
            .job(&second)
            .is_some_and(|job| job.status == JobStatus::Failed)
    });
}
