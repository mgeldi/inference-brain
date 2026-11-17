//! The Pack rule's verdicts: Strata and PolyStrata rows, judged by the dense part on the card,
//! the KV window the engine keeps there, the reserve it leaves free, the draft head, and the
//! routed experts in its cache or in system memory.
//!
//! The figures come from a **resolved plan** (the row's placement flags, read the way the
//! estimate reads the cache types) and a synthetic GGUF on disk whose tensor-info names the
//! routed experts, the per-layer table and their types. The machine is a 32768 MiB card with
//! 30000 MiB free and 65536 MiB of system memory. Each test states the engine's own words (the
//! quotes are in `backend_kind::fit_rules`) that its case rests on.
//!
//! The arithmetic the tests state, over the fixture file's own dimensions (8 layers of 8
//! key/value heads of 128 key and 128 value fields): 16384 values a token, which at the `int8`
//! the row states (64 codes and a half-float scale in 66 bytes) are 16.5 KiB a token — a
//! `--kv-resident 4096` window is 66 MiB, the whole 16384-token cache 264 MiB. PolyStrata names no cache type, so it caches at f16: 32 KiB a
//! token, and it names no window: the whole 16384-token context of it, 512 MiB, stands on the
//! card. The draft head of a Strata row is 256 MiB (`tests::write_draft_head`).

use super::pack;
use super::row_memory;
use super::tests::{
    self, DRAFT_MIB, MIB, Model, Q2_0_EXPERT_MIB, catalog, parts, roomy, verdict_of, write_gguf,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::{
    ExpertCache, ExpertHold, PackFigures, PleIo, STRATA_ENGINE_HOST_MIB,
};
use crate::config::Config;
use crate::launcher::preflight::{Holding, MemoryFacts};
use crate::protocol::models::{FitCommitDto, FitDto, FitReserveDto, FitVerdict, ModelRowDto};
use crate::testkit::TempDir;

/// The fixture's model: 8192 MiB of dense part and 4096 MiB of routed experts, in the tensor-info
/// of the file the row loads.
const DENSE_MIB: u64 = 8_192;
const EXPERT_MIB: u64 = 4_096;
/// The `--kv-resident 4096` window of the Strata rows, at the file's own dimensions and int8.
const WINDOW_MIB: u64 = 66;
/// The whole 16384-token cache at int8, which the engine pins in RAM while it streams the window.
const PINNED_MIB: u64 = 264;
/// What the Strata launch's card part costs beside its experts: dense, window, reserve, draft
/// head and the allowance of 2048.
const CARD_MIN: u64 = DENSE_MIB + WINDOW_MIB + 512 + DRAFT_MIB + 2_048;

/// The catalog row `key` with its draft directory on disk, over a model file of `model`.
fn row_of(temp: &TempDir, key: &str, model: Model) -> (Config, ModelRowDto) {
    let config = catalog(temp, key, &[]);
    tests::write_draft_head(&config);
    model.write(&tests::artifact(&config, key), 64 * MIB);
    let row = tests::figures_of(&config, key).0;
    (config, row)
}

/// The row of the fixture `key`, over a model file of `dense` MiB of dense part and `expert` MiB
/// of routed experts.
fn strata(temp: &TempDir, key: &str, dense: u64, expert: u64) -> ModelRowDto {
    row_of(temp, key, Model::new(dense, expert)).1
}

/// A machine of `free` MiB free on a 32768 MiB card and `ram` MiB of system memory.
fn host(free: u64, ram: u64) -> MemoryFacts {
    tests::machine(Some(32_768), Some(free), Holding::Absent, Some(ram))
}

#[test]
fn a_strata_launch_the_card_holds_whole_verdicts_gpu() {
    // The card's part is 11074 MiB and the launch needs 15170 of the 30000 it will have: every
    // part of the launch, the routed experts included, stands on the card.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, EXPERT_MIB);
    let fit = verdict_of(&row, &roomy());

    assert_eq!(fit.verdict, FitVerdict::Gpu);
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(DENSE_MIB + EXPERT_MIB),
        "the dense part and, on a `gpu` row, every expert the card's cache holds"
    );
    assert_eq!(
        split.weights_ram_mib,
        Some(EXPERT_MIB + PINNED_MIB + STRATA_ENGINE_HOST_MIB),
        "the arena keeps every expert in RAM beside the card's copies, and the whole KV cache the \
         window streams from is pinned there"
    );
    assert_eq!(
        split.kv_mib,
        Some(WINDOW_MIB),
        "the `--kv-resident` window at int8"
    );
    assert_eq!(
        split.projector_mib,
        Some(0),
        "a launch with no vision projector"
    );
    assert_eq!(
        split.overhead_mib,
        Some(2_048 + 512 + DRAFT_MIB),
        "the allowance, the reserve and the draft head"
    );
    assert_eq!(CARD_MIN, 11_074, "the card part the comment states");
    assert!(
        row.vram_estimate_mib.is_none(),
        "the card's share of a pack launch is no figure the daemon has: the row states its parts"
    );
}

#[test]
fn a_placed_row_that_states_less_than_the_setup_reserve_carries_the_notice() {
    // The row states 512 MiB on a 32768 MiB card, whose floor is 2048; the verdict is the
    // placement's all the same.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, EXPERT_MIB);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(
        fit.reserve_short,
        Some(FitReserveDto {
            stated_mib: 512,
            floor_mib: 2_048
        })
    );
}

#[test]
fn a_strata_launch_whose_experts_the_card_cannot_hold_verdicts_system_memory() {
    // The engine caches on the card the 19646 MiB the launch leaves of the card emptied less its
    // screen reserve (30720); the arena holds all 32768 MiB of experts in system memory, those
    // copies included.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, 32_768);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(DENSE_MIB + 19_646),
        "the cache holds what the card emptied less its screen reserve leaves"
    );
    assert_eq!(
        split.weights_ram_mib,
        Some(32_768 + PINNED_MIB + STRATA_ENGINE_HOST_MIB)
    );
}

#[test]
fn what_a_pack_row_needs_on_the_card_does_not_move_with_the_model_that_runs() {
    // The wizard, the card bar and the model page said 29,9, 28,9 and 28,2 GB for one
    // row, depending on which model ran. The parts are placed on the card emptied less its screen
    // reserve, whatever is free now and whoever holds it; the verdict is still the live one.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, 32_768);
    let idle = verdict_of(&row, &roomy());
    let another = tests::machine(
        Some(32_768),
        Some(18_000),
        Holding::Known(11_000),
        Some(65_536),
    );
    let busy = verdict_of(&row, &another);
    assert_eq!(parts(&busy), parts(&idle));
    assert_eq!(busy.verdict, FitVerdict::SystemMemory);
}

#[test]
fn the_setups_strata_row_is_rated_while_it_runs_on_a_board_that_attributes_no_memory() {
    // The row the one-button setup writes for Swift 1.5 (`row_args` of `pairs/candidates.toml`),
    // running on Windows: `nvidia-smi` under WDDM names the engine's pid and no memory, and the
    // engine has filled the card with its expert cache (30.1 of 31.8 GB). The daemon served this
    // row `unknown` and the card drew no bar; the card the engine fills is its own, and the row is
    // judged against all of it.
    let temp = TempDir::new("fit-pack");
    let pack = temp.join("work/pack").display().to_string();
    let args = [
        "--pack",
        pack.as_str(),
        "--expert-cache",
        "auto",
        "--prefill",
        "auto",
        "--spec",
        "4",
        "--kv",
        "int8",
        "--vram-reserve-mib",
        "2037",
    ];
    let config = catalog(&temp, "strata-auto", &args);
    Model::new(DENSE_MIB, 40_000).write(&tests::artifact(&config, "strata-auto"), 64 * MIB);
    let row = tests::figures_of(&config, "strata-auto").0;
    let running = tests::board_naming_no_memory(32_607, 30_800);
    let memory = row_memory(&running, Some(95_862 * MIB), None);

    let fit = verdict_of(&row, &memory);
    assert_eq!(fit.verdict, FitVerdict::SystemMemory, "{fit:?}");
    let split = parts(&fit);
    assert!(
        split.weights_gpu_mib > Some(DENSE_MIB),
        "the card's cache holds experts beside the dense part: {split:?}"
    );
}

#[test]
fn the_default_arena_has_a_hard_ram_gate_and_the_two_opt_outs_have_none() {
    // `strata --help`: "--mmap-experts R2.1: opt OUT of the resident expert arena" and
    // "--resident-experts … plain mmap if it does not fit". The engine's own refusal for the
    // default: "the expert arena needs %.2f GiB of RAM but %.2f GiB is available". 40000 MiB of
    // experts over a card that leaves 18926 for them put 21074 MiB in RAM, on a host of 8192
    // (4096 usable).
    let temp = TempDir::new("fit-pack");
    let small_ram = host(30_000, 8_192);
    for (key, verdict) in [
        ("strata-auto", FitVerdict::DoesNotFit),
        ("strata-mmap", FitVerdict::SystemMemory),
        ("strata-resident", FitVerdict::SystemMemory),
    ] {
        let row = strata(&temp, key, DENSE_MIB, 40_000);
        assert_eq!(verdict_of(&row, &small_ram).verdict, verdict, "{key}");
    }
}

#[test]
fn a_resident_experts_launch_reads_gpu_when_the_card_holds_everything() {
    // The owner's low-RAM rows pass `--resident-experts`; it was read as "the whole expert set in
    // RAM", so such a row could never read `gpu`, however large the card.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-resident", DENSE_MIB, EXPERT_MIB);
    assert_eq!(verdict_of(&row, &roomy()).verdict, FitVerdict::Gpu);
    let huge_card = tests::machine(Some(65_536), Some(65_536), Holding::Absent, Some(2_048));
    assert_eq!(
        verdict_of(&row, &huge_card).verdict,
        FitVerdict::DoesNotFit,
        "the 264 MiB the engine pins for the streamed KV do not fit a host of 2048 (usable: none)"
    );
}

#[test]
fn an_owner_like_strata_row_reads_system_memory() {
    // The shape of a real pack on a 32 GB card: 4400 MiB of dense part, the experts in a GPU cache
    // plus system memory (45000 MiB at half floats, 1152 MiB at Q2_0), and a per-layer
    // token-embedding table of 28800 MiB the engine reads from the SSD. Counted as dense weight
    // the table puts the card's part at 36082 MiB over 30000: `does_not_fit`, for a row that
    // runs every day.
    let temp = TempDir::new("fit-pack");
    let model = Model::new(4_400, 45_000)
        .q2_0_experts()
        .table(28_800)
        .expert_count(512);
    let (_, row) = row_of(&temp, "strata-resident", model);

    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = parts(&fit);
    // card_min = 4400 + 66 + 512 + 256 + 2048 = 7282; on the card emptied less its screen reserve
    // (30720) the cache holds the other 23438.
    assert_eq!(split.weights_gpu_mib, Some(4_400 + 23_438));
    assert_eq!(
        split.weights_ram_mib,
        Some(45_000 + Q2_0_EXPERT_MIB - 23_438 + PINNED_MIB + STRATA_ENGINE_HOST_MIB),
        "the table is in neither; the pinned KV cache is in RAM"
    );
}

#[test]
fn a_q2_0_expert_is_weighed_and_an_unnamed_type_leaves_the_row_unknown() {
    // Q2_0 (type 42) is 64 values in 18 bytes; without the table row the whole split was `None`
    // and the file was read as dense. A tensor of a type the table does not name still leaves
    // the split unknown — never the other tensors' sum, never "all dense".
    let temp = TempDir::new("fit-pack");
    let (_, named) = row_of(
        &temp,
        "strata-auto",
        Model::new(DENSE_MIB, 0).q2_0_experts(),
    );
    let fit = verdict_of(&named, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(
        parts(&fit).weights_gpu_mib,
        Some(DENSE_MIB + Q2_0_EXPERT_MIB),
        "the Q2_0 experts are the cache's"
    );

    let (_, unnamed) = row_of(
        &temp,
        "strata-auto",
        Model::new(DENSE_MIB, EXPERT_MIB).unnamed_type_expert(),
    );
    let fit = verdict_of(&unnamed, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
}

#[test]
fn a_dense_only_gguf_that_states_experts_is_unknown() {
    // `<arch>.expert_count` 512 and no `_exps` tensor: the experts are in another file (a
    // ready-made pack's `experts.bin`). The dense part alone is not the model.
    let temp = TempDir::new("fit-pack");
    let (_, row) = row_of(
        &temp,
        "strata-auto",
        Model::new(DENSE_MIB, 0).expert_count(512),
    );
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
}

#[test]
fn a_ready_made_pack_row_is_unknown_whatever_its_gguf_says() {
    // strata_adapter.py: "Ready-made NVFP4 pack: the experts are the pack's experts.bin and
    // --model is only the dense GGUF". The row with `--ple-file` and `--embd-file` was `gpu`
    // with its experts never weighed.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-ready-made", DENSE_MIB, 0);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
}

#[test]
fn the_per_layer_table_is_never_on_the_card_and_ple_io_ram_locks_it_in_ram() {
    // `strata --help`: "--ple-io direct|mmap|ram … direct (default): unbuffered SSD reads, the
    // table never enters RAM or the file cache; mmap: A/B arm; ram: the whole table locked in
    // RAM at start". 28800 MiB of table.
    let temp = TempDir::new("fit-pack");
    let table = Model::new(DENSE_MIB, EXPERT_MIB).table(28_800);
    let (_, direct) = row_of(&temp, "strata-auto", table);
    let fit = verdict_of(&direct, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu, "the table is on no card");
    assert_eq!(
        parts(&fit).weights_ram_mib,
        Some(EXPERT_MIB + PINNED_MIB + STRATA_ENGINE_HOST_MIB),
        "and in no RAM: the arena's experts, the pinned KV cache and the engine's host part"
    );

    let (_, locked) = row_of(&temp, "strata-ple-ram", table);
    let fit = verdict_of(&locked, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(
        parts(&fit).weights_ram_mib,
        Some(28_800 + EXPERT_MIB + PINNED_MIB + STRATA_ENGINE_HOST_MIB),
        "`ram` puts the table in system memory"
    );
    // 28800 + 264 pinned MiB do not fit a host of 20000 (15904 usable), `direct` does.
    let small_ram = host(30_000, 20_000);
    assert_eq!(verdict_of(&direct, &small_ram).verdict, FitVerdict::Gpu);
    assert_eq!(
        verdict_of(&locked, &small_ram).verdict,
        FitVerdict::DoesNotFit
    );
}

#[test]
fn ple_io_mmap_and_direct_state_the_same_ram() {
    // The words as the engine's help defines them: neither locks the table. Stated, not default.
    let temp = TempDir::new("fit-pack");
    for word in ["direct", "mmap"] {
        let config = catalog(
            &temp,
            "strata-auto",
            &[
                "--pack",
                "/pack",
                "--mtp",
                "/mtp",
                "--expert-cache",
                "auto",
                "--kv-resident",
                "4096",
                "--vram-reserve-mib",
                "512",
                "--ple-io",
                word,
            ],
        );
        let plan = tests::plan(&config, "strata-auto");
        let facts = tests::facts(&plan, None, None);
        assert_eq!(
            facts.flags.ple_io,
            Some(if word == "direct" {
                PleIo::Direct
            } else {
                PleIo::Mmap
            })
        );
    }
}

#[test]
fn the_streamed_kv_is_pinned_in_system_memory() {
    // `--kv-resident N`: "keep N cells of each QSA layer in VRAM and the whole K/V in pinned
    // RAM". The 4096-token window of a 16384-token launch pins its whole 264 MiB; a window
    // that covers the context is not streamed.
    let temp = TempDir::new("fit-pack");
    let streamed = strata(&temp, "strata-mmap", DENSE_MIB, EXPERT_MIB);
    let whole = strata(&temp, "strata-whole-kv", DENSE_MIB, EXPERT_MIB);
    // A host with 4096 + 200 MiB: 200 usable, under the 264 pinned of the mapped row.
    let tight = host(30_000, 4_096 + 200);
    assert_eq!(
        verdict_of(&streamed, &tight).verdict,
        FitVerdict::DoesNotFit
    );
    // The arena row pins nothing and holds its 4096 MiB of experts: a host with exactly that
    // much usable.
    let fit = verdict_of(&whole, &host(30_000, 4_096 + EXPERT_MIB));
    assert_eq!(fit.verdict, FitVerdict::Gpu, "nothing is pinned");
    assert_eq!(
        parts(&fit).kv_mib,
        Some(PINNED_MIB),
        "the whole cache stands on the card"
    );
}

#[test]
fn the_draft_head_is_on_the_card_and_a_missing_one_is_not_loaded() {
    // The engine's log: "expert cache auto: %.2f GiB free, %d MiB reserved (+%lld MiB for the
    // draft head)". At 15000 MiB free the launch needs 11074 + 4096 = 15170: the 256 MiB of the
    // head move the last experts to RAM.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-resident", DENSE_MIB, EXPERT_MIB);
    let fit = verdict_of(&row, &host(15_000, 65_536));
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    assert_eq!(
        verdict_of(&row, &host(15_170, 65_536)).verdict,
        FitVerdict::Gpu
    );

    // The same row with no `--mtp` directory on disk: the launch leaves `--mtp` out
    // (`backends::strata_mtp`), so no head stands on the card and the rest still fits there.
    let config = catalog(&temp, "strata-resident", &[]);
    std::fs::remove_dir_all(config.settings.model_dir.join("strata/mtp")).expect("remove");
    let without = tests::figures_of(&config, "strata-resident").0;
    let fit = verdict_of(&without, &host(15_000, 65_536));
    assert_eq!(
        fit.verdict,
        FitVerdict::Gpu,
        "the head's MiB are free again"
    );
    assert_eq!(parts(&fit).overhead_mib, Some(2_048 + 512));
}

#[test]
fn a_relative_mtp_directory_is_unknown_and_an_engine_with_none_has_no_draft_head() {
    // The engine resolves a relative path against its own working directory, which the daemon
    // does not know. PolyStrata names no draft directory: its draft block is a tensor of the
    // model file, counted in the dense part.
    let temp = TempDir::new("fit-pack");
    let config = catalog(
        &temp,
        "strata-auto",
        &[
            "--pack",
            "/pack",
            "--mtp",
            "relative/mtp",
            "--expert-cache",
            "auto",
            "--kv-resident",
            "4096",
            "--vram-reserve-mib",
            "512",
        ],
    );
    let plan = tests::plan(&config, "strata-auto");
    assert_eq!(
        super::draft::draft_head_bytes(&plan),
        super::draft::DraftHead::Unknown
    );
    let poly = catalog(&temp, "polystrata-test", &[]);
    assert_eq!(
        super::draft::draft_head_bytes(&tests::plan(&poly, "polystrata-test")),
        super::draft::DraftHead::Absent
    );
}

#[test]
fn a_strata_launch_the_card_and_the_host_together_cannot_hold_verdicts_does_not_fit() {
    let temp = TempDir::new("fit-pack");
    // The experts past the card's leftover and past the host: 40000 MiB of experts over a card
    // that leaves 18926 MiB for them and a host of 8000 MiB (3904 usable).
    let row = strata(&temp, "strata-auto", DENSE_MIB, 40_000);
    assert_eq!(
        verdict_of(&row, &host(30_000, 8_000)).verdict,
        FitVerdict::DoesNotFit,
        "the experts stand nowhere"
    );

    // The dense part alone past the card: whatever happens to the experts, the launch cannot
    // start on this machine.
    let oversize = strata(&temp, "strata-auto", 31_000, EXPERT_MIB);
    assert_eq!(
        verdict_of(&oversize, &roomy()).verdict,
        FitVerdict::DoesNotFit,
        "31000 MiB of dense part, 66 of window, 512 of reserve, 256 of draft head and 2048 of \
         allowance over 30000"
    );
}

#[test]
fn a_strata_launch_that_states_no_expert_cache_verdicts_unknown() {
    // The adapter writes no placement flag of its own: a row that states none places its experts
    // nowhere the daemon can see, and the rule says nothing. The parts it does know stay stated.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-bare", DENSE_MIB, EXPERT_MIB);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert_eq!(
        fit.split.map(|split| split.weights_gpu_mib),
        Some(Some(DENSE_MIB)),
        "the dense part is a fact of the file, whatever the row says about the experts"
    );
}

#[test]
fn a_strata_expert_cache_that_states_a_count_verdicts_unknown() {
    // `--expert-cache 64`: a number of experts, and no figure for the bytes of 64 experts of this
    // model. Documented in `docs/control-api.md` as one of the flags whose figures the daemon
    // does not have.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-count", DENSE_MIB, EXPERT_MIB);
    assert_eq!(verdict_of(&row, &roomy()).verdict, FitVerdict::Unknown);
}

#[test]
fn a_strata_launch_that_states_no_window_keeps_the_whole_cache_on_the_card() {
    // `strata --help`: "0 (default): all of it in VRAM". An unstated `--kv-resident` is that
    // default, not an unknown, and nothing is pinned in RAM.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-no-window", DENSE_MIB, EXPERT_MIB);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(
        parts(&fit).kv_mib,
        Some(PINNED_MIB),
        "the whole 16384 tokens"
    );
}

#[test]
fn a_strata_launch_with_no_artifact_verdicts_unknown_and_no_split() {
    // No file on disk: no split of the model, and a launch the daemon has nothing to place.
    let temp = TempDir::new("fit-pack");
    let config = catalog(&temp, "strata-auto", &[]);
    let row = tests::figures_of(&config, "strata-auto").0;
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
}

#[test]
fn a_strata_launch_with_no_board_verdicts_unknown() {
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, EXPERT_MIB);
    let no_board = tests::machine(None, None, Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &no_board).verdict, FitVerdict::Unknown);
    // The host's memory is a figure the Pack rule needs beside the card: without it the
    // placement of the experts is unknown, never a launch assumed to fit.
    let no_ram = tests::machine(Some(32_768), Some(30_000), Holding::Absent, None);
    assert_eq!(verdict_of(&row, &no_ram).verdict, FitVerdict::Unknown);
}

/// The `strata-vision` row, which decodes one request at a time, with `extra` arguments added, over
/// the model file the Pack tests use and a projector of 2 MiB (none when `projector` is false).
fn vision_row(temp: &TempDir, extra: &[&str], projector: bool) -> ModelRowDto {
    let mut config = catalog(temp, "strata-vision", &[]);
    tests::model_mut(&mut config, "strata-vision")
        .args
        .extend(extra.iter().map(ToString::to_string));
    let models = config.settings.model_dir.clone();
    std::fs::create_dir_all(models.join("strata")).expect("the model folder");
    if projector {
        std::fs::File::create(models.join("strata/mmproj.gguf"))
            .and_then(|file| file.set_len(2 * MIB))
            .expect("size the projector");
    }
    tests::write_draft_head(&config);
    write_gguf(
        &tests::artifact(&config, "strata-vision"),
        DENSE_MIB,
        EXPERT_MIB,
        (DENSE_MIB + EXPERT_MIB) * MIB,
    );
    tests::figures_of(&config, "strata-vision").0
}

#[test]
fn a_strata_vision_launch_that_decodes_two_requests_at_once_counts_the_projector_its_command_names()
{
    // R-14: `--vision` needs the row's projector, the image bound and the reserve, and the
    // adapter writes `--mmproj <path>` on the command from the row's `mmproj` key. Strata
    // declares **no** `Vision` field for that path, so the projector is read by the flag the
    // engine's artifact table names it by (`launch::projector`), off the built command. With two
    // requests at once the reader stays on the card, so the 2 MiB the row names are counted.
    let temp = TempDir::new("fit-pack");
    let row = vision_row(&temp, &["--batch", "2"], true);

    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(
        parts(&fit).projector_mib,
        Some(2),
        "the projector of a Strata vision launch that keeps its reader stands on the card beside the dense part"
    );
    // The reserve the vision row must state is in the overhead, and a card that cannot hold the
    // launch's own parts says so.
    assert_eq!(parts(&fit).overhead_mib, Some(2_048 + 512 + DRAFT_MIB));
    let tight = tests::machine(Some(32_768), Some(10_000), Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &tight).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn a_strata_vision_launch_that_keeps_its_reader_and_has_no_file_for_it_verdicts_unknown() {
    // The one part of the card's share the row cannot weigh: the Pack rule says nothing, and
    // never counts a projector the launch is given as zero. The parts the file does state stay on
    // the row beside the unknown.
    let temp = TempDir::new("fit-pack");
    let row = vision_row(&temp, &["--batch", "2"], false);

    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert_eq!(
        parts(&fit).projector_mib,
        None,
        "the file is not there: no figure, never a zero"
    );
    assert_eq!(parts(&fit).weights_gpu_mib, Some(DENSE_MIB));
}

#[test]
fn a_strata_vision_launch_that_decodes_one_request_at_a_time_holds_no_projector_on_the_card() {
    // Strata starts its reader with the first picture and stops it after a while without one, and
    // runs it on the processor when the card has no room (measured on 0.1.59 with the card full:
    // a picture read, the card's memory the same before and after). Between pictures it holds
    // nothing, so the Pack rule counts none: the file's 2 MiB are not in the card's share, and a
    // file that is not there changes nothing of it.
    let temp = TempDir::new("fit-pack");
    let with_file = verdict_of(&vision_row(&temp, &[], true), &roomy());
    assert_eq!(with_file.verdict, FitVerdict::Gpu);
    assert_eq!(parts(&with_file).projector_mib, Some(0));

    let temp = TempDir::new("fit-pack");
    let no_file = verdict_of(&vision_row(&temp, &[], false), &roomy());
    assert_eq!(no_file.verdict, FitVerdict::Gpu);
    assert_eq!(parts(&no_file).projector_mib, Some(0));
    assert_eq!(
        parts(&no_file).weights_gpu_mib,
        parts(&with_file).weights_gpu_mib
    );
}

#[test]
fn a_batch_strata_launch_counts_the_context_once_per_slot() {
    // `--batch 4`: every slot decodes with the whole context, so the resident KV window is one
    // per slot: four of them, not one divided four ways.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-batch", DENSE_MIB, EXPERT_MIB);
    assert_eq!(
        parts(&verdict_of(&row, &roomy())).kv_mib,
        Some(4 * WINDOW_MIB),
        "4 slots of a 4096-token window at int8"
    );
}

/// The `polystrata-test` row over a model of `model` and the PolyStrata fixtures' reserve.
fn poly(temp: &TempDir, key: &str, model: Model) -> ModelRowDto {
    let config = catalog(temp, key, &[]);
    model.write(&tests::artifact(&config, key), 12 * MIB);
    tests::figures_of(&config, key).0
}

#[test]
fn a_polystrata_launch_caches_experts_on_the_card_and_reads_the_rest_through_the_file_cache() {
    // `strata-poly`: "%d of %d routed experts in VRAM", and when the files do not fit the RAM,
    // "the file cache cannot hold them …, so answers will read experts from the disk": a speed
    // question, no gate. The whole cache of the context, at the f16 it caches at (its table
    // names no type), stands on the card: 512 MiB, beside the dense part, the reserve and the
    // allowance: 11264 MiB.
    let temp = TempDir::new("fit-pack");
    let row = poly(&temp, "polystrata-test", Model::new(DENSE_MIB, EXPERT_MIB));
    let fit = verdict_of(&row, &roomy());
    assert_eq!(
        fit.verdict,
        FitVerdict::Gpu,
        "the engine's cache holds every expert"
    );
    let split = parts(&fit);
    assert_eq!(split.weights_gpu_mib, Some(DENSE_MIB + EXPERT_MIB));
    assert_eq!(
        split.kv_mib,
        Some(512),
        "16384 tokens of 8 layers of 8 heads of 128+128 values at f16"
    );
    assert_eq!(split.overhead_mib, Some(2_048 + 512));

    // 40000 MiB of experts: the card's cache holds 19456 of the emptied card, the file cache the
    // other 20544, and a host of 8192 MiB has no gate to refuse them.
    let big = poly(&temp, "polystrata-test", Model::new(DENSE_MIB, 40_000));
    let small_ram = host(30_000, 8_192);
    let fit = verdict_of(&big, &small_ram);
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    assert_eq!(parts(&fit).weights_gpu_mib, Some(DENSE_MIB + 19_456));
    assert_eq!(parts(&fit).weights_ram_mib, Some(40_000 - 19_456));
}

#[test]
fn a_polystrata_launch_whose_weights_are_not_all_in_the_model_file_is_unknown() {
    // A draft block from a file of its own (`--draft-model`), and a per-layer table on an engine
    // that names no `--ple-io`: the model file is not the whole launch, or the table stands
    // somewhere nothing says.
    let temp = TempDir::new("fit-pack");
    let drafted = poly(
        &temp,
        "polystrata-draft-model",
        Model::new(DENSE_MIB, EXPERT_MIB),
    );
    assert_eq!(verdict_of(&drafted, &roomy()).verdict, FitVerdict::Unknown);
    let tabled = poly(
        &temp,
        "polystrata-test",
        Model::new(DENSE_MIB, EXPERT_MIB).table(900),
    );
    assert_eq!(verdict_of(&tabled, &roomy()).verdict, FitVerdict::Unknown);
}

#[test]
fn a_polystrata_launch_that_states_no_reserve_is_judged_with_the_most_the_engine_leaves() {
    // `--vram-reserve-mib` unstated: the engine's default is a function of the card and the PC's
    // free RAM, at most 1024 MiB, and the row is judged with that most (a row added from a file
    // states none, and every such row read "not rated").
    let temp = TempDir::new("fit-pack");
    let model = Model::new(DENSE_MIB, EXPERT_MIB);
    let unstated = verdict_of(&poly(&temp, "polystrata-no-reserve", model), &roomy());
    assert_eq!(unstated.verdict, FitVerdict::Gpu);
    // The same launch stating 512 MiB: the default stands in the overhead in its place.
    let stated = verdict_of(&poly(&temp, "polystrata-test", model), &roomy());
    let overhead = |fit: &FitDto| fit.split.and_then(|split| split.overhead_mib).unwrap();
    assert_eq!(overhead(&unstated), overhead(&stated) - 512 + 1_024);
}

#[test]
fn a_model_with_no_routed_expert_is_placed_wholly_on_the_card() {
    // A tensor-info table that names no expert tensor and no expert count: the whole artifact is
    // the dense part, there is nothing to move, and the launch fits the card as a whole.
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-dense", DENSE_MIB, 0);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    let split = parts(&fit);
    assert_eq!(split.weights_gpu_mib, Some(DENSE_MIB));
    assert_eq!(
        split.weights_ram_mib,
        Some(PINNED_MIB + STRATA_ENGINE_HOST_MIB),
        "no expert to hold; the window's pinned cache and the engine's host part"
    );
}

#[test]
fn the_pack_figures_read_the_window_within_the_footprint_and_the_engine_owns_the_rest() {
    // The rule's own arithmetic, stated where no row carries it: an engine that names no window
    // keeps the whole cache on the card and pins nothing, and PolyStrata's cache is the engine's.
    let temp = TempDir::new("fit-pack");
    let config = catalog(&temp, "polystrata-test", &[]);
    let plan = tests::plan(&config, "polystrata-test");
    let facts = tests::facts(&plan, None, None);
    let rule = BackendKind::PolyStrata
        .capabilities()
        .fit
        .as_pack()
        .expect("PolyStrata's rule is a Pack rule");
    let figures = pack::figures(rule, &facts, Some(DENSE_MIB * MIB));

    assert_eq!(
        figures.kv_window_mib,
        facts.kv_mib(facts.tokens),
        "no `--kv-resident` flag on this engine: the whole cache of the context"
    );
    assert_eq!(
        figures.kv_pinned_mib,
        Some(0),
        "and none of it pinned in RAM"
    );
    assert_eq!(figures.expert_cache, Some(ExpertCache::Own));
    assert_eq!(
        figures.hold,
        ExpertHold::FileCache,
        "PolyStrata has no arena"
    );
    assert_eq!(figures.reserve_mib, Some(512), "the row states the reserve");
    assert_eq!(
        figures.allowance_mib, 2_048,
        "the same allowance the estimate counts"
    );
}

/// The roomy machine with `commit` MiB of free commit, as Windows reports it.
fn with_commit(commit: Option<u64>) -> MemoryFacts {
    MemoryFacts {
        commit_free_mib: commit,
        ..roomy()
    }
}

#[test]
fn a_host_that_reports_no_commit_leaves_the_verdict_as_it_was() {
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, 32_768);
    let fit = verdict_of(&row, &with_commit(None));
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    assert_eq!(parts(&fit).weights_gpu_mib, Some(DENSE_MIB + 19_646));
}

#[test]
fn the_arena_charges_every_expert_and_the_cards_cache_to_the_commit_and_an_equal_figure_fits() {
    // dense 8192 + window 66 + draft head 256 + allowance 2048 + pinned 264 + the engine's host
    // + all 32768 experts in RAM + the 18926 the card's cache holds besides.
    let need = DENSE_MIB
        + WINDOW_MIB
        + DRAFT_MIB
        + 2_048
        + PINNED_MIB
        + STRATA_ENGINE_HOST_MIB
        + 32_768
        + 18_926;
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-auto", DENSE_MIB, 32_768);
    assert_eq!(
        verdict_of(&row, &with_commit(Some(need))).verdict,
        FitVerdict::SystemMemory
    );
    // One MiB short of commit is a marker on the placement, not a refusal.
    let fit = verdict_of(&row, &with_commit(Some(need - 1)));
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    assert_eq!(
        fit.commit_tight,
        Some(FitCommitDto {
            needs_mib: need,
            free_mib: need - 1
        })
    );
    assert_eq!(parts(&fit).weights_gpu_mib, Some(DENSE_MIB + 19_646));
    assert_eq!(
        verdict_of(&row, &with_commit(Some(need))).commit_tight,
        None
    );
}

#[test]
fn the_file_cache_charges_only_the_experts_the_card_holds() {
    // `strata-mmap` keeps the other 13842 MiB in the file cache: the cache on the card is 18926.
    let need =
        DENSE_MIB + WINDOW_MIB + DRAFT_MIB + 2_048 + PINNED_MIB + STRATA_ENGINE_HOST_MIB + 18_926;
    let temp = TempDir::new("fit-pack");
    let row = strata(&temp, "strata-mmap", DENSE_MIB, 32_768);
    assert_eq!(
        verdict_of(&row, &with_commit(Some(need))).verdict,
        FitVerdict::SystemMemory
    );
    let tight = verdict_of(&row, &with_commit(Some(need - 1)));
    assert_eq!(tight.verdict, FitVerdict::SystemMemory);
    assert_eq!(tight.commit_tight.map(|short| short.needs_mib), Some(need));
}

/// ONE measurement on ONE machine, not a law: Strata 0.1.57 (cuda13) running Swift 1.5 IQ3_S with
/// MTP on an RTX 5090 (32607 MiB, driver 621.14) and 93.6 GiB of RAM, Windows 11, 2026-11-11.
/// The free commit fell from 77.6 GiB to 0.5 GiB (engine log), so the launch took 77.1 GiB. The
/// figures are the ones the native notes and the engine log give:
/// dense 4425 MiB, experts 47962 MiB (the arena, "loaded 46.84 GiB"), no table in RAM, reserve
/// 2037 MiB, draft head 840 MiB, the card 30580 MiB free. The KV window (256 MiB) is assumed: the
/// notes could not derive it, and the need does not depend on it (it moves the cache by as much).
/// The old rule counted the experts once: 55531 MiB, "fits"; the card's cache is the rest.
#[test]
fn the_arena_commit_of_a_measured_strata_launch_lands_within_four_gib_of_it() {
    const MEASURED_MIB: u64 = 78_950;
    const FREE_BEFORE_MIB: u64 = 79_462;
    let figures = PackFigures {
        dense_mib: Some(4_425),
        expert_mib: Some(47_962),
        table_mib: Some(0),
        kv_window_mib: Some(256),
        kv_pinned_mib: Some(0),
        reserve_mib: Some(2_037),
        default_reserve_mib: None,
        projector_mib: Some(0),
        draft_mib: Some(840),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: STRATA_ENGINE_HOST_MIB,
    };
    let host = |commit| MemoryFacts {
        vram_total_mib: Some(32_607),
        vram_free_mib: Some(30_580),
        ram_total_mib: Some(95_846),
        commit_free_mib: Some(commit),
        ..roomy()
    };
    // The cache holds 30580 - (4425 + 256 + 2037 + 840 + 2048) = 20974 MiB; the need is the
    // card's 30580 less the reserve, plus all 47962 experts in RAM and the engine's host.
    let need = 30_580 - 2_037 + 47_962 + STRATA_ENGINE_HOST_MIB;
    assert_eq!(
        pack::verdict(figures, &host(need)),
        FitVerdict::SystemMemory
    );
    assert_eq!(
        pack::verdict(figures, &host(need - 1)),
        FitVerdict::SystemMemory
    );
    assert_eq!(
        pack::commit_tight(figures, &host(need - 1)),
        Some(FitCommitDto {
            needs_mib: need,
            free_mib: need - 1
        })
    );
    assert!(
        need.abs_diff(MEASURED_MIB) <= 4_096,
        "within the plan's tolerance"
    );
    // The rule has no headroom of its own: the host as it was fits to the MiB, and it is the
    // judge's 4 GiB of headroom (plan B3, P6) that turns this host away.
    assert_eq!(
        pack::verdict(figures, &host(FREE_BEFORE_MIB)),
        FitVerdict::SystemMemory
    );
    assert!(
        need + 4_096 > FREE_BEFORE_MIB,
        "the judge's headroom refuses it"
    );
}

/// The same measurement: the engine loaded the whole arena (50,295,996,416 bytes, 50 GiB of
/// resident memory) before it sized the card's cache. The arena needs all 47962 MiB in RAM, not
/// the 26988 the card's cache would leave, and no commit check stands in for that on Linux.
#[test]
fn the_arena_of_a_measured_strata_launch_holds_every_expert_in_ram() {
    let figures = PackFigures {
        dense_mib: Some(4_425),
        expert_mib: Some(47_962),
        table_mib: Some(0),
        kv_window_mib: Some(256),
        kv_pinned_mib: Some(0),
        reserve_mib: Some(2_037),
        default_reserve_mib: None,
        projector_mib: Some(0),
        draft_mib: Some(840),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: STRATA_ENGINE_HOST_MIB,
    };
    let host = |ram| MemoryFacts {
        vram_free_mib: Some(30_580),
        ram_total_mib: Some(ram),
        commit_free_mib: None,
        ..roomy()
    };
    // 40000 MiB of RAM (35904 usable) held the 26988 MiB the card's cache leaves, not the arena.
    assert_eq!(
        pack::verdict(figures, &host(40_000)),
        FitVerdict::DoesNotFit
    );
    assert_eq!(
        pack::verdict(figures, &host(47_962 + 4_096)),
        FitVerdict::SystemMemory
    );
    let split = pack::split(figures).expect("the dense part is known");
    let placed = pack::placed(figures, split, &host(95_846));
    assert_eq!(
        placed.weights_ram_mib,
        Some(47_962 + STRATA_ENGINE_HOST_MIB),
        "every expert and the engine's host part"
    );
    assert_eq!(placed.weights_gpu_mib, Some(4_425 + 20_974));
}

/// The planned Swift 1.5 IQ3_S row (without `--kv-resident 0`,
/// which the adapter refuses) over the dimensions its real header states (shard 1 of
/// `ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF`, read 2026-11-11). 12 of its 48 layers
/// attend, each with 2 heads of 256 + 256 values: 1056 bytes a token at int8, the figure
/// `strata --help` gives for a cell ("int8's 1,056"). The 36 recurrent layers hold a fixed state.
#[test]
fn the_planned_strata_row_sizes_its_cache_from_the_real_header() {
    use crate::model_file::gguf::{Want, read_from};
    let header = crate::testkit::Gguf::new()
        .string("general.architecture", "qwen4exp")
        .number("qwen4exp.block_count", 48)
        .number("qwen4exp.attention.head_count", 24)
        .number("qwen4exp.attention.head_count_kv", 2)
        .number("qwen4exp.attention.key_length", 256)
        .number("qwen4exp.attention.value_length", 256)
        .number("qwen4exp.full_attention_interval", 4)
        .number("qwen4exp.ssm.conv_kernel", 4)
        .number("qwen4exp.ssm.state_size", 128)
        .number("qwen4exp.ssm.group_count", 16)
        .number("qwen4exp.ssm.inner_size", 6_144)
        .bytes();
    let facts = read_from(&mut header.as_slice(), Want::Metadata).expect("the header parses");
    let shape = crate::launch::kv_shape::KvShape::of(&facts).expect("the header sizes a cache");
    let temp = TempDir::new("fit-pack");
    let args = [
        "--pack",
        "/pack",
        "--expert-cache",
        "auto",
        "--prefill",
        "auto",
        "--spec",
        "4",
        "--kv",
        "int8",
        "--vram-reserve-mib",
        "2037",
    ];
    let mut config = catalog(&temp, "strata-no-window", &args);
    for model in config
        .models
        .iter_mut()
        .filter(|m| m.key == "strata-no-window")
    {
        model.context = 32_768;
    }
    let plan = tests::plan(&config, "strata-no-window");
    let rule = BackendKind::Strata.capabilities().fit.as_pack();
    let figures = pack::figures(
        rule.expect("Strata's rule is a Pack rule"),
        &tests::facts(&plan, Some(shape), None),
        None,
    );
    // 32768 x 12 x 1056 bytes of cache and 36 x 817152 f32 of state: 532905984 bytes.
    assert_eq!(figures.kv_window_mib, Some(508));
    assert_eq!(figures.kv_pinned_mib, Some(0));
    assert_eq!(figures.reserve_mib, Some(2_037));
}

/// The measured launch at idle (2026-11-11): the commit need was about 76.75 GiB, the free commit 74.4 GiB.
/// The model started and answered, because Windows grew the page file; only RAM or VRAM short
/// make it `does_not_fit`.
#[test]
fn a_commit_only_shortfall_is_tight_and_never_a_refusal() {
    let figures = PackFigures {
        dense_mib: Some(4_425),
        expert_mib: Some(47_962),
        table_mib: Some(0),
        kv_window_mib: Some(256),
        kv_pinned_mib: Some(0),
        reserve_mib: Some(2_037),
        default_reserve_mib: None,
        projector_mib: Some(0),
        draft_mib: Some(840),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: 2_048,
        engine_host_mib: STRATA_ENGINE_HOST_MIB,
    };
    let host = |ram, commit| MemoryFacts {
        vram_total_mib: Some(32_607),
        vram_free_mib: Some(30_580),
        ram_total_mib: Some(ram),
        commit_free_mib: commit,
        ..roomy()
    };
    let (need, free) = (76_505 + STRATA_ENGINE_HOST_MIB, 78_586);
    let tight = host(95_846, Some(free));
    assert_eq!(pack::verdict(figures, &tight), FitVerdict::SystemMemory);
    assert_eq!(
        pack::commit_tight(figures, &tight),
        Some(FitCommitDto {
            needs_mib: need,
            free_mib: free
        })
    );
    // RAM short: still `does_not_fit`, and no commit marker beside it.
    let small = host(40_000, Some(free));
    assert_eq!(pack::verdict(figures, &small), FitVerdict::DoesNotFit);
    assert_eq!(pack::commit_tight(figures, &small), None);
    // Unknown or sufficient commit: the verdict as before, no marker.
    for commit in [None, Some(need)] {
        let roomy = host(95_846, commit);
        assert_eq!(pack::verdict(figures, &roomy), FitVerdict::SystemMemory);
        assert_eq!(pack::commit_tight(figures, &roomy), None);
    }
}
