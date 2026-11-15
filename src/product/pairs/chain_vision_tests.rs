//! The images step of the model part over a scripted door: one `SetVision` sub-job inside the part
//! for a pair that turns images on here, whichever way the row came about, never for a pair that
//! leaves them off, a failure that keeps the model ready and says so, a cancel that ends the
//! chain, and the restart of a model that runs when its row changed. The candidate is invented.

use super::chain::{SetupResult, run};
use super::progress::{PairSetupRequest, PartState, SetupProgress, SkipBecause};
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, runtime};
use super::setup::{Resolved, validate};
use super::synthetic::{Fixture, Spec, catalog_row, offers_of, shipped_offer};
use super::types::PlacementKind;
use super::vision::{ImagesNow, NO_DISK_ROOM, images_now};
use crate::product::ProductSnapshot;
use crate::product::jobs::JobStore;
use crate::product::types::{
    ControlAction, GpuDevice, HardwareInventory, ProductAction, RuntimeOwnership,
};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const REPO: &str = "example-org/Seeing-GGUF";
const FILE: &str = "Example-Q4_K_M.gguf";

/// A dense candidate whose file weighs 1000 bytes and whose reader weighs `reader_bytes`.
fn seeing(reader_bytes: u64) -> Resolved {
    let reader = format!(
        "\n[candidate.projector]\nfile = \"mmproj-F16.gguf\"\nsize_bytes = {reader_bytes}\nsha256 = \"{}\"\n",
        "ab".repeat(32)
    );
    let offers = offers_of(&[Spec {
        size_bytes: 1_000,
        curated: &reader,
        ..Spec::new("seeing-model", REPO)
    }]);
    let engines = Fixture::new(Some(24), 64).world().engines;
    let asked = PairSetupRequest {
        id: "seeing-model".to_owned(),
        context: 32_768,
        placement: PlacementKind::Card,
    };
    validate(&asked, &offers, &engines).expect("one button")
}

/// A PC whose engine is there, so that the chain begins at the model.
fn with_engine(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    facts
        .runtimes
        .push(runtime("llama-cpp", "b11574", RuntimeOwnership::Managed));
    facts.catalog.toml = catalog_text(&["llama-cpp"]);
    facts
}

/// The reply of a download that adds its row, with the row in the product.
fn downloaded(key: &'static str) -> Reply {
    Reply::done(json!({"added": {"key": key, "name": "Example"}})).changing(move |facts| {
        facts
            .catalog
            .models
            .push(catalog_row(key, REPO, FILE, true));
    })
}

fn switched(changed: bool) -> Reply {
    Reply::done(json!({"model": "seeing-model", "vision": "on", "changed": changed}))
}

fn started() -> Reply {
    Reply::done(json!({}))
}

fn drive(door: &Scripted, resolved: &Resolved) -> (SetupResult, SetupProgress) {
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let result = run(door, resolved, &handle);
    let progress = (store.snapshots().into_iter())
        .find_map(|job| job.setup)
        .expect("the driver shows its progress");
    (result, progress)
}

fn set_vision(action: &ProductAction) -> Option<(&str, bool, bool)> {
    match action {
        ProductAction::SetVision { key, on, file } => Some((key.as_str(), *on, file.is_some())),
        _ => None,
    }
}

#[test]
fn a_download_that_added_the_row_is_followed_by_one_set_vision_before_the_part_ends() {
    let temp = TempDir::new("pairs-chain-vision-download");
    let door = Scripted::new(
        with_engine(&temp),
        vec![downloaded("seeing-model"), switched(true), started()],
    );

    let (result, progress) = drive(&door, &seeing(1_000));

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["download_model", "set_vision", "control"]);
    assert_eq!(
        set_vision(&door.queued()[1]),
        Some(("seeing-model", true, false)),
        "the row's key, on, and no chosen file: the pin is the reader"
    );
    assert_eq!(progress.model, PartState::Done);
    assert_eq!(progress.vision_failed, None);
}

#[test]
fn a_model_that_is_here_gets_the_reader_on_a_second_press() {
    let temp = TempDir::new("pairs-chain-vision-here");
    let mut product = with_engine(&temp);
    product
        .catalog
        .models
        .push(catalog_row("seeing-model", REPO, FILE, true));
    let door = Scripted::new(product, vec![switched(false), started()]);

    let (result, progress) = drive(&door, &seeing(1_000));

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["set_vision", "control"]);
    assert_eq!(
        progress.model,
        PartState::Skipped {
            because: SkipBecause::AlreadyHere
        },
        "the part ends as it did before the step"
    );
}

#[test]
fn a_reader_that_does_not_fit_is_never_asked_for() {
    let temp = TempDir::new("pairs-chain-vision-off");
    // 200 GiB beside a 1000-byte model: no place on the PC of the scenario holds it
    let door = Scripted::new(
        with_engine(&temp),
        vec![downloaded("seeing-model"), started()],
    );

    let (result, progress) = drive(&door, &seeing(200 << 30));

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["download_model", "control"]);
    assert_eq!(progress.vision_failed, None);
}

#[test]
fn a_candidate_without_a_reader_is_set_up_as_it_always_was() {
    let temp = TempDir::new("pairs-chain-vision-none");
    let offers = offers_of(&[Spec {
        size_bytes: 1_000,
        ..Spec::new("seeing-model", REPO)
    }]);
    let engines = Fixture::new(Some(24), 64).world().engines;
    let asked = PairSetupRequest {
        id: "seeing-model".to_owned(),
        context: 32_768,
        placement: PlacementKind::Card,
    };
    let resolved = validate(&asked, &offers, &engines).expect("one button");
    let door = Scripted::new(
        with_engine(&temp),
        vec![downloaded("seeing-model"), started()],
    );

    let (result, _) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(door.names(), ["download_model", "control"]);
}

#[test]
fn a_reader_that_cannot_be_fetched_never_fails_the_setup_and_is_said() {
    for failure in [
        Reply::fails("checksum of mmproj-F16.gguf does not match"),
        Reply::Refuse("the queue is full".to_owned()),
    ] {
        let temp = TempDir::new("pairs-chain-vision-failed");
        let door = Scripted::new(
            with_engine(&temp),
            vec![downloaded("seeing-model"), failure, started()],
        );

        let (result, progress) = drive(&door, &seeing(1_000));

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(door.names(), ["download_model", "set_vision", "control"]);
        assert_eq!(progress.model, PartState::Done, "the model is ready");
        assert_eq!(progress.start, PartState::Done);
        assert!(progress.vision_failed.is_some(), "{progress:?}");
    }
    let temp = TempDir::new("pairs-chain-vision-failed-words");
    let door = Scripted::new(
        with_engine(&temp),
        vec![
            downloaded("seeing-model"),
            Reply::fails("checksum of mmproj-F16.gguf does not match"),
            started(),
        ],
    );
    let (_, progress) = drive(&door, &seeing(1_000));
    assert_eq!(
        progress.vision_failed.as_deref(),
        Some("checksum of mmproj-F16.gguf does not match")
    );
}

#[test]
fn a_reader_job_that_ends_cancelled_ends_the_chain_cancelled_at_the_model_part() {
    let temp = TempDir::new("pairs-chain-vision-cancelled");
    let door = Scripted::new(
        with_engine(&temp),
        vec![downloaded("seeing-model"), Reply::cancelled()],
    );

    let (result, progress) = drive(&door, &seeing(1_000));

    assert!(result.is_err(), "{result:?}");
    assert_eq!(progress.model, PartState::Cancelled);
    assert_eq!(progress.start, PartState::Waiting);
    assert_eq!(progress.vision_failed, None);
    assert_eq!(door.names(), ["download_model", "set_vision"]);
}

#[test]
fn a_model_that_runs_is_restarted_when_the_images_changed_its_row_and_not_when_they_did_not() {
    for (changed, names) in [
        (true, vec!["set_vision", "control"]),
        (false, vec!["set_vision"]),
    ] {
        let temp = TempDir::new("pairs-chain-vision-restart");
        let mut product = with_engine(&temp);
        product
            .catalog
            .models
            .push(catalog_row("seeing-model", REPO, FILE, true));
        let door = Scripted::new(product, vec![switched(changed), started()])
            .serving_model("seeing-model");

        let (result, progress) = drive(&door, &seeing(1_000));

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(door.names(), names, "changed: {changed}");
        assert_eq!(progress.start, PartState::Done);
        if changed {
            assert!(matches!(
                door.queued().last(),
                Some(ProductAction::Control {
                    command: ControlAction::Restart
                })
            ));
        }
    }
}

#[test]
fn the_part_is_running_while_the_reader_is_fetched_and_ends_after_it() {
    let temp = TempDir::new("pairs-chain-vision-running");
    let store = JobStore::default();
    let handle = store.create("Set up", PathBuf::from("driver.log"));
    let door = Scripted::new(
        with_engine(&temp),
        vec![
            downloaded("seeing-model"),
            Reply::slow(&[(300, 1_000), (700, 1_000)], json!({"changed": false})),
            started(),
        ],
    );
    // what the driver job says of the model part at each look at the reader's job
    let seen = Arc::new(Mutex::new(Vec::<PartState>::new()));
    let (reading, sink) = (store.clone(), seen.clone());
    door.on_pause(Box::new(move |_| {
        let looked = reading.snapshots().into_iter().find_map(|job| job.setup);
        sink.lock_recover()
            .extend(looked.map(|progress| progress.model));
    }));

    let result = run(&door, &seeing(1_000), &handle);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(*seen.lock_recover(), vec![PartState::Running; 2]);
    let model = store.snapshots().into_iter().find_map(|job| job.setup);
    assert_eq!(model.map(|progress| progress.model), Some(PartState::Done));
}

/// A PC with a card of 24 GiB and 64 GiB of memory, and whatever disk the temporary folder is on.
fn with_card(temp: &TempDir) -> ProductSnapshot {
    let mut product = with_engine(temp);
    product.hardware = HardwareInventory {
        gpu: vec![GpuDevice {
            name: "Test card".to_owned(),
            memory_mib: Some(24 * 1024),
            driver: None,
            compute_cap: None,
        }],
        memory_bytes: Some(64 << 30),
        ..HardwareInventory::default()
    };
    product
}

#[test]
fn a_disk_with_no_room_for_the_reader_is_told_apart_from_a_reader_that_does_not_fit() {
    let temp = TempDir::new("pairs-chain-vision-disk");
    let product = with_card(&temp);
    // Strata starts its reader on demand: it costs the card nothing, so only the disk can say no.
    let mut offer = shipped_offer("strata-swift-1-5-iq3-s").clone();
    assert_eq!(
        images_now(&offer, &product),
        ImagesNow::On,
        "the pin as it ships"
    );

    let pin = offer.projector.as_mut().expect("a pinned reader");
    pin.size_bytes = u64::MAX / 4;
    assert_eq!(images_now(&offer, &product), ImagesNow::DiskShort);
}

#[test]
fn a_disk_that_lost_its_room_since_the_list_is_said_in_the_progress_and_the_setup_goes_on() {
    let temp = TempDir::new("pairs-chain-vision-disk-said");
    // A card so large that the reader fits it whatever its size: only the disk stands in the way.
    let mut product = with_engine(&temp);
    product.hardware = HardwareInventory {
        gpu: vec![GpuDevice {
            name: "Test card".to_owned(),
            memory_mib: Some(1 << 40),
            driver: None,
            compute_cap: None,
        }],
        memory_bytes: Some(1 << 60),
        ..HardwareInventory::default()
    };
    let door = Scripted::new(product, vec![downloaded("seeing-model"), started()]);

    let mut resolved = seeing(1_000);
    // what the list judged as 1000 bytes, the disk finds a petabyte now (the check stops at a TiB)
    resolved.offer.projector.as_mut().expect("a pin").size_bytes = 1 << 50;

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        door.names(),
        ["download_model", "control"],
        "nothing is asked for"
    );
    assert_eq!(progress.model, PartState::Done);
    assert_eq!(progress.vision_failed.as_deref(), Some(NO_DISK_ROOM));
}
