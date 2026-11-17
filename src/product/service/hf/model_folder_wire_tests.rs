//! What the search says of a model folder, as the window reads it (`ModelFolder`): the commit of the
//! listing, whether this PC runs it and on what basis, what is already in the models folder, the
//! room on its disk, and why the tab cannot download it. Listings and PCs are synthetic; no hub is
//! asked (the search of a folder over a loopback hub is `model_folder_search_wire_tests`).

use super::download::SPACE_MARGIN_BYTES;
use super::files::{RepoFiles, RepoInfo};
use super::folder_disk::Disk;
use super::folder_plan::room_for;
use super::folder_synthetic_tests::{COMMIT, MODEL, REPO, Synthetic};
use super::model_folder::ModelFolder;
use super::model_folder_tests::edge0_siblings;
use crate::product::{GpuDevice, HardwareInventory};
use serde_json::{Value, json};

const Q3K: &str = "Edge0/Edge0-145B-q3k";
const NVFP4: &str = "Edge0/Edge0-145B-NVFP4";

fn pc(card_mib: Option<u64>, ram_mib: Option<u64>) -> HardwareInventory {
    HardwareInventory {
        memory_bytes: ram_mib.map(|mib| mib << 20),
        gpu: card_mib
            .map(|mib| GpuDevice {
                name: "NVIDIA GeForce RTX 5090".to_owned(),
                memory_mib: Some(mib),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    }
}

fn folder_of(repo: &str, info: &Value) -> ModelFolder {
    let info: RepoInfo = serde_json::from_value(info.clone()).expect("a listing");
    RepoFiles::from_info(repo, &info)
        .model_folder
        .expect("an Edge0 folder")
}

/// The listing of a release of the real folder's sizes, at the commit of the fixtures.
fn release(q3k: bool) -> Value {
    json!({ "sha": COMMIT, "siblings": edge0_siblings(q3k).0 })
}

fn disk(whole: u64, free: Option<u64>) -> Disk {
    Disk {
        whole_bytes: whole,
        staged_bytes: 0,
        free_bytes: free,
    }
}

fn wire(folder: ModelFolder, repo: &str, hardware: &HardwareInventory, disk: &Disk) -> Value {
    serde_json::to_value(folder.placed(repo, hardware, disk)).expect("the answer")
}

#[test]
fn a_folder_no_shipped_candidate_sets_up_is_judged_by_an_estimate_and_says_so() {
    let folder = folder_of(NVFP4, &release(false));
    let bytes = folder.bytes;
    let answer = wire(
        folder,
        NVFP4,
        &pc(Some(32_607), Some(93_184)),
        &disk(0, Some(900 << 30)),
    );

    assert_eq!(
        answer,
        json!({
            "engine": "edge0", "files": 21, "bytes": bytes,
            "setup": null,
            "revision": COMMIT,
            "fit": { "runs": true, "basis": "estimated" },
            "vision": true,
            "here_bytes": 0,
            "need_bytes": bytes,
            "free_bytes": 900_u64 << 30,
            "block": null,
        })
    );
}

#[test]
fn the_estimate_follows_the_pc_and_is_unknown_where_the_pc_states_no_memory() {
    let runs = |hardware: HardwareInventory| {
        let answer = wire(
            folder_of(NVFP4, &release(false)),
            NVFP4,
            &hardware,
            &disk(0, None),
        );
        assert_eq!(answer["fit"]["basis"], "estimated");
        answer["fit"]["runs"].clone()
    };
    assert_eq!(runs(pc(Some(32_607), Some(93_184))), json!(true));
    assert_eq!(
        runs(pc(Some(8_192), Some(16_384))),
        json!(false),
        "an 8 GB card, 16 GiB of memory"
    );
    assert_eq!(
        runs(pc(Some(32_607), Some(24_576))),
        json!(false),
        "the arena of the experts needs more"
    );
    assert_eq!(
        runs(pc(None, Some(93_184))),
        Value::Null,
        "no card is stated"
    );
    assert_eq!(
        runs(pc(Some(32_607), None)),
        Value::Null,
        "no system memory is stated"
    );
}

#[test]
fn the_shipped_repository_keeps_its_own_measured_verdict_and_its_entry() {
    let answer = wire(
        folder_of(Q3K, &release(true)),
        Q3K,
        &pc(Some(32_607), Some(93_184)),
        &disk(0, Some(1 << 40)),
    );
    assert_eq!(answer["fit"], json!({ "runs": true, "basis": "measured" }));
    assert_eq!(
        answer["setup"],
        json!({ "pair": "edge0-145b-q3k", "label": "Edge0 145B Q3_K", "runs": true })
    );
    let small = wire(
        folder_of(Q3K, &release(true)),
        Q3K,
        &pc(Some(8_192), Some(16_384)),
        &disk(0, None),
    );
    assert_eq!(small["fit"], json!({ "runs": false, "basis": "measured" }));
}

#[test]
fn a_folder_that_cannot_be_downloaded_says_why() {
    // the listing names no commit
    let mut info = release(false);
    info.as_object_mut().expect("a listing").remove("sha");
    let answer = wire(
        folder_of(NVFP4, &info),
        NVFP4,
        &pc(Some(32_607), Some(93_184)),
        &disk(0, None),
    );
    assert_eq!(answer["revision"], Value::Null);
    assert_eq!(answer["block"], json!({ "code": "no_commit" }));

    // the listing lacks a file Edge0 needs: the first missing one is named
    let mut info = release(false);
    let siblings = info["siblings"].as_array_mut().expect("siblings");
    siblings.retain(|sibling| sibling["rfilename"] != "profile.bin");
    let answer = wire(
        folder_of(NVFP4, &info),
        NVFP4,
        &pc(Some(32_607), Some(93_184)),
        &disk(0, None),
    );
    assert_eq!(
        answer["block"],
        json!({ "code": "incomplete", "file": "profile.bin" })
    );
    assert_eq!(answer["revision"], COMMIT);
    // a folder without the projection file the launch reads has no figures to estimate by
    let mut info = release(false);
    let siblings = info["siblings"].as_array_mut().expect("siblings");
    siblings.retain(|sibling| sibling["rfilename"] != "latent_dense_q8.bin");
    let answer = wire(
        folder_of(NVFP4, &info),
        NVFP4,
        &pc(Some(32_607), Some(93_184)),
        &disk(0, None),
    );
    assert_eq!(
        answer["block"],
        json!({ "code": "incomplete", "file": "latent_dense_q8.bin" })
    );
    assert_eq!(answer["fit"], json!({ "runs": null, "basis": "estimated" }));
}

#[test]
fn what_is_already_here_and_what_is_free_are_what_the_disk_says() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = folder_of(REPO, &folder.info());
    let answer = wire(
        model,
        REPO,
        &pc(Some(32_607), Some(93_184)),
        &disk(12_345, Some(777)),
    );
    assert_eq!(answer["here_bytes"], 12_345);
    assert_eq!(answer["free_bytes"], 777);
    assert_eq!(answer["bytes"], folder.bytes());
}

#[test]
fn what_the_download_still_needs_counts_the_whole_files_and_the_staged_partials_like_the_plan() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = folder_of(REPO, &folder.info());
    let total = model.bytes;
    // Some members are whole in the models folder and an interrupted download left more in staging.
    let (whole, staged) = (total / 4, total / 2);
    let need = total - whole - staged;
    let tight = Disk {
        whole_bytes: whole,
        staged_bytes: staged,
        free_bytes: Some(need + SPACE_MARGIN_BYTES),
    };
    let answer = wire(model.clone(), REPO, &pc(Some(32_607), Some(93_184)), &tight);
    assert_eq!(answer["here_bytes"], whole);
    assert_eq!(answer["need_bytes"], need);
    assert!(
        need < total - whole,
        "the staged partials are not still to come"
    );
    // the figure is the plan's: it accepts this disk, and refuses one byte less
    room_for(&tight, total, REPO).expect("the plan accepts the resumed download");
    let short = Disk {
        free_bytes: Some(need + SPACE_MARGIN_BYTES - 1),
        ..tight
    };
    assert!(room_for(&short, total, REPO).is_err());
    // nothing here and nothing staged: the whole folder
    let bare = wire(model, REPO, &pc(Some(32_607), Some(93_184)), &disk(0, None));
    assert_eq!(bare["need_bytes"], total);
}
