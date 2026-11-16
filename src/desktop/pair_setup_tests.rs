//! The recommended setup through the doors of the desktop core: the chain's actions are
//! the window's own, so the engine adopted again makes the starter catalog on a first run, the
//! start brings the idle daemon up by itself, one chain runs at a time, and a cancel of the driver
//! job reaches the sub-job that runs. The candidate is the machine's own (`<data root>/pairs`), a
//! model of four bytes whose file is already in the models folder, so nothing is downloaded and no
//! engine is installed; the daemon is a bash script and a fake socket (`daemon_fixture_tests`).
//! The chain over a scripted door, with every transition, is `product::pairs::setup_tests`.

use super::core::DesktopCore;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Gate, Harness, RecordingSink, quick_paces, status_naming_catalog,
};
use super::error::DesktopError;
use super::first_run_tests::{adopt_a_program, catalog_reading_daemon, succeeded};
use super::pair_setup::CoreDoor;
use crate::product::{
    FailBecause, JobId, JobSnapshot, JobStatus, ModelDraft, PairSetupRequest, PartState,
    PlacementKind, ProductAction, ProductSnapshot, SetupDoor, SetupError, SetupProgress,
    SkipBecause,
};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_until};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A candidate of the machine's own whose file weighs four bytes.
const CANDIDATE: &str = r#"schema = 1

[[candidate]]
id = "tiny-model"
label = "Tiny model"
summary = "An invented model for the tests."
summary_de = "Ein erfundenes Modell für die Tests."
backend = "llama-cpp"
quality = "good"
purposes = ["general"]
context = 32768
min_context = 8192

[candidate.model]
repo = "example-org/Tiny-GGUF"
file = "Tiny-Q4_K_M.gguf"
quant = "Q4_K_M"
licence = "apache-2.0"
size_bytes = 4
sha256 = "b83633aa785344791618f2fddf131b010ea04912a60430760b070bad293f65bd"

[candidate.header]
context_length = 40960
block_count = 36
head_count = 32
head_count_kv = 8
key_length = 128
value_length = 128
dense_bytes = 4
"#;

pub(super) fn request() -> PairSetupRequest {
    PairSetupRequest {
        id: "tiny-model".to_owned(),
        context: 32_768,
        placement: PlacementKind::Card,
    }
}

/// The candidate file, and the model file it names where the chain looks for it.
fn put_the_candidate_and_its_file(harness: &Harness) {
    let pairs = harness.data_root.join("pairs");
    std::fs::create_dir_all(&pairs).expect("the pairs directory");
    std::fs::write(pairs.join("tiny.toml"), CANDIDATE).expect("the candidate");
    let folder = harness.data_root.join("models/example-org/Tiny-GGUF");
    std::fs::create_dir_all(&folder).expect("the model folder");
    std::fs::write(folder.join("Tiny-Q4_K_M.gguf"), b"GGUF").expect("the model file");
}

fn job_of(core: &DesktopCore, id: &JobId) -> JobSnapshot {
    core.product_snapshot()
        .jobs
        .into_iter()
        .find(|job| &job.id == id)
        .expect("the job is in the snapshot")
}

fn progress_of(core: &DesktopCore, id: &JobId) -> SetupProgress {
    job_of(core, id)
        .setup
        .expect("the driver shows its progress")
}

pub(super) fn settled(core: &DesktopCore, id: &JobId) -> bool {
    !matches!(
        job_of(core, id).status,
        JobStatus::Queued | JobStatus::Running
    )
}

#[test]
fn a_first_run_adopts_the_engine_again_into_the_starter_catalog_and_the_start_brings_the_daemon_up()
{
    let harness = Harness::new("pair-setup-first-run");
    harness.remove_catalog();
    // the engine is recorded by an earlier setup, then the catalog goes: the state a person is in
    // after a catalog that was deleted, with the engine still registered
    let sink = RecordingSink::shared();
    let options = harness.spawning(catalog_reading_daemon(&harness));
    let core = harness
        .start_at(options, quick_paces(), &sink)
        .expect("a first run starts without a catalog");
    let adopt = core.dispatch(adopt_a_program(&harness)).expect("adopted");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    core.force_quit();
    drop(core);
    harness.remove_catalog();
    put_the_candidate_and_its_file(&harness);
    let options = harness.spawning(catalog_reading_daemon(&harness));
    let core = Arc::new(
        harness
            .start_at(options, quick_paces(), &RecordingSink::shared())
            .expect("the next launch finds no catalog"),
    );
    assert!(
        matches!(
            core.product_snapshot().catalog_state,
            crate::product::CatalogState::Missing { .. }
        ),
        "the engine is recorded and the catalog is not there"
    );
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));

    // the processor, so that the row carries the typed profile the starter catalog has to hold
    let on_the_processor = PairSetupRequest {
        placement: PlacementKind::Processor,
        ..request()
    };
    let id = core
        .set_up_pair(&on_the_processor)
        .expect("the setup is started");

    wait_until("the setup ends", PATIENCE, || settled(&core, &id));
    let job = job_of(&core, &id);
    assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    let progress = progress_of(&core, &id);
    assert_eq!(
        progress.engine,
        PartState::Done,
        "the adoption made the catalog"
    );
    assert_eq!(progress.engine_version.as_deref(), Some("1.0"));
    assert_eq!(
        progress.model,
        PartState::Skipped {
            because: SkipBecause::FoundInModelsFolder
        }
    );
    assert_eq!(progress.model_key.as_deref(), Some("tiny-model"));
    assert_eq!(progress.start, PartState::Done);
    let catalog = std::fs::read_to_string(harness.catalog_path()).expect("the starter catalog");
    assert!(
        catalog.contains("schema = 2") && catalog.contains("tiny-model"),
        "{catalog}"
    );
    assert!(
        catalog.contains("gpu_layers = 0"),
        "the row says the model runs on the processor: {catalog}"
    );
    assert!(
        harness.daemon_spawned(),
        "the start brought the idle daemon up"
    );
    let (keeper, done) = binder.join().expect("the fake is bound");
    core.force_quit();
    drop(done);
    keeper.join().expect("the keeper ends");
}

/// The status of a daemon that names the catalog and serves no model: its process is stopped. The
/// default status has `first-model` running, and the chain leaves a start alone while another model
/// runs (`SkipBecause::AnotherModelRuns`).
fn status_without_a_model(catalog: &Path) -> String {
    let mut status: serde_json::Value =
        serde_json::from_str(&status_naming_catalog(catalog)).expect("the fake's status");
    status["state"] = "stopped".into();
    status["model"] = serde_json::Value::Null;
    status.to_string()
}

/// A core attached to a daemon that holds every `POST` until the gate opens, with a registered
/// engine and the candidate with its file: a chain that reaches the start waits there.
pub(super) fn core_with_a_held_start(harness: &Harness) -> (Arc<DesktopCore>, FakeDaemon, Gate) {
    put_the_candidate_and_its_file(harness);
    let gate = Gate::closed();
    let fake = FakeDaemon::serving(
        harness,
        Answers {
            post_gate: Some(gate.clone()),
            ..Answers::with_status(status_without_a_model(&harness.catalog_path()))
        },
    );
    let sink = RecordingSink::shared();
    let core = Arc::new(
        harness
            .start_at(harness.options(), quick_paces(), &sink)
            .expect("the core attaches"),
    );
    let adopt = core.dispatch(adopt_a_program(harness)).expect("adopted");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    (core, fake, gate)
}

#[test]
fn one_setup_runs_at_a_time_and_the_second_is_refused_in_words() {
    let harness = Harness::new("pair-setup-gate");
    let (core, _fake, gate) = core_with_a_held_start(&harness);

    let first = core.set_up_pair(&request()).expect("the first is started");
    wait_until("the start reaches the daemon", PATIENCE, || {
        gate.entered() == 1
    });
    let refused = core.set_up_pair(&request());

    match refused {
        Err(DesktopError::Refused { action, reason }) => {
            assert_eq!(action, "setup_pair");
            assert_eq!(reason, "a setup is already running");
        }
        other => panic!("a second chain is refused: {other:?}"),
    }
    assert!(!settled(&core, &first), "the first still runs");
    gate.open();
    wait_until("the first ends", PATIENCE, || settled(&core, &first));
    // once it has ended, the next one may begin
    let again = core
        .set_up_pair(&request())
        .expect("a setup after the first");
    wait_until("the next ends", PATIENCE, || settled(&core, &again));
    core.force_quit();
}

/// The door of the core that remembers which jobs it was asked to stop.
struct Recording {
    inner: CoreDoor,
    cancelled: Mutex<Vec<String>>,
}

impl SetupDoor for Recording {
    fn queue(&self, action: ProductAction) -> Result<JobId, SetupError> {
        self.inner.queue(action)
    }
    fn register(&self, draft: &ModelDraft) -> Result<String, SetupError> {
        self.inner.register(draft)
    }
    fn job(&self, id: &str) -> Option<JobSnapshot> {
        self.inner.job(id)
    }
    fn cancel(&self, id: &str) {
        self.cancelled.lock_recover().push(id.to_owned());
        self.inner.cancel(id);
    }
    fn facts(&self) -> ProductSnapshot {
        self.inner.facts()
    }
    fn serving(&self) -> Option<String> {
        self.inner.serving()
    }
    fn serving_draft_layers(&self) -> Option<bool> {
        self.inner.serving_draft_layers()
    }
    fn pause(&self) {
        self.inner.pause();
    }
}

#[test]
fn cancelling_the_driver_job_reaches_the_sub_job_that_runs() {
    let harness = Harness::new("pair-setup-cancel");
    let (core, _fake, gate) = core_with_a_held_start(&harness);
    let service = core.service();
    let resolved = service.resolve_pair(&request()).expect("a valid request");
    let door = Arc::new(Recording {
        inner: CoreDoor::of(&core, service),
        cancelled: Mutex::new(Vec::new()),
    });
    let id = service
        .start_pair_setup(Arc::clone(&door) as Arc<dyn SetupDoor>, resolved)
        .expect("the chain is started");
    wait_until("the start reaches the daemon", PATIENCE, || {
        gate.entered() == 1
    });
    let start = core
        .product_snapshot()
        .jobs
        .into_iter()
        .find(|job| job.label.starts_with("Control"))
        .expect("the start is a job of its own");

    core.cancel_job(&id).expect("the driver job is cancelled");

    wait_until("the sub-job is asked to stop", PATIENCE, || {
        !door.cancelled.lock_recover().is_empty()
    });
    assert_eq!(
        *door.cancelled.lock_recover(),
        std::slice::from_ref(&start.id),
        "once, and the sub-job that runs"
    );
    gate.open();
    wait_until("the driver job ends", PATIENCE, || settled(&core, &id));
    core.force_quit();
}

#[test]
fn a_request_for_a_pair_that_is_not_on_the_list_queues_nothing() {
    let harness = Harness::new("pair-setup-unknown");
    let (core, _fake, _gate) = core_with_a_held_start(&harness);
    let before = core.product_snapshot().jobs.len();

    let refused = core.set_up_pair(&PairSetupRequest {
        id: "not-a-pair".to_owned(),
        ..request()
    });

    assert!(
        matches!(refused, Err(DesktopError::Product { .. })),
        "{refused:?}"
    );
    assert_eq!(
        core.product_snapshot().jobs.len(),
        before,
        "nothing was queued"
    );
    core.force_quit();
}

#[test]
fn a_part_that_fails_is_shown_with_its_cause_and_the_words_of_the_job() {
    let harness = Harness::new("pair-setup-fail");
    put_the_candidate_and_its_file(&harness);
    // a file of the name with another size
    std::fs::write(
        harness
            .data_root
            .join("models/example-org/Tiny-GGUF/Tiny-Q4_K_M.gguf"),
        b"GGUF-and-more",
    )
    .expect("a longer file");
    let _fake = FakeDaemon::serving(&harness, Answers::naming(&harness.catalog_path()));
    let core = Arc::new(
        harness
            .start_at(harness.options(), quick_paces(), &RecordingSink::shared())
            .expect("the core attaches"),
    );
    let adopt = core.dispatch(adopt_a_program(&harness)).expect("adopted");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });

    let id = core.set_up_pair(&request()).expect("the setup is started");

    wait_until("the setup ends", PATIENCE, || settled(&core, &id));
    let job = job_of(&core, &id);
    assert_eq!(job.status, JobStatus::Failed);
    let progress = progress_of(&core, &id);
    assert_eq!(
        progress.model,
        PartState::Failed {
            because: FailBecause::OtherFileThere
        }
    );
    assert_eq!(progress.start, PartState::Waiting);
    assert!(
        job.error
            .as_deref()
            .is_some_and(|words| words.contains("not this model")),
        "{:?}",
        job.error
    );
    core.force_quit();
}
