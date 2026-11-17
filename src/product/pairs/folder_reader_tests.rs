//! The picture reader in the setup of a model folder the Hugging Face tab listed
//! (`pairs::folder_offer`, then the chain): the plan's reader is a file of the folder and the pin of
//! the offer, in the folder's own repository, whether a shipped candidate sets the folder up or not;
//! the chain switches images on once the row is written, the setup ends well when that fails (the
//! words are kept for the window, and say to reinstall Edge0 when the install predates the reader),
//! and a plan with no reader (a folder of an older revision) asks for no switch at all. Synthetic
//! files and a scripted door; nothing reaches the hub or the engine.

use super::chain::run;
use super::folder_offer::{FolderFile, resolved_for};
use super::progress::SetupProgress;
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, runtime};
use super::setup::Resolved;
use crate::product::jobs::JobStore;
use crate::product::types::{ProductAction, ProductSnapshot, RuntimeOwnership};
use crate::testkit::TempDir;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const REPO: &str = "Edge0/Edge0-Test-NVFP4";

/// A plan of a small folder, with the readers `readers` (path, bytes) listed among its files.
fn plan(readers: &[(&str, &[u8])]) -> Vec<FolderFile> {
    let own: [(&str, &[u8]); 3] = [
        ("dense.bin", b"the dense layers"),
        ("experts.bin", b"the routed experts, a lot of them"),
        ("model.json", br#"{"model_name": "edge0-145b-fp4"}"#),
    ];
    own.iter()
        .chain(readers.iter())
        .map(|(path, bytes)| FolderFile {
            path: (*path).to_owned(),
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
        .collect()
}

fn resolved(readers: &[(&str, &[u8])]) -> Resolved {
    resolved_for(REPO, "other: edge0", &plan(readers), None).expect("the folder has weights")
}

fn with_edge0(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    let mut engine = runtime("edge0", "0.2.0", RuntimeOwnership::Managed);
    engine.backend = "edge0".to_owned();
    facts.runtimes.push(engine);
    facts.catalog.toml = catalog_text(&["edge0"]);
    facts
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

fn asked_for_images(door: &Scripted) -> Vec<ProductAction> {
    door.queued()
        .into_iter()
        .filter(|action| matches!(action, ProductAction::SetVision { .. }))
        .collect()
}

#[test]
fn the_reader_of_the_plan_is_a_file_of_the_folder_and_the_pin_of_the_offer() {
    let resolved = resolved(&[("mmproj-BF16.gguf", b"a picture reader")]);
    let offer = &resolved.offer;

    let pin = offer.reader().expect("the plan's reader is pinned");
    assert_eq!(
        (pin.repo.as_str(), pin.file.as_str(), pin.bytes),
        (REPO, "mmproj-BF16.gguf", 16),
        "the folder's own repository, so the file lies in the folder"
    );
    assert_eq!(
        pin.sha256,
        format!("{:x}", Sha256::digest(b"a picture reader"))
    );
    assert!(
        offer
            .extra
            .iter()
            .any(|extra| extra.file == "mmproj-BF16.gguf"),
        "downloaded and verified with the folder"
    );
    assert!(offer.is_folder());
}

#[test]
fn a_plan_with_several_readers_pins_the_one_the_engine_wants() {
    let resolved = resolved(&[
        ("mmproj-F16.gguf", b"half"),
        ("mmproj-BF16.gguf", b"brain"),
        ("mmproj-Q8_0.gguf", b"eight"),
    ]);
    assert_eq!(
        resolved.offer.reader().map(|pin| pin.file),
        Some("mmproj-BF16.gguf".to_owned())
    );
}

#[test]
fn a_plan_with_no_reader_pins_none_and_the_chain_never_asks_for_images() {
    let temp = TempDir::new("folder-reader-none");
    let resolved = resolved(&[]);
    assert_eq!(resolved.offer.reader(), None);
    let files = plan(&[]).len();
    let door = Scripted::new(
        with_edge0(&temp),
        (0..=files).map(|_| Reply::done(json!({}))).collect(),
    );

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert!(asked_for_images(&door).is_empty(), "{:?}", door.queued());
    assert_eq!(progress.vision_failed, None);
}

#[test]
fn a_folder_no_candidate_sets_up_gets_images_on_once_its_row_is_written() {
    let temp = TempDir::new("folder-reader-on");
    let resolved = resolved(&[("mmproj-BF16.gguf", b"a picture reader")]);
    let files = plan(&[("mmproj-BF16.gguf", b"a picture reader")]).len();
    // the files, the images step, the start
    let door = Scripted::new(
        with_edge0(&temp),
        (0..=files + 1).map(|_| Reply::done(json!({}))).collect(),
    );

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    let key = door.registered()[0].key.clone();
    let asked = asked_for_images(&door);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        matches!(&asked[0], ProductAction::SetVision { key: asked, on: true, file: None } if *asked == key),
        "{:?}",
        asked[0]
    );
    assert_eq!(progress.vision_failed, None);
    let names = door.names();
    let at = names
        .iter()
        .position(|name| name == "set_vision")
        .expect("asked");
    assert!(
        names[..at]
            .iter()
            .filter(|name| *name == "download_model")
            .count()
            == files
            && names[at + 1..] == ["control"],
        "every file, then the images step, then the start: {names:?}"
    );
}

#[test]
fn an_install_without_the_reader_program_leaves_the_row_off_and_the_setup_ends_well() {
    let temp = TempDir::new("folder-reader-old-install");
    let resolved = resolved(&[("mmproj-BF16.gguf", b"a picture reader")]);
    let files = plan(&[("mmproj-BF16.gguf", b"a picture reader")]).len();
    let refusal = "this Edge0 install has no picture reader program (/x/edge0-strata/build/strata-vision); \
                   reinstall Edge0 under Engines, then switch images on; nothing was changed";
    let mut replies: Vec<Reply> = (0..files).map(|_| Reply::done(json!({}))).collect();
    replies.push(Reply::fails_with(
        refusal,
        json!({"error_code": "vision_encoder_missing"}),
    ));
    replies.push(Reply::done(json!({})));
    let door = Scripted::new(with_edge0(&temp), replies);

    let (result, progress) = drive(&door, &resolved);

    assert!(
        result.is_ok(),
        "the model is ready without the reader: {result:?}"
    );
    assert_eq!(
        progress.vision_failed.as_deref(),
        Some(refusal),
        "the words the window shows beside the model's line"
    );
    assert!(
        progress
            .vision_failed
            .as_deref()
            .is_some_and(|words| words.contains("reinstall Edge0"))
    );
    assert_eq!(door.registered().len(), 1, "the row was written");
}
