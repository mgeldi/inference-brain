//! A model folder (`Offer::is_folder`) for the engines that read the Hugging Face layout: the shipped
//! folders are one-button pairs of vLLM and FreeToken on a card of the maintainer's class, each in
//! its engine's own list; the check takes a folder's files and refuses a GGUF among them; and the
//! setup downloads every file without a row and registers the folder they are in.

use super::chain::{SetupResult, run};
use super::check;
use super::progress::{PairSetupRequest, PartState, SetupProgress};
use super::rank::recommend;
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, runtime};
use super::setup::{Resolved, validate};
use super::synthetic::{Fixture, shipped_offer, shipped_offers};
use super::types::{PlacementKind, Purpose, SetupRoute};
use crate::backend_kind::BackendKind;
use crate::product::jobs::JobStore;
use crate::product::types::{ProductAction, RuntimeOwnership};
use crate::product::{ProductPlatform, ProductSnapshot};
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;

/// A folder candidate of `backend` with one further shard, in the shape the shipped ones have.
fn folder_file(backend: &str, extra_file: &str) -> String {
    format!(
        r#"schema = 1

[[candidate]]
id = "example-folder"
label = "Example Folder"
summary = "An example model folder."
backend = "{backend}"
quality = "good"
purposes = ["general"]
context = 32768
min_context = 4096

[candidate.model]
repo = "example-org/Example-Folder"
file = "model-00001-of-00002.safetensors"
quant = "BF16"
licence = "apache-2.0"
size_bytes = 4000000000
sha256 = "{digest}"

[candidate.header]
context_length = 40960
block_count = 36
head_count = 32
head_count_kv = 8
key_length = 128
value_length = 128
dense_bytes = 4000000000

[[candidate.extra]]
file = "{extra_file}"
size_bytes = 726
sha256 = "{digest}"
"#,
        digest = "a".repeat(64),
    )
}

#[test]
fn a_folder_states_its_files_as_extra_and_a_gguf_among_them_is_refused() {
    let offers = check::parse("f.toml", &folder_file("vllm", "config.json")).expect("valid");
    assert!(offers[0].is_folder());
    assert_eq!(offers[0].total_bytes(), Some(4_000_000_726));
    let refused = check::parse("f.toml", &folder_file("vllm", "model.gguf"));
    let words = refused
        .expect_err("a GGUF is no file of a folder")
        .to_string();
    assert!(words.contains("model.gguf"), "{words}");
    // A GGUF engine states no folder: its extra files are a preparation's.
    assert!(check::parse("f.toml", &folder_file("llama-cpp", "config.json")).is_err());
}

#[test]
fn vllm_and_freetoken_each_offer_their_folder_by_one_button_on_a_32_gb_card() {
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![
        (BackendKind::Vllm, "0.29.0".to_owned()),
        (BackendKind::FreeToken, "0.2.2".to_owned()),
    ];
    let world = fixture.world();
    let recommendation = recommend(&world, &shipped_offers());
    let general = recommendation
        .lists
        .iter()
        .find(|list| list.purpose == Purpose::General)
        .expect("general");
    for (backend, id) in [
        (BackendKind::Vllm, "qwen3-4b-vllm"),
        (BackendKind::FreeToken, "qwen3-4b-freetoken"),
    ] {
        let group = general
            .by_engine
            .iter()
            .find(|group| group.backend == backend)
            .unwrap_or_else(|| panic!("a list of {backend:?}"));
        let pairs = std::iter::once(&group.top).chain(&group.alternatives);
        let pair = pairs
            .into_iter()
            .find(|pair| pair.id == id)
            .unwrap_or_else(|| panic!("{id} in its engine's list"));
        assert_eq!(pair.setup, SetupRoute::OneButton, "{id}");
        assert!(pair.placement.is_some(), "{id} is judged on the card");
    }
}

#[test]
fn freetoken_on_windows_offers_no_model_folder() {
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![(BackendKind::FreeToken, "0.2.5+g8a920adc1".to_owned())];
    let mut world = fixture.world();
    for engine in &mut world.engines {
        engine.platform = ProductPlatform::Windows;
    }
    let lists = recommend(&world, &shipped_offers()).lists;
    let mut groups = lists.iter().flat_map(|list| &list.by_engine);
    assert!(groups.all(|group| group.backend != BackendKind::FreeToken));
}

/// The shipped vLLM folder, resolved for a setup on a PC with vLLM installed.
fn resolved() -> Resolved {
    let offer = shipped_offer("qwen3-4b-vllm").clone();
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![(BackendKind::Vllm, "0.29.0".to_owned())];
    let asked = PairSetupRequest {
        id: offer.id.clone(),
        context: 32_768,
        placement: PlacementKind::Card,
    };
    validate(&asked, &[offer], &fixture.world().engines).expect("one button")
}

fn with_vllm(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    let mut engine = runtime("vllm", "0.29.0", RuntimeOwnership::Managed);
    engine.backend = "vllm".to_owned();
    facts.runtimes.push(engine);
    facts.catalog.toml = catalog_text(&["vllm"]);
    facts
}

fn drive(door: &Scripted, resolved: &Resolved) -> (SetupResult, SetupProgress) {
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

#[test]
fn the_setup_downloads_every_file_of_the_folder_and_registers_the_folder() {
    let temp = TempDir::new("pairs-folder-setup");
    let resolved = resolved();
    let files = 1 + resolved.offer.extra.len();
    let mut replies = (0..files)
        .map(|_| Reply::done(json!({})))
        .collect::<Vec<_>>();
    replies.push(Reply::done(json!({})));
    let door = Scripted::new(with_vllm(&temp), replies);

    let (result, progress) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    let mut names = vec!["download_model"; files];
    names.push("control");
    assert_eq!(
        door.names(),
        names,
        "no preparation, no row with a download"
    );
    let fetched = door
        .queued()
        .into_iter()
        .filter_map(|action| match action {
            ProductAction::DownloadModel { file, add, .. } => Some((file, add.is_none())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(fetched.iter().all(|(_, rowless)| *rowless));
    assert!(fetched.iter().any(|(file, _)| file == "config.json"));
    let drafts = door.registered();
    assert_eq!(drafts.len(), 1);
    let folder = facts(&temp).paths.models.join("Qwen").join("Qwen3-4B");
    assert_eq!(drafts[0].artifact, folder, "the row names the folder");
    assert_eq!(drafts[0].backend, "vllm");
    assert_eq!(drafts[0].fields, json!({}), "a card placement adds nothing");
    assert_eq!(progress.model, PartState::Done);
}
