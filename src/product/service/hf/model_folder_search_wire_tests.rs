//! The search of a model folder over a loopback hub, as far as it reads this PC: the commit of the
//! listing, what the models folder already holds of the folder and the room its disk reports reach
//! the window as the listing's own fields (`here_bytes`, `free_bytes`). The fields themselves are
//! `model_folder_wire_tests`; this is the wiring of `search`.

use super::fake_hub_tests::{FakeHub, Fixture, Serving};
use super::folder_synthetic_tests::{COMMIT, MODEL, REPO, Synthetic};
use crate::product::{GpuDevice, HardwareInventory, ProductAction};
use crate::sync::LockExt;
use serde_json::json;

#[test]
fn the_search_reads_what_the_models_folder_holds_and_the_room_its_disk_has() {
    let folder = Synthetic::nvfp4(MODEL);
    let hit = json!({ "id": REPO, "downloads": 3, "likes": 1, "gated": false,
                      "tags": ["gguf"], "pipeline_tag": "text-generation" });
    let hub = FakeHub::start(
        vec![(REPO, folder.info())],
        json!([hit]),
        Serving::ByPath(folder.served()),
    );
    let fixture = Fixture::at(&hub).with_free_bytes(777_000_000_000);
    fixture.service.inner.snapshot.lock_recover().hardware = HardwareInventory {
        memory_bytes: Some(93_184 << 20),
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".to_owned(),
            memory_mib: Some(32_607),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    // `index.txt` is whole in the models folder, `native_experts.txt` has another size
    let root = fixture.service.inner.paths.models.join(REPO);
    std::fs::create_dir_all(&root).expect("the folder of the repository");
    let index = folder.bytes_of("index.txt");
    std::fs::write(root.join("index.txt"), index).expect("a whole file");
    std::fs::write(root.join("native_experts.txt"), b"short").expect("a file of another size");

    let answer = fixture
        .run(ProductAction::SearchModels {
            query: "edge0".to_owned(),
        })
        .expect("the search")
        .0;

    let listed = &answer["repos"][0]["model_folder"];
    assert_eq!(listed["revision"], COMMIT);
    assert_eq!(listed["here_bytes"], index.len());
    assert_eq!(listed["free_bytes"], 777_000_000_000_u64);
    assert_eq!(listed["block"], serde_json::Value::Null);
    assert_eq!(listed["fit"]["basis"], "estimated");
    assert_eq!(listed["files"], 17);
    assert_eq!(
        listed["vision"], true,
        "the folder holds its picture reader"
    );
}
