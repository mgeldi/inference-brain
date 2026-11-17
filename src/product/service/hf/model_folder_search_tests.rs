//! The search of a repository that is one released model folder (Edge0's), on a loopback hub: the
//! folder is listed as the folder, with no file and no quant, the shipped setup entry is named
//! where there is one, and an ordinary repository of the same search is listed as before. The
//! listings are the synthetic ones of `model_folder_tests`; nothing reaches the real hub.

use super::fake_hub_tests::{COMMIT, FILE, FakeHub, Fixture, REPO, Serving, repo_info, weights};
use super::model_folder_tests::edge0_siblings;
use crate::product::{GpuDevice, HardwareInventory, ProductAction};
use crate::sync::LockExt;
use serde_json::{Value, json};

const Q3K: &str = "Edge0/Edge0-145B-q3k";
const NVFP4: &str = "Edge0/Edge0-145B-NVFP4";

fn hub_of_three() -> FakeHub {
    let (body, digest) = weights(4096);
    let edge0 = |repo: &str, q3k: bool| {
        json!({
            "id": repo, "sha": COMMIT, "gated": false, "tags": ["gguf", "license:other"],
            "cardData": { "license": "other", "license_name": "edge0-community-model-1.0" },
            "gguf": { "architecture": "qwen4exp" },
            "siblings": edge0_siblings(q3k).0,
        })
    };
    let hit = |repo: &str, tags: Value| {
        json!({ "id": repo, "downloads": 10, "likes": 1, "gated": false, "tags": tags,
                "pipeline_tag": "text-generation" })
    };
    FakeHub::start(
        vec![
            (Q3K, edge0(Q3K, true)),
            (NVFP4, edge0(NVFP4, false)),
            (
                REPO,
                repo_info(&digest, body.len() as u64, Some("mit"), false),
            ),
        ],
        json!([
            hit(Q3K, json!(["gguf", "license:other"])),
            hit(NVFP4, json!(["gguf", "license:other"])),
            hit(REPO, json!(["gguf", "license:mit"])),
        ]),
        Serving::Whole(body),
    )
}

fn pc(card_mib: u64, ram_mib: Option<u64>) -> HardwareInventory {
    HardwareInventory {
        memory_bytes: ram_mib.map(|mib| mib << 20),
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".to_owned(),
            memory_mib: Some(card_mib),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

fn search(fixture: &Fixture, hardware: HardwareInventory) -> Value {
    fixture.service.inner.snapshot.lock_recover().hardware = hardware;
    fixture
        .run(ProductAction::SearchModels {
            query: "edge0".to_owned(),
        })
        .expect("the hub answers the search")
        .0
}

fn repo<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["repos"]
        .as_array()
        .expect("repos")
        .iter()
        .find(|repo| repo["repo"] == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
}

#[test]
fn the_search_lists_a_folder_as_the_folder_with_no_file_and_no_quant() {
    let hub = hub_of_three();
    let fixture = Fixture::at(&hub);
    let answer = search(&fixture, pc(32_607, Some(93_184)));

    for name in [Q3K, NVFP4] {
        let hit = repo(&answer, name);
        assert_eq!(hit["files"], json!([]), "{name}: no GGUF file is offered");
        assert_eq!(hit["fit"], Value::Null, "{name}: no quant is chosen");
        assert_eq!(hit["licence"], "other: edge0-community-model-1.0");
        assert_eq!(hit["model_folder"]["engine"], "edge0");
    }
    let q3k = &repo(&answer, Q3K)["model_folder"];
    assert_eq!(
        (q3k["files"].as_u64(), q3k["bytes"].as_u64()),
        (Some(69), Some(106_274_702_165))
    );
    // The shipped candidate's own figures: its setup entry, and that this PC runs it.
    assert_eq!(
        q3k["setup"],
        json!({ "pair": "edge0-145b-q3k", "label": "Edge0 145B Q3_K", "runs": true })
    );
    // No shipped candidate sets up the NVFP4 folder, so no verdict is made for it.
    let nvfp4 = &repo(&answer, NVFP4)["model_folder"];
    assert_eq!(nvfp4["files"].as_u64(), Some(21));
    assert_eq!(
        (q3k["vision"].as_bool(), nvfp4["vision"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(nvfp4["setup"], Value::Null);
}

#[test]
fn an_ordinary_repository_of_the_same_search_is_listed_as_before() {
    let hub = hub_of_three();
    let fixture = Fixture::at(&hub);
    let answer = search(&fixture, pc(24_576, Some(65_536)));
    let ordinary = repo(&answer, REPO);
    assert_eq!(ordinary["model_folder"], Value::Null);
    let names: Vec<&str> = ordinary["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    assert!(names.contains(&FILE), "{names:?}");
    assert_ne!(ordinary["fit"], Value::Null);
}

#[test]
fn the_verdict_of_the_shipped_entry_follows_the_pc_and_is_absent_without_one() {
    let hub = hub_of_three();
    let fixture = Fixture::at(&hub);
    let runs =
        |hardware| repo(&search(&fixture, hardware), Q3K)["model_folder"]["setup"]["runs"].clone();
    assert_eq!(runs(pc(8_192, Some(16_384))), json!(false));
    assert_eq!(runs(pc(32_607, None)), Value::Null);
}
