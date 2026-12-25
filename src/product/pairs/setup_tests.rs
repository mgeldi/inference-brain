//! The one-button setup over a scripted door: every transition of the state machine (the engine
//! skipped, adopted or installed; the model already here, found in the folder, another file there,
//! downloaded, downloaded without its row; the start skipped, done, refused by the memory check,
//! failed), the progress the driver job shows, the cancel of the driver reaching the sub-job, a
//! sub-job cancelled elsewhere, one that vanished, and the request's validation. The door is
//! `scripted`: no thread, no sleeping, no service.

use super::chain::{SetupDone, SetupResult, run};
use super::offer::Offer;
use super::progress::{
    FailBecause, PairSetupRequest, PartState, SetupPart, SetupProgress, SkipBecause,
};
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, plan, runtime};
use super::setup::{Resolved, SetupError, validate};
use super::shipped;
use super::synthetic::{Fixture, PREPARED_TAIL, Spec, offers_of, prepared_file};
use super::types::PlacementKind;
use super::world::EngineFact;
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{
    CatalogState, ControlAction, JobSnapshot, JobStatus, ModelSummary, ProductAction,
    RuntimeOwnership, RuntimeRegistration, RuntimeRevision,
};
use crate::product::{ProductError, ProductSnapshot};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const REPO: &str = "example-org/Tiny-GGUF";
const FILE: &str = "Example-Q4_K_M.gguf";
const BYTES: u64 = 1_000;

fn request(id: &str, context: u32, placement: PlacementKind) -> PairSetupRequest {
    PairSetupRequest {
        id: id.to_owned(),
        context,
        placement,
    }
}

/// The engines of a PC with a card, as the ranking has them: llama.cpp installs by itself.
fn engines() -> Vec<EngineFact> {
    Fixture::new(Some(24), 64).world().engines
}

/// `validate` over those engines.
fn validated(request: &PairSetupRequest, offers: &[Offer]) -> Result<Resolved, SetupError> {
    validate(request, offers, &engines())
}

/// A dense candidate whose file weighs 1000 bytes, on a card.
fn tiny(placement: PlacementKind) -> Resolved {
    let offers = offers_of(&[Spec {
        size_bytes: BYTES,
        ..Spec::new("tiny-model", REPO)
    }]);
    let mut resolved =
        validated(&request("tiny-model", 32_768, placement), &offers).expect("a valid request");
    resolved.sha256 = zeros_digest(BYTES);
    resolved
}

/// The SHA-256 of `length` zero bytes: what `put_the_file` writes.
fn zeros_digest(length: u64) -> String {
    use std::io::Read;
    crate::product::archive::digest_of(std::io::repeat(0).take(length), || false)
        .expect("a read of memory")
        .expect("not stopped")
}

/// A mixture-of-experts candidate (the shipped one) whose file weighs 1000 bytes here.
fn tiny_experts() -> Resolved {
    let shipped = shipped::candidates().to_vec();
    let mut resolved = validated(
        &request(
            "qwen3-30b-a3b-instruct-2507",
            32_768,
            PlacementKind::ExpertsInMemory,
        ),
        &shipped,
    )
    .expect("a valid request");
    resolved.size_bytes = BYTES;
    resolved.sha256 = zeros_digest(BYTES);
    resolved
}

/// The driver job of a run: a store of its own, to read the job and to cancel it.
struct Driver {
    store: JobStore,
    handle: JobHandle,
}

impl Driver {
    fn new() -> Self {
        let store = JobStore::default();
        let handle = store.create("Set up", PathBuf::from("driver.log"));
        Self { store, handle }
    }

    fn job(&self) -> JobSnapshot {
        self.store
            .snapshots()
            .into_iter()
            .find(|job| job.id == self.handle.id())
            .expect("the driver job")
    }

    fn progress(&self) -> SetupProgress {
        self.job().setup.expect("the driver shows its progress")
    }
}

struct Ran {
    result: SetupResult,
    driver: Driver,
}

fn drive(door: &Scripted, resolved: &Resolved) -> Ran {
    let driver = Driver::new();
    let result = run(door, resolved, &driver.handle);
    Ran { result, driver }
}

fn failure_words(result: SetupResult) -> String {
    result.expect_err("the setup stopped").to_string()
}

fn done_of(result: SetupResult) -> (SetupDone, String) {
    let (value, words) = result.expect("the setup ended well");
    (
        serde_json::from_value(value).expect("a typed result"),
        words,
    )
}

// --- the facts the chain finds --------------------------------------------------------------------

/// A catalog that defines the engine, registered as the product installed it.
fn with_engine(temp: &TempDir, version: &str) -> ProductSnapshot {
    let mut facts = facts(temp);
    facts
        .runtimes
        .push(runtime("llama-cpp", version, RuntimeOwnership::Managed));
    facts.catalog.toml = catalog_text(&["llama-cpp"]);
    facts
}

fn row(key: &str, artifact: &str, available: bool) -> ModelSummary {
    ModelSummary {
        key: key.to_owned(),
        display_name: key.to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: "llama-cpp".to_owned(),
        artifact: artifact.to_owned(),
        model_ref: Some(REPO.to_owned()),
        context: 8_192,
        available,
        artifact_modified_ms: None,
        file_fault: None,
        fault_detail: None,
        vision: None,
        files: Vec::new(),
        fields: Value::Null,
    }
}

fn ok() -> Value {
    json!({})
}

fn added(key: &str) -> Value {
    json!({"added": {"key": key, "name": "Example"}})
}

/// The reply of a download that adds its row, with the row in the product.
fn downloaded(key: &'static str) -> Reply {
    Reply::done(added(key)).changing(move |facts| {
        facts
            .catalog
            .models
            .push(row(key, &format!("models/{REPO}/{FILE}"), true));
    })
}

/// A file of `length` bytes where the chain looks for the model.
fn put_the_file(facts: &ProductSnapshot, length: usize) {
    let target = facts.paths.models.join(REPO).join(FILE);
    std::fs::create_dir_all(target.parent().expect("a parent")).expect("the models folder");
    std::fs::write(target, vec![0_u8; length]).expect("the file");
}

fn state(progress: &SetupProgress, part: SetupPart) -> PartState {
    match part {
        SetupPart::Engine => progress.engine.clone(),
        SetupPart::Model => progress.model.clone(),
        SetupPart::Start => progress.start.clone(),
    }
}

// --- the request ----------------------------------------------------------------------------------

#[test]
fn a_request_for_an_id_that_is_not_on_the_list_is_refused() {
    let offers = offers_of(&[Spec::new("tiny-model", REPO)]);
    let refused = validated(&request("other", 32_768, PlacementKind::Card), &offers);
    assert!(matches!(refused, Err(SetupError::UnknownPair { ref id }) if id == "other"));
}

#[test]
fn a_pair_that_is_set_up_by_hand_is_refused_whatever_the_window_says() {
    let offers = offers_of(&[Spec {
        backend: "strata",
        ..Spec::new("by-hand", "example-org/Prepared-GGUF")
    }]);
    let refused = validated(&request("by-hand", 32_768, PlacementKind::Card), &offers);
    assert!(
        matches!(refused, Err(SetupError::SetUpByHand { .. })),
        "{refused:?}"
    );
    // The refusal carries the card's own sentence, the reason included.
    let words = refused.map(|_| ()).unwrap_err().to_string();
    assert!(words.ends_with(&offers[0].summary), "{words}");
}

#[test]
fn a_prepared_pair_with_its_preparation_is_set_up_by_one_button() {
    let offers = super::check::parse("p.toml", &prepared_file(PREPARED_TAIL)).expect("valid");
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.registered = vec![(
        crate::backend_kind::BackendKind::Strata,
        "0.1.55".to_owned(),
    )];
    let asked = request("example-prepared", 32_768, PlacementKind::ExpertsInMemory);
    let resolved = validate(&asked, &offers, &fixture.world().engines).expect("one button");
    assert_eq!(resolved.size_bytes, offers[0].size_bytes.expect("a size"));
}

#[test]
fn a_memory_outside_what_the_candidate_offers_is_refused_and_the_edges_are_not() {
    let offers = offers_of(&[Spec::new("tiny-model", REPO)]);
    for (context, ok) in [
        (8_191, false),
        (8_192, true),
        (32_768, true),
        (32_769, false),
    ] {
        let checked = validated(
            &request("tiny-model", context, PlacementKind::Card),
            &offers,
        );
        assert_eq!(checked.is_ok(), ok, "{context}: {checked:?}");
    }
}

#[test]
fn experts_in_system_memory_need_a_model_that_has_experts() {
    let dense = offers_of(&[Spec::new("tiny-model", REPO)]);
    let refused = validated(
        &request("tiny-model", 32_768, PlacementKind::ExpertsInMemory),
        &dense,
    );
    assert!(
        matches!(refused, Err(SetupError::NoExperts { .. })),
        "{refused:?}"
    );

    let moe = shipped::candidates().to_vec();
    for placement in [
        PlacementKind::ExpertsInMemory,
        PlacementKind::Card,
        PlacementKind::Processor,
    ] {
        let checked = validated(
            &request("qwen3-30b-a3b-instruct-2507", 32_768, placement),
            &moe,
        );
        assert!(checked.is_ok(), "{placement:?}: {checked:?}");
    }
    for placement in [PlacementKind::Card, PlacementKind::Processor] {
        let checked = validated(&request("tiny-model", 32_768, placement), &dense);
        assert!(checked.is_ok(), "a dense model takes {placement:?}");
    }
}

// --- the engine -----------------------------------------------------------------------------------

#[test]
fn an_engine_that_is_registered_in_a_catalog_that_is_there_is_not_installed_again() {
    let temp = TempDir::new("pairs-setup-engine-skip");
    let door = Scripted::new(
        with_engine(&temp, "b11574"),
        vec![downloaded("tiny-model"), Reply::done(ok())],
    );

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    let progress = ran.driver.progress();
    assert_eq!(
        progress.engine,
        PartState::Skipped {
            because: SkipBecause::AlreadyInstalled
        }
    );
    assert_eq!(progress.engine_version.as_deref(), Some("b11574"));
    assert_eq!(door.names(), ["download_model", "control"]);
}

#[test]
fn the_managed_engine_and_the_highest_version_are_the_ones_used() {
    let temp = TempDir::new("pairs-setup-engine-pick");
    let mut product = facts(&temp);
    product.runtimes = vec![
        runtime("adopted", "b99999", RuntimeOwnership::Adopted),
        runtime("older", "b11574", RuntimeOwnership::Managed),
        runtime("newer", "b12000", RuntimeOwnership::Managed),
    ];
    product.catalog.toml = catalog_text(&["adopted", "older", "newer"]);
    let door = Scripted::new(product, vec![downloaded("tiny-model"), Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok());
    assert_eq!(
        ran.driver.progress().engine_version.as_deref(),
        Some("b12000")
    );
    let ProductAction::DownloadModel { add: Some(add), .. } = &door.queued()[0] else {
        panic!("a download that adds the row");
    };
    assert_eq!(
        add.runtime_id, "newer",
        "the row names the engine that was chosen"
    );
}

/// A managed install as the state file holds it: its source, its digest and a kept revision.
fn held_managed(id: &str, version: &str) -> RuntimeRegistration {
    RuntimeRegistration {
        source: Some(format!("archive:llama-cpp/{version}")),
        integrity: Some(format!("sha256:{}", "0".repeat(64))),
        previous: vec![RuntimeRevision {
            version: "b1".to_owned(),
            program: PathBuf::from("runtimes/llama-cpp/b1/llama-server"),
            runtime_dir: None,
            source: None,
            integrity: None,
            label: None,
        }],
        ..runtime(id, version, RuntimeOwnership::Managed)
    }
}

#[test]
fn an_engine_that_is_registered_is_asked_for_exactly_as_held_never_made_another_kind_of_engine() {
    // The catalog is gone and the engine is still registered: the chain writes the engine's block by
    // asking for its registration again, unchanged, so that a managed install stays managed.
    let temp = TempDir::new("pairs-setup-engine-adopt");
    let mut product = facts(&temp);
    let held = held_managed("llama-cpp", "b11574");
    product.runtimes = vec![held.clone()];
    product.catalog_state = CatalogState::Missing {
        path: temp.join("catalog.toml"),
    };
    let door = Scripted::new(
        product,
        vec![
            Reply::done(json!({"runtime": "llama-cpp"})).changing(|facts| {
                facts.catalog_state = CatalogState::Present;
                facts.catalog.toml = catalog_text(&["llama-cpp"]);
            }),
            downloaded("tiny-model"),
            Reply::done(ok()),
        ],
    );

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    assert_eq!(door.names(), ["adopt_runtime", "download_model", "control"]);
    let ProductAction::AdoptRuntime { registration } = &door.queued()[0] else {
        panic!("an adoption");
    };
    assert_eq!(
        serde_json::to_value(registration).expect("a registration"),
        serde_json::to_value(&held).expect("a registration"),
        "the registration as the state file holds it: ownership, source, digest and revisions"
    );
    let progress = ran.driver.progress();
    assert_eq!(progress.engine, PartState::Done);
    assert_eq!(progress.engine_version.as_deref(), Some("b11574"));
}

#[test]
fn an_engine_the_catalog_does_not_define_is_written_into_it_and_not_used_blind() {
    // A runtime of the state file is not an engine of this catalog until the catalog has its block; a row
    // on it would be refused only after the download. The managed one comes first, then the highest version.
    let temp = TempDir::new("pairs-setup-engine-block");
    let mut product = facts(&temp);
    let newer = held_managed("llama-cpp-b12000", "b12000");
    product.runtimes = vec![
        runtime("llama-cpp-b99999", "b99999", RuntimeOwnership::Adopted),
        held_managed("llama-cpp-b11574", "b11574"),
        newer.clone(),
    ];
    let door = Scripted::new(
        product,
        vec![
            Reply::done(json!({"runtime": "llama-cpp-b12000"})).changing(|facts| {
                facts.catalog.toml = catalog_text(&["llama-cpp-b12000"]);
            }),
            downloaded("tiny-model"),
            Reply::done(ok()),
        ],
    );

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    let ProductAction::AdoptRuntime { registration } = &door.queued()[0] else {
        panic!("the block is written first");
    };
    assert_eq!(registration.id, newer.id);
    assert_eq!(registration.ownership, RuntimeOwnership::Managed);
    let ProductAction::DownloadModel { add: Some(add), .. } = &door.queued()[1] else {
        panic!("a download that adds the row");
    };
    assert_eq!(add.runtime_id, "llama-cpp-b12000");
}

#[test]
fn an_engine_of_the_configuration_is_used_as_it_is_with_no_block_to_write() {
    let temp = TempDir::new("pairs-setup-engine-configured");
    let mut product = facts(&temp);
    product.runtimes = vec![runtime("llama-cpp", "b1", RuntimeOwnership::Configured)];
    // the block is in the overlay or the user catalog, which the shared text does not show
    let door = Scripted::new(product, vec![downloaded("tiny-model"), Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    assert_eq!(
        door.names(),
        ["download_model", "control"],
        "nothing adopted, nothing installed"
    );
}

fn installing(version: &'static str) -> Vec<Reply> {
    vec![
        Reply::done(plan(version)),
        Reply::slow(
            &[(10, 100)],
            json!({"runtime": "llama-cpp", "version": version, "program": "x"}),
        )
        .changing(move |facts| {
            facts
                .runtimes
                .push(runtime("llama-cpp", version, RuntimeOwnership::Managed));
        }),
    ]
}

#[test]
fn an_engine_that_is_not_there_is_found_planned_and_installed() {
    let temp = TempDir::new("pairs-setup-engine-install");
    let mut replies = installing("b11574");
    replies.extend([downloaded("tiny-model"), Reply::done(ok())]);
    let door = Scripted::new(facts(&temp), replies);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    assert_eq!(
        door.names(),
        [
            "find_install_plan",
            "install_runtime",
            "download_model",
            "control"
        ]
    );
    let ProductAction::FindInstallPlan { backend, variant } = &door.queued()[0] else {
        panic!("the plan is looked up first");
    };
    assert_eq!((backend.as_str(), variant), ("llama-cpp", &None));
    let ProductAction::InstallRuntime { plan, runtime } = &door.queued()[1] else {
        panic!("then installed");
    };
    assert_eq!(
        runtime, &None,
        "the setup installs the plan under its own id"
    );
    assert_eq!(
        plan.version, "b11574",
        "the plan that was found is the plan that is installed"
    );
    let progress = ran.driver.progress();
    assert_eq!(progress.engine, PartState::Done);
    assert_eq!(progress.engine_version.as_deref(), Some("b11574"));
}

#[test]
fn an_engine_that_cannot_be_planned_installed_or_read_stops_the_chain_with_the_jobs_words() {
    let cases: Vec<(Vec<Reply>, &str)> = vec![
        (
            vec![Reply::fails("no recipe for this PC")],
            "no recipe for this PC",
        ),
        (
            vec![
                Reply::done(plan("b1")),
                Reply::fails("the checksum differs"),
            ],
            "the checksum differs",
        ),
        (
            vec![Reply::done(json!({"not": "a plan"}))],
            "the answer of the job could not be read",
        ),
        (
            vec![Reply::Refuse("the catalog moved".into())],
            "the catalog moved",
        ),
    ];
    for (replies, words) in cases {
        let temp = TempDir::new("pairs-setup-engine-fail");
        let door = Scripted::new(facts(&temp), replies);

        let ran = drive(&door, &tiny(PlacementKind::Card));

        assert_eq!(failure_words(ran.result), words);
        let progress = ran.driver.progress();
        assert_eq!(
            progress.engine,
            PartState::Failed {
                because: FailBecause::Install
            }
        );
        assert_eq!(
            progress.model,
            PartState::Waiting,
            "the model waits: {words}"
        );
        assert_eq!(progress.start, PartState::Waiting);
        assert!(
            door.names().len() <= 2,
            "nothing runs after a failed engine"
        );
    }
}

#[test]
fn a_cancel_that_arrives_while_a_part_finishes_queues_nothing_for_the_next_one() {
    let temp = TempDir::new("pairs-setup-cancel-queue");
    let driver = Driver::new();
    let (store, id) = (driver.store.clone(), driver.handle.id().to_owned());
    // the plan is found; by then the driver has been cancelled, so the install is not queued
    let found = Reply::done(plan("b1")).changing(move |_| {
        store.cancel(&id).expect("the driver can be cancelled");
    });
    let door = Scripted::new(facts(&temp), vec![found]);

    let result = run(&door, &tiny(PlacementKind::Card), &driver.handle);

    assert!(result.expect_err("cancelled").is_cancelled());
    assert_eq!(
        door.names(),
        ["find_install_plan"],
        "no install was started for nothing"
    );
    assert_eq!(driver.progress().engine, PartState::Cancelled);
}

#[test]
fn the_bytes_of_a_part_that_ended_are_not_shown_as_the_next_parts() {
    let temp = TempDir::new("pairs-setup-stale-bytes");
    // the engine installs with bytes; the model is a file that was found (no job), the start is skipped
    let mut product = facts(&temp);
    product.catalog.toml = catalog_text(&["llama-cpp"]);
    put_the_file(&product, 1_000);
    let door = Scripted::new(product, installing("b11574")).serving_model("something-else");

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    let job = ran.driver.job();
    assert_eq!(
        (job.downloaded_bytes, job.total_bytes, job.progress),
        (0, None, None)
    );
}

#[test]
fn a_pair_whose_engine_the_product_cannot_install_is_refused_as_the_list_would_have_it() {
    use crate::product::InstallRoute;
    let offers = offers_of(&[Spec::new("tiny-model", REPO)]);
    let request = request("tiny-model", 32_768, PlacementKind::Card);
    let guided = |installed: Option<&str>| {
        let mut engines = engines();
        for engine in &mut engines {
            engine.rank.route = InstallRoute::Guided {
                layer: "WSL2".to_owned(),
            };
            engine.installed = installed.map(str::to_owned);
        }
        engines
    };

    let refused = validate(&request, &offers, &guided(None));
    assert!(
        matches!(refused, Err(SetupError::SetUpByHand { .. })),
        "{refused:?}"
    );
    // an engine that is there is used whatever its route says
    assert!(validate(&request, &offers, &guided(Some("b1"))).is_ok());
}

// --- the model ------------------------------------------------------------------------------------

#[test]
fn a_model_that_is_in_the_catalog_and_available_is_not_downloaded() {
    let temp = TempDir::new("pairs-setup-model-here");
    let mut product = with_engine(&temp, "b1");
    product
        .catalog
        .models
        .push(row("mine", &format!("/m/{FILE}"), true));
    let door = Scripted::new(product, vec![Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    let (done, _) = done_of(ran.result);
    assert_eq!(done.model_key, "mine", "the key of the row that was there");
    let progress = ran.driver.progress();
    assert_eq!(
        progress.model,
        PartState::Skipped {
            because: SkipBecause::AlreadyHere
        }
    );
    assert_eq!(progress.model_key.as_deref(), Some("mine"));
    assert_eq!(door.names(), ["control"], "only the start was queued");
}

#[test]
fn a_row_that_is_not_available_does_not_count_as_the_model_being_here() {
    let temp = TempDir::new("pairs-setup-model-gone");
    let mut product = with_engine(&temp, "b1");
    product
        .catalog
        .models
        .push(row("mine", &format!("/m/{FILE}"), false));
    let door = Scripted::new(product, vec![downloaded("tiny-model-2"), Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert_eq!(done_of(ran.result).0.model_key, "tiny-model-2");
    assert_eq!(door.names(), ["download_model", "control"]);
}

/// The model the chain asked to start, from the `control` action it queued last.
fn started(door: &Scripted) -> String {
    let Some(ProductAction::Control {
        command: ControlAction::StartModel { model, .. },
    }) = door.queued().last().cloned()
    else {
        panic!("the last action is a start");
    };
    model
}

#[test]
fn a_whole_file_in_the_models_folder_is_registered_without_a_download() {
    let temp = TempDir::new("pairs-setup-model-found");
    let product = with_engine(&temp, "b1");
    put_the_file(&product, 1_000);
    let door = Scripted::new(product, vec![Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Processor));

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    assert_eq!(
        door.names(),
        ["control"],
        "a registration is not a job: no download, no action"
    );
    let [draft] = door.registered().try_into().expect("one registration");
    assert_eq!(
        draft.key, "tiny-model",
        "the key the pair asks for; the door numbers it"
    );
    assert_eq!(draft.runtime_id, "llama-cpp");
    assert_eq!(draft.model_ref.as_deref(), Some(REPO));
    assert_eq!(draft.context, 32_768);
    assert!(draft.artifact.ends_with(format!("{REPO}/{FILE}")));
    assert_eq!(
        draft.fields,
        json!({"profile": {"placement": {"gpu_layers": 0}}})
    );
    let progress = ran.driver.progress();
    assert_eq!(
        progress.model,
        PartState::Skipped {
            because: SkipBecause::FoundInModelsFolder
        }
    );
    assert_eq!(progress.model_key.as_deref(), Some("tiny-model"));
    assert_eq!(started(&door), "tiny-model");
}

#[test]
fn a_registration_never_replaces_a_row_that_has_the_key_and_the_chain_starts_the_row_it_wrote() {
    let temp = TempDir::new("pairs-setup-model-key");
    let mut product = with_engine(&temp, "b1");
    put_the_file(&product, 1_000);
    for key in ["tiny-model", "tiny-model-2"] {
        product.catalog.models.push(row(key, "/m/other.gguf", true));
    }
    let door = Scripted::new(product, vec![Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert_eq!(done_of(ran.result).0.model_key, "tiny-model-3");
    assert_eq!(
        started(&door),
        "tiny-model-3",
        "the row it wrote, not the id of the pair"
    );
}

#[test]
fn a_row_of_the_user_catalog_with_the_key_of_the_pair_is_not_shadowed_and_not_started() {
    // The shared file the facts show has no such row; the user catalog (or an alias, or a served id)
    // does, and the daemon would load that row under the key. The write counts it, and numbers the key.
    let temp = TempDir::new("pairs-setup-model-user-row");
    let product = with_engine(&temp, "b1");
    put_the_file(&product, 1_000);
    let door = Scripted::new(product, vec![Reply::done(ok())]).with_names_taken(&["tiny-model"]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    let (done, _) = done_of(ran.result);
    assert_eq!(done.model_key, "tiny-model-2");
    assert_eq!(
        started(&door),
        "tiny-model-2",
        "the person's own model is not the one that is started"
    );
}

#[test]
fn a_row_that_another_writer_adds_between_the_look_and_the_write_is_not_replaced() {
    // The chain looked at the catalog (no row of the key), and by the time of its write a row is there
    // (another window's registration, say): the write sees it, and the chain takes the next key.
    let temp = TempDir::new("pairs-setup-model-race");
    let product = with_engine(&temp, "b1");
    put_the_file(&product, 1_000);
    let door = Scripted::new(product, vec![Reply::done(ok())])
        .with_names_taken(&["tiny-model", "tiny-model-2"]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert_eq!(done_of(ran.result).0.model_key, "tiny-model-3");
    assert_eq!(started(&door), "tiny-model-3");
}

#[test]
fn a_file_that_was_found_and_cannot_be_added_says_so_and_not_that_it_was_downloaded() {
    let temp = TempDir::new("pairs-setup-model-found-refused");
    let product = with_engine(&temp, "b1");
    put_the_file(&product, 1_000);
    let door = Scripted::new(product, Vec::new()).refusing_registration("the catalog moved");

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert_eq!(failure_words(ran.result), "the catalog moved");
    assert_eq!(
        ran.driver.progress().model,
        PartState::Failed {
            because: FailBecause::AddFound
        },
        "a cause of its own: the window words a found file, not a download"
    );
    assert!(door.queued().is_empty());
}

#[test]
fn a_file_of_the_name_with_another_size_stops_the_part_and_nothing_is_queued() {
    let temp = TempDir::new("pairs-setup-model-other");
    let product = with_engine(&temp, "b1");
    put_the_file(&product, 999);
    let door = Scripted::new(product, Vec::new());

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(failure_words(ran.result).contains("not this model"));
    let progress = ran.driver.progress();
    assert_eq!(
        progress.model,
        PartState::Failed {
            because: FailBecause::OtherFileThere
        }
    );
    assert_eq!(progress.start, PartState::Waiting);
    assert!(door.queued().is_empty(), "no download, no registration");
}

#[test]
fn a_file_of_the_right_size_with_another_digest_stops_the_part_and_is_left_alone() {
    let temp = TempDir::new("pairs-setup-model-digest");
    let product = with_engine(&temp, "b1");
    let target = product.paths.models.join(REPO).join(FILE);
    std::fs::create_dir_all(target.parent().expect("a parent")).expect("the models folder");
    std::fs::write(&target, vec![1_u8; 1_000]).expect("the file");
    let door = Scripted::new(product, Vec::new());

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(failure_words(ran.result).contains("not this model"));
    let because = FailBecause::OtherFileThere;
    assert_eq!(ran.driver.progress().model, PartState::Failed { because });
    assert!(door.queued().is_empty(), "no download, no registration");
    assert_eq!(std::fs::read(&target).expect("kept"), vec![1_u8; 1_000]);
}

#[test]
fn a_download_adds_its_row_with_the_place_the_pair_runs_in() {
    let cases = [
        (PlacementKind::Card, json!({})),
        (
            PlacementKind::Processor,
            json!({"profile": {"placement": {"gpu_layers": 0}}}),
        ),
    ];
    for (placement, fields) in cases {
        let temp = TempDir::new("pairs-setup-model-download");
        let door = Scripted::new(
            with_engine(&temp, "b1"),
            vec![downloaded("tiny-model"), Reply::done(ok())],
        );

        let ran = drive(&door, &tiny(placement));

        assert!(ran.result.is_ok(), "{:?}", ran.result);
        let ProductAction::DownloadModel {
            repo,
            file,
            expected_sha256,
            add: Some(add),
            parts: _,
        } = &door.queued()[0]
        else {
            panic!("a download that adds the row");
        };
        assert_eq!((repo.as_str(), file.as_str()), (REPO, FILE));
        assert_eq!(expected_sha256.len(), 64);
        assert_eq!(add.key, "tiny-model");
        assert_eq!(add.display_name, "Example tiny-model");
        assert_eq!(add.backend, "llama-cpp");
        assert_eq!(add.runtime_id, "llama-cpp");
        assert_eq!(add.context, 32_768);
        assert_eq!(add.fields, fields, "{placement:?}");
        assert!(
            add.fields.pointer("/profile/prefill_chunk").is_none()
                && add.fields.get("args").is_none(),
            "the prompt batch belongs to the experts placement alone: {placement:?}"
        );
        assert_eq!(ran.driver.progress().model, PartState::Done);
    }
}

#[test]
fn the_experts_of_a_large_model_are_asked_to_stay_in_system_memory() {
    let temp = TempDir::new("pairs-setup-model-experts");
    let door = Scripted::new(
        with_engine(&temp, "b1"),
        vec![downloaded("qwen3-30b-a3b-instruct-2507"), Reply::done(ok())],
    );

    let ran = drive(&door, &tiny_experts());

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    let ProductAction::DownloadModel { add: Some(add), .. } = &door.queued()[0] else {
        panic!("a download that adds the row");
    };
    // The row of the experts placement states the prompt batch with the placement: the typed
    // profile's `prefill_chunk` is the logical batch (`-b`), and the physical one (`-ub`), which
    // the profile has no field for, is the row's argument.
    assert_eq!(
        add.fields,
        json!({
            "profile": {
                "placement": {"moe_experts_in_ram": "all"},
                "prefill_chunk": 2_048,
            },
            "args": ["-ub", "2048"],
        })
    );
}

#[test]
fn a_found_experts_file_is_registered_with_the_placement_and_the_batch() {
    // The other door to the same row: a whole file in the models folder is registered without a
    // download, and its fields are the same ones.
    let resolved = tiny_experts();
    let temp = TempDir::new("pairs-setup-model-experts-found");
    let product = with_engine(&temp, "b1");
    let target = product
        .paths
        .models
        .join(&resolved.offer.repo)
        .join(&resolved.offer.file);
    std::fs::create_dir_all(target.parent().expect("a parent")).expect("the models folder");
    let length = usize::try_from(BYTES).expect("a file the tests can write");
    std::fs::write(&target, vec![0_u8; length]).expect("the file");
    let door = Scripted::new(product, vec![Reply::done(ok())]);

    let ran = drive(&door, &resolved);

    assert!(ran.result.is_ok(), "{:?}", ran.result);
    let [draft] = door.registered().try_into().expect("one registration");
    assert_eq!(
        draft.fields,
        json!({
            "profile": {
                "placement": {"moe_experts_in_ram": "all"},
                "prefill_chunk": 2_048,
            },
            "args": ["-ub", "2048"],
        })
    );
    assert_eq!(
        ran.driver.progress().model,
        PartState::Skipped {
            because: SkipBecause::FoundInModelsFolder
        }
    );
}

#[test]
fn the_progress_of_a_download_is_mirrored_into_the_driver_job() {
    let temp = TempDir::new("pairs-setup-mirror");
    let door = Scripted::new(
        with_engine(&temp, "b1"),
        vec![
            Reply::slow(&[(100, 1_000), (600, 1_000)], added("tiny-model")),
            Reply::done(ok()),
        ],
    );
    let driver = Driver::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (store, id, kept) = (
        driver.store.clone(),
        driver.handle.id().to_owned(),
        Arc::clone(&seen),
    );
    door.on_pause(Box::new(move |_| {
        let job = store
            .snapshots()
            .into_iter()
            .find(|job| job.id == id)
            .expect("the driver");
        kept.lock_recover().push((
            job.downloaded_bytes,
            job.total_bytes,
            job.status,
            job.message,
        ));
    }));

    let result = run(&door, &tiny(PlacementKind::Card), &driver.handle);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        *seen.lock_recover(),
        [
            (
                100,
                Some(1_000),
                JobStatus::Running,
                "downloading".to_owned()
            ),
            (
                600,
                Some(1_000),
                JobStatus::Running,
                "downloading".to_owned()
            ),
        ],
        "the bytes and the words are the sub-job's; the status is the driver's own"
    );
}

#[test]
fn a_download_that_fails_or_adds_no_row_stops_the_part_with_its_words() {
    let cases = [
        (
            Reply::fails("huggingface.co answered 503 (Service Unavailable)"),
            "huggingface.co answered 503 (Service Unavailable)",
            FailBecause::Download,
        ),
        (
            Reply::done(json!({"add_error": "the catalog moved while the file came down"})),
            "the catalog moved while the file came down",
            FailBecause::AddRow,
        ),
        (
            Reply::done(json!({"path": "x"})),
            "the model was not added",
            FailBecause::AddRow,
        ),
    ];
    for (reply, words, because) in cases {
        let temp = TempDir::new("pairs-setup-model-fail");
        let door = Scripted::new(with_engine(&temp, "b1"), vec![reply]);

        let ran = drive(&door, &tiny(PlacementKind::Card));

        assert_eq!(failure_words(ran.result), words);
        let progress = ran.driver.progress();
        assert_eq!(progress.model, PartState::Failed { because });
        assert_eq!(
            progress.engine,
            PartState::Skipped {
                because: SkipBecause::AlreadyInstalled
            }
        );
        assert_eq!(progress.start, PartState::Waiting);
        assert_eq!(door.names(), ["download_model"]);
    }
}

#[test]
fn a_catalog_of_the_older_format_stops_a_pair_that_needs_a_profile_before_anything_is_downloaded() {
    let older = |temp: &TempDir| {
        let mut product = with_engine(temp, "b1");
        product.catalog.toml =
            "[settings]\ndefault_model = \"x\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\n"
                .to_owned();
        product
    };
    for placement in [PlacementKind::Processor, PlacementKind::ExpertsInMemory] {
        let temp = TempDir::new("pairs-setup-older-catalog");
        let door = Scripted::new(older(&temp), Vec::new());
        let resolved = if placement == PlacementKind::Processor {
            tiny(placement)
        } else {
            tiny_experts()
        };

        let ran = drive(&door, &resolved);

        assert!(
            failure_words(ran.result).contains("schema 1"),
            "{placement:?}"
        );
        assert_eq!(
            ran.driver.progress().model,
            PartState::Failed {
                because: FailBecause::OldCatalog
            }
        );
        assert!(
            door.queued().is_empty(),
            "nothing was downloaded: {placement:?}"
        );
    }
}

#[test]
fn a_catalog_that_can_hold_the_place_lets_every_pair_through() {
    let cases = [
        // a file with no version is schema 1; a pair that fits the card writes no profile
        (
            "[backends.llama-cpp]\nkind = \"llama-cpp\"\n",
            PlacementKind::Card,
        ),
        // schema 2 takes any place
        (
            "schema = 2\n[backends.llama-cpp]\nkind = \"llama-cpp\"\n",
            PlacementKind::Processor,
        ),
        // a catalog whose schema cannot be read is left to the write
        ("this is not toml = = =", PlacementKind::Processor),
    ];
    for (text, placement) in cases {
        let temp = TempDir::new("pairs-setup-catalog-schema");
        let mut product = with_engine(&temp, "b1");
        product.catalog.toml = text.to_owned();
        let door = Scripted::new(product, vec![downloaded("tiny-model"), Reply::done(ok())]);

        let ran = drive(&door, &tiny(placement));

        assert!(
            ran.result.is_ok(),
            "{text:?} {placement:?}: {:?}",
            ran.result
        );
    }
    // a catalog that is not there is made as schema 2, by the adoption of the engine that was recorded
    let temp = TempDir::new("pairs-setup-catalog-missing");
    let mut product = with_engine(&temp, "b1");
    product.catalog_state = CatalogState::Missing {
        path: temp.join("catalog.toml"),
    };
    product.catalog.toml = String::new();
    let adopted = Reply::done(json!({"runtime": "llama-cpp"})).changing(|facts| {
        facts.catalog_state = CatalogState::Present;
        facts.catalog.toml = "schema = 2\n".to_owned();
    });
    let door = Scripted::new(
        product,
        vec![adopted, downloaded("tiny-model"), Reply::done(ok())],
    );
    let ran = drive(&door, &tiny(PlacementKind::Processor));
    assert!(ran.result.is_ok(), "{:?}", ran.result);
}

// --- the start ------------------------------------------------------------------------------------

fn here(temp: &TempDir) -> ProductSnapshot {
    let mut product = with_engine(temp, "b1");
    product
        .catalog
        .models
        .push(row("mine", &format!("/m/{FILE}"), true));
    product
}

#[test]
fn the_model_is_started_with_the_balanced_preset_and_no_override() {
    let temp = TempDir::new("pairs-setup-start");
    let door = Scripted::new(here(&temp), vec![Reply::done(ok())]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    let (done, words) = done_of(ran.result);
    assert_eq!(
        done,
        SetupDone {
            pair: "tiny-model".into(),
            model_key: "mine".into(),
            started: true
        }
    );
    assert!(words.contains("set up and was asked to start"), "{words}");
    let ProductAction::Control { command } = &door.queued()[0] else {
        panic!("a control action");
    };
    assert!(matches!(
        command,
        ControlAction::StartModel { model, preset, port: None, override_preflight: false }
            if model == "mine" && preset == "balanced"
    ));
    assert_eq!(ran.driver.progress().start, PartState::Done);
}

#[test]
fn another_model_that_runs_is_left_running_and_the_chain_still_succeeds() {
    let temp = TempDir::new("pairs-setup-another");
    let door = Scripted::new(here(&temp), Vec::new()).serving_model("something-else");

    let ran = drive(&door, &tiny(PlacementKind::Card));

    let (done, words) = done_of(ran.result);
    assert!(!done.started);
    assert!(words.contains("another model is running"), "{words}");
    assert_eq!(
        ran.driver.progress().start,
        PartState::Skipped {
            because: SkipBecause::AnotherModelRuns
        }
    );
    assert!(
        door.queued().is_empty(),
        "nothing was switched under the person"
    );
}

#[test]
fn a_model_that_already_serves_is_not_started_again() {
    let temp = TempDir::new("pairs-setup-serving");
    let door = Scripted::new(here(&temp), Vec::new()).serving_model("mine");

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(done_of(ran.result).0.started);
    assert_eq!(ran.driver.progress().start, PartState::Done);
    assert!(door.queued().is_empty());
}

#[test]
fn a_start_the_memory_check_refuses_is_told_apart_from_one_that_fails() {
    let refusal = json!({
        "ok": false,
        "error": "model mine cannot fit: its weights alone are 9 MiB",
        "error_code": "preflight_blocked",
        "preflight_facts": {"model": "mine"}
    });
    let cases = [
        (
            Reply::fails_with(
                "model mine cannot fit: its weights alone are 9 MiB",
                refusal,
            ),
            FailBecause::MemoryCheck,
        ),
        (
            Reply::fails_with("no such file", json!({"error_code": "other"})),
            FailBecause::Start,
        ),
        (
            Reply::fails("the daemon did not answer"),
            FailBecause::Start,
        ),
        (Reply::Refuse("no daemon".into()), FailBecause::Start),
    ];
    for (reply, because) in cases {
        let temp = TempDir::new("pairs-setup-start-fail");
        let door = Scripted::new(here(&temp), vec![reply]);

        let ran = drive(&door, &tiny(PlacementKind::Card));

        assert!(ran.result.is_err());
        let progress = ran.driver.progress();
        assert_eq!(progress.start, PartState::Failed { because });
        assert_eq!(
            progress.model,
            PartState::Skipped {
                because: SkipBecause::AlreadyHere
            },
            "what is done stays done"
        );
    }
}

// --- waiting and cancelling -----------------------------------------------------------------------

#[test]
fn a_cancel_of_the_driver_reaches_the_sub_job_and_ends_the_chain_cancelled_at_that_part() {
    let temp = TempDir::new("pairs-setup-cancel");
    let door = Scripted::new(with_engine(&temp, "b1"), vec![Reply::hangs()]);
    let driver = Driver::new();
    let (store, id) = (driver.store.clone(), driver.handle.id().to_owned());
    door.on_pause(Box::new(move |pauses| {
        if pauses == 2 {
            store.cancel(&id).expect("the driver can be cancelled");
        }
    }));

    let result = run(&door, &tiny(PlacementKind::Card), &driver.handle);

    let error = result.expect_err("cancelled");
    assert!(error.is_cancelled(), "{error}");
    assert_eq!(
        door.cancelled(),
        ["scripted-1"],
        "the sub-job was asked once"
    );
    let progress = driver.progress();
    assert_eq!(progress.model, PartState::Cancelled);
    assert_eq!(progress.start, PartState::Waiting);
    assert_eq!(progress.now, SetupPart::Model);
}

#[test]
fn a_sub_job_cancelled_elsewhere_ends_the_chain_cancelled() {
    let temp = TempDir::new("pairs-setup-cancel-elsewhere");
    let door = Scripted::new(with_engine(&temp, "b1"), vec![Reply::cancelled()]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert!(ran.result.expect_err("cancelled").is_cancelled());
    assert_eq!(ran.driver.progress().model, PartState::Cancelled);
    assert!(door.cancelled().is_empty(), "the driver was not cancelled");
}

#[test]
fn a_cancel_before_a_part_begins_ends_the_chain_at_that_part_and_queues_nothing() {
    let temp = TempDir::new("pairs-setup-cancel-between");
    let door = Scripted::new(with_engine(&temp, "b1"), Vec::new());
    let driver = Driver::new();
    driver.store.cancel(driver.handle.id()).expect("cancelled");

    let result = run(&door, &tiny(PlacementKind::Card), &driver.handle);

    assert!(result.expect_err("cancelled").is_cancelled());
    assert_eq!(driver.progress().engine, PartState::Cancelled);
    assert!(door.queued().is_empty());
}

#[test]
fn a_sub_job_the_store_forgot_fails_the_part() {
    let temp = TempDir::new("pairs-setup-gone");
    let door = Scripted::new(with_engine(&temp, "b1"), vec![Reply::vanishes()]);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    assert_eq!(failure_words(ran.result), "the job is gone");
    assert_eq!(
        ran.driver.progress().model,
        PartState::Failed {
            because: FailBecause::Download
        }
    );
}

#[test]
fn every_transition_is_shown_in_the_driver_job() {
    let temp = TempDir::new("pairs-setup-shown");
    let mut replies = installing("b11574");
    replies.extend([downloaded("tiny-model"), Reply::done(ok())]);
    let door = Scripted::new(facts(&temp), replies);

    let ran = drive(&door, &tiny(PlacementKind::Card));

    let progress = ran.driver.progress();
    assert_eq!(
        progress,
        SetupProgress {
            pair: "tiny-model".into(),
            label: "Example tiny-model".into(),
            now: SetupPart::Start,
            engine: PartState::Done,
            model: PartState::Done,
            start: PartState::Done,
            model_key: Some("tiny-model".into()),
            engine_version: Some("b11574".into()),
            optional_failed: None,
            vision_failed: None,
        }
    );
    for part in [SetupPart::Engine, SetupPart::Model, SetupPart::Start] {
        assert_eq!(state(&progress, part), PartState::Done);
    }
}

// --- the row that is written loads ----------------------------------------------------------------

#[test]
fn the_rows_the_chain_asks_for_load_with_the_profile_they_carry() {
    use crate::config::Config;
    use crate::config::schema_v2::{ExpertsInRam, GpuLayers};
    use crate::product::catalog::{empty_catalog, upsert_model, upsert_runtime};
    use crate::product::types::ModelDraft;

    let cases = [
        (tiny_experts(), true),
        (tiny(PlacementKind::Processor), false),
    ];
    for (resolved, experts) in cases {
        let temp = TempDir::new("pairs-setup-loads");
        let product = with_engine(&temp, "b1");
        let door = Scripted::new(product, vec![downloaded("row"), Reply::done(ok())]);
        let ran = drive(&door, &resolved);
        assert!(ran.result.is_ok(), "{:?}", ran.result);
        let ProductAction::DownloadModel { add: Some(add), .. } = &door.queued()[0] else {
            panic!("a download that adds the row");
        };
        let file = temp.write("models/row.gguf", "GGUF");
        let mut text = empty_catalog(&temp.join("models"));
        text = upsert_runtime(&text, &runtime_of(&temp)).expect("the engine block");
        let draft = ModelDraft {
            key: "row".into(),
            display_name: add.display_name.clone(),
            backend: add.backend.clone(),
            runtime_id: "llama-cpp".into(),
            artifact: file,
            model_ref: None,
            context: add.context,
            fields: add.fields.clone(),
        };
        text = upsert_model(&text, &draft).expect("the row");
        let path = temp.write("inference-brain.models.toml", &text);

        let config = Config::load(&path).unwrap_or_else(|error| panic!("{error}\n{text}"));

        let Some(model) = config.model("row") else {
            panic!("the row the chain asked for is in the catalog: {text}");
        };
        let profile = model.profile.as_ref().expect("the row carries a profile");
        let placement = profile
            .placement
            .as_ref()
            .unwrap_or_else(|| panic!("the row carries a placement: {text}"));
        if experts {
            assert_eq!(
                placement.moe_experts_in_ram,
                Some(ExpertsInRam::All),
                "{text}"
            );
            assert_eq!(
                profile.prefill_chunk,
                Some(2_048),
                "the experts row states the batch that reads a prompt about 3× faster: {text}"
            );
            assert_eq!(
                model.args,
                ["-ub", "2048"],
                "…and the physical side of it, which the typed profile has no field for: {text}"
            );
        } else {
            assert_eq!(placement.gpu_layers, Some(GpuLayers::Count(0)), "{text}");
            assert_eq!(profile.prefill_chunk, None, "no batch: {text}");
            assert!(model.args.is_empty(), "and no argument: {text}");
        }
    }
}

fn runtime_of(temp: &TempDir) -> crate::product::types::RuntimeRegistration {
    let mut registered = runtime("llama-cpp", "b1", RuntimeOwnership::Managed);
    registered.program = temp.join("runtimes/llama-cpp/b1/llama-server");
    registered.runtime_dir = Some(temp.join("runtimes/llama-cpp/b1"));
    registered
}

/// The kind of error a chain that stops hands the job (a `ProductError`, with the part's words).
#[test]
fn a_failure_of_the_chain_is_a_product_error_with_the_words_of_the_part() {
    let error: ProductError = SetupError::Failed {
        words: "no room".into(),
    }
    .into();
    assert_eq!(error.to_string(), "no room");
    assert!(!error.is_cancelled());
}

#[test]
fn setup_checks_the_runtime_build_before_downloading_new_weights() {
    let temp = TempDir::new("pair-engine-minimum");
    let mut resolved = tiny(PlacementKind::Card);
    resolved.offer.min_engine_version = Some("b12977".to_owned());
    for (installed, action) in [
        ("b12774", "find_install_plan"),
        ("unknown", "find_install_plan"),
        ("b12977", "download_model"),
    ] {
        let door = Scripted::new(
            with_engine(&temp, installed),
            vec![Reply::fails("stop at the first job")],
        );
        assert!(drive(&door, &resolved).result.is_err());
        assert_eq!(door.names(), [action], "{installed}");
    }
}
