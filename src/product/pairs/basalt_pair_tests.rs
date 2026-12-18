//! What the pair machinery makes of a Basalt pack: Qwen3.8 27B as the one file Basalt reads, with
//! the size and the digest the makers publish for it. The candidate is built here rather than read
//! from `pairs/candidates.toml`, and that is the state of things: one button downloads the pack and
//! writes the row that names it (`Offer::is_own_pack`, `setup::validate`, `rank::route_for`), but the
//! judge sizes a launch from the cache of the model, which a `.basalt` pack does not state — Basalt
//! gives its cache as bytes per position (`docs/models/qwen38-27b.md` of the release), not as the
//! head shapes a candidate header holds, and Inference Brain reads nothing inside the pack. So the
//! pair would be listed among those that fit nowhere while stating no need of its own, which
//! `pairs::tier24_tests` refuses of a shipped list; the pack stays off that list until the header can
//! carry a per-position cache figure. Synthetic throughout: nothing reaches the hub, no Basalt is
//! installed or started here.

use super::check;
use super::judge::{self, Pools};
use super::offer::Offer;
use super::progress::PairSetupRequest;
use super::scripted_tests::facts;
use super::setup::{SetupError, validate};
use super::shipped::candidates;
use super::synthetic::{Fixture, machine};
use super::types::PlacementKind;
use crate::backend_kind::{BackendKind, ModelFormat};
use crate::product::service::hf::model_target;
use crate::testkit::TempDir;

const TEXT: &str = r#"
schema = 1

[[candidate]]
id = "qwen38-27b-pack"
label = "Qwen3.8 27B (Basalt NVFP4)"
summary = "One Basalt pack of Qwen3.8 27B: 21.1 GB, Apache-2.0 checkpoint of a Qwen model."
summary_de = "Ein Basalt-Pack von Qwen3.8 27B: 21,1 GB, Apache-2.0-Checkpoint eines Qwen-Modells."
backend = "basalt"
quality = "strong"
purposes = ["general"]
context = 32768
min_context = 8192

[candidate.model]
repo = "jesdga/Qwen3.8-27B-Basalt"
file = "Qwen3.8-27B-QUASAR-NVFP4.basalt"
quant = "NVFP4"
licence = "other"
size_bytes = 21149505930
sha256 = "5ec89e71b4bd461a5abf607825d3cd99e74d2476b8ba087fd690f09a067919ba"

[candidate.header]
context_length = 262144
"#;

const REPO: &str = "jesdga/Qwen3.8-27B-Basalt";
const FILE: &str = "Qwen3.8-27B-QUASAR-NVFP4.basalt";
const BYTES: u64 = 21_149_505_930;

/// The candidate above, as the shipped file's check accepts it.
fn pack() -> Offer {
    check::parse("c.toml", TEXT).expect("a Basalt pack is a candidate")[0].clone()
}

#[test]
fn a_basalt_pack_is_one_file_of_its_own_format_with_a_size_and_a_digest() {
    let offer = pack();
    assert_eq!(offer.backend, BackendKind::Basalt);
    assert_eq!(offer.format(), ModelFormat::Own);
    assert!(offer.is_own_pack(), "the one file is the whole model");
    assert!(!offer.is_folder(), "a pack is one file, not a folder");
    assert!(
        offer.has_download_facts(),
        "one size, one digest, as a GGUF"
    );
    assert_eq!(offer.total_bytes(), Some(BYTES));
    assert!(
        offer.projector.is_none(),
        "the picture reader is inside the pack"
    );
    assert!(
        offer.row_args.is_empty() && offer.extra.is_empty() && offer.floor.is_none(),
        "the file's format rule gives those to a prepared model and to a folder only"
    );
}

#[test]
fn the_one_button_downloads_the_pack_when_basalt_is_registered() {
    let offer = pack();
    let mut fixture = Fixture::new(Some(32), 94);
    fixture.registered = vec![(BackendKind::Basalt, "0.4.1".to_owned())];
    let request = PairSetupRequest {
        id: offer.id.clone(),
        context: offer.context,
        placement: PlacementKind::Card,
    };
    let resolved = validate(
        &request,
        std::slice::from_ref(&offer),
        &fixture.world().engines,
    )
    .expect("the engine is there and the file is one download");
    assert_eq!(resolved.size_bytes, BYTES);
    // Without the engine the same candidate is the pair a person sets up themselves, as for every
    // engine that is not installed and installable on this PC.
    let without = validate(&request, &[offer], &[]).expect_err("no engine, no button");
    assert!(
        matches!(without, SetupError::SetUpByHand { .. }),
        "{without}"
    );
}

/// A pack that states no floor states no need, and no pack states a cache the judge could size a
/// launch from. The two packs that ship state the floor they were measured at, and `needs` answers
/// with it (`basalt_floor_tests` holds the figures).
#[test]
fn a_pack_without_a_floor_states_no_need_and_a_shipped_pack_states_its_measured_floor() {
    let offer = pack();
    assert!(offer.shape().is_none(), "the pack publishes no head shapes");
    assert!(offer.kv().is_none());
    let needs = judge::needs(&offer);
    assert_eq!(
        (needs.card_mib, needs.ram_mib),
        (None, None),
        "what the pair needs cannot be worked out of what the pack states"
    );
    assert!(
        judge::place(&offer, &Pools::of(&machine(Some(32), 94))).is_none(),
        "the judge sizes a launch from the cache of the model"
    );
    let shipped: Vec<_> = candidates()
        .iter()
        .filter(|offer| offer.backend == BackendKind::Basalt)
        .collect();
    assert_eq!(
        shipped.len(),
        4,
        "the 27B, the Flash-Next, the Qwen4 and the Mistral 5 Nano pack"
    );
    for offer in shipped {
        let floor = offer.floor.expect("a shipped pack states its floor");
        let needs = judge::needs(offer);
        assert_eq!(
            (needs.card_mib, needs.ram_mib),
            (Some(floor.memory_mib - floor.ram_mib), Some(floor.ram_mib)),
            "{}: a pair that states no need of its own is not on the shipped list",
            offer.id
        );
    }
}

#[test]
fn the_download_takes_a_pack_by_its_name_and_no_other_ending() {
    let temp = TempDir::new("basalt-pack-download");
    let paths = &facts(&temp).paths;
    let target = model_target(paths, REPO, FILE).expect("a Basalt pack is a file to download");
    assert!(
        target.file_name().is_some_and(|name| name == FILE),
        "{}",
        target.display()
    );
    assert!(
        model_target(paths, REPO, "README.md").is_err(),
        "the ending still decides what the client fetches"
    );
}
