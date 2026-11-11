//! The model part for a candidate that prepares, over a scripted door: the order of the actions
//! (every file, then the preparation, then the row), the row's own arguments, a failed preparation
//! and the retry after it, and a cancel during the preparation. The candidate is invented.

use super::chain::{SetupResult, run};
use super::check;
use super::progress::{FailBecause, PairSetupRequest, PartState, SetupPart, SetupProgress};
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, runtime};
use super::setup::{Resolved, validate};
use super::synthetic::{Fixture, PREPARED_TAIL, prepared_file};
use super::types::PlacementKind;
use crate::backend_kind::BackendKind;
use crate::product::ProductSnapshot;
use crate::product::jobs::JobStore;
use crate::product::types::{ProductAction, RuntimeOwnership};
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;

const REPO: &str = "example-org/Example-Prepared-GGUF";
const FILE: &str = "Example-Q4_K_M.gguf";

/// The candidate with an extra file the downloader takes, whose model file weighs 1000 bytes here.
fn prepared() -> Resolved {
    let text = prepared_file(PREPARED_TAIL).replace("draft.bin", "draft.gguf");
    let offers = check::parse("p.toml", &text).expect("valid");
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let asked = PairSetupRequest {
        id: "example-prepared".to_owned(),
        context: 32_768,
        placement: PlacementKind::ExpertsInMemory,
    };
    let mut resolved = validate(&asked, &offers, &fixture.world().engines).expect("one button");
    resolved.size_bytes = 1_000;
    resolved
}

/// A PC whose engine is there, so that the chain begins at the model.
fn with_engine(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    let mut engine = runtime("strata", "0.1.55", RuntimeOwnership::Managed);
    engine.backend = "strata".to_owned();
    facts.runtimes.push(engine);
    facts.catalog.toml = catalog_text(&["strata"]);
    facts
}

/// The files of the model where the downloads would put them.
fn put_files(facts: &ProductSnapshot, names: &[&str]) {
    let folder = facts.paths.models.join(REPO);
    std::fs::create_dir_all(&folder).expect("the models folder");
    for name in names {
        std::fs::write(folder.join(name), vec![0_u8; 1_000]).expect("a file");
    }
}

/// The replies of the two downloads, then those of `rest`.
fn replies(rest: Vec<Reply>) -> Vec<Reply> {
    let mut all = vec![Reply::done(json!({})), Reply::done(json!({}))];
    all.extend(rest);
    all
}

/// The setup run once; its result and the progress its driver job showed.
fn drive(door: &Scripted, resolved: &Resolved) -> (SetupResult, SetupProgress) {
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let result = run(door, resolved, &handle);
    (result, progress_of(&store))
}

fn progress_of(store: &JobStore) -> SetupProgress {
    store
        .snapshots()
        .into_iter()
        .find_map(|job| job.setup)
        .expect("the driver shows its progress")
}

#[test]
fn every_file_is_downloaded_without_a_row_then_prepared_then_registered_with_its_arguments() {
    let temp = TempDir::new("pairs-chain-prepared-order");
    let rest = vec![Reply::done(json!({})), Reply::done(json!({}))];
    let door = Scripted::new(with_engine(&temp), replies(rest));
    let resolved = prepared();

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        door.names(),
        [
            "download_model",
            "download_model",
            "prepare_model",
            "control"
        ]
    );
    let queued = door.queued();
    let fetched = |action: &ProductAction| match action {
        ProductAction::DownloadModel {
            file,
            expected_sha256,
            add,
            ..
        } => (file.clone(), expected_sha256.clone(), add.is_none()),
        other => panic!("a download, not {other:?}"),
    };
    let (main, extra) = (fetched(&queued[0]), fetched(&queued[1]));
    assert_eq!((main.0.as_str(), main.2), (FILE, true));
    assert_eq!((extra.0.as_str(), extra.2), ("draft.gguf", true));
    assert_eq!(
        extra.1, resolved.offer.extra[0].sha256,
        "the extra file's own digest"
    );
    assert!(
        matches!(&queued[2], ProductAction::PrepareModel { pair, runtime }
            if pair == "example-prepared" && runtime == "strata")
    );
    let drafts = door.registered();
    assert_eq!(drafts.len(), 1);
    let args = drafts[0].fields["args"].as_array().expect("arguments");
    let model = drafts[0].artifact.display().to_string();
    assert_eq!(
        args[..2],
        [json!("-ub"), json!("2048")],
        "the place comes first"
    );
    assert_eq!(
        args[2..],
        [json!("--model"), json!(model)],
        "then the candidate's own"
    );
    assert_eq!(progress.model, PartState::Done);
}

#[test]
fn a_failed_preparation_registers_nothing_and_a_retry_goes_on_at_the_preparation() {
    let temp = TempDir::new("pairs-chain-prepared-retry");
    let door = Scripted::new(
        with_engine(&temp),
        replies(vec![Reply::fails("step 1 failed")]),
    );

    let (result, progress) = drive(&door, &prepared());

    let words = result.expect_err("the preparation failed").to_string();
    assert!(words.contains("step 1 failed"), "{words}");
    let because = FailBecause::Prepare;
    assert_eq!(progress.model, PartState::Failed { because });
    assert!(door.registered().is_empty());
    assert!(
        !door.names().contains(&"control".to_owned()),
        "nothing was started"
    );

    // the files are here now; the second press prepares again and registers
    let facts = with_engine(&temp);
    put_files(&facts, &[FILE, "draft.gguf"]);
    let both = vec![Reply::done(json!({})), Reply::done(json!({}))];
    let door = Scripted::new(facts, both);

    let (result, _) = drive(&door, &prepared());

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["prepare_model", "control"]);
    assert_eq!(door.registered().len(), 1);
}

#[test]
fn a_file_of_the_name_with_another_size_stops_the_part_before_anything_is_queued() {
    let temp = TempDir::new("pairs-chain-prepared-other");
    let facts = with_engine(&temp);
    put_files(&facts, &["draft.gguf"]);
    std::fs::write(facts.paths.models.join(REPO).join(FILE), b"short").expect("a file");
    let door = Scripted::new(facts, Vec::new());

    let (result, progress) = drive(&door, &prepared());

    assert!(result.is_err());
    let because = FailBecause::OtherFileThere;
    assert_eq!(progress.model, PartState::Failed { because });
    assert!(door.queued().is_empty());
}

#[test]
fn a_cancel_during_the_preparation_ends_the_chain_cancelled_at_the_model() {
    let temp = TempDir::new("pairs-chain-prepared-cancel");
    let door = Scripted::new(with_engine(&temp), replies(vec![Reply::hangs()]));
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let (canceller, id) = (store.clone(), handle.id().to_owned());
    door.on_pause(Box::new(move |pauses| {
        if pauses == 2 {
            canceller.cancel(&id).expect("the driver can be cancelled");
        }
    }));

    let result = run(&door, &prepared(), &handle);

    assert!(result.expect_err("cancelled").is_cancelled());
    assert_eq!(
        door.cancelled(),
        ["scripted-3"],
        "the preparation was asked once"
    );
    assert!(door.registered().is_empty());
    let progress = progress_of(&store);
    assert_eq!(
        (progress.model, progress.now),
        (PartState::Cancelled, SetupPart::Model)
    );
    assert_eq!(progress.start, PartState::Waiting);
}
