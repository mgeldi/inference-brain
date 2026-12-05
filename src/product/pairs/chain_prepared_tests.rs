//! The model part for a candidate that prepares, over a scripted door: the order of the actions
//! (every file, then the preparation, then the row), the row's own arguments, a failed preparation
//! and the retry after it, and a cancel during the preparation. The candidate is invented.

use super::candidate::PrepareNeed;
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
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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
    // `validate` takes the size from the offer, so the two say the same.
    resolved.size_bytes = 1_000;
    resolved.offer.size_bytes = Some(1_000);
    // the files `put_files` writes are zeros
    let zeros = crate::product::archive::digest_of(&[0_u8; 1_000][..], || false)
        .expect("a read of memory")
        .expect("not stopped");
    resolved.sha256.clone_from(&zeros);
    resolved.offer.sha256 = Some(zeros.clone());
    for extra in &mut resolved.offer.extra {
        extra.sha256.clone_from(&zeros);
    }
    resolved
}

/// [`prepared`] with a step that needs llama.cpp's gguf-py.
fn needing_gguf_py() -> Resolved {
    let mut resolved = prepared();
    for step in &mut resolved.offer.prepare {
        step.needs = vec![PrepareNeed::GgufPy];
    }
    resolved
}

#[test]
fn what_the_steps_need_is_fetched_before_any_download_and_a_failed_fetch_downloads_nothing() {
    let temp = TempDir::new("pairs-chain-prepared-needs");
    let refused =
        "llama.cpp's gguf-py could not be fetched from https://raw.githubusercontent.com/x";
    let door = Scripted::new(with_engine(&temp), vec![Reply::fails(refused)]);

    let (result, progress) = drive(&door, &needing_gguf_py());

    let words = result.expect_err("the fetch failed").to_string();
    assert!(words.contains("raw.githubusercontent.com"), "{words}");
    let because = FailBecause::Prepare;
    assert_eq!(progress.model, PartState::Failed { because });
    assert_eq!(door.names(), ["fetch_prepare_needs"]);

    let mut all = vec![Reply::done(json!({}))];
    all.extend(replies(vec![
        Reply::done(json!({})),
        Reply::done(json!({})),
    ]));
    let door = Scripted::new(with_engine(&temp), all);

    let (result, _) = drive(&door, &needing_gguf_py());

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        door.names(),
        [
            "fetch_prepare_needs",
            "download_model",
            "download_model",
            "prepare_model",
            "control"
        ]
    );
    assert!(matches!(
        &door.queued()[0],
        ProductAction::FetchPrepareNeeds { pair } if pair == "example-prepared"
    ));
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
    let model = drafts[0].artifact.display().to_string();
    assert_eq!(
        drafts[0].fields,
        json!({"args": ["--model", model]}),
        "the candidate's own arguments only, none of the llama.cpp row"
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
fn a_file_of_the_right_size_with_another_digest_stops_the_part_and_is_left_alone() {
    let temp = TempDir::new("pairs-chain-prepared-digest");
    let facts = with_engine(&temp);
    put_files(&facts, &["draft.gguf"]);
    let model = facts.paths.models.join(REPO).join(FILE);
    std::fs::write(&model, vec![7_u8; 1_000]).expect("a file");
    let door = Scripted::new(facts, Vec::new());

    let (result, progress) = drive(&door, &prepared());

    assert!(result.is_err());
    let because = FailBecause::OtherFileThere;
    assert_eq!(progress.model, PartState::Failed { because });
    assert!(door.queued().is_empty());
    assert_eq!(std::fs::read(&model).expect("kept"), vec![7_u8; 1_000]);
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

/// The bytes and the total the driver showed at each look at a running download.
fn shown_while_downloading(door: &Scripted, resolved: &Resolved) -> Vec<(u64, Option<u64>)> {
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let (reader, shown) = (store, Arc::new(Mutex::new(Vec::new())));
    let sink = Arc::clone(&shown);
    door.on_pause(Box::new(move |_| {
        if let Some(job) = reader.snapshots().first() {
            sink.lock_recover()
                .push((job.downloaded_bytes, job.total_bytes));
        }
    }));
    let _ = run(door, resolved, &handle);
    shown.lock_recover().clone()
}

#[test]
fn one_bar_counts_the_bytes_of_all_files_and_reaches_the_total_once() {
    let temp = TempDir::new("pairs-chain-prepared-bar");
    let replies = vec![
        Reply::slow(&[(500, 1_000)], json!({})),
        Reply::slow(&[(400, 1_000), (1_000, 1_000)], json!({})),
        Reply::done(json!({})),
        Reply::done(json!({})),
    ];
    let door = Scripted::new(with_engine(&temp), replies);

    let shown = shown_while_downloading(&door, &prepared());

    let bytes = shown.iter().map(|(done, _)| *done).collect::<Vec<_>>();
    assert_eq!(
        bytes,
        [500, 1_400, 2_000],
        "the second file adds to the first"
    );
    assert!(shown.iter().all(|(_, total)| *total == Some(2_000)));
}

#[test]
fn a_retry_after_a_failed_second_file_starts_at_the_bytes_of_the_first() {
    let temp = TempDir::new("pairs-chain-prepared-bar-retry");
    let first = vec![Reply::slow(&[(500, 1_000)], json!({})), Reply::fails("cut")];
    let door = Scripted::new(with_engine(&temp), first);
    assert_eq!(shown_while_downloading(&door, &prepared()).len(), 1);

    let facts = with_engine(&temp);
    put_files(&facts, &[FILE]);
    let again = vec![Reply::slow(&[(0, 1_000), (300, 1_000)], json!({}))];
    let door = Scripted::new(facts, again);

    let bytes = shown_while_downloading(&door, &prepared())
        .iter()
        .map(|(done, _)| *done)
        .collect::<Vec<_>>();

    assert_eq!(bytes, [1_000, 1_300], "never below the first file's bytes");
}

/// A row of the candidate that lacks an option the candidate's row states now (a model set up
/// before its candidate gained a step) is brought up to date under its own key: no download, no
/// second row, the steps not done, the options it lacks added; a model that runs is restarted.
#[test]
fn a_row_the_candidate_moved_past_is_prepared_again_and_gets_what_it_lacks() {
    let temp = TempDir::new("pairs-chain-prepared-upgrade");
    let mut facts = with_engine(&temp);
    put_files(&facts, &[FILE, "draft.gguf"]);
    facts
        .catalog
        .models
        .push(crate::product::types::ModelSummary {
            backend: "strata".to_owned(),
            fields: json!({ "args": ["--own", "kept"] }),
            ..super::synthetic::catalog_row("example-prepared", REPO, FILE, true)
        });
    let rest = vec![
        Reply::done(json!({})),
        Reply::done(json!({})),
        Reply::done(json!({})),
    ];
    let door = Scripted::new(facts, rest).serving_model("example-prepared");

    let (result, progress) = drive(&door, &prepared());

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["prepare_model", "edit_model", "control"]);
    let queued = door.queued();
    let ProductAction::EditModel { key, fields } = &queued[1] else {
        panic!("an edit of the row, not {:?}", queued[1]);
    };
    assert_eq!(key, "example-prepared");
    let args = fields["args"].as_array().expect("the row's arguments");
    assert_eq!(
        &args[..3],
        [json!("--own"), json!("kept"), json!("--model")]
    );
    assert!(
        args[3].as_str().is_some_and(|path| path.ends_with(FILE)),
        "{args:?}"
    );
    assert!(door.registered().is_empty(), "no second row");
    assert_eq!(progress.model, PartState::Done);
}

/// An optional step that failed during the upgrade is kept in the progress with its words, and the
/// model that runs is not restarted for a line that brings nothing new.
#[test]
fn a_failed_optional_step_is_said_and_restarts_nothing() {
    let temp = TempDir::new("pairs-chain-prepared-optional");
    let mut facts = with_engine(&temp);
    put_files(&facts, &[FILE, "draft.gguf"]);
    facts
        .catalog
        .models
        .push(crate::product::types::ModelSummary {
            backend: "strata".to_owned(),
            fields: json!({ "args": [] }),
            ..super::synthetic::catalog_row("example-prepared", REPO, FILE, true)
        });
    let words = "tools/mtp_pack.py: llama.cpp's gguf-py was not found";
    let rest = vec![
        Reply::done(json!({ "ran": 0, "skipped": 1, "left_out": 1, "optional_failed": words })),
        Reply::done(json!({})),
    ];
    let door = Scripted::new(facts, rest).serving_model("example-prepared");

    let (result, progress) = drive(&door, &prepared());

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["prepare_model", "edit_model"]);
    assert_eq!(progress.optional_failed.as_deref(), Some(words));
    assert_eq!(progress.model, PartState::Done);
}

/// The model runs without its draft layers although its row names them (the folder was not
/// complete when it started); the setup makes them and must restart it, since the row does not
/// change. A launch that says it loads them already is left running.
#[test]
fn steps_that_made_draft_layers_restart_a_model_whose_line_lacks_them() {
    for (loads, restarted) in [(false, true), (true, false)] {
        let temp = TempDir::new("pairs-chain-prepared-draft");
        let mut facts = with_engine(&temp);
        put_files(&facts, &[FILE, "draft.gguf"]);
        facts
            .catalog
            .models
            .push(crate::product::types::ModelSummary {
                backend: "strata".to_owned(),
                fields: json!({ "args": [] }),
                ..super::synthetic::catalog_row("example-prepared", REPO, FILE, true)
            });
        // The candidate's row names a place below the work folder; the row states it, and the
        // place is not there yet: behind, and nothing for the setup to add to the row.
        let draft = temp.join("work/draft").display().to_string();
        facts.catalog.models[0].fields = json!({ "args": ["--draft", draft] });
        let rest = vec![
            Reply::done(json!({ "ran": 1, "skipped": 1, "left_out": 0 })),
            Reply::done(json!({})),
        ];
        let door = Scripted::new(facts, rest)
            .serving_model("example-prepared")
            .serving_draft_layers_as(loads);

        let mut resolved = prepared();
        resolved.offer.row_args = vec!["--draft".to_owned(), "{work}/draft".to_owned()];
        let (result, _) = drive(&door, &resolved);

        assert!(result.is_ok(), "{result:?}");
        let expected: &[&str] = if restarted {
            &["prepare_model", "control"]
        } else {
            &["prepare_model"]
        };
        assert_eq!(
            door.names(),
            expected,
            "running line loads draft layers: {loads}"
        );
    }
}

#[test]
fn a_split_llama_gguf_verifies_each_shard_before_registering_the_first_with_placement() {
    let temp = TempDir::new("pairs-chain-split-gguf");
    let mut snapshot = facts(&temp);
    snapshot
        .runtimes
        .push(runtime("llama-cpp", "b12977", RuntimeOwnership::Managed));
    snapshot.catalog.toml = catalog_text(&["llama-cpp"]);
    let offer = super::synthetic::shipped_offer("qwen4-35b-a3b-q4-k-m");
    let mut resolved = Resolved {
        offer: offer.clone(),
        placement: PlacementKind::ExpertsInMemory,
        context: 32768,
        size_bytes: offer.size_bytes.expect("first shard's size"),
        sha256: offer.sha256.clone().expect("first shard's digest"),
    };
    resolved.offer.projector = None;
    let replies = (0..4).map(|_| Reply::done(json!({}))).collect();
    let door = Scripted::new(snapshot, replies);
    let (result, _) = drive(&door, &resolved);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        door.names(),
        [
            "download_model",
            "download_model",
            "download_model",
            "control"
        ]
    );
    let pins = std::iter::once((&offer.file, &resolved.sha256))
        .chain(offer.extra.iter().map(|extra| (&extra.file, &extra.sha256)));
    for (action, (path, digest)) in door.queued().iter().zip(pins) {
        assert!(matches!(action, ProductAction::DownloadModel {
            file, expected_sha256, add: None, ..
        } if file == path && expected_sha256 == digest));
    }
    let drafts = door.registered();
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].artifact.ends_with(&offer.file));
    assert_eq!(
        drafts[0].fields,
        super::chain::fields_of(resolved.placement)
    );
}

#[test]
fn qwen4_native_pair_installs_its_shape_before_writing_the_selected_lookup_table() {
    let tmp = TempDir::new("pairs-qwen4-shape");
    let mut resolved = prepared();
    resolved.offer.file = "Qwen4-35B-A3B-Balanced.strata".into();
    resolved.offer.extra[0].file = "Qwen4-35B-A3B-PLE-Q8_0.gguf".into();
    resolved.offer.prepare.clear();
    resolved.offer.row_args.clear();
    let door = Scripted::new(
        with_engine(&tmp),
        replies(vec![Reply::done(json!({})), Reply::done(json!({}))]),
    );
    let (result, _) = drive(&door, &resolved);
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
    assert_eq!(
        door.registered()[0].fields["args"],
        json!(["--ple-file", "Qwen4-35B-A3B-PLE-Q8_0.gguf"])
    );
}
