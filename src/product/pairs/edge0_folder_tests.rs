//! The Edge0 145B folder as a one-button pair: the shipped candidate is a released folder (named by
//! its `experts.bin`, two GGUF files among its files), it states its row's arguments and the floor
//! measured on a 32 GB card, and the setup downloads every file and registers the folder with exactly those
//! arguments. Synthetic: the downloads are scripted, nothing reaches the hub.

use super::chain::{SetupResult, run};
use super::check;
use super::judge::{self, Pools};
use super::progress::{PairSetupRequest, SetupProgress};
use super::scripted_tests::{Reply, Scripted, catalog_text, facts, runtime};
use super::setup::{Resolved, validate};
use super::synthetic::{Fixture, machine, shipped_offer};
use super::types::PlacementKind;
use crate::backend_kind::BackendKind;
use crate::product::ProductSnapshot;
use crate::product::jobs::JobStore;
use crate::product::types::{ProductAction, RuntimeOwnership};
use crate::testkit::TempDir;
use serde_json::json;
use std::path::PathBuf;

const ID: &str = "edge0-145b-q3k";

#[test]
fn the_shipped_edge0_folder_is_a_folder_with_its_ggufs_its_arguments_and_its_floor() {
    let offer = shipped_offer(ID);
    assert_eq!(offer.backend, BackendKind::Edge0);
    assert!(offer.is_folder());
    assert_eq!(offer.file, "experts.bin");
    for file in ["model-skeleton.gguf", "ple-fp8.gguf", "scales/l0.f32"] {
        assert!(offer.extra.iter().any(|extra| extra.file == file), "{file}");
    }
    assert_eq!(offer.total_bytes(), Some(105_367_159_157));
    // The words state the folder in the unit the window states every size in (GiB, written GB),
    // so the summary, the engine's note and the download line say one figure: 98.1 of them.
    let gib = (offer.total_bytes().unwrap_or(0) + (1 << 29)) >> 30;
    assert_eq!(gib, 98, "whole GiB, rounded");
    assert!(
        offer.summary.contains("a 98 GB download"),
        "{}",
        offer.summary
    );
    assert!(
        offer.summary_de.contains("98 GB Download"),
        "{}",
        offer.summary_de
    );
    // The speed the summary names is the vendor's, and it names the slow prompt there.
    assert!(
        offer.summary.contains("Vendor's figures"),
        "{}",
        offer.summary
    );
    assert!(offer.summary.contains("prompts slow"), "{}", offer.summary);
    assert!(
        offer.summary_de.contains("Herstellerzahlen"),
        "{}",
        offer.summary_de
    );
    // Never the top of a class nobody measured.
    assert_eq!(offer.curation.leads, super::curation::Leads::WhereBacked);
    assert_eq!(
        offer.row_args,
        [
            "--model-option",
            "du=q8",
            "--model-option",
            "ple-io=direct",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096"
        ]
    );
    let floor = offer.floor.expect("the measured floor");
    assert_eq!((floor.ram_mib, floor.memory_mib), (51_200, 67_584));
}

/// A released folder in the shape of the shipped one, with `row_arg` as its one argument.
fn released_folder(row_arg: &str) -> String {
    format!(
        r#"schema = 1

[[candidate]]
id = "example-edge0"
label = "Example Edge0"
summary = "An example released folder."
backend = "edge0"
quality = "good"
purposes = ["general"]
context = 32768
min_context = 4096
row_args = ["{row_arg}"]

[candidate.model]
repo = "example-org/Example-Edge0"
file = "experts.bin"
quant = "Q3_K"
licence = "other"
size_bytes = 4000000000
sha256 = "{digest}"

[candidate.header]
context_length = 40960
block_count = 36
head_count = 32
head_count_kv = 8
key_length = 128
value_length = 128
expert_count = 64
expert_used_count = 8
dense_bytes = 1000000000

[[candidate.extra]]
file = "model-skeleton.gguf"
size_bytes = 1000000000
sha256 = "{digest}"

[candidate.floor]
ram_mib = 20480
memory_mib = 36864
"#,
        digest = "a".repeat(64),
    )
}

#[test]
fn a_released_folder_takes_gguf_files_and_plain_arguments_but_no_path() {
    let offers = check::parse("e.toml", &released_folder("du=q8")).expect("valid");
    assert!(offers[0].is_folder());
    let refused = check::parse("e.toml", &released_folder("/models/elsewhere"))
        .expect_err("a path names a place of this machine")
        .to_string();
    assert!(refused.contains("row_args"), "{refused}");
}

fn resolved() -> Resolved {
    let offer = shipped_offer(ID).clone();
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![(BackendKind::Edge0, "0.2.0".to_owned())];
    let asked = PairSetupRequest {
        id: offer.id.clone(),
        context: 131_072,
        placement: PlacementKind::ExpertsInMemory,
    };
    validate(&asked, &[offer], &fixture.world().engines).expect("one button")
}

fn with_edge0(temp: &TempDir) -> ProductSnapshot {
    let mut facts = facts(temp);
    let mut engine = runtime("edge0", "0.2.0", RuntimeOwnership::Managed);
    engine.backend = "edge0".to_owned();
    facts.runtimes.push(engine);
    facts.catalog.toml = catalog_text(&["edge0"]);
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
fn the_setup_downloads_the_folder_and_registers_it_with_the_candidates_arguments_only() {
    let temp = TempDir::new("pairs-edge0-setup");
    let resolved = resolved();
    let files = 1 + resolved.offer.extra.len();
    let mut replies = (0..=files)
        .map(|_| Reply::done(json!({})))
        .collect::<Vec<_>>();
    replies.push(Reply::done(json!({})));
    let door = Scripted::new(with_edge0(&temp), replies);

    let (result, _) = drive(&door, &resolved);

    assert!(result.is_ok(), "{result:?}");
    let fetched = door
        .queued()
        .into_iter()
        .filter(|action| matches!(action, ProductAction::DownloadModel { .. }))
        .count();
    assert_eq!(fetched, files);
    let drafts = door.registered();
    assert_eq!(drafts.len(), 1);
    let folder = facts(&temp)
        .paths
        .models
        .join("Edge0")
        .join("Edge0-145B-q3k");
    assert_eq!(drafts[0].artifact, folder, "the row names the folder");
    assert_eq!(drafts[0].backend, "edge0");
    assert_eq!(
        drafts[0].fields,
        json!({ "args": resolved.offer.row_args }),
        "no placement of another engine"
    );
}

/// The machines the folder is judged on: the 32 GB card with 94 GiB of memory it was measured on,
/// a 16 GB card, a host whose 48 GiB hold it only in the low-RAM mode, and one with too little.
#[test]
fn the_folder_is_placed_on_a_32_gb_card_with_96_gb_and_refused_where_the_memory_is_short() {
    let offer = shipped_offer(ID);
    let placed = judge::place(offer, &Pools::of(&machine(Some(32), 94))).expect("the measured PC");
    assert_eq!(placed.kind, PlacementKind::ExpertsInMemory);
    assert_eq!(placed.context, 131_072);
    let card = placed.card_mib.expect("a card figure");
    assert!(
        (24_000..=32_768).contains(&card),
        "the card figure is the Pack rule's, the engine fills the card with experts: {card}"
    );
    let low = Pools::of(&machine(Some(32), 48));
    assert!(
        judge::low_ram_applies(offer, &low),
        "48 GiB of RAM: the low-RAM mode"
    );
    assert!(judge::place(offer, &low).is_some(), "48 GiB of RAM");
    // The vendor's test budget (a 16 GiB card, 20 GiB of RAM) with a quarter of the RAM kept for
    // Windows: a 16 GB card with 32 GiB is offered in the low-RAM mode, 16 GiB of RAM is not.
    let vendor = Pools::of(&machine(Some(16), 32));
    let budget = judge::place(offer, &vendor).expect("the vendor's budget with headroom");
    assert!(budget.low_ram);
    assert!(
        budget.ram_mib.is_some_and(|ram| ram <= 24 * 1_024),
        "{budget:?}"
    );
    assert!(
        judge::place(offer, &Pools::of(&machine(Some(32), 16))).is_none(),
        "16 GiB of RAM"
    );
    assert!(
        judge::place(offer, &Pools::of(&machine(Some(8), 128))).is_none(),
        "an 8 GB card"
    );
    assert!(
        judge::place(offer, &Pools::of(&machine(None, 256))).is_none(),
        "no card"
    );
}

/// A folder already in the models folder, where the setup would download it, is counted as found and
/// left out of the download; a file of another size counts for nothing.
#[test]
fn files_already_whole_in_the_models_folder_are_found_and_not_announced_as_a_download() {
    let text = released_folder("du=q8")
        .replace("size_bytes = 4000000000", "size_bytes = 4000")
        .replace("size_bytes = 1000000000", "size_bytes = 1000")
        .replace("dense_bytes = 1000000000", "dense_bytes = 1000");
    let offers = check::parse("e.toml", &text).expect("valid");
    let offer = &offers[0];
    let temp = TempDir::new("pairs-edge0-found");
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.models_dir = Some(temp.join("models"));
    assert_eq!(fixture.world().found_bytes(offer), 0, "nothing there yet");

    temp.write("models/example-org/Example-Edge0/experts.bin", [0; 4000]);
    temp.write(
        "models/example-org/Example-Edge0/model-skeleton.gguf",
        [0; 999],
    );
    assert_eq!(
        fixture.world().found_bytes(offer),
        4000,
        "the skeleton is short"
    );
    temp.write(
        "models/example-org/Example-Edge0/model-skeleton.gguf",
        [0; 1000],
    );
    assert_eq!(fixture.world().found_bytes(offer), 5000, "the whole folder");
    fixture.models_dir = None;
    assert_eq!(
        fixture.world().found_bytes(offer),
        0,
        "a world that reads no disk"
    );
}

/// A setup that was interrupted left part of a file in the staging folder: the offer counts that
/// part as already here, so a resumed setup announces what is left, never more than the file.
#[test]
fn the_part_an_interrupted_setup_left_in_staging_is_not_announced_again() {
    let text = released_folder("du=q8")
        .replace("size_bytes = 4000000000", "size_bytes = 4000")
        .replace("size_bytes = 1000000000", "size_bytes = 1000")
        .replace("dense_bytes = 1000000000", "dense_bytes = 1000");
    let offers = check::parse("e.toml", &text).expect("valid");
    let offer = &offers[0];
    let temp = TempDir::new("pairs-edge0-staged");
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.models_dir = Some(temp.join("models"));
    fixture.staging_dir = Some(temp.join("staging"));
    let part = format!(
        "staging/example-org/Example-Edge0/experts.bin.{}.part",
        "a".repeat(16)
    );
    temp.write(&part, [0; 1500]);
    assert_eq!(fixture.world().found_bytes(offer), 1500, "the part arrived");
    temp.write(
        "staging/example-org/Example-Edge0/model-skeleton.gguf.bbbbbbbbbbbbbbbb.part",
        [0; 700],
    );
    assert_eq!(
        fixture.world().found_bytes(offer),
        1500,
        "a part of another version counts for nothing"
    );
    temp.write(&part, [0; 4500]);
    assert_eq!(
        fixture.world().found_bytes(offer),
        4000,
        "never more than the file"
    );
    temp.write("models/example-org/Example-Edge0/experts.bin", [0; 4000]);
    fixture.staging_dir = None;
    assert_eq!(
        fixture.world().found_bytes(offer),
        4000,
        "the whole file is found"
    );
}

/// This PC's own use of an Edge0 folder speaks for its candidate: the row names the folder, which no
/// file size matches, so the folder is matched by the repository's path and the size of the
/// candidate's `model.file` inside it.
#[test]
fn the_use_of_a_folder_on_this_pc_is_a_measurement_of_its_candidate() {
    use super::usage::{MIN_SESSIONS, Usage, usage_evidence};
    use crate::model_history::{HistoryView, ModelProfileHistory};
    let text = released_folder("du=q8").replace("size_bytes = 4000000000", "size_bytes = 4000");
    let offers = check::parse("e.toml", &text).expect("valid");
    let temp = TempDir::new("pairs-edge0-used");
    let folder = temp.join("models/example-org/Example-Edge0");
    temp.write("models/example-org/Example-Edge0/experts.bin", [0; 4000]);
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![(BackendKind::Edge0, "0.2.0".to_owned())];
    fixture.models = vec![crate::product::ModelSummary {
        backend: "edge0".to_owned(),
        artifact: folder.to_string_lossy().into_owned(),
        ..super::synthetic::catalog_row("example-edge0", "example-org/Example-Edge0", "x", true)
    }];
    let history = [ModelProfileHistory {
        model: "example-edge0".to_owned(),
        profile_id: "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f".to_owned(),
        label: "edge0".to_owned(),
        history: HistoryView {
            prompt_tps: None,
            decode_tps: Some(115.0),
            prompt_tokens: 0,
            decode_tokens: 11_000,
            prompt_seconds: 0.0,
            decode_seconds: 95.7,
            sessions: MIN_SESSIONS,
            last_used_ms: Some(1_793_491_200_000),
            electricity: crate::electricity::ElectricityTotals::default(),
        },
        peak_vram_mib: None,
    }];
    let evidence = |fixture: &Fixture| {
        let world = fixture.world();
        usage_evidence(&Usage {
            history: &history,
            models: &fixture.models,
            offers: &[&offers[0]],
            engines: &world.engines,
            machine: world.machine,
        })
    };
    let found = evidence(&fixture);
    assert_eq!(found.len(), 1, "the folder the person ran here speaks");
    assert_eq!(found[0].backend, BackendKind::Edge0);
    assert!((found[0].tokens_per_second - 115.0).abs() < f64::EPSILON);
    temp.write("models/example-org/Example-Edge0/experts.bin", [0; 3999]);
    assert!(
        evidence(&fixture).is_empty(),
        "another size is another model"
    );
}
