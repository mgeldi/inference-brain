//! The setup of a model folder the Hugging Face tab listed, as the chain of the one-button pair runs
//! it: the offer made from the plan's files (`folder_offer::resolved_for`), the engine asked for first
//! and by name (so the platform's own recipe answers), every file downloaded with the digest the plan
//! states, the row written for the folder with no arguments of its own, and the stops of the chain
//! (a file of another size, a cancel). Synthetic files and a scripted door; nothing reaches the hub or
//! the engine, and nothing here depends on the system the test runs on.

use super::chain::run;
use super::folder_offer::{FOLDER_CONTEXT, FolderFile, resolved_for, with_left_out};
use super::offer::Offer;
use super::progress::{FailBecause, PartState, SetupProgress, SkipBecause};
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, plan, runtime};
use super::setup::Resolved;
use super::synthetic::{catalog_row, shipped_offer};
use super::types::PlacementKind;
use crate::backend_kind::BackendKind;
use crate::product::jobs::JobStore;
use crate::product::recipes::{TestPc, find_on};
use crate::product::types::{
    GpuDevice, InstallSource, ModelSummary, ProductAction, ProductPlatform, ProductSnapshot,
    RuntimeOwnership,
};
use crate::product::{ComputeCap, FolderSetupRequest};
use crate::testkit::TempDir;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const REPO: &str = "Edge0/Edge0-Test-NVFP4";

/// The files of a small synthetic folder: path and bytes.
fn contents() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("dense.bin", b"the dense layers"),
        ("experts.bin", b"the routed experts, a lot of them"),
        ("index.txt", b"layer 0 experts 512"),
        ("mtp/dense.bin", b"a draft head"),
        ("model.json", br#"{"model_name": "edge0-145b-fp4"}"#),
    ]
}

/// What the plan states of `contents`: each file's size and the SHA-256 of its bytes.
fn plan_of(contents: &[(&str, &[u8])]) -> Vec<FolderFile> {
    contents
        .iter()
        .map(|(path, bytes)| FolderFile {
            path: (*path).to_owned(),
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
        .collect()
}

fn resolved() -> Resolved {
    resolved_for(REPO, "other: edge0", &plan_of(&contents()), None).expect("the folder has weights")
}

/// The product with Edge0 installed: the chain's engine part has nothing to do.
fn with_edge0(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    let mut engine = runtime("edge0", "0.2.0", RuntimeOwnership::Managed);
    engine.backend = "edge0".to_owned();
    facts.runtimes.push(engine);
    facts.catalog.toml = catalog_text(&["edge0"]);
    facts
}

fn folder_of(facts: &ProductSnapshot) -> PathBuf {
    facts.paths.models.join("Edge0").join("Edge0-Test-NVFP4")
}

fn drive(door: &Scripted, resolved: &Resolved) -> (super::chain::SetupResult, SetupProgress) {
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let result = run(door, resolved, &handle);
    let progress = store
        .snapshots()
        .into_iter()
        .find_map(|job| job.setup)
        .expect("the driver shows its progress");
    (result, progress)
}

/// The files the chain asked to download, in order, with the digest each is held to.
fn downloads(door: &Scripted) -> Vec<(String, String)> {
    door.queued()
        .into_iter()
        .filter_map(|action| match action {
            ProductAction::DownloadModel {
                file,
                expected_sha256,
                add,
                ..
            } => {
                assert!(add.is_none(), "no row is made by a file of a folder");
                Some((file, expected_sha256))
            }
            _ => None,
        })
        .collect()
}

/// The replies of a setup that downloads `files` files and starts the model.
fn replies(files: usize) -> Vec<Reply> {
    (0..=files).map(|_| Reply::done(json!({}))).collect()
}

fn write(path: &std::path::Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
    std::fs::write(path, bytes).expect("a file");
}

#[test]
fn a_folder_no_candidate_sets_up_is_offered_plainly_as_the_listing_states_it() {
    let resolved = resolved();
    let offer = &resolved.offer;

    assert_eq!(
        (offer.id.as_str(), offer.label.as_str()),
        ("edge0-test-nvfp4", "Edge0-Test-NVFP4"),
        "the key is the repository's name in lower case"
    );
    assert_eq!(
        (offer.backend, offer.repo.as_str()),
        (BackendKind::Edge0, REPO)
    );
    assert!(offer.is_folder(), "named by its experts file");
    assert_eq!(offer.file, "experts.bin");
    assert!(
        offer.row_args.is_empty(),
        "the adapter's own defaults run it"
    );
    assert_eq!((offer.floor, offer.low_ram.as_ref()), (None, None));
    assert_eq!(
        (resolved.context, resolved.placement),
        (FOLDER_CONTEXT, PlacementKind::Card)
    );
    assert_eq!(FOLDER_CONTEXT, 131_072);
    let sent: Vec<&str> = offer
        .extra
        .iter()
        .map(|extra| extra.file.as_str())
        .collect();
    assert_eq!(
        sent,
        ["dense.bin", "index.txt", "mtp/dense.bin", "model.json"]
    );
    let total: u64 = contents().iter().map(|(_, bytes)| bytes.len() as u64).sum();
    assert_eq!(offer.total_bytes(), Some(total));
    assert_eq!(
        resolved.sha256,
        format!("{:x}", Sha256::digest(b"the routed experts, a lot of them"))
    );
    assert!(
        resolved_for(REPO, "mit", &plan_of(&contents()[..1]), None).is_none(),
        "a folder with no experts file has no offer"
    );
}

#[test]
fn the_engine_is_asked_for_first_and_by_name_then_every_file_with_the_plans_digest() {
    let temp = TempDir::new("folder-offer-engine");
    let resolved = resolved();
    let mut replies = vec![
        Reply::done(plan("0.2.0")),
        Reply::done(json!({"runtime": "edge0-0.2.0", "version": "0.2.0"})),
    ];
    replies.extend(self::replies(contents().len()));
    let door = Scripted::new(facts(&temp), replies);

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    let queued = door.queued();
    assert!(
        matches!(queued.first(), Some(ProductAction::FindInstallPlan { backend, variant: None })
            if backend == "edge0"),
        "the engine's own recipe is looked up by the engine's name: {:?}",
        queued.first()
    );
    assert!(matches!(
        queued.get(1),
        Some(ProductAction::InstallRuntime { .. })
    ));
    assert_eq!(progress.engine, PartState::Done);
    // the files follow the engine, the weights file first, each with the digest of the plan
    let asked = downloads(&door);
    assert_eq!(
        asked.first().map(|(file, _)| file.as_str()),
        Some("experts.bin")
    );
    let mut got = asked;
    got.sort();
    let mut wanted: Vec<(String, String)> = plan_of(&contents())
        .into_iter()
        .map(|file| (file.path, file.sha256))
        .collect();
    wanted.sort();
    assert_eq!(got, wanted);
}

#[test]
fn the_platforms_own_recipe_installs_the_engine_of_a_folder() {
    // The chain asks for the engine by name (`FindInstallPlan`), and the recipe table answers per
    // platform: a zip of the release on Windows, a build from source on Linux.
    let engine = resolved().engine();
    let mut pc = TestPc::default();
    pc.hardware.gpu.push(GpuDevice {
        name: "NVIDIA GeForce RTX 5090".into(),
        driver: Some("621.14".into()),
        compute_cap: Some(ComputeCap::new(12, 0)),
        memory_mib: Some(32_768),
    });

    let windows = find_on(
        ProductPlatform::Windows,
        "x86_64",
        engine,
        None,
        &pc.facts(),
    )
    .expect("Edge0 installs on Windows");
    assert_eq!(windows.backend, "edge0");
    let InstallSource::Archives {
        executable, parts, ..
    } = windows.source
    else {
        panic!("Windows gets the release archives");
    };
    assert_eq!(executable, PathBuf::from("edge0-infer.exe"));
    assert!(!parts.is_empty());

    let linux = find_on(ProductPlatform::Linux, "x86_64", engine, None, &pc.facts())
        .expect("Edge0 installs on Linux");
    assert!(matches!(linux.source, InstallSource::SourceBuild { .. }));
}

#[test]
fn the_row_is_the_folder_with_no_arguments_and_the_engines_default_context() {
    let temp = TempDir::new("folder-offer-row");
    let resolved = resolved();
    let door = Scripted::new(with_edge0(&temp), replies(contents().len()));

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        progress.engine,
        PartState::Skipped {
            because: SkipBecause::AlreadyInstalled
        }
    );
    assert_eq!(downloads(&door).len(), contents().len());
    let drafts = door.registered();
    assert_eq!(drafts.len(), 1);
    let draft = &drafts[0];
    assert_eq!(draft.key, "edge0-test-nvfp4");
    assert_eq!(
        draft.artifact,
        folder_of(&facts(&temp)),
        "the row names the folder"
    );
    assert_eq!(draft.backend, "edge0");
    assert_eq!(draft.model_ref.as_deref(), Some(REPO));
    assert_eq!(draft.context, 131_072);
    assert_eq!(
        draft.fields,
        json!({}),
        "no arguments of its own, no placement of another engine"
    );
    assert_eq!(progress.model, PartState::Done);
    assert_eq!(progress.model_key.as_deref(), Some("edge0-test-nvfp4"));
}

#[test]
fn a_second_press_finds_the_row_and_downloads_nothing() {
    let temp = TempDir::new("folder-offer-again");
    let resolved = resolved();
    let mut script = replies(contents().len());
    script.push(Reply::done(json!({})));
    let door = Scripted::new(with_edge0(&temp), script);
    let (first, _) = drive(&door, &resolved);
    assert!(first.is_ok(), "{first:?}");
    let before = door.queued().len();

    let (second, progress) = drive(&door, &resolved);

    assert!(second.is_ok(), "{second:?}");
    let again: Vec<ProductAction> = door.queued().split_off(before);
    assert!(
        again
            .iter()
            .all(|action| !matches!(action, ProductAction::DownloadModel { .. })),
        "{again:?}"
    );
    assert_eq!(door.registered().len(), 1, "no second row");
    assert_eq!(
        progress.model,
        PartState::Skipped {
            because: SkipBecause::AlreadyHere
        }
    );
}

#[test]
fn a_folder_already_whole_on_disk_is_adopted_without_a_download() {
    let temp = TempDir::new("folder-offer-here");
    let resolved = resolved();
    let facts = with_edge0(&temp);
    for (path, bytes) in contents() {
        write(&folder_of(&facts).join(path), bytes);
    }
    let door = Scripted::new(facts, replies(0));

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert!(downloads(&door).is_empty(), "every file was kept");
    assert_eq!(door.registered().len(), 1, "the row is added");
    assert_eq!(progress.model, PartState::Done);
    assert!(
        door.queued()
            .iter()
            .any(|action| matches!(action, ProductAction::Control { .. })),
        "and the model is started"
    );
}

#[test]
fn a_file_of_the_name_but_another_size_stops_the_setup_and_is_left_as_it_is() {
    let temp = TempDir::new("folder-offer-other");
    let resolved = resolved();
    let facts = with_edge0(&temp);
    let other = folder_of(&facts).join("experts.bin");
    write(&other, b"something else entirely");
    write(&folder_of(&facts).join("dense.bin"), contents()[0].1);
    let door = Scripted::new(facts, replies(3));

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_err());
    assert_eq!(
        progress.model,
        PartState::Failed {
            because: FailBecause::OtherFileThere
        }
    );
    assert!(
        downloads(&door).is_empty(),
        "nothing was downloaded after it"
    );
    assert!(door.registered().is_empty(), "no row was added");
    assert_eq!(
        std::fs::read(&other).expect("still there"),
        b"something else entirely",
        "the file was not touched"
    );
}

#[test]
fn a_cancel_during_a_download_ends_the_setup_cancelled_and_adds_nothing() {
    let temp = TempDir::new("folder-offer-cancel");
    let resolved = resolved();
    let door = Scripted::new(with_edge0(&temp), vec![Reply::hangs()]);
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let (cancelling, id) = (store.clone(), handle.id().to_owned());
    door.on_pause(Box::new(move |pauses| {
        if pauses == 2 {
            cancelling.cancel(&id).expect("the driver can be cancelled");
        }
    }));

    let result = run(&door, &resolved, &handle);

    let error = result.expect_err("cancelled");
    assert!(error.is_cancelled(), "{error}");
    assert_eq!(
        door.cancelled(),
        ["scripted-1"],
        "the download was asked to stop once"
    );
    assert_eq!(downloads(&door).len(), 1, "no file after the cancelled one");
    assert!(door.registered().is_empty());
    let progress = store
        .snapshots()
        .into_iter()
        .find_map(|job| job.setup)
        .expect("progress");
    assert_eq!(progress.model, PartState::Cancelled);
    assert_eq!(progress.start, PartState::Waiting);
}

/// The files of the shipped candidate, as a plan that finds the repository unchanged states them:
/// the candidate's own files and the picture reader it pins, which the folder download takes as a
/// member of the folder.
fn shipped_plan(offer: &Offer) -> Vec<FolderFile> {
    let reader = offer.projector.as_ref().expect("the pinned picture reader");
    std::iter::once(FolderFile {
        path: offer.file.clone(),
        bytes: offer.size_bytes.expect("a size"),
        sha256: offer.sha256.clone().expect("a digest"),
    })
    .chain(offer.extra.iter().map(|extra| FolderFile {
        path: extra.file.clone(),
        bytes: extra.size_bytes,
        sha256: extra.sha256.clone(),
    }))
    .chain(std::iter::once(FolderFile {
        path: reader.file.clone(),
        bytes: reader.size_bytes,
        sha256: reader.sha256.clone(),
    }))
    .collect()
}

#[test]
fn the_plan_of_the_shipped_repository_is_the_shipped_candidate_with_its_reader_as_a_file() {
    let shipped = shipped_offer("edge0-145b-q3k");
    let mut files = shipped_plan(shipped);
    // the plan lists the files by path, which is the order of the candidate's own extras
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let resolved = resolved_for(&shipped.repo, "other", &files, Some(shipped)).expect("an offer");

    // its id, label, arguments, floor and files as curated, the reader among the files, and the
    // pin the plan's reader is
    let mut wanted = shipped.clone();
    let reader = shipped.projector.as_ref().expect("a pin");
    wanted.extra.push(super::candidate::CandidateExtra {
        file: reader.file.clone(),
        size_bytes: reader.size_bytes,
        sha256: reader.sha256.clone(),
    });
    wanted.extra.sort_by(|a, b| a.file.cmp(&b.file));
    assert_eq!(resolved.offer, wanted);
    assert_eq!(resolved.offer.projector, shipped.projector);
    assert_eq!(
        resolved.offer.extra.len(),
        68,
        "the 68 files and the weights file make 69"
    );
    assert_eq!(resolved.size_bytes, shipped.size_bytes.expect("a size"));
    assert_eq!(resolved.context, shipped.context);
    assert_eq!(resolved.offer.row_args, shipped.row_args);
}

#[test]
fn a_repository_that_moved_on_keeps_the_curated_row_and_takes_the_listings_files() {
    let shipped = shipped_offer("edge0-145b-q3k");
    let mut files = shipped_plan(shipped);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let moved = FolderFile {
        sha256: "e".repeat(64),
        bytes: 123,
        ..files[3].clone()
    };
    files[3] = moved.clone();

    let resolved = resolved_for(&shipped.repo, "other", &files, Some(shipped)).expect("an offer");

    assert_ne!(&resolved.offer, shipped);
    assert_eq!(
        (
            &resolved.offer.id,
            &resolved.offer.row_args,
            resolved.offer.floor
        ),
        (&shipped.id, &shipped.row_args, shipped.floor)
    );
    let taken = resolved
        .offer
        .extra
        .iter()
        .find(|extra| extra.file == moved.path)
        .expect("the moved file");
    assert_eq!(
        (taken.size_bytes, taken.sha256.as_str()),
        (123, moved.sha256.as_str())
    );
}

#[test]
fn the_shipped_repository_is_set_up_under_the_candidates_key_and_arguments() {
    let temp = TempDir::new("folder-offer-shipped");
    let shipped = shipped_offer("edge0-145b-q3k");
    let mut files = shipped_plan(shipped);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let resolved = resolved_for(&shipped.repo, "other", &files, Some(shipped)).expect("an offer");
    // one reply more than the files: the images step of the chain, which the reader makes
    let door = Scripted::new(with_edge0(&temp), replies(files.len() + 1));

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    let drafts = door.registered();
    assert_eq!(drafts[0].key, "edge0-145b-q3k");
    assert_eq!(drafts[0].fields, json!({ "args": shipped.row_args }));
    assert_eq!(downloads(&door).len(), files.len());
    assert!(
        downloads(&door)
            .iter()
            .any(|(file, _)| file == "mmproj-BF16.gguf"),
        "the reader is downloaded with the folder, a member of it"
    );
    // the row is written, then images are switched on for it, then the model starts
    let queued = door.queued();
    let at = queued
        .iter()
        .position(|action| matches!(action, ProductAction::SetVision { .. }))
        .expect("the images step asks the switch");
    assert!(
        matches!(&queued[at], ProductAction::SetVision { key, on: true, file: None } if key == "edge0-145b-q3k"),
        "{:?}",
        queued[at]
    );
    assert!(
        matches!(queued.last(), Some(ProductAction::Control { .. })),
        "the start comes after the images step"
    );
    assert_eq!(progress.vision_failed, None);
}

#[test]
fn a_folder_the_catalog_already_has_is_found_by_its_repository_and_its_folder() {
    let temp = TempDir::new("folder-offer-has");
    let resolved = resolved();
    let mut facts = with_edge0(&temp);
    let folder = folder_of(&facts);
    facts.catalog.models.push(ModelSummary {
        backend: "edge0".to_owned(),
        artifact: folder.to_string_lossy().into_owned(),
        ..catalog_row("mine", REPO, "x", true)
    });
    let door = Scripted::new(facts, replies(1));

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert!(downloads(&door).is_empty());
    assert_eq!(progress.model_key.as_deref(), Some("mine"));
}

#[test]
fn the_files_a_folder_leaves_out_are_named_in_the_result_and_a_failure_stays_one() {
    let done = Ok((
        json!({"pair": "p", "model_key": "k", "started": true}),
        "words".to_owned(),
    ));
    let (value, words) = with_left_out(
        done,
        vec!["README.md".to_owned(), "assets/hero.png".to_owned()],
    )
    .expect("still a success");
    assert_eq!(words, "words");
    assert_eq!(
        value,
        json!({"pair": "p", "model_key": "k", "started": true,
               "left_out": ["README.md", "assets/hero.png"]})
    );
    // a pair leaves out nothing, and its result is untouched
    let plain = json!({"pair": "p", "model_key": "k", "started": false});
    let kept = with_left_out(Ok((plain.clone(), String::new())), Vec::new()).expect("success");
    assert_eq!(kept.0, plain);
    // a failure is the chain's own
    let failed = with_left_out(
        Err(crate::product::ProductError::Cancelled(
            crate::product::Cancelled,
        )),
        vec!["README.md".to_owned()],
    );
    assert!(failed.expect_err("a failure").is_cancelled());
}

#[test]
fn the_request_is_a_repository_and_the_commit_the_tab_showed() {
    let request: FolderSetupRequest = serde_json::from_value(json!({
        "repo": REPO,
        "revision": "0123456789abcdef0123456789abcdef01234567",
    }))
    .expect("the window's request");
    assert_eq!(request.repo, REPO);
    assert_eq!(
        serde_json::to_value(&request).expect("a request"),
        json!({ "repo": REPO, "revision": "0123456789abcdef0123456789abcdef01234567" })
    );
    for refused in [
        json!({}),
        json!({ "repo": REPO }),
        json!({ "revision": "abc" }),
        json!({ "repo": 3, "revision": "abc" }),
    ] {
        assert!(
            serde_json::from_value::<FolderSetupRequest>(refused.clone()).is_err(),
            "{refused}"
        );
    }
}
