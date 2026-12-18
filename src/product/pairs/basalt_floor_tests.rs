//! What a Basalt pack states as the memory its load needs, and what the judge makes of it. The
//! four packs that ship are the files and the figures of the brief: the sizes and digests are the
//! hub's (the first two files downloaded and checked against it on 2026-11-18), and the first two
//! floors are the load measured on one RTX 5090 (32 GB) with 91 GiB of system memory on Basalt
//! 0.4.1: the 27B pack 16.0 GiB on the card and 2.4 GiB in RAM, the Flash-Next pack 27.5 GiB on
//! the card and 40.3 GiB of page-locked RAM. The Qwen4 pack was not measured here: its floor is
//! the makers' own figures (the published file less the n-gram table the engine reads from the
//! SSD). The Mistral 5 Nano pack is not measured here either: its floor is the makers' hardware
//! figure (one 32 GB Blackwell card, and system RAM about the file's size). Synthetic throughout:
//! nothing reaches the hub and no engine is started.

use super::check;
use super::judge;
use super::offer::Offer;
use super::shipped::candidates;
use crate::backend_kind::BackendKind;

const GIB: u64 = 1024;

/// (id, repository, file, bytes, SHA-256, RAM floor MiB, card plus RAM MiB) of each shipped pack.
const PACKS: [(&str, &str, &str, u64, &str, u64, u64); 4] = [
    (
        "qwen38-27b-basalt",
        "jesdga/Qwen3.8-27B-Basalt",
        "Qwen3.8-27B-QUASAR-NVFP4.basalt",
        21_149_505_930,
        "5ec89e71b4bd461a5abf607825d3cd99e74d2476b8ba087fd690f09a067919ba",
        // 2.4 GiB, rounded up.
        2458,
        // 16.0 GiB on the card, and the RAM above.
        16 * GIB + 2458,
    ),
    (
        "qwen38-flash-next-basalt",
        "jesdga/Qwen3.8-Flash-Next-Basalt",
        "Qwen3.8-FN-NVFP4-DQ6_K.basalt",
        131_681_979_197,
        "177f9b70c63ecd7efd17fc705ad85a8c8253d59e4f04dd10a001b556d15fad33",
        // 40.3 GiB, rounded up.
        41_268,
        // 27.5 GiB on the card, and the RAM above.
        28_160 + 41_268,
    ),
    (
        "qwen4-35b-a3b-basalt",
        "jesdga/Qwen4-35B-A3B-Basalt",
        "Qwen4-35B-A3B-NVFP4.basalt",
        34_384_266_513,
        "09bc931b1a7b8e2544fcc2b9d8c567f72e778fd4b4cbad0d7c21f7a74e3d07c0",
        // 2.0 GiB: the engine's own host part (the Python server, the tokenizer, the CUDA
        // context), the figures of the release's own guide.
        2048,
        // 21.0 GiB on the card: the published file less the n-gram table the engine reads
        // from the SSD, and the RAM above.
        21_540 + 2048,
    ),
    (
        "mistral-5-nano-basalt",
        "jesdga/Mistral-5-Nano-Basalt",
        "Mistral-5-Nano-Preview-MXFP4.basalt",
        59_214_119_810,
        "a4112e8130f4ac34979a4e3b41ef93327786e5cb85a8ccc64d8a25a653fcc200",
        // "plan RAM of about the size of the file": 56,471.5 MiB, rounded up.
        56_472,
        // One 32 GB Blackwell card (30,720 MiB) plus the RAM above.
        30_720 + 56_472,
    ),
];

fn basalt_offers() -> Vec<&'static Offer> {
    candidates()
        .iter()
        .filter(|offer| offer.backend == BackendKind::Basalt)
        .collect()
}

#[test]
fn the_four_packs_are_the_files_and_the_digests_the_hub_states() {
    let offers = basalt_offers();
    let ids: Vec<&str> = offers.iter().map(|offer| offer.id.as_str()).collect();
    assert_eq!(ids, [PACKS[0].0, PACKS[1].0, PACKS[2].0, PACKS[3].0]);
    for (offer, (id, repo, file, bytes, sha256, _, _)) in offers.iter().zip(PACKS) {
        assert_eq!(offer.repo, repo, "{id}");
        assert_eq!(offer.file, file, "{id}");
        assert_eq!(offer.size_bytes, Some(bytes), "{id}");
        assert_eq!(offer.sha256.as_deref(), Some(sha256), "{id}");
        assert!(
            offer.is_own_pack(),
            "{id}: one file of the engine's own format"
        );
    }
}

#[test]
fn each_pack_states_the_floor_it_was_measured_at_and_needs_answers_with_it() {
    for (offer, (id, _, _, _, _, ram_mib, memory_mib)) in basalt_offers().iter().zip(PACKS) {
        let floor = offer.floor.expect("a shipped pack states its floor");
        assert_eq!(
            (floor.ram_mib, floor.memory_mib),
            (ram_mib, memory_mib),
            "{id}"
        );
        let needs = judge::needs(offer);
        assert_eq!(needs.ram_mib, Some(ram_mib), "{id}");
        assert_eq!(needs.card_mib, Some(memory_mib - ram_mib), "{id}");
    }
}

/// The Flash-Next pack asks for much more system memory and card than the 27B and Qwen4 packs,
/// which is what makes the 27B pack the pick of a PC with less (the statements are in
/// `curation_tests`).
#[test]
fn the_flash_next_pack_asks_more_of_system_memory_and_card_than_the_27b_and_qwen4_packs() {
    let offers = basalt_offers();
    let needs = |id: &str| {
        judge::needs(
            offers
                .iter()
                .find(|offer| offer.id == id)
                .unwrap_or_else(|| panic!("{id}: a shipped pack")),
        )
    };
    let (small, large, qwen4) = (
        needs("qwen38-27b-basalt"),
        needs("qwen38-flash-next-basalt"),
        needs("qwen4-35b-a3b-basalt"),
    );
    assert!(large.ram_mib > small.ram_mib);
    assert!(large.card_mib > small.card_mib);
    assert!(large.ram_mib > qwen4.ram_mib);
    assert!(large.card_mib > qwen4.card_mib);
}

const PACK: &str = r#"
schema = 1

[[candidate]]
id = "a-pack"
label = "A pack"
summary = "One Basalt pack."
summary_de = "Ein Basalt-Pack."
backend = "basalt"
quality = "strong"
purposes = ["general"]
context = 32768
min_context = 8192

[candidate.model]
repo = "someone/A-Pack"
file = "A-Pack.basalt"
quant = "NVFP4"
licence = "other"
size_bytes = 1000000
sha256 = "5ec89e71b4bd461a5abf607825d3cd99e74d2476b8ba087fd690f09a067919ba"

[candidate.header]
context_length = 262144
"#;

/// A pack may state a floor and nothing else of a preparation: its row, extra files and steps stay
/// the business of the engine and of the prepared formats.
#[test]
fn a_pack_may_state_a_floor_and_no_other_part_of_a_preparation() {
    let with_floor = format!("{PACK}\n[candidate.floor]\nram_mib = 2458\nmemory_mib = 18842\n");
    let offers = check::parse("c.toml", &with_floor).expect("a pack states a floor");
    assert_eq!(offers[0].floor.map(|floor| floor.memory_mib), Some(18842));

    let with_args = format!("{PACK}\nrow_args = [\"--kv\", \"int8\"]\n");
    let error = check::parse("c.toml", &with_args).expect_err("a pack states no row arguments");
    assert!(error.to_string().contains("row_args"), "{error}");
}
