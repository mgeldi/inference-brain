//! The speed model: the bytes each token reads, the bandwidth of the card by its name and by its
//! memory size, the class boundaries, the estimate against the 16 measured figures of one rig, the
//! measured figure that replaces an estimate only on hardware of this PC's class, and the shipped
//! measurement (`pairs::MEASURED`) speaking for a PC of the rig's class.

use super::gpus::class_gbps;
use super::judge::{self, Pools};
use super::offer::Offer;
use super::speed::{
    CARD_EFFICIENCY, PER_TOKEN_SECONDS, SYSTEM_BANDWIDTH_GBPS, SYSTEM_EFFICIENCY,
    WORKING_DEPTH_TOKENS, active_bytes, class_of, estimated_tps, estimated_tps_at, speed_of,
};
use super::synthetic::{
    Fixture, GIB, figure, machine, machine_mib, rig, sharded_file, shipped_offer, tested,
};
use super::types::{PairSpeed, Placement, PlacementKind, SpeedClass};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Library, Machine};
use crate::product::{GpuDevice, HardwareInventory};
use crate::testkit::TempDir;

/// MiB, for the bytes of a cache the judge's arithmetic sizes in whole MiB.
const MIB: u64 = 1_048_576;

/// The placement a measured figure was taken with: `kind`, at the candidate's own context. The
/// fields the estimate does not read are empty.
fn measured_placement(kind: PlacementKind, context: u32) -> Placement {
    Placement {
        kind,
        context,
        lowered_from: None,
        card_mib: None,
        ram_mib: None,
        gpu_layers: None,
        low_ram: false,
    }
}

/// The bytes of the cache of `depth` tokens, by the arithmetic the judge sizes the offered context
/// with: the shape of the candidate's header at the engine's default precision, in whole MiB.
fn kv_bytes(offer: &Offer, depth: u64) -> f64 {
    let cache = offer
        .kv()
        .expect("the shipped header sizes a cache")
        .mib(depth, 1);
    cache.saturating_mul(MIB) as f64
}

/// The 16 measured figures the estimate is fitted on, decode tokens per second. **Rig:** RTX 5090
/// 32 GiB (32607 MiB), Ryzen 7 9800X3D, 91 GiB DDR5 (93184 MiB). **Engine build:** llama.cpp
/// `b11574` (`ubuntu-cuda-13.4-x64`). **Method:** `llama-bench -fa on -n 128`, the `card` rows with
/// `-ngl 99` at the bench's own shallow depth (0 here), the `card16k` rows with `-d 16384`, the
/// `experts` rows with `-ncmoe 99 -t 8` and the `cpu` rows with `-ngl 0 -t 8`, the last two at the
/// bench's depth too. `None` is a flavour the rig did not run.
const MEASURED: [(&str, PlacementKind, u64, Option<f64>); 20] = [
    ("qwen3-4b", PlacementKind::Card, 0, Some(405.2)),
    ("qwen3-4b", PlacementKind::Card, 16_384, Some(244.6)),
    ("qwen3-4b", PlacementKind::ExpertsInMemory, 0, None),
    ("qwen3-4b", PlacementKind::Processor, 0, Some(23.9)),
    ("qwen3-8b", PlacementKind::Card, 0, Some(270.7)),
    ("qwen3-8b", PlacementKind::Card, 16_384, Some(189.4)),
    ("qwen3-8b", PlacementKind::ExpertsInMemory, 0, None),
    ("qwen3-8b", PlacementKind::Processor, 0, Some(13.0)),
    ("qwen3-14b", PlacementKind::Card, 0, Some(163.3)),
    ("qwen3-14b", PlacementKind::Card, 16_384, Some(132.4)),
    ("qwen3-14b", PlacementKind::ExpertsInMemory, 0, None),
    ("qwen3-14b", PlacementKind::Processor, 0, None),
    (
        "qwen3-30b-a3b-instruct-2507",
        PlacementKind::Card,
        0,
        Some(400.2),
    ),
    (
        "qwen3-30b-a3b-instruct-2507",
        PlacementKind::Card,
        16_384,
        Some(282.7),
    ),
    (
        "qwen3-30b-a3b-instruct-2507",
        PlacementKind::ExpertsInMemory,
        0,
        Some(48.1),
    ),
    (
        "qwen3-30b-a3b-instruct-2507",
        PlacementKind::Processor,
        0,
        Some(29.6),
    ),
    ("gpt-oss-20b", PlacementKind::Card, 0, Some(419.4)),
    ("gpt-oss-20b", PlacementKind::Card, 16_384, Some(374.7)),
    ("gpt-oss-20b", PlacementKind::ExpertsInMemory, 0, Some(44.4)),
    ("gpt-oss-20b", PlacementKind::Processor, 0, Some(23.7)),
];

#[test]
fn a_dense_model_reads_its_whole_file_and_a_mixture_of_experts_only_the_experts_it_uses() {
    let dense = shipped_offer("qwen3-8b");
    assert_eq!(active_bytes(dense), dense.size_bytes);
    let moe = shipped_offer("qwen3-30b-a3b-instruct-2507");
    let (size, dense_bytes) = (
        moe.size_bytes.expect("a size"),
        moe.header.dense_bytes.expect("dense bytes"),
    );
    // 8 of 128 experts work on each token.
    assert_eq!(
        active_bytes(moe),
        Some(dense_bytes + (size - dense_bytes) * 8 / 128)
    );
}

#[test]
fn a_token_reads_the_dense_bytes_and_its_experts_of_every_shard_but_not_the_table() {
    let offer = &super::check::parse("s.toml", &sharded_file()).expect("valid")[0];
    let (total, dense) = (5_027_783_488 + 42_949_672_960, 1_073_741_824);
    let table = offer.header.table_bytes.expect("a table");
    // 4 of 64 experts work on each token.
    assert_eq!(
        active_bytes(offer),
        Some(dense + (total - dense - table) * 4 / 64)
    );
}

#[test]
fn the_classes_change_at_twelve_and_thirty_tokens_a_second() {
    assert_eq!(class_of(30.0), SpeedClass::Fast);
    assert_eq!(class_of(29.99), SpeedClass::Smooth);
    assert_eq!(class_of(12.0), SpeedClass::Smooth);
    assert_eq!(class_of(11.99), SpeedClass::Slow);
    assert_eq!(class_of(0.0), SpeedClass::Slow);
}

#[test]
fn a_card_is_assumed_a_bandwidth_by_its_memory() {
    for (card_mib, gbps) in [
        (8 * GIB, 300),
        (8 * GIB + 1, 400),
        (12 * GIB, 400),
        (12 * GIB + 1, 450),
        (16 * GIB, 450),
        (16 * GIB + 1, 900),
        (24 * GIB, 900),
        (24 * GIB + 1, 1_000),
    ] {
        assert_eq!(class_gbps(card_mib), gbps, "{card_mib} MiB");
    }
}

#[test]
fn the_estimate_is_the_bandwidth_of_the_memory_the_active_bytes_sit_in() {
    let dense = shipped_offer("qwen3-8b");
    let size = dense.size_bytes.expect("a size") as f64;
    let on_card = Pools::of(&machine(Some(24), 64));
    let placement = judge::place(dense, &on_card).expect("on the card");
    let depth = (u64::from(placement.context) / 2).min(WORKING_DEPTH_TOKENS);
    let tps = estimated_tps(dense, &placement, &on_card).expect("an estimate");
    let expected =
        1.0 / ((size + kv_bytes(dense, depth)) / (900e9 * CARD_EFFICIENCY) + PER_TOKEN_SECONDS);
    assert!((tps - expected).abs() < 1e-6, "{tps} against {expected}");
    // The processor: the same bytes, at the bandwidth of system memory.
    let on_processor = Pools::of(&machine(None, 32));
    let placement = judge::place(dense, &on_processor).expect("on the processor");
    assert_eq!(placement.kind, PlacementKind::Processor);
    let depth = (u64::from(placement.context) / 2).min(WORKING_DEPTH_TOKENS);
    let tps = estimated_tps(dense, &placement, &on_processor).expect("an estimate");
    let expected = 1.0
        / ((size + kv_bytes(dense, depth)) / (SYSTEM_BANDWIDTH_GBPS * 1e9 * SYSTEM_EFFICIENCY)
            + PER_TOKEN_SECONDS);
    assert!((tps - expected).abs() < 1e-6, "{tps} against {expected}");
    // A mixture of experts with its experts in system memory: the shared bytes and the cache at the
    // card's rate, the used experts at the system's, and the token's own cost over all of it.
    let moe = shipped_offer("gpt-oss-20b");
    let small = Pools::of(&machine(Some(8), 16));
    let placement = judge::place(moe, &small).expect("experts in memory");
    assert_eq!(placement.kind, PlacementKind::ExpertsInMemory);
    let depth = (u64::from(placement.context) / 2).min(WORKING_DEPTH_TOKENS);
    let (total, shared) = (
        moe.size_bytes.expect("a size") as f64,
        moe.header.dense_bytes.expect("dense bytes") as f64,
    );
    let used = (total - shared) * 4.0 / 32.0;
    let expected = 1.0
        / ((shared + kv_bytes(moe, depth)) / (300e9 * CARD_EFFICIENCY)
            + used / (60e9 * SYSTEM_EFFICIENCY)
            + PER_TOKEN_SECONDS);
    let tps = estimated_tps(moe, &placement, &small).expect("an estimate");
    assert!((tps - expected).abs() < 1e-6, "{tps} against {expected}");
}

#[test]
fn the_depth_is_half_the_offered_context_and_never_more_than_sixteen_thousand() {
    let offer = shipped_offer("qwen3-8b");
    let pools = Pools::of(&machine(Some(24), 64));
    // Offered at 32768: the estimate is the estimate at 16384 tokens of cache, the most there is.
    let placement = judge::place(offer, &pools).expect("on the card");
    assert_eq!(placement.context, 32_768);
    let at_depth =
        estimated_tps_at(offer, &placement, &pools, WORKING_DEPTH_TOKENS).expect("an estimate");
    let offered = estimated_tps(offer, &placement, &pools).expect("an estimate");
    assert!(
        (at_depth - offered).abs() < 1e-9,
        "{at_depth} against {offered}"
    );
    // The judge lowers the context to 16384: half of it, 8192 tokens, is the depth then.
    let lowered = Pools::of(&machine(Some(12), 64));
    let placement = judge::place(offer, &lowered).expect("placed lower");
    assert_eq!(
        (placement.context, placement.lowered_from),
        (16_384, Some(32_768))
    );
    let at_depth = estimated_tps_at(offer, &placement, &lowered, 8_192).expect("an estimate");
    let offered = estimated_tps(offer, &placement, &lowered).expect("an estimate");
    assert!(
        (at_depth - offered).abs() < 1e-9,
        "{at_depth} against {offered}"
    );
    // A cache of nothing counts the weights alone, and is the faster of the two.
    let bare = estimated_tps_at(offer, &placement, &lowered, 0).expect("an estimate");
    assert!(
        bare > offered,
        "the cache of a depth is read too: {bare} against {offered}"
    );
}

#[test]
fn an_unknown_card_falls_back_to_the_class_of_its_memory() {
    let named = Pools::of(&rig());
    assert_eq!(
        named.card_gbps,
        Some(1792),
        "the table's figure for an RTX 5090"
    );
    // The synthetic machine's "Example Card" is in no table: the memory-size classes stay, with
    // their unchanged figures.
    assert_eq!(Pools::of(&machine(Some(24), 64)).card_gbps, Some(900));
    assert_eq!(
        Pools::of(&machine_mib(32_607, 93_184)).card_gbps,
        Some(1_000),
        "the same memory, unnamed"
    );
    assert_eq!(
        Pools::of(&machine(None, 32)).card_gbps,
        None,
        "no card, no bandwidth"
    );
    // The estimate runs on the bandwidth of the name, not of the class: the same model on the same
    // memory, named and unnamed.
    let offer = shipped_offer("qwen3-8b");
    let placement = measured_placement(PlacementKind::Card, 32_768);
    let unnamed = Pools::of(&machine_mib(32_607, 93_184));
    let by_name = estimated_tps_at(offer, &placement, &named, 0).expect("an estimate");
    let by_class = estimated_tps_at(offer, &placement, &unnamed, 0).expect("an estimate");
    assert!(
        by_name > by_class * 1.5,
        "1792 GB/s against the class's 1000: {by_name} against {by_class}"
    );
}

#[test]
fn unnamed_processor_graphics_read_the_system_memory_and_its_measured_figure() {
    // A 780M with 16 GiB assigned: the class of its size (450 GB/s) would be a card's.
    let apu = Machine::of(&HardwareInventory {
        memory_bytes: Some(48 << 30),
        gpu: vec![GpuDevice {
            name: "AMD Radeon 780M Graphics".to_owned(),
            memory_mib: Some(16 * 1024),
            driver: None,
            compute_cap: None,
        }],
        processor_graphics: true,
        ..HardwareInventory::default()
    });
    let pools = Pools::of(&apu);
    assert_eq!((pools.card_mib, pools.card_gbps), (Some(16 * 1024), None));
    let offer = shipped_offer("qwen3-8b");
    let placement = measured_placement(PlacementKind::Card, 8_192);
    let on_apu = estimated_tps_at(offer, &placement, &pools, 0).expect("an estimate");
    let processor = measured_placement(PlacementKind::Processor, 8_192);
    let on_system = estimated_tps_at(offer, &processor, &pools, 0).expect("an estimate");
    assert!(
        (on_apu - on_system).abs() < on_system * 1e-9,
        "the same memory at the same share: {on_apu} against {on_system}"
    );
    let measured = Pools {
        system_gbps: Some(120.0),
        ..pools
    };
    let faster = estimated_tps_at(offer, &placement, &measured, 0).expect("an estimate");
    assert!(faster > on_apu, "this PC's measured figure moves it too");
}

#[test]
fn the_bandwidth_of_the_largest_card_is_the_one_the_estimate_reads() {
    // Several cards: the name of the one with the most memory speaks, wherever it stands in the
    // inventory.
    let cards = Machine::of(&HardwareInventory {
        memory_bytes: Some(64 << 30),
        gpu: [
            ("NVIDIA GeForce RTX 4060", 8_192_u64),
            ("NVIDIA GeForce RTX 5090", 32_607),
        ]
        .map(|(name, mib)| GpuDevice {
            name: (*name).to_owned(),
            memory_mib: Some(mib),
            driver: None,
            compute_cap: None,
        })
        .to_vec(),
        ..HardwareInventory::default()
    });
    assert_eq!(Pools::of(&cards).card_gbps, Some(1_792));
}

#[test]
fn the_cache_of_a_depth_is_the_headers_own_dimensions() {
    // Qwen3 8B: 36 layers of 8 key/value heads of 128 values of keys and 128 of values, at f16:
    // 144 KiB a token, so 2304 MiB at the working depth of 16384.
    let qwen = shipped_offer("qwen3-8b");
    assert_eq!(kv_bytes(qwen, 16_384), 2_304.0 * MIB as f64);
    // gpt-oss 20B states a 128-token window, and the curated header of a candidate states no
    // pattern of which layers slide: the judge's arithmetic then counts every layer over the depth
    // (24 layers of 8 heads of 64 + 64 values at f16, 48 KiB a token). A model file that states its
    // pattern is sized with the sliding layers capped at their window (`launch::kv_size`).
    let oss = shipped_offer("gpt-oss-20b");
    assert_eq!(kv_bytes(oss, 16_384), 768.0 * MIB as f64);
    assert_eq!(kv_bytes(oss, 256), 12.0 * MIB as f64);
    // A depth of nothing is no cache at all.
    assert_eq!(kv_bytes(qwen, 0), 0.0);
}

#[test]
fn the_estimate_of_the_measured_rig_is_within_a_third_of_every_measured_figure() {
    let pools = Pools::of(&rig());
    assert_eq!(pools.card_gbps, Some(1792), "the rig's card, by its name");
    let (mut sum, mut worst, mut rows): (f64, f64, u32) = (0.0, 0.0, 0);
    for (id, kind, depth, measured) in MEASURED {
        let Some(measured) = measured else {
            continue; // the rig ran this candidate no such way
        };
        let offer = shipped_offer(id);
        let placement = measured_placement(kind, offer.context);
        let tps = estimated_tps_at(offer, &placement, &pools, depth).expect("an estimate");
        let off = (tps - measured).abs() / measured;
        assert!(
            off <= 0.30,
            "{id} as {kind:?} at a depth of {depth}: {tps:.1} against the measured {measured:.1}, \
             {:.1} % off",
            off * 100.0
        );
        sum += off;
        worst = worst.max(off);
        rows += 1;
    }
    assert_eq!(rows, 16, "the 16 figures of the rig, none left out");
    let mean = sum / f64::from(rows);
    assert!(
        mean < 0.12,
        "the fit of the constants: a mean of {:.1} % over the 16 figures, the worst {:.1} %",
        mean * 100.0,
        worst * 100.0
    );
}

#[test]
fn the_measured_rig_runs_every_measured_candidate_on_its_card() {
    // Why the `card` and `card16k` rows of the table are what this PC's estimate is asked for: the
    // judge places all five candidates wholly on the rig's 32 GiB card.
    let pools = Pools::of(&rig());
    for id in [
        "qwen3-4b",
        "qwen3-8b",
        "qwen3-14b",
        "qwen3-30b-a3b-instruct-2507",
        "gpt-oss-20b",
    ] {
        let placement = judge::place(shipped_offer(id), &pools).expect("placed");
        assert_eq!(
            placement.kind,
            PlacementKind::Card,
            "{id} on the rig's card"
        );
    }
}

fn shown(fixture: &Fixture, id: &str) -> (f64, PairSpeed) {
    let world = fixture.world();
    let offer = shipped_offer(id);
    let placement = judge::place(offer, &world.pools).expect("placed");
    let speed = speed_of(offer, &placement, &world).expect("a speed");
    (speed.tokens_per_second, speed.shown)
}

#[test]
fn a_measured_figure_of_the_same_class_replaces_the_estimate() {
    let mut fixture = Fixture::new(Some(24), 64);
    let (estimate, shown_before) = shown(&fixture, "qwen3-8b");
    assert!(matches!(shown_before, PairSpeed::Estimated { .. }));
    // A card of 16 GiB is within a factor of two of 24 GiB: the same class.
    fixture.evidence = vec![figure("qwen3-8b", tested(), 71.5, 16)];
    let (rate, speed) = shown(&fixture, "qwen3-8b");
    assert!((rate - 71.5).abs() < f64::EPSILON && (rate - estimate).abs() > 1.0);
    let PairSpeed::Measured {
        tokens_per_second,
        build,
        build_differs,
        measured_on,
        vram_mib,
        gpu_count,
        ram_mib,
        ..
    } = speed
    else {
        panic!("a measured speed, got {speed:?}");
    };
    assert!((tokens_per_second - 71.5).abs() < f64::EPSILON);
    assert_eq!(build, tested());
    assert_eq!(measured_on, "2026-10-12");
    assert_eq!(
        (vram_mib, gpu_count, ram_mib),
        (Some(16 * GIB), Some(1), Some(64 * GIB))
    );
    // The machine installs the tested build, and this is its figure.
    assert!(!build_differs);
    // It is a figure for that model only: another one stays an estimate.
    assert!(matches!(
        shown(&fixture, "qwen3-14b").1,
        PairSpeed::Estimated { .. }
    ));
}

#[test]
fn a_figure_from_a_card_three_times_off_is_ignored() {
    let mut fixture = Fixture::new(Some(24), 64);
    for card_gib in [8, 72] {
        fixture.evidence = vec![figure("qwen3-8b", tested(), 71.5, card_gib)];
        assert!(
            matches!(shown(&fixture, "qwen3-8b").1, PairSpeed::Estimated { .. }),
            "a {card_gib} GiB card is not this PC's class"
        );
    }
    // Neither does a figure for another number of cards, or the processor flavour.
    let mut two_cards = figure("qwen3-8b", tested(), 71.5, 24);
    two_cards.gpu_count = Some(2);
    let mut cpu = figure("qwen3-8b", tested(), 71.5, 24);
    cpu.flavour = "cpu".to_owned();
    fixture.evidence = vec![two_cards, cpu];
    assert!(matches!(
        shown(&fixture, "qwen3-8b").1,
        PairSpeed::Estimated { .. }
    ));
}

#[test]
fn the_figure_of_another_build_says_so_and_the_median_counts() {
    let mut fixture = Fixture::new(Some(24), 64);
    // Only a newer build than the one the product installs was measured, three times.
    fixture.evidence = vec![
        figure("qwen3-8b", "b99999", 60.0, 24),
        figure("qwen3-8b", "b99999", 140.0, 24),
        figure("qwen3-8b", "b99999", 62.0, 24),
    ];
    let (rate, speed) = shown(&fixture, "qwen3-8b");
    assert!(
        (rate - 62.0).abs() < f64::EPSILON,
        "the median, not the best"
    );
    let PairSpeed::Measured {
        build,
        build_differs,
        ..
    } = speed
    else {
        panic!("a measured speed");
    };
    assert_eq!(build, "b99999");
    assert!(build_differs);
}

#[test]
fn the_shipped_measurement_of_qwen3_8b_speaks_on_the_rig_it_was_taken_on() {
    // The evidence the engine ranking and the pairs build for every PC: the shipped measurements.
    let temp = TempDir::new("shipped-qwen3-8b");
    let shipped = Library::default().read(&temp.join("recipes"));
    let mut fixture = Fixture::on(rig());
    fixture.evidence = shipped.evidence;
    let (rate, speed) = shown(&fixture, "qwen3-8b");
    let PairSpeed::Measured {
        tokens_per_second,
        build,
        build_differs,
        measured_on,
        vram_mib,
        gpu_count,
        ram_mib,
        flavour,
    } = speed
    else {
        panic!("the shipped measurement must speak on the rig it was taken on, got {speed:?}");
    };
    // The figure itself, not a class: the 281.4 tokens a second of the shipped recipe.
    assert!(
        (rate - 281.4).abs() < f64::EPSILON,
        "the rate the ranking orders by"
    );
    assert!(
        (tokens_per_second - 281.4).abs() < f64::EPSILON,
        "the figure shown"
    );
    assert_eq!(build, "b11960");
    assert_eq!(flavour, "cuda-13.4");
    // The pin moved on (b12359) and nobody measured it yet: the figure of the former pin speaks,
    // as a figure of another build.
    assert_ne!(tested(), "b11960");
    assert!(build_differs, "b11960 is not the build the person gets");
    assert_eq!(measured_on, "2026-11-03");
    assert_eq!(
        (vram_mib, gpu_count, ram_mib),
        (Some(32_607), Some(1), Some(93_184)),
        "the rig the recipe states"
    );
    // A PC that still has the former pin installed gets its own build's figure.
    fixture.registered = vec![(BackendKind::LlamaCpp, "b11960".to_owned())];
    let (_, own) = shown(&fixture, "qwen3-8b");
    let PairSpeed::Measured {
        build,
        build_differs,
        ..
    } = own
    else {
        panic!("the shipped measurement speaks for its own build, got {own:?}");
    };
    assert_eq!((build.as_str(), build_differs), ("b11960", false));
}

#[test]
fn a_figure_counts_only_when_it_was_measured_the_way_this_pc_runs_the_model() {
    // Qwen3 30B-A3B runs wholly on a 24 GiB card, and with its experts in system memory on a 12 GiB
    // or a 16 GiB one. Both cards are within a factor of two of the measured rig, so the class rule
    // of the engine ranking lets the figure through; the placement must not.
    let id = "qwen3-30b-a3b-instruct-2507";
    let on_rig = figure(id, tested(), 91.5, 24);
    for (card_gib, ram_gib, kind, measured) in [
        (24, 64, PlacementKind::Card, true),
        (16, 64, PlacementKind::ExpertsInMemory, false),
        (12, 64, PlacementKind::ExpertsInMemory, false),
    ] {
        let mut fixture = Fixture::new(Some(card_gib), ram_gib);
        fixture.evidence = vec![on_rig.clone()];
        let world = fixture.world();
        let placement = judge::place(shipped_offer(id), &world.pools).expect("placed");
        assert_eq!(placement.kind, kind, "{card_gib} GiB card");
        let (_, speed) = shown(&fixture, id);
        assert_eq!(
            matches!(speed, PairSpeed::Measured { .. }),
            measured,
            "{card_gib} GiB card: {speed:?}"
        );
    }
    // A figure from a rig that states no system memory places no experts there: the same.
    let mut blind = figure(id, tested(), 91.5, 16);
    blind.ram_mib = None;
    let mut fixture = Fixture::new(Some(16), 64);
    fixture.evidence = vec![blind];
    assert!(matches!(shown(&fixture, id).1, PairSpeed::Estimated { .. }));
    // A figure measured with the experts in memory counts on a PC that runs them there, and not on
    // one that holds the model wholly on its card.
    let experts = figure(id, tested(), 33.0, 16);
    let mut small = Fixture::new(Some(12), 64);
    small.evidence = vec![experts.clone()];
    assert!(matches!(shown(&small, id).1, PairSpeed::Measured { .. }));
    let mut big = Fixture::new(Some(24), 64);
    big.evidence = vec![experts];
    assert!(matches!(shown(&big, id).1, PairSpeed::Estimated { .. }));
}
