//! The judge against the daemon's own arithmetic: the expected numbers are worked out here from
//! `EstimateInput`, the resident rule and the reserves, not written by hand.

use super::judge::{self, DISK_MARGIN_BYTES, Needs, Pools};
use super::offer::Offer;
use super::synthetic::{
    GIB, PREPARED_TAIL, machine, machine_mib, prepared_file, sharded_file, shipped_offer,
};
use super::types::{JudgedOn, PlacementKind, Pool, ProcessorBecause};
use crate::backend_kind::fit_rules::STRATA_ENGINE_HOST_MIB;
use crate::launch::estimate::{EstimateInput, FIXED_MIB};
use crate::launch::projector::ProjectorBytes;
use crate::product::engine_recommendation::Machine;
use crate::product::{GpuDevice, HardwareInventory};

const MIB: u64 = 1_048_576;

fn pools(card_gib: Option<u64>, ram_gib: u64) -> Pools {
    Pools::of(&machine(card_gib, ram_gib))
}

/// The estimate of `weights` bytes standing on the card with the cache of `offer` at `tokens`.
fn estimate_total(offer: &Offer, weights: u64, tokens: u32) -> u64 {
    EstimateInput {
        kind: offer.backend,
        weights_bytes: Some(weights),
        offloads_weights: false,
        weights_on_the_card: true,
        tokens: u64::from(tokens),
        copies: 1,
        kv: offer.kv(),
        projector: ProjectorBytes::Absent,
    }
    .parts()
    .total_mib
    .expect("the estimate is whole")
}

/// What the card must hold for `offer` at `tokens`, and the budget a `card_mib` card leaves.
fn card_need(offer: &Offer, tokens: u32) -> u64 {
    estimate_total(offer, offer.size_bytes.expect("a size"), tokens)
}

/// What a prepared model's row keeps on a `card_mib` card: the least the card must hold, the
/// screen reserve the setup writes, and the experts, as many as the card has room for.
fn prepared_card(offer: &Offer, dense: u64, experts: u64, card_mib: u64) -> u64 {
    // the reserve the setup writes: 2717 MiB, or a twelfth of the card when that is more
    let least = estimate_total(offer, dense, 32_768) + 2_717.max(card_mib / 16).max(card_mib / 12);
    (least + experts).min(card_budget(card_mib))
}

fn card_budget(card_mib: u64) -> u64 {
    card_mib - 1_024.max(card_mib / 16)
}

#[test]
fn qwen3_8b_steps_down_the_context_ladder_as_the_card_shrinks() {
    let offer = shipped_offer("qwen3-8b");
    let at = |tokens| card_need(offer, tokens);
    // The 8 GiB card cannot hold the model even at its least context: with the memory to run it, the
    // model is placed on the processor, with no layer on the card.
    assert!(at(8_192) > card_budget(8 * GIB));
    let eight = judge::place(offer, &pools(Some(8), 64)).expect("on the processor");
    assert_eq!(eight.kind, PlacementKind::Processor);
    assert_eq!(eight.gpu_layers, Some(0));
    assert_eq!(eight.card_mib, None);
    // Without the memory for that it is placed nowhere.
    assert_eq!(judge::place(offer, &pools(Some(8), 8)), None);
    // The 12 GiB card holds 16K but not 32K.
    assert!(at(32_768) > card_budget(12 * GIB) && at(16_384) <= card_budget(12 * GIB));
    let twelve = judge::place(offer, &pools(Some(12), 64)).expect("fits at 16K");
    assert_eq!(twelve.kind, PlacementKind::Card);
    assert_eq!(twelve.context, 16_384);
    assert_eq!(twelve.lowered_from, Some(32_768));
    assert_eq!(twelve.card_mib, Some(at(16_384)));
    assert_eq!(twelve.ram_mib, None);
    // The engine decides how many layers a card placement puts on the card.
    assert_eq!(twelve.gpu_layers, None);
    // The 16 and 24 GiB cards hold the whole 32K.
    for gib in [16, 24] {
        assert!(at(32_768) <= card_budget(gib * GIB));
        let placement = judge::place(offer, &pools(Some(gib), 64)).expect("fits at 32K");
        assert_eq!(placement.context, 32_768);
        assert_eq!(placement.lowered_from, None);
        assert_eq!(placement.card_mib, Some(at(32_768)));
    }
}

#[test]
fn the_card_reserve_is_decided_to_the_mebibyte() {
    let offer = shipped_offer("qwen3-8b");
    let need = card_need(offer, 32_768);
    // Below 16 GiB the reserve is its floor of 1024 MiB: the card that leaves exactly the need fits.
    let exact = need + 1_024;
    let at_edge = judge::place(offer, &Pools::of(&machine_mib(exact, 65_536))).expect("fits");
    assert_eq!(at_edge.context, 32_768);
    let under = judge::place(offer, &Pools::of(&machine_mib(exact - 1, 65_536))).expect("fits");
    assert_eq!(under.context, 16_384);
    // Past 16 GiB the reserve is a sixteenth of the card.
    let big = shipped_offer("qwen3-32b");
    let need = card_need(big, 32_768);
    let smallest = (1..)
        .map(|extra| need * 16 / 15 + extra - 8)
        .find(|card| card_budget(*card) >= need)
        .expect("a card is large enough");
    let fits = judge::place(big, &Pools::of(&machine_mib(smallest, 65_536))).expect("fits");
    assert_eq!(fits.context, 32_768);
    let short = judge::place(big, &Pools::of(&machine_mib(smallest - 1, 65_536))).expect("fits");
    assert!(short.context < 32_768);
}

#[test]
fn a_prepared_model_is_placed_with_its_experts_in_memory_above_its_floor_only() {
    let text = prepared_file(PREPARED_TAIL);
    let offer = &super::check::parse("p.toml", &text).expect("valid")[0];
    let at = |card_mib, ram_mib| judge::place(offer, &Pools::of(&machine_mib(card_mib, ram_mib)));
    // The floor is 48000 MiB of system memory and 62000 MiB with the largest card.
    let placed = at(16 * GIB, 48_000).expect("above both thresholds");
    assert_eq!(placed.kind, PlacementKind::ExpertsInMemory);
    let dense = offer.header.dense_bytes.expect("dense bytes");
    let experts = (offer.size_bytes.expect("a size") - dense) / MIB;
    // The engine fills the card with experts: the card holds the least it must, the screen reserve
    // the setup writes and as many experts as fit, the figure the model list shows for that row.
    assert_eq!(
        placed.card_mib,
        Some(prepared_card(offer, dense, experts, 16 * GIB))
    );
    // system memory holds the experts and the engine's own host part beside them
    assert_eq!(placed.ram_mib, Some(experts + STRATA_ENGINE_HOST_MIB));
    assert!(
        at(16 * GIB, 47_999).is_none(),
        "system memory is below its threshold"
    );
    assert!(
        at(13_999, 48_000).is_none(),
        "card and memory are below theirs"
    );
    assert!(at(14_000, 48_000).is_some());
    // Prepared candidates are never placed on a machine with no card.
    assert!(at(0, 128 * GIB).is_none());
}

#[test]
fn a_model_in_shards_puts_its_dense_bytes_on_the_card_and_all_the_rest_in_memory() {
    let offer = &super::check::parse("s.toml", &sharded_file()).expect("valid")[0];
    let total = offer.total_bytes().expect("a size");
    let dense = offer.header.dense_bytes.expect("dense bytes");
    let table = offer.header.table_bytes.expect("a table");
    let placed = judge::place(offer, &Pools::of(&machine_mib(16 * GIB, 64 * GIB)))
        .expect("the dense bytes fit the card");
    assert_eq!(placed.kind, PlacementKind::ExpertsInMemory);
    // The card holds the dense bytes and the experts its cache takes, never the table: with the
    // table in it, the model would not be placed.
    let experts = (total - dense - table) / MIB;
    assert_eq!(
        placed.card_mib,
        Some(prepared_card(offer, dense, experts, 16 * GIB))
    );
    assert!(dense + table > 16 * GIB * MIB);
    // System memory holds the other shard's experts; the table is read from disk and stands in
    // neither pool.
    assert_eq!(
        placed.ram_mib,
        Some((total - dense - table) / MIB + STRATA_ENGINE_HOST_MIB)
    );
}

#[test]
fn a_mixture_of_experts_model_keeps_its_experts_in_system_memory_when_the_card_is_small() {
    let offer = shipped_offer("gpt-oss-20b");
    let pools = pools(Some(8), 16);
    let placement = judge::place(offer, &pools).expect("experts in memory");
    assert_eq!(placement.kind, PlacementKind::ExpertsInMemory);
    assert_eq!(placement.context, 32_768);
    let dense = offer.header.dense_bytes.expect("dense bytes");
    // The card holds the shared tensors, the allowance and the cache: an estimate of the dense bytes.
    assert_eq!(
        placement.card_mib,
        Some(estimate_total(offer, dense, 32_768))
    );
    let experts = (offer.size_bytes.expect("a size") - dense) / MIB;
    assert_eq!(placement.ram_mib, Some(experts));
    assert!(placement.card_mib.expect("card") <= card_budget(8 * GIB));
    assert!(experts <= 16 * GIB - 4_096);
    // No system memory read: no experts placement, and the model is too big for the card.
    let no_ram = Pools {
        ram_mib: None,
        ..pools
    };
    assert_eq!(judge::place(offer, &no_ram), None);
    // Too little system memory for the experts.
    assert_eq!(
        judge::place(
            offer,
            &Pools {
                ram_mib: Some(8 * GIB),
                ..pools
            }
        ),
        None
    );
}

#[test]
fn a_dense_model_never_gets_experts_in_memory_or_partial_offload() {
    let offer = shipped_offer("qwen3-14b");
    assert_eq!(offer.experts(), None);
    // Too big for an 8 GiB card: all on the processor, or nowhere; never split.
    for ram_gib in [64, 512] {
        let placement = judge::place(offer, &pools(Some(8), ram_gib)).expect("on the processor");
        assert_eq!(placement.kind, PlacementKind::Processor);
    }
    assert_eq!(judge::place(offer, &pools(Some(8), 8)), None);
}

#[test]
fn a_card_that_holds_nothing_falls_back_on_the_processor_as_a_pc_without_one_does() {
    let offer = shipped_offer("qwen3-4b");
    // 4 GiB card: 3072 MiB left after its reserve, and the model needs more at its least context.
    assert!(card_need(offer, offer.min_context) > card_budget(4 * GIB));
    for ram_gib in [16, 32] {
        let with_card = judge::place(offer, &pools(Some(4), ram_gib)).expect("on the processor");
        let without = judge::place(offer, &pools(None, ram_gib)).expect("on the processor");
        assert_eq!(with_card, without, "{ram_gib} GiB");
        assert_eq!(with_card.kind, PlacementKind::Processor);
        assert_eq!(with_card.gpu_layers, Some(0));
        assert_eq!((with_card.context, with_card.card_mib), (32_768, None));
    }
    // The same model keeps the card on a card that holds it: nothing falls back there.
    let kept = judge::place(offer, &pools(Some(8), 16)).expect("on the card");
    assert_eq!(kept.kind, PlacementKind::Card);
    assert_eq!(kept.gpu_layers, None);
    // And a mixture of experts that fits the card with its experts in memory keeps that, not the
    // processor.
    let moe = judge::place(shipped_offer("gpt-oss-20b"), &pools(Some(8), 16)).expect("placed");
    assert_eq!(moe.kind, PlacementKind::ExpertsInMemory);
    assert_eq!(moe.gpu_layers, None);
    // A card and no system memory read: nothing to fall back on.
    let no_ram = Pools {
        ram_mib: None,
        ..pools(Some(4), 16)
    };
    assert_eq!(judge::place(offer, &no_ram), None);
}

#[test]
fn without_a_card_the_model_runs_on_the_processor() {
    let offer = shipped_offer("qwen3-4b");
    let placement = judge::place(offer, &pools(None, 16)).expect("fits on the processor");
    assert_eq!(placement.kind, PlacementKind::Processor);
    assert_eq!(placement.context, 32_768);
    let kv = offer.kv().expect("a cache").mib(32_768, 1);
    let size = offer.size_bytes.expect("a size") / MIB;
    assert_eq!(placement.ram_mib, Some(size + 1_024 + kv));
    assert_eq!(placement.card_mib, None);
    assert_eq!(placement.gpu_layers, Some(0));
    // The reserve of system memory: 4096 MiB up to 16 GiB, a quarter beyond.
    let need = placement.ram_mib.expect("ram");
    let edge = Pools::of(&machine_mib(0, need + 4_096));
    assert_eq!(judge::place(offer, &edge).expect("fits").context, 32_768);
    let below = Pools::of(&machine_mib(0, need + 4_095));
    assert_eq!(judge::place(offer, &below).expect("fits").context, 16_384);
    let big_ram = Pools::of(&machine_mib(0, 65_536));
    assert!(judge::place(shipped_offer("qwen3-30b-a3b-instruct-2507"), &big_ram).is_some());
}

#[test]
fn a_card_with_an_unknown_memory_is_judged_on_the_processor() {
    let inventory = HardwareInventory {
        memory_bytes: Some(16 << 30),
        gpu: vec![GpuDevice {
            name: "Example Card".to_owned(),
            memory_mib: None,
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    let pools = Pools::of(&Machine::of(&inventory));
    assert_eq!(
        pools.judged_on(),
        JudgedOn::Processor {
            because: ProcessorBecause::CardMemoryUnknown
        }
    );
    let placement = judge::place(shipped_offer("qwen3-4b"), &pools).expect("on the processor");
    assert_eq!(placement.kind, PlacementKind::Processor);
}

#[test]
fn the_list_is_judged_on_what_the_machine_states() {
    assert_eq!(pools(Some(24), 64).judged_on(), JudgedOn::Card);
    assert_eq!(
        pools(None, 16).judged_on(),
        JudgedOn::Processor {
            because: ProcessorBecause::NoCard
        }
    );
    let unread = Pools::of(&Machine::of(&HardwareInventory::default()));
    assert_eq!(unread.judged_on(), JudgedOn::Unknown);
    // A card but no system memory: the card still judges.
    let card_only = Pools {
        ram_mib: None,
        ..pools(Some(24), 64)
    };
    assert_eq!(card_only.judged_on(), JudgedOn::Card);
    assert!(judge::place(shipped_offer("qwen3-4b"), &card_only).is_some());
    // Several cards are judged on the largest.
    let two = Machine::of(&HardwareInventory {
        memory_bytes: Some(64 << 30),
        gpu: [8, 24]
            .map(|gib| GpuDevice {
                name: "Example Card".to_owned(),
                memory_mib: Some(gib * GIB),
                driver: None,
                compute_cap: None,
            })
            .to_vec(),
        ..HardwareInventory::default()
    });
    let two = Pools::of(&two);
    assert_eq!((two.card_mib, two.cards), (Some(24 * GIB), 2));
}

#[test]
fn the_amd_card_the_sysfs_reader_lists_is_judged_as_a_card_of_its_own() {
    // The name the Linux `sysfs` reader writes for a discrete AMD card: one PCI row names the whole
    // family, so the name carries all of it, and the card is the 24 GiB of that row.
    let inventory = HardwareInventory {
        memory_bytes: Some(64 << 30),
        gpu: vec![GpuDevice {
            name: "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M".to_owned(),
            memory_mib: Some(24_576),
            driver: Some("amdgpu".to_owned()),
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    let pools = Pools::of(&Machine::of(&inventory));
    assert_eq!(pools.judged_on(), JudgedOn::Card);
    assert_eq!((pools.card_mib, pools.cards), (Some(24_576), 1));
    // The name is in the table of published bandwidths, whose row of the 7900 XT answers for it.
    assert_eq!(pools.card_gbps, Some(800));
    // A model the card holds is placed **on the card**, as on an NVIDIA card of the same memory.
    let placement = judge::place(shipped_offer("qwen3-8b"), &pools).expect("on the card");
    assert_eq!(placement.kind, PlacementKind::Card);
}

#[test]
fn a_pc_whose_card_is_processor_graphics_is_judged_on_the_card_at_the_bandwidth_of_its_name() {
    // A Strix Halo with 96 GiB assigned to its graphics and 32 GiB left to the system: a card of
    // its own memory, whose speed is the table's 256 GB/s and not the 1000 of a card that size.
    let inventory = HardwareInventory {
        memory_bytes: Some(32 << 30),
        gpu: vec![GpuDevice {
            name: "AMD Radeon(TM) 8060S Graphics".to_owned(),
            memory_mib: Some(96 * 1024),
            driver: None,
            compute_cap: None,
        }],
        processor_graphics: true,
        ..HardwareInventory::default()
    };
    let pools = Pools::of(&Machine::of(&inventory));
    assert_eq!(pools.judged_on(), JudgedOn::Card);
    assert_eq!(
        (pools.card_mib, pools.card_gbps),
        (Some(96 * 1024), Some(256))
    );
    let placement = judge::place(shipped_offer("qwen3-32b"), &pools).expect("on the card");
    assert_eq!(placement.kind, PlacementKind::Card);
}

#[test]
fn the_hardware_class_is_the_smallest_pool_that_holds_the_pair_with_its_reserve() {
    let offer = shipped_offer("qwen3-8b");
    let Needs { card_mib, ram_mib } = judge::needs(offer);
    let (card, ram) = (
        card_mib.expect("a card class"),
        ram_mib.expect("a memory class"),
    );
    let on_card = card_need(offer, offer.min_context);
    assert!(card_budget(card) >= on_card && card_budget(card - 1) < on_card);
    let kv = offer
        .kv()
        .expect("a cache")
        .mib(u64::from(offer.min_context), 1);
    let on_processor = offer.size_bytes.expect("a size") / MIB + 1_024 + kv;
    let budget = |ram: u64| ram - 4_096.max(ram / 4);
    assert!(budget(ram) >= on_processor && budget(ram - 1) < on_processor);
    // The demand the nothing-fits words compare with the budget has no reserve in it.
    assert_eq!(judge::demand_mib(offer, Pool::Card), Some(on_card));
    assert_eq!(judge::demand_mib(offer, Pool::System), Some(on_processor));
    // The card is asked for the resident model only: the experts placement needs system memory, and
    // when that was read the list is judged on it (`rank::too_small`).
    let moe = shipped_offer("gpt-oss-20b");
    assert_eq!(
        judge::demand_mib(moe, Pool::Card),
        Some(card_need(moe, moe.min_context))
    );
    assert_eq!(FIXED_MIB, 2_048);
}

#[test]
fn a_download_that_leaves_less_than_the_margin_is_short_of_disk() {
    let download = 5_000_000_000;
    assert!(!judge::disk_short(
        download,
        Some(download + DISK_MARGIN_BYTES)
    ));
    assert!(judge::disk_short(
        download,
        Some(download + DISK_MARGIN_BYTES - 1)
    ));
    assert!(!judge::disk_short(download, None));
    // Nothing to download never fills a disk.
    assert!(!judge::disk_short(0, Some(0)));
}

#[test]
fn qwen4_maps_the_ple_in_system_memory_on_both_gpu_placements() {
    let q4 = shipped_offer("qwen4-35b-a3b-q4-k-m");
    let q8 = shipped_offer("qwen4-35b-a3b-q8-0");
    let table = q4.header.table_bytes.expect("the PLE");
    for (offer, card) in [(q4, 32), (q8, 48)] {
        let placed = judge::place(offer, &pools(Some(card), 32)).expect("the layers fit");
        assert_eq!(placed.kind, PlacementKind::Card);
        assert_eq!(placed.ram_mib, Some(table.div_ceil(MIB)));
        assert_eq!(judge::place(offer, &pools(Some(card), 8)), None);
    }
    let split = judge::place(q4, &pools(Some(12), 64)).expect("the experts fit in RAM");
    assert_eq!(split.kind, PlacementKind::ExpertsInMemory);
    assert_eq!(
        split.ram_mib,
        Some(q4.expert_bytes().expect("routed experts") / MIB + table.div_ceil(MIB))
    );
}
