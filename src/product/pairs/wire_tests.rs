//! What the pair recommendation puts on the wire, written once by the Rust types and read by the
//! window's own schema.
//!
//! The window reads `pairs` of the product snapshot with a tolerant schema (`api/pairs.ts`), and a
//! tolerant reader would hide a key the Rust side renamed. So the document is written here from the
//! real types, for the machines the window is shown on and for every variant a code can take, into
//! `desktop/ui/src/api/wire/pairs.json`, compared with that file, and parsed by the window's own
//! test. A Rust type that changes fails here until the file is regenerated
//! (`cargo test --locked regenerate_pairs_wire -- --ignored`), and the file then fails the schema
//! until they agree.

use super::check;
use super::judge::DISK_MARGIN_BYTES;
use super::rank::recommend;
use super::synthetic::{
    Fixture, STRATA, Spec, figure, llama_cpp_offers, machine_mib, offers_of, shipped_offer, tested,
};
use super::types::{ManualBecause, PairRecommendation, SetupRoute};
use crate::product::engine_recommendation::Machine;
use crate::product::{HardwareInventory, InstallRoute};
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/pairs.json")
}

fn as_json(recommendation: &PairRecommendation) -> Value {
    serde_json::to_value(recommendation).expect("the recommendation serialises")
}

fn on(fixture: &Fixture) -> PairRecommendation {
    recommend(&fixture.world(), &llama_cpp_offers())
}

/// The machine of a PC with `card` GiB and `ram` GiB, ranked over the shipped candidates.
fn pc(card: Option<u64>, ram: u64) -> PairRecommendation {
    on(&Fixture::new(card, ram))
}

/// A card whose memory the inventory does not state, 16 GiB of system memory.
fn unknown_card() -> PairRecommendation {
    let inventory = HardwareInventory {
        memory_bytes: Some(16 << 30),
        gpu: vec![crate::product::GpuDevice {
            name: "Example Card".to_owned(),
            memory_mib: None,
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    on(&Fixture::on(Machine::of(&inventory)))
}

/// A 2 GiB card and no system memory read: the card is the pool nothing fits.
fn card_without_memory_reading() -> PairRecommendation {
    let inventory = HardwareInventory {
        memory_bytes: None,
        gpu: vec![crate::product::GpuDevice {
            name: "Example Card".to_owned(),
            memory_mib: Some(2_048),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    on(&Fixture::on(Machine::of(&inventory)))
}

/// The longer-memory role: a strong model with a heavy cache next to one with a light cache.
fn longer_memory() -> PairRecommendation {
    let heavy = Spec {
        quality: "strong",
        purposes: r#"["general"]"#,
        kv_heads: 16,
        ..Spec::new("example-heavy", "example-org/Example-Heavy-GGUF")
    };
    let light = Spec {
        purposes: r#"["general"]"#,
        kv_heads: 2,
        ..Spec::new("example-light", "example-org/Example-Light-GGUF")
    };
    let offers = offers_of(&[heavy, light]);
    let refs = offers.iter().collect::<Vec<_>>();
    recommend(&Fixture::new(Some(16), 64).world(), &refs)
}

/// The better-answers role: a good model that answers slowly next to a basic one that is much faster.
fn better_answers() -> PairRecommendation {
    let better = Spec {
        size_bytes: 10_000_000_000,
        kv_heads: 2,
        purposes: r#"["general"]"#,
        ..Spec::new("example-better", "example-org/Example-Better-GGUF")
    };
    let faster = Spec {
        quality: "basic",
        size_bytes: 1_000_000_000,
        kv_heads: 2,
        purposes: r#"["general"]"#,
        ..Spec::new("example-faster", "example-org/Example-Faster-GGUF")
    };
    let offers = offers_of(&[better, faster]);
    let refs = offers.iter().collect::<Vec<_>>();
    recommend(&Fixture::new(None, 32).world(), &refs)
}

/// A pair by hand next to the shipped ones, and the two reasons only an engine with a guided or
/// adopt-only route can give: no shipped engine has one that reads GGUF as it comes, so the document
/// states them on a pair by hand.
fn by_hand() -> PairRecommendation {
    let strata = check::parse("strata.toml", STRATA).expect("valid");
    let mut offers = llama_cpp_offers();
    offers.extend(&strata);
    let mut recommendation = recommend(&Fixture::new(Some(24), 64).world(), &offers);
    let mut guided = recommendation.lists[0].manual[0].clone();
    guided.id = "example-guided".to_owned();
    guided.setup = SetupRoute::Manual {
        because: ManualBecause::EngineGuided,
    };
    guided.engine_route = InstallRoute::Guided {
        layer: "WSL2".to_owned(),
    };
    let mut adopt = guided.clone();
    adopt.id = "example-adopt".to_owned();
    adopt.setup = SetupRoute::Manual {
        because: ManualBecause::EngineAdopt,
    };
    adopt.engine_route = InstallRoute::Adopt;
    recommendation.lists[1].manual = vec![guided, adopt];
    recommendation
}

/// Two measured pairs, one of them for a build the person does not get.
fn measured() -> PairRecommendation {
    let mut fixture = Fixture::new(Some(24), 64);
    let plain = on(&fixture);
    let top = plain.lists[0].top.as_ref().expect("a top").id.clone();
    let second = plain.lists[0].alternatives[0].id.clone();
    fixture.evidence = vec![
        figure(&top, tested(), 91.5, 24),
        figure(&second, "b99999", 64.0, 24),
    ];
    on(&fixture)
}

fn disk_short() -> PairRecommendation {
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.free_disk_bytes = Some(1_073_741_824);
    on(&fixture)
}

/// One shipped pair that reads images, alone on a PC with a card of `card_mib` MiB and 64 GiB of
/// system memory, in the state `change` puts the fixture in: the outcomes of its picture reader.
fn reading(id: &str, card_mib: u64, change: impl FnOnce(&mut Fixture)) -> PairRecommendation {
    let mut fixture = Fixture::on(machine_mib(card_mib, 64 << 10));
    change(&mut fixture);
    recommend(&fixture.world(), &[shipped_offer(id)])
}

/// The four outcomes besides images on: less memory, no room, no room on the disk, and a reader that
/// is on the PC already.
fn readers() -> [(&'static str, PairRecommendation); 4] {
    let small = shipped_offer("qwen3.5-2b");
    let (model, reader) = (
        small.total_bytes().expect("a size"),
        small.reader().expect("a pin"),
    );
    let temp = TempDir::new("pairs-wire-reader");
    let file = temp.join("models").join(&reader.repo).join(&reader.file);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
    // a sparse file of the pinned size: only its length is looked at
    let sparse = std::fs::File::create(&file).expect("the file");
    sparse.set_len(reader.bytes).expect("a length");
    [
        (
            "vision_lowers_memory",
            reading("qwen3.5-9b", 10_240, |_| {}),
        ),
        ("vision_no_room", reading("qwen3.5-4b", 6_144, |_| {})),
        (
            "vision_disk_short",
            reading("qwen3.5-2b", 24_576, |fixture| {
                fixture.free_disk_bytes = Some(model + DISK_MARGIN_BYTES + reader.bytes - 1);
            }),
        ),
        (
            "vision_here",
            reading("qwen3.5-2b", 24_576, |fixture| {
                fixture.models_dir = Some(temp.join("models"));
            }),
        ),
    ]
}

fn no_candidates() -> PairRecommendation {
    let general_only = Spec {
        purposes: r#"["general"]"#,
        ..Spec::new("example-general", "example-org/Example-General-GGUF")
    };
    let offers = offers_of(&[general_only]);
    let refs = offers.iter().collect::<Vec<_>>();
    recommend(&Fixture::new(Some(24), 64).world(), &refs)
}

fn skipped() -> PairRecommendation {
    PairRecommendation {
        skipped: vec!["broken.toml".to_owned()],
        ..PairRecommendation::default()
    }
}

fn wire() -> Value {
    let mut document = wire_without_readers();
    let outcomes = document.as_object_mut().expect("an object of scenarios");
    for (name, recommendation) in readers() {
        outcomes.insert(name.to_owned(), as_json(&recommendation));
    }
    document
}

fn wire_without_readers() -> Value {
    json!({
        "empty": as_json(&PairRecommendation::default()),
        "card24": as_json(&pc(Some(24), 64)),
        "card8": as_json(&pc(Some(8), 16)),
        "nocard_16": as_json(&pc(None, 16)),
        "nocard_128": as_json(&pc(None, 128)),
        "better_answers": as_json(&better_answers()),
        "small_card_processor": as_json(&pc(Some(4), 16)),
        "card_2_ram_unknown_too_small": as_json(&card_without_memory_reading()),
        "card_memory_unknown": as_json(&unknown_card()),
        "memory_unread": as_json(&on(&Fixture::on(Machine::of(&HardwareInventory::default())))),
        "only_fit": as_json(&pc(None, 7)),
        "longer_memory": as_json(&longer_memory()),
        "by_hand": as_json(&by_hand()),
        "measured": as_json(&measured()),
        "disk_short": as_json(&disk_short()),
        "no_candidates": as_json(&no_candidates()),
        "one_file_skipped": as_json(&skipped()),
    })
}

#[test]
fn the_pairs_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the pairs wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the pairs wire file is JSON");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/pairs.json is not what the Rust types write: run \
         `cargo test --locked regenerate_pairs_wire -- --ignored`, read the diff, and make the \
         front end's schema agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/pairs.json from the Rust types"]
fn regenerate_pairs_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn every_document_reads_back_into_the_types_that_wrote_it() {
    let document = wire();
    let scenarios = document.as_object().expect("an object of scenarios");
    assert!(scenarios.len() >= 14);
    for (name, value) in scenarios {
        let read: PairRecommendation =
            serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(&as_json(&read), value, "{name}");
    }
}

/// Every code in the document, found anywhere in it: the proof that the window has each to word.
fn found(document: &Value, key: &str, value: &str) -> bool {
    match document {
        Value::Object(map) => map
            .iter()
            .any(|(name, inner)| (name == key && inner == value) || found(inner, key, value)),
        Value::Array(items) => items.iter().any(|item| found(item, key, value)),
        _ => false,
    }
}

#[test]
fn the_document_carries_every_code_the_window_must_word() {
    let document = wire();
    for (key, values) in [
        (
            "role",
            &[
                "recommended",
                "better_answers",
                "faster",
                "longer_memory",
                "smaller_download",
                "also_good",
                "manual_setup",
            ][..],
        ),
        ("lead", &["best_balance", "best_but_slow", "only_fit"]),
        ("quality", &["basic", "good", "strong", "very_strong"]),
        ("purpose", &["general", "coding"]),
        ("class", &["fast", "smooth", "slow"]),
        (
            "because",
            &[
                "memory_unread",
                "too_small",
                "disk_short",
                "no_candidates",
                "needs_prepared_model",
                "engine_guided",
                "engine_adopt",
                "no_card",
                "card_memory_unknown",
            ],
        ),
        ("pool", &["card", "system"]),
        ("basis", &["estimated", "measured"]),
    ] {
        for value in values {
            assert!(
                found(&document, key, value),
                "{key} = {value} is not in the document"
            );
        }
    }
    // The kinds of the tagged variants.
    for (key, value) in [
        ("kind", "card"),
        ("kind", "experts_in_memory"),
        ("kind", "processor"),
        ("kind", "measured"),
        ("kind", "estimated"),
        ("kind", "one_button"),
        ("kind", "manual"),
        ("kind", "unknown"),
        ("kind", "automatic"),
        ("kind", "guided"),
        ("kind", "adopt"),
        ("kind", "lowers_memory"),
        ("kind", "no_room"),
        ("kind", "disk_short"),
    ] {
        assert!(
            found(&document, key, value),
            "{key} = {value} is not in the document"
        );
    }
    assert!(document.to_string().contains("\"build_differs\":true"));
    assert!(document.to_string().contains("\"lowered_from\":"));
    assert!(document.to_string().contains("\"here\":true"));
}

#[test]
fn the_document_states_the_shapes_the_window_reads() {
    let wire = wire();
    let top = &wire["card24"]["lists"][0]["top"];
    assert_eq!(top["id"], "qwen3.6-35b-a3b-iq4-xs");
    assert_eq!(top["role"], "recommended");
    assert_eq!(top["lead"], "best_balance");
    assert_eq!(top["setup"], json!({ "kind": "one_button" }));
    assert_eq!(
        top["speed"],
        json!({ "kind": "estimated", "class": "fast" })
    );
    assert_eq!(top["placement"]["kind"], "card");
    assert_eq!(top["engine_route"], json!({ "kind": "automatic" }));
    // The picture reader: on, and each reason it stays off, as the window reads them.
    let reader = |case: &str| wire[case]["lists"][0]["top"]["vision"].clone();
    assert_eq!(
        top["vision"],
        json!({ "bytes": 899_283_680_u64, "on": true, "here": false })
    );
    assert_eq!(
        reader("vision_here"),
        json!({ "bytes": 668_227_264_u64, "on": true, "here": true })
    );
    assert_eq!(
        reader("vision_lowers_memory"),
        json!({ "bytes": 918_166_080_u64, "on": false, "here": false,
                "cost": { "kind": "lowers_memory", "from": 32_768, "to": 16_384 } })
    );
    assert_eq!(
        reader("vision_no_room"),
        json!({ "bytes": 672_423_616_u64, "on": false, "here": false, "cost": { "kind": "no_room" } })
    );
    assert_eq!(
        reader("vision_disk_short"),
        json!({ "bytes": 668_227_264_u64, "on": false, "here": false, "cost": { "kind": "disk_short" } })
    );
    // A pair that reads no images states none.
    let text_only = wire["measured"]["lists"][0]["alternatives"]
        .as_array()
        .expect("alternatives")
        .iter()
        .find(|pair| pair["id"] == "gpt-oss-20b")
        .expect("a text-only alternative");
    assert!(text_only.get("vision").is_none());
    assert_eq!(top["reference_mbit"], 100);
    // An absent optional is a null, and a flag that is off is not written.
    assert_eq!(top["already_here"], Value::Null);
    assert!(top["placement"].get("lowered_from").is_none());
    // `gpu_layers` is written for a processor placement only (0: no layer on the card), also on a PC
    // whose card does not hold the model.
    assert!(top["placement"].get("gpu_layers").is_none());
    for case in ["nocard_16", "small_card_processor"] {
        let placement = &wire[case]["lists"][0]["top"]["placement"];
        assert_eq!(placement["kind"], "processor", "{case}");
        assert_eq!(placement["gpu_layers"], 0, "{case}");
    }
    assert_eq!(
        wire["small_card_processor"]["machine"]["judged_on"],
        json!({ "kind": "card" })
    );
    assert!(wire["card24"].get("skipped").is_none());
    assert_eq!(wire["one_file_skipped"]["skipped"], json!(["broken.toml"]));
    assert_eq!(
        wire["card24"]["machine"]["judged_on"],
        json!({ "kind": "card" })
    );
    assert_eq!(
        wire["nocard_16"]["machine"]["judged_on"],
        json!({ "kind": "processor", "because": "no_card" })
    );
    assert_eq!(
        wire["only_fit"]["lists"][1]["nothing"]["because"],
        "too_small"
    );
    assert_eq!(
        wire["empty"],
        json!({ "basis": "estimated", "machine": null, "lists": [] })
    );
    // The measured speed carries where it was taken.
    let speeds = wire["measured"]["lists"][0]["alternatives"]
        .as_array()
        .expect("alternatives")
        .iter()
        .chain([&wire["measured"]["lists"][0]["top"]])
        .map(|pair| pair["speed"].clone())
        .filter(|speed| speed["kind"] == "measured")
        .collect::<Vec<_>>();
    assert_eq!(speeds.len(), 2);
    assert!(speeds.iter().any(|speed| speed["build_differs"] == true));
    assert!(
        speeds
            .iter()
            .all(|speed| speed["vram_mib"] == 24_576 && speed["gpu_count"] == 1)
    );
}
