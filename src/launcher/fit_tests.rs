//! The `fit` of one `/models` row: the verdict, the parts of the estimate, and the card they were
//! judged against (T-09G).
//!
//! A row's parts and a machine reading are all the judging takes, so these tests are portable: no
//! process, no socket, no GPU helper. Every verdict class has its case, and so does the offload's
//! rule, the running model's holding counted as free, an unreadable holding, and every input the
//! daemon does not have. The parity test at the end holds the verdict to the OOM preflight's: the
//! same plan against the same machine, for every fixture launch, a sized KV pool included.

use super::fit::{fit_machine, launch_figures, row_fit, row_memory};
use super::preflight::{Holding, LaunchFacts, MemoryFacts, MemoryReading, PreflightVerdict};
use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::LaunchRequest;
use crate::launch::kv_shape::{Basis, Heads, KvShape};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::projector::ProjectorBytes;
use crate::launcher::build_command;
use crate::launcher::preflight::projector_bytes;
use crate::protocol::gpu::{GpuBoardDto, GpuDto, GpuUnavailableDto};
use crate::protocol::models::{FitDto, FitSplitDto, FitVerdict, ModelRowDto};
use crate::testkit::TempDir;
use crate::units::Pid;

pub(super) const MIB: u64 = 1_048_576;
pub(super) const GIB: u64 = 1_024 * MIB;

/// A row of `kind` with `weights` on disk, a `context`-token cache and a launch that keeps
/// (`false`) or offloads (`true`) its weights, as the supervisor builds it for a model with no
/// plan: the catalog's `context` once.
fn row(kind: BackendKind, weights: Option<u64>, context: u32, offloads: bool) -> ModelRowDto {
    row_over(kind, weights, context, offloads, None)
}

/// [`row`] over the split of the model file's weights the supervisor's memo read (`None`: it
/// read none, as for a row with no plan).
fn row_over(
    kind: BackendKind,
    weights: Option<u64>,
    context: u32,
    offloads: bool,
    split: Option<crate::model_file::gguf_weights::WeightBytes>,
) -> ModelRowDto {
    let figures = launch_figures(
        kind,
        weights,
        offloads,
        &LaunchFacts::of_row(None, context, ProjectorBytes::Absent).with_weights(split),
    );
    ModelRowDto {
        key: "test-model".to_string(),
        backend_kind: kind.as_str().to_string(),
        context,
        artifact_bytes: weights,
        offloads_weights: offloads,
        vram_estimate_mib: figures.estimate_mib,
        fit_launch: figures.launch(),
        ..ModelRowDto::default()
    }
}

/// The machine a row is judged against: a card of `card` MiB, `free` of it free now, the process
/// that runs holding `holding` of it, and `ram` MiB of system memory. A `None` is a read the host
/// did not make, which is what makes a verdict `unknown` and never a guess. The budget is the
/// preflight's own (`MemoryReading::free_after`), not a second statement of it.
pub(super) fn machine(
    card: Option<u64>,
    free: Option<u64>,
    holding: Holding,
    ram: Option<u64>,
) -> MemoryFacts {
    MemoryFacts::of(&MemoryReading {
        total_mib: card,
        free_mib: free,
        ram_total_mib: ram,
        holding,
    })
}

/// A card of 32 GiB with 20 GiB free, 64 GiB of system memory, and nothing running on it.
fn card() -> MemoryFacts {
    machine(Some(32_768), Some(20_480), Holding::Absent, Some(65_536))
}

fn split(fit: &FitDto) -> FitSplitDto {
    fit.split.expect("the row states its parts")
}

/// The parts the supervisor handed the plane for `row`'s launch: `fit_launch` is the row's typed
/// hand-off (never a wire field), and its `split` is what the plane publishes (T-09G3).
fn parts_of(row: &ModelRowDto) -> Option<FitSplitDto> {
    row.fit_launch.map(|launch| launch.split)
}

#[test]
fn weights_the_card_holds_verdict_gpu_and_place_every_part_on_it() {
    // 4 GiB of weights, 8192 tokens of context: 4096 + 2048 + 128, within 20480 free.
    let llama = row(BackendKind::LlamaCpp, Some(4 * GIB), 8_192, false);
    let fit = row_fit(&llama, &card());

    assert_eq!(fit.verdict, FitVerdict::Gpu);
    let parts = split(&fit);
    assert_eq!(parts.weights_gpu_mib, Some(4_096));
    assert_eq!(
        parts.weights_ram_mib,
        Some(0),
        "a launch that offloads nothing places nothing in RAM"
    );
    assert_eq!(parts.kv_mib, Some(128));
    assert_eq!(parts.overhead_mib, Some(2_048));
    let named = parts.weights_gpu_mib.unwrap_or(0)
        + parts.weights_ram_mib.unwrap_or(0)
        + parts.kv_mib.unwrap_or(0)
        + parts.overhead_mib.unwrap_or(0);
    assert_eq!(
        Some(named),
        llama.vram_estimate_mib,
        "the split adds up to the estimate the row publishes"
    );
}

#[test]
fn an_estimate_over_the_budget_verdicts_does_not_fit() {
    // 20 GiB of weights, 262144 tokens: 20480 + 2048 + 4096 over a 20480 MiB budget.
    let ninfer = row(BackendKind::NInfer, Some(20 * GIB), 262_144, false);
    assert_eq!(ninfer.vram_estimate_mib, Some(26_624));
    let fit = row_fit(&ninfer, &card());

    assert_eq!(fit.verdict, FitVerdict::DoesNotFit);
    // The parts stand where the launch puts them; the verdict says the card does not hold them.
    let parts = split(&fit);
    assert_eq!(parts.weights_gpu_mib, Some(20_480));
    assert_eq!(parts.kv_mib, Some(4_096));
}

#[test]
fn the_running_models_holding_counts_as_free_of_the_budget() {
    // The row needs 20480 + 2048 + 128. 18000 MiB are free and the model that runs holds 5000 of
    // them on the card: a restart gives that back, so the launch fits.
    let llama = row(BackendKind::LlamaCpp, Some(20 * GIB), 8_192, false);
    assert_eq!(llama.vram_estimate_mib, Some(22_656));

    let held = machine(
        Some(32_768),
        Some(18_000),
        Holding::Known(5_000),
        Some(65_536),
    );
    assert_eq!(row_fit(&llama, &held).verdict, FitVerdict::Gpu);
    assert_eq!(fit_machine(&held).gpu_budget_mib, Some(23_000));
    assert_eq!(
        fit_machine(&held).gpu_held_by_model_mib,
        Some(5_000),
        "the machine names the holding it counted free, so a client can show both"
    );

    // Nothing running on the card: the same row does not fit the 18000 that are free.
    let cold = machine(Some(32_768), Some(18_000), Holding::Absent, Some(65_536));
    assert_eq!(row_fit(&llama, &cold).verdict, FitVerdict::DoesNotFit);
    assert_eq!(fit_machine(&cold).gpu_budget_mib, Some(18_000));
    assert_eq!(fit_machine(&cold).gpu_held_by_model_mib, None);

    // Free and holding added together are capped at the whole card.
    let capped = machine(
        Some(20_000),
        Some(18_000),
        Holding::Known(5_000),
        Some(65_536),
    );
    assert_eq!(fit_machine(&capped).gpu_budget_mib, Some(20_000));
    assert_eq!(row_fit(&llama, &capped).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn a_model_whose_holding_the_host_did_not_report_holds_at_most_the_cards_use() {
    // A model runs, and the host does not attribute device memory to processes: `nvidia-smi`
    // under WDDM, which is every Windows PC. The board names the pid and no memory. The model
    // holds at most what the card has in use less the screen reserve the other programs are
    // counted with, so a restart has the card less that reserve: the rows are judged against
    // that, and none is left "not rated" because a model runs.
    let wddm = board(Some(4_242), None);
    let memory = row_memory(&wddm, Some(65_536 * MIB), None);
    assert_eq!(memory.vram_total_mib, Some(32_607));
    assert_eq!(
        memory.vram_free_mib,
        Some(30_570),
        "30317 free + the 2290 in use, less the 2037 of the screen reserve"
    );
    assert_eq!(
        memory.engine_holds_mib, None,
        "the bound is not the model's own figure, and the machine object does not name it as one"
    );
    assert_eq!(fit_machine(&memory).gpu_budget_mib, Some(30_570));
    assert_eq!(fit_machine(&memory).gpu_held_by_model_mib, None);

    let big = row(BackendKind::NInfer, Some(24 * GIB), 4_096, false);
    assert_eq!(row_fit(&big, &memory).verdict, FitVerdict::Gpu);
    assert!(row_fit(&big, &memory).split.is_some());
    let small = row(BackendKind::LlamaCpp, Some(GIB + GIB / 5), 4_096, false);
    assert_eq!(
        row_fit(&small, &memory).verdict,
        FitVerdict::Gpu,
        "the small model the Windows PC runs is rated while it runs"
    );

    // The block rule needs the two totals and no budget: weights past the card and the host
    // together fit nowhere, whatever the holding is.
    let huge = row(BackendKind::NInfer, Some(100 * GIB), 4_096, false);
    assert_eq!(row_fit(&huge, &memory).verdict, FitVerdict::DoesNotFit);

    // The same card with the holding listed has its budget, and the big row fits it.
    let listed = row_memory(&board(Some(4_242), Some(26_000)), Some(65_536 * MIB), None);
    assert_eq!(row_fit(&big, &listed).verdict, FitVerdict::Gpu);
}

#[test]
fn a_launch_that_offloads_verdicts_system_memory_and_places_its_weights_in_ram() {
    // 65 GiB of weights with part of the layers in system RAM: past the card, within the card and
    // the host memory together, and the cache and the allowance within the card's budget.
    let llama = row(BackendKind::LlamaCpp, Some(65 * GIB), 262_144, true);
    assert!(
        llama.vram_estimate_mib.is_none(),
        "the daemon publishes no card estimate for an offload"
    );

    let fit = row_fit(&llama, &card());
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let parts = split(&fit);
    assert_eq!(
        parts.weights_gpu_mib, None,
        "the file's size says nothing of the card's share"
    );
    assert_eq!(parts.weights_ram_mib, Some(66_560));
    assert_eq!(
        parts.kv_mib,
        Some(4_096),
        "the cache of the context stands on the card"
    );
    assert_eq!(
        parts.overhead_mib,
        Some(2_048),
        "the engine's allowance stands on the card, a launch that offloads included"
    );
}

#[test]
fn an_offload_whose_cache_and_allowance_are_past_the_card_verdicts_does_not_fit() {
    // The weights are within the card and the host together, but the cache of a 1M-token context
    // alone is 16384 MiB: more than a 12 GiB budget holds, whatever happens to the weights.
    let llama = row(BackendKind::LlamaCpp, Some(20 * GIB), 1_048_576, true);
    let small = machine(Some(16_384), Some(12_288), Holding::Absent, Some(65_536));

    let fit = row_fit(&llama, &small);
    assert_eq!(fit.verdict, FitVerdict::DoesNotFit);
    assert_eq!(split(&fit).kv_mib, Some(16_384));

    // The same launch with a 4k context stands: 2048 + 64 on the card, the weights beside it.
    let short = row(BackendKind::LlamaCpp, Some(20 * GIB), 4_096, true);
    assert_eq!(row_fit(&short, &small).verdict, FitVerdict::SystemMemory);
}

#[test]
fn weights_over_the_card_and_the_host_memory_together_verdict_does_not_fit() {
    // The preflight's block rule, on the row: 100 GiB against 32 GiB of card and 64 GiB of RAM.
    let llama = row(BackendKind::LlamaCpp, Some(100 * GIB), 8_192, true);
    let fit = row_fit(&llama, &card());

    assert_eq!(fit.verdict, FitVerdict::DoesNotFit);
    assert_eq!(split(&fit).weights_ram_mib, Some(102_400));

    // A launch that keeps them on the card is past the same machine, with no budget stated.
    let resident = row(BackendKind::NInfer, Some(100 * GIB), 8_192, false);
    let unread = machine(Some(32_768), None, Holding::Absent, Some(65_536));
    assert_eq!(row_fit(&resident, &unread).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn an_offload_the_machine_cannot_be_stated_for_verdicts_unknown() {
    let llama = row(BackendKind::LlamaCpp, Some(65 * GIB), 8_192, true);

    // No host memory figure: the card alone says nothing about an offload.
    let no_ram = machine(Some(32_768), Some(20_480), Holding::Absent, None);
    let fit = row_fit(&llama, &no_ram);
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    // The parts are the launch's own arithmetic, so they stand.
    assert_eq!(split(&fit).weights_ram_mib, Some(66_560));

    // No card figure either, and no budget with a card whose holding is unreadable.
    let no_card = machine(None, None, Holding::Absent, Some(65_536));
    assert_eq!(row_fit(&llama, &no_card).verdict, FitVerdict::Unknown);
    let unreadable = machine(Some(32_768), Some(7_000), Holding::Unreadable, Some(65_536));
    assert_eq!(row_fit(&llama, &unreadable).verdict, FitVerdict::Unknown);
}

#[test]
fn a_board_the_host_did_not_read_verdicts_unknown_and_keeps_the_parts() {
    let llama = row(BackendKind::LlamaCpp, Some(4 * GIB), 8_192, false);
    let memory = machine(None, None, Holding::Absent, Some(65_536));
    let fit = row_fit(&llama, &memory);

    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert_eq!(fit_machine(&memory).gpu_total_mib, None);
    assert_eq!(fit_machine(&memory).gpu_budget_mib, None);
    assert_eq!(split(&fit).weights_gpu_mib, Some(4_096));
    assert_eq!(split(&fit).kv_mib, Some(128));
}

#[test]
fn a_row_whose_plan_states_nothing_is_judged_by_no_rule_and_says_unknown() {
    // The new truth of T-09G3: Strata, PolyStrata, vLLM and FreeToken rows are judged, by their
    // own rules and the flags of their resolved plan — no longer "an engine whose weights do not
    // sit on the card", which is what this test used to say. The row the helper builds here has
    // **no plan** (`LaunchFacts::of_row(None, ..)`), so no flag is stated:
    //
    // - Strata and PolyStrata (Pack): no expert cache, no window, no reserve → `unknown`; the
    //   dense part of the file on disk is a fact of the file and stays stated.
    // - FreeToken (Stream): no plan to read the placement knobs from, so nothing says the launch
    //   stands on a card → `unknown` with no split.
    // - vLLM (Share): its rule needs no flag of the row (the default share of the engine stands
    //   in for a launch that states none), so a vLLM row is judged from its bytes on disk alone:
    //   121 GiB over a 32 GiB card is past the share, `does_not_fit`. The preflight, which judges
    //   no vLLM launch, says `Unknown` — the divergence `the_preflight_judges_no_new_engine_launch...`
    //   pins on every machine.
    let read = Some(crate::model_file::gguf_weights::WeightBytes {
        dense_bytes: 121 * GIB,
        ..Default::default()
    });
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        let unstated = row_over(kind, Some(121 * GIB), 262_144, false, read);
        let fit = row_fit(&unstated, &card());
        assert_eq!(fit.verdict, FitVerdict::Unknown, "{kind:?}");
        assert!(
            parts_of(&unstated).is_some_and(|parts| parts.weights_gpu_mib.is_some()),
            "{kind:?}: the dense part of the file the memo read is stated"
        );
        // No split read (a file that is no GGUF, a tensor of an unnamed type): no parts at all,
        // never the whole artifact as the dense part.
        let unread = row(kind, Some(121 * GIB), 262_144, false);
        assert!(parts_of(&unread).is_none(), "{kind:?}: nothing was weighed");
    }
    let streamed = row(BackendKind::FreeToken, Some(121 * GIB), 262_144, false);
    let fit = row_fit(&streamed, &card());
    assert_eq!(
        fit.verdict,
        FitVerdict::Unknown,
        "the row states no placement"
    );
    assert!(fit.split.is_none(), "a launch placed nowhere has no parts");

    let fetched = row_over(BackendKind::Vllm, Some(121 * GIB), 262_144, false, read);
    assert_eq!(
        row_fit(&fetched, &card()).verdict,
        FitVerdict::DoesNotFit,
        "vLLM takes 0.9 of a 32 GiB card, and 121 GiB of weights do not live inside it, whatever \
         the cache is"
    );
    // With no bytes on disk (a remote reference) the Share rule has nothing to place: unknown.
    let remote = row(BackendKind::Vllm, None, 262_144, false);
    let fit = row_fit(&remote, &card());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none());
}

#[test]
fn a_row_with_nothing_on_disk_verdicts_unknown_with_no_split() {
    for weights in [None, Some(0)] {
        let llama = row(BackendKind::LlamaCpp, weights, 8_192, false);
        let fit = row_fit(&llama, &card());
        assert_eq!(fit.verdict, FitVerdict::Unknown, "{weights:?}");
        assert!(fit.split.is_none(), "{weights:?}");
    }
}

#[test]
fn a_file_under_one_mib_is_no_models_weights() {
    // The preflight's floor (`weights_on_the_card` / `card_weights`, 1 MiB), applied once where a
    // launch's weights enter the fit's placement figures: a file under 1 MiB is no model's
    // weights, so **every** rule is left with nothing to place — no split, and `unknown`. A stub
    // places nothing: the Pack rule would read its 7 bytes as a dense part of 0 MiB and the Share
    // rule as a weight figure of 0 MiB, and a split of zeros beside an `unknown` reads as parts
    // the daemon worked out. The row keeps publishing the size: `artifact_bytes` is a fact of the
    // disk, not of the launch.
    let tiny = row(BackendKind::LlamaCpp, Some(7), 8_192, false);
    let fit = row_fit(&tiny, &card());

    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none());

    // The same 7-byte artifact for each engine the change judges, on a plan that states the flags
    // its rule reads: Strata's expert cache, window and reserve, PolyStrata's reserve, vLLM's
    // share of the card, and the FreeToken row's `--gpu`.
    use crate::launcher::fit::tests;
    let temp = TempDir::new("fit-floor");
    let config = tests::catalog(&temp, "strata-auto", &[]);
    tests::write_draft_head(&config);
    for key in [
        "strata-auto",
        "polystrata-test",
        "vllm-share",
        "freetoken-gpu",
    ] {
        let path = tests::artifact(&config, key);
        if key.starts_with("strata") || key.starts_with("polystrata") {
            tests::write_gguf(&path, 0, 0, 7);
        } else {
            tests::write_dir(&path, 7);
        }
        let (stub, _, _) = tests::figures_of(&config, key);
        let fit = row_fit(&stub, &card());
        assert_eq!(
            stub.artifact_bytes,
            Some(7),
            "{key}: the bytes on disk stay published"
        );
        assert_eq!(
            fit.verdict,
            FitVerdict::Unknown,
            "{key}: a stub is no model's weights, so its rule has no verdict to draw"
        );
        assert!(
            fit.split.is_none(),
            "{key}: and nothing to place, so no split of zeros"
        );
    }
}

#[test]
fn a_row_the_supervisor_worked_no_parts_out_for_is_unknown() {
    // The row of a daemon that serves a list without parts (a document read off the wire): the
    // plane has nothing to compare with the card.
    let bare = ModelRowDto::default();
    let fit = row_fit(&bare, &card());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none());
}

#[test]
fn the_verdict_never_invents_a_share_of_the_weights_for_the_card_to_hold() {
    // A resident row past the card keeps every weight in the card's column, which is what the
    // launch states; the verdict says the card does not hold it. No share is moved to RAM here.
    let llama = row(BackendKind::LlamaCpp, Some(30 * GIB), 8_192, false);
    let fit = row_fit(&llama, &card());

    assert_eq!(fit.verdict, FitVerdict::DoesNotFit);
    assert_eq!(split(&fit).weights_gpu_mib, Some(30_720));
    assert_eq!(split(&fit).weights_ram_mib, Some(0));
}

#[test]
fn a_board_sample_becomes_the_machine_the_row_is_judged_against() {
    let memory = row_memory(&board(Some(4_242), Some(12_000)), Some(65_536 * MIB), None);
    assert_eq!(memory.vram_total_mib, Some(32_607));
    assert_eq!(
        memory.vram_free_mib,
        Some(32_607),
        "30317 free + 12000 held, capped at the card"
    );
    assert_eq!(memory.engine_holds_mib, Some(12_000));
    assert_eq!(memory.ram_total_mib, Some(65_536));
    assert_eq!(
        memory,
        MemoryFacts::of(&MemoryReading {
            total_mib: Some(32_607),
            free_mib: Some(30_317),
            ram_total_mib: Some(65_536),
            holding: Holding::Known(12_000),
        }),
        "the reading is the preflight's, through the same constructor"
    );

    // A row that does not fit the free figure alone fits the budget the holding opens: 29 GiB of
    // weights, 8192 tokens: 29696 + 2048 + 128.
    let llama = row(BackendKind::LlamaCpp, Some(29 * GIB), 8_192, false);
    assert_eq!(row_fit(&llama, &memory).verdict, FitVerdict::Gpu);
    let cold = row_memory(&board(None, None), Some(65_536 * MIB), None);
    assert_eq!(
        row_fit(&llama, &cold).verdict,
        FitVerdict::DoesNotFit,
        "with no model on the card the same row is past the free figure"
    );
}

#[test]
fn a_board_that_was_not_read_states_no_card() {
    for sample in [GpuDto::pending(), unavailable("no driver")] {
        let memory = row_memory(&sample, Some(65_536 * MIB), None);
        assert_eq!(memory.vram_total_mib, None);
        assert_eq!(memory.vram_free_mib, None);
        assert_eq!(memory.engine_holds_mib, None);
        assert_eq!(memory.ram_total_mib, Some(65_536));

        let llama = row(BackendKind::LlamaCpp, Some(4 * GIB), 8_192, false);
        assert_eq!(row_fit(&llama, &memory).verdict, FitVerdict::Unknown);
        assert_eq!(fit_machine(&memory).gpu_budget_mib, None);
    }
}

#[test]
fn a_board_with_no_model_on_it_judges_against_the_free_figure() {
    // No process and no memory: a card with nothing on it, its free figure is the budget.
    let memory = row_memory(&board(None, None), None, None);
    assert_eq!(memory.vram_total_mib, Some(32_607));
    assert_eq!(memory.vram_free_mib, Some(30_317));
    assert_eq!(memory.engine_holds_mib, None);
    assert_eq!(
        memory.ram_total_mib, None,
        "a host that did not report its memory says nothing"
    );
}
#[test]
fn the_commit_the_host_reports_stands_in_the_facts_a_row_is_judged_against() {
    let board = board(None, None);
    assert_eq!(
        row_memory(&board, None, Some(1_536)).commit_free_mib,
        Some(1_536)
    );
    assert_eq!(row_memory(&board, None, None).commit_free_mib, None);
}

// The parity between the verdict a row carries and the OOM preflight of the launch it describes.

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

/// The fixture catalog, with the launches the verdict has to agree on: llama.cpp with every layer
/// on the card and with the default preset (which offloads), NInfer with the default pool and with
/// a sized shared pool, llama.cpp with slots that divide the context, and the two engines whose
/// weights are not judged.
pub(super) fn catalog() -> Config {
    let mut config = parse_config(CATALOG).expect("parse the fixture catalog");
    let variants: [(&str, &str, &[&str], u32); 8] = [
        (
            "llama-test",
            "llama-resident",
            &["-ngl", "99", "-fit", "off"],
            262_144,
        ),
        (
            "llama-test",
            "llama-split",
            &["-ngl", "99", "-fit", "off", "-np", "4"],
            262_144,
        ),
        // T-09N2: a row whose cache types the estimate reads: the key side at ggml's 34 bytes of
        // 32 values, the value side at 18 of 32. The parity runs over it so that a quantised row
        // cannot drift from the preflight that judges the same launch.
        (
            "llama-test",
            "llama-quantised",
            &["-ngl", "99", "-fit", "off", "-ctk", "q8_0", "-ctv", "q4_0"],
            262_144,
        ),
        // Rows whose cache the estimate may not be able to size: a TurboQuant cache needs the
        // model's own dimensions, and a type the engine's table does not name needs nothing the
        // estimate has.
        (
            "llama-test",
            "llama-turbo",
            &[
                "-ngl", "99", "-fit", "off", "-ctk", "turbo3", "-ctv", "turbo3",
            ],
            262_144,
        ),
        (
            "llama-test",
            "llama-forked",
            &["-ngl", "99", "-fit", "off", "-ctk", "made-up"],
            262_144,
        ),
        // A vision row: the card holds its projector, at the size of the file the command names
        // (the row's `mmproj`, set below, which the adapter joins under `model_dir`).
        (
            "llama-test",
            "llama-projector",
            &["-ngl", "99", "-fit", "off"],
            262_144,
        ),
        // A row whose arguments put layers in system memory: a statement the engine's fit does
        // not override, so the fit judges it by the offload's rule and the preflight lets it go.
        ("llama-test", "llama-offload", &["-ngl", "20"], 262_144),
        (
            "ninfer-test",
            "ninfer-pool",
            &[
                "--max-concurrency",
                "4",
                "--kv-capacity",
                "524288",
                "--max-context",
                "65536",
            ],
            65_536,
        ),
    ];
    for (from, key, args, context) in variants {
        let mut model = config
            .models
            .iter()
            .find(|model| model.key == from)
            .expect("the fixture has the model")
            .clone();
        model.key = key.to_owned();
        model.args = args.iter().map(ToString::to_string).collect();
        model.context = context;
        if key == "llama-projector" {
            model.mmproj = Some("vision/mmproj.gguf".to_owned());
        }
        config.models.push(model);
    }
    config
}

fn plan_of(config: &Config, key: &str) -> LaunchPlan {
    let request = LaunchRequest {
        model: key.to_owned(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .expect("the fixture launch resolves")
}

/// The row the supervisor builds for `key` with `weights` on disk: the figures of its default
/// plan, over the projector that plan's card holds, with the cache sized by the calibration.
pub(super) fn row_of_plan(
    config: &Config,
    key: &str,
    weights: Option<u64>,
) -> (ModelRowDto, LaunchPlan) {
    row_of_plan_over(config, key, weights, None)
}

/// The same row over the cache dimensions of a model file (`shape`, as the supervisor reads them
/// off the file it memoises).
fn row_of_plan_over(
    config: &Config,
    key: &str,
    weights: Option<u64>,
    shape: Option<KvShape>,
) -> (ModelRowDto, LaunchPlan) {
    let model = config.model(key).expect("the fixture has the model");
    let plan = plan_of(config, key);
    let kind = model.backend_kind();
    let figures = launch_figures(
        kind,
        weights,
        plan.facts().offloads_weights,
        &plan
            .estimate_facts(projector_bytes(&plan))
            .with_shape(shape),
    );
    let row = ModelRowDto {
        key: plan.built().model_key.clone(),
        backend_kind: kind.as_str().to_owned(),
        context: model.context,
        artifact_bytes: weights,
        offloads_weights: plan.facts().offloads_weights,
        vram_estimate_mib: figures.estimate_mib,
        fit_launch: figures.launch(),
        ..ModelRowDto::default()
    };
    (row, plan)
}

/// The machines the parity runs over: a card of 32000 MiB that is cold, busy, or holds the
/// model that runs; a card that was not read; a host with plenty, little, or no memory reported.
pub(super) fn machines() -> Vec<MemoryFacts> {
    let mut machines = Vec::new();
    for free in [None, Some(0), Some(10_000), Some(26_000), Some(31_000)] {
        for holding in [
            Holding::Absent,
            Holding::Unreadable,
            Holding::Known(5_000),
            Holding::Known(40_000),
        ] {
            for ram in [None, Some(8_000), Some(64_000)] {
                machines.push(machine(Some(32_000), free, holding, ram));
            }
        }
    }
    machines.push(machine(None, None, Holding::Absent, Some(64_000)));
    machines
}

/// The word the verdict of a resident row must have, given what the preflight said of the same
/// plan against the same machine.
fn word_of(preflight: PreflightVerdict) -> FitVerdict {
    match preflight {
        PreflightVerdict::Fits => FitVerdict::Gpu,
        PreflightVerdict::Warn { .. } | PreflightVerdict::Block { .. } => FitVerdict::DoesNotFit,
        PreflightVerdict::Unknown => FitVerdict::Unknown,
    }
}

/// Holds the row of `plan` to the preflight's verdict on every machine of the matrix, both
/// judged over the artifacts of the same plan (its weights, the projector its card holds, weighed
/// the way the supervisor weighs it, and the cache dimensions of `shape`); returns the number of
/// machines compared.
fn agree_on_every_machine(
    row: &ModelRowDto,
    plan: &LaunchPlan,
    weights: u64,
    shape: Option<KvShape>,
) -> usize {
    let projector = projector_bytes(plan);
    let machines = machines();
    for memory in &machines {
        let preflight = plan
            .preflight_shaped(Some(weights), projector, shape, memory)
            .verdict;
        assert_eq!(
            row_fit(row, memory).verdict,
            word_of(preflight),
            "{} {weights} {memory:?}: the preflight said {preflight:?}",
            row.key
        );
        if let PreflightVerdict::Warn { estimate_mib, .. } = preflight {
            assert_eq!(
                row.vram_estimate_mib,
                Some(estimate_mib),
                "{}: the row publishes the estimate the preflight warns with",
                row.key
            );
        }
    }
    machines.len()
}

#[test]
fn a_resident_row_is_judged_as_the_preflight_judges_its_launch() {
    let config = catalog();
    let mut compared = 0;
    // The engines the preflight judges. The four it does not (Strata, PolyStrata, vLLM,
    // FreeToken: `judged_weights_bytes` gates on the engine's `weights_in_vram`) are pinned to
    // their divergence in `the_preflight_judges_no_new_engine_launch_and_the_fit_judges_it`.
    for key in [
        "llama-resident",
        "llama-split",
        "llama-quantised",
        "llama-projector",
        "ninfer-test",
        "ninfer-pool",
    ] {
        for weights in [4 * GIB, 20 * GIB, 24 * GIB, 28 * GIB, 100 * GIB] {
            let (row, plan) = row_of_plan(&config, key, Some(weights));
            assert!(
                !row.offloads_weights,
                "{key}: the fixture launch keeps its weights on the card"
            );
            compared += agree_on_every_machine(&row, &plan, weights, None);
        }
    }
    assert!(compared > 1_000, "the matrix ran: {compared}");
}

#[test]
fn the_parts_of_a_resident_row_add_up_to_the_estimate_of_its_plan() {
    let config = catalog();
    for key in [
        "llama-resident",
        "llama-split",
        "llama-quantised",
        "llama-projector",
        "ninfer-test",
        "ninfer-pool",
    ] {
        let (row, _) = row_of_plan(&config, key, Some(24 * GIB));
        let parts = parts_of(&row).expect("the row has parts");
        let named = parts.weights_gpu_mib.unwrap_or(0)
            + parts.weights_ram_mib.unwrap_or(0)
            + parts.kv_mib.unwrap_or(0)
            + parts.projector_mib.unwrap_or(0)
            + parts.overhead_mib.unwrap_or(0);
        match parts.projector_mib {
            // Every part stated: the resident parts are the same arithmetic over the same plan,
            // so they add up to the row's estimate — at this cache precision, and with this
            // projector on the card.
            Some(_) => assert_eq!(Some(named), row.vram_estimate_mib, "{key}"),
            // A part the daemon could not weigh (a projector file that is not there): the row
            // states the parts it read and no total, and the verdict is `unknown`.
            None => {
                assert_eq!(
                    row.vram_estimate_mib, None,
                    "{key}: an unweighed part leaves the estimate with no figure"
                );
                assert!(parts.kv_mib.is_some(), "{key}: the cache is still a figure");
            }
        }
    }
}

/// A catalog whose model directory is `dir`: the rows' files, and the projector the
/// `llama-projector` row names, are weighed there.
fn catalog_under(config: &Config, dir: &std::path::Path) -> Config {
    let mut config = config.clone();
    config.settings.model_dir = dir.to_path_buf();
    config
}

#[test]
fn a_projector_the_card_holds_is_counted_by_the_row_and_the_preflight_alike() {
    let temp = TempDir::new("fit-projector");
    let models = temp.join("models");
    std::fs::create_dir_all(models.join("vision")).expect("the projector's folder");
    std::fs::File::create(models.join("vision/mmproj.gguf"))
        .and_then(|file| file.set_len(2 * GIB))
        .expect("size the projector");
    let config = catalog_under(&catalog(), &models);

    let (row, plan) = row_of_plan(&config, "llama-projector", Some(4 * GIB));
    let parts = parts_of(&row).expect("the row has parts");
    assert_eq!(
        parts.projector_mib,
        Some(2_048),
        "the card holds the projector, at the size of its file"
    );
    assert_eq!(
        row.vram_estimate_mib,
        Some(4_096 + 2_048 + parts.kv_mib.unwrap_or(0) + 2_048),
        "weights, allowance, cache and projector, in one figure"
    );
    // The parity, on every machine: the row and the preflight judge the same launch with the
    // same projector, and say the same word.
    let compared = agree_on_every_machine(&row, &plan, 4 * GIB, None);
    assert!(compared > 60, "the matrix ran: {compared}");
    // A card the launch's own estimate would fit, once the projector is named, is where the two
    // agree that it does not: the projector is 2048 MiB of the 4096 the card has.
    let tight = machine(Some(4_608), Some(4_608), Holding::Absent, Some(65_536));
    assert_eq!(row_fit(&row, &tight).verdict, FitVerdict::DoesNotFit);
    assert_eq!(
        plan.preflight(Some(4 * GIB), projector_bytes(&plan), &tight)
            .verdict,
        PreflightVerdict::Warn {
            estimate_mib: row.vram_estimate_mib.expect("the row states its figure"),
            free_mib: 4_608,
        }
    );
}

#[test]
fn a_projector_file_that_is_not_there_leaves_the_row_and_the_preflight_saying_nothing() {
    let temp = TempDir::new("fit-projector-missing");
    let models = temp.join("models");
    std::fs::create_dir_all(&models).expect("an empty model folder");
    let config = catalog_under(&catalog(), &models);

    let (row, plan) = row_of_plan(&config, "llama-projector", Some(4 * GIB));
    assert_eq!(
        row.vram_estimate_mib, None,
        "a missing projector is unknown, not a projector of no bytes"
    );
    let parts = parts_of(&row).expect("the row states the parts it read");
    assert_eq!(
        parts.projector_mib, None,
        "and the part it could not weigh is null, never zero"
    );
    assert_eq!(parts.kv_mib, Some(4_096), "the cache it did work out stays");
    let memory = machine(Some(32_000), Some(31_000), Holding::Absent, Some(65_536));
    assert_eq!(row_fit(&row, &memory).verdict, FitVerdict::Unknown);
    assert_eq!(
        plan.preflight(Some(4 * GIB), projector_bytes(&plan), &memory)
            .verdict,
        PreflightVerdict::Unknown,
        "the preflight refuses nothing it cannot measure"
    );
    assert_eq!(
        agree_on_every_machine(&row, &plan, 4 * GIB, None),
        machines().len(),
        "and the two agree on every machine of the matrix"
    );
}

#[test]
fn a_quantised_cache_is_the_smaller_estimate_of_the_two() {
    // The same 262144-token launch, once at f16 and once at q8_0 for the keys and q4_0 for the
    // values: the cache is the only part that moves, and the estimate follows it.
    let config = catalog();
    let (plain, _) = row_of_plan(&config, "llama-resident", Some(4 * GIB));
    let (quantised, _) = row_of_plan(&config, "llama-quantised", Some(4 * GIB));
    assert_eq!(
        parts_of(&plain).expect("parts").kv_mib,
        Some(4_096),
        "16 KiB a token at f16"
    );
    assert_eq!(
        parts_of(&quantised).expect("parts").kv_mib,
        Some(1_664),
        "34/32 and 18/32 bytes an element: 0.40625 of the f16 cache"
    );
    assert_eq!(
        plain.vram_estimate_mib.map(|total| total - 4_096),
        quantised.vram_estimate_mib.map(|total| total - 1_664),
        "weights and allowance are the same figures"
    );
    // A card that holds the quantised launch (4096 + 2048 + 1664 = 7808) and not the f16 one
    // (4096 + 2048 + 4096 = 10240): the cache precision moves the verdict, which is the whole
    // point of counting it.
    let memory = machine(Some(8_000), Some(8_000), Holding::Absent, Some(65_536));
    assert_eq!(
        row_fit(&plain, &memory).verdict,
        FitVerdict::DoesNotFit,
        "10240 MiB of f16 launch over an 8000 MiB budget"
    );
    assert_eq!(
        row_fit(&quantised, &memory).verdict,
        FitVerdict::Gpu,
        "the same row, caching quantised, stands: the preset moved the verdict"
    );
}

#[test]
fn a_sized_kv_pool_is_judged_by_its_pool_and_not_by_the_context() {
    // NInfer, four slots over a pool of 524288 tokens, 24 GiB of weights, on a card whose budget
    // is 32000 MiB. The context alone says 24576 + 2048 + 1024 = 27648 and fits. The pool is
    // 8192 MiB of cache: 34816, which the preflight warns of, and so does the row.
    let config = catalog();
    let (row, plan) = row_of_plan(&config, "ninfer-pool", Some(24 * GIB));
    let memory = machine(Some(32_768), Some(32_000), Holding::Absent, Some(65_536));

    assert_eq!(row.context, 65_536);
    assert_eq!(
        LaunchFacts::of_row(None, 65_536, ProjectorBytes::Absent).estimate(
            BackendKind::NInfer,
            Some(24 * GIB),
            false
        ),
        Some(27_648),
        "the context alone would fit"
    );
    assert_eq!(row.vram_estimate_mib, Some(34_816));
    let parts = parts_of(&row).expect("the row has parts");
    assert_eq!(parts.kv_mib, Some(8_192));
    assert_eq!(row_fit(&row, &memory).verdict, FitVerdict::DoesNotFit);
    assert_eq!(
        plan.preflight(Some(24 * GIB), ProjectorBytes::Absent, &memory)
            .verdict,
        PreflightVerdict::Warn {
            estimate_mib: 34_816,
            free_mib: 32_000,
        }
    );
}

#[test]
fn an_offloading_launch_is_the_fits_own_rule_and_the_preflight_lets_it_through() {
    // A llama.cpp row that states a layer count below "all" offloads: the preflight does not judge
    // such a launch at all (Unknown, and `/switch` goes ahead), where the row says what the
    // machine can hold. Weights past the card and the host together are the one place they say
    // the same word. (A row that states no layer count is the engine's own fit, judged in
    // `fit_auto_tests`.)
    let config = catalog();
    let memory = machine(Some(32_000), Some(26_000), Holding::Absent, Some(64_000));
    for weights in [4 * GIB, 100 * GIB] {
        let (row, plan) = row_of_plan(&config, "llama-offload", Some(weights));
        assert!(row.offloads_weights, "a partial layer count offloads");
        let preflight = plan.preflight(Some(weights), ProjectorBytes::Absent, &memory);
        assert_eq!(preflight.verdict, PreflightVerdict::Unknown);
        assert!(!preflight.blocks());
        let expected = if weights > 96_000 * MIB {
            FitVerdict::DoesNotFit
        } else {
            FitVerdict::SystemMemory
        };
        assert_eq!(row_fit(&row, &memory).verdict, expected, "{weights}");
    }
}

#[test]
fn a_model_with_no_plan_is_judged_by_its_context() {
    // The adapter refused the arguments: there is no plan to take a footprint from, and the
    // catalog's context is the one cache.
    let facts = LaunchFacts::of_row(None, 65_536, ProjectorBytes::Absent);
    assert_eq!((facts.tokens, facts.copies), (65_536, 1));
    let figures = launch_figures(BackendKind::NInfer, Some(4 * GIB), false, &facts);
    assert_eq!(figures.estimate_mib, Some(4_096 + 2_048 + 1_024));
}

/// A dense grouped-query model's cache: 32 layers of 8 key/value heads of 128 values, 32 query
/// heads. 128 KiB a token at f16, eight times the calibration.
fn dense_shape() -> KvShape {
    KvShape {
        basis: Basis::Model,
        layers: 32,
        full_attention_interval: 0,
        recurrent_bytes: 0,
        heads: Heads::Even(8),
        key_head: 128,
        value_head: 128,
        gqa: Some(4),
        window: None,
    }
}

#[test]
fn a_row_sized_from_its_model_file_is_judged_as_the_preflight_judges_its_launch() {
    let config = catalog();
    let shape = Some(dense_shape());
    let mut compared = 0;
    for key in [
        "llama-resident",
        "llama-split",
        "llama-quantised",
        "llama-turbo",
    ] {
        for weights in [4 * GIB, 20 * GIB, 28 * GIB, 100 * GIB] {
            let (row, plan) = row_of_plan_over(&config, key, Some(weights), shape);
            compared += agree_on_every_machine(&row, &plan, weights, shape);
        }
    }
    assert!(compared > 800, "the matrix ran: {compared}");

    let (plain, _) = row_of_plan_over(&config, "llama-resident", Some(4 * GIB), shape);
    assert_eq!(
        parts_of(&plain).expect("parts").kv_mib,
        Some(32_768),
        "262144 tokens at 128 KiB: eight times the calibrated 4096"
    );
    let (calibrated, _) = row_of_plan(&config, "llama-resident", Some(4 * GIB));
    assert_eq!(parts_of(&calibrated).expect("parts").kv_mib, Some(4_096));
    // The same model caching quantised: 34/32 on K and 18/32 on V of the 8 times larger cache.
    let (quantised, _) = row_of_plan_over(&config, "llama-quantised", Some(4 * GIB), shape);
    assert_eq!(parts_of(&quantised).expect("parts").kv_mib, Some(13_312));
}

#[test]
fn a_cache_the_estimate_cannot_size_leaves_the_row_and_the_preflight_saying_nothing() {
    let config = catalog();
    // A TurboQuant cache with no file read: the rules need the model's ratio and heads. A type
    // the engine's table does not name: nothing to size it with.
    for key in ["llama-turbo", "llama-forked"] {
        let (row, plan) = row_of_plan(&config, key, Some(4 * GIB));
        let parts = parts_of(&row).expect("the row states the parts it read");
        assert_eq!(parts.kv_mib, None, "{key}: never a guess of f16");
        assert_eq!(row.vram_estimate_mib, None, "{key}");
        assert_eq!(
            parts.weights_gpu_mib,
            Some(4_096),
            "{key}: the weights were read"
        );
        let memory = machine(Some(32_000), Some(31_000), Holding::Absent, Some(65_536));
        assert_eq!(row_fit(&row, &memory).verdict, FitVerdict::Unknown, "{key}");
        assert_eq!(
            plan.preflight(Some(4 * GIB), ProjectorBytes::Absent, &memory)
                .verdict,
            PreflightVerdict::Unknown,
            "{key}: the preflight refuses nothing it cannot measure"
        );
        assert_eq!(
            agree_on_every_machine(&row, &plan, 4 * GIB, None),
            machines().len(),
            "{key}: and the two agree on every machine of the matrix"
        );
        // The block rule rests on the weights alone: it still speaks.
        let (huge, plan) = row_of_plan(&config, key, Some(100 * GIB));
        let roomy = machine(Some(32_000), Some(31_000), Holding::Absent, Some(64_000));
        assert_eq!(
            row_fit(&huge, &roomy).verdict,
            FitVerdict::DoesNotFit,
            "{key}"
        );
        assert!(
            plan.preflight(Some(100 * GIB), ProjectorBytes::Absent, &roomy)
                .blocks(),
            "{key}: weights past the card and the host together are refused whatever the cache is"
        );
    }
    // The TurboQuant cache over a model that states its ratio is sized: 262144 tokens, turbo3 on
    // both sides of a ratio-4 model (no K raise).
    let (turbo, _) = row_of_plan_over(&config, "llama-turbo", Some(4 * GIB), Some(dense_shape()));
    assert_eq!(
        parts_of(&turbo).expect("parts").kv_mib,
        Some(32_768 * 50 / 128 * 2 / 4)
    );
}

#[test]
fn a_plan_made_from_a_built_command_is_estimated_as_the_plan_that_resolved_it() {
    // The daemon's switch holds a plan made from the command the adapter built (`from_built`), which
    // has no per-source readings; the row and the preview hold the plan that resolved. The cache
    // types and the projector are read off the command, so the two state one figure.
    let temp = TempDir::new("fit-built");
    let models = temp.join("models");
    std::fs::create_dir_all(models.join("vision")).expect("the projector's folder");
    std::fs::File::create(models.join("vision/mmproj.gguf"))
        .and_then(|file| file.set_len(2 * GIB))
        .expect("size the projector");
    let config = catalog_under(&catalog(), &models);
    for key in [
        "llama-resident",
        "llama-quantised",
        "llama-turbo",
        "llama-projector",
    ] {
        let resolved = plan_of(&config, key);
        let request = LaunchRequest {
            model: key.to_owned(),
            preset: config.settings.default_preset.clone(),
            port: None,
            extra_args: Vec::new(),
        };
        let built = build_command(&config, &request).expect("the fixture launch builds");
        let from_built = LaunchPlan::from_built(
            &config,
            &EngineBuilds::static_only(),
            built,
            LaunchRole::Primary,
        );
        assert!(
            from_built.knobs().readings.is_empty(),
            "{key}: the start paths keep no per-source readings"
        );
        assert_eq!(
            projector_bytes(&from_built),
            projector_bytes(&resolved),
            "{key}"
        );
        let weights = Some(4 * GIB);
        let kind = BackendKind::LlamaCpp;
        let shape = Some(dense_shape());
        assert_eq!(
            from_built
                .estimate_facts(projector_bytes(&from_built))
                .with_shape(shape)
                .parts(kind, weights, false),
            resolved
                .estimate_facts(projector_bytes(&resolved))
                .with_shape(shape)
                .parts(kind, weights, false),
            "{key}"
        );
    }
    let quantised = plan_of(&config, "llama-quantised");
    assert_eq!(
        LaunchFacts::of_plan(&quantised, ProjectorBytes::Absent)
            .parts(BackendKind::LlamaCpp, Some(4 * GIB), false)
            .kv_mib,
        Some(1_664),
        "the fixture row really states a cache: q8_0 keys over q4_0 values"
    );
}

/// The same plan, row and artifact of a fixture launch from the per-engine catalog, judged on
/// every machine of the matrix against the **preflight's** answer.
///
/// Where they differ, and why: the OOM preflight judges one launch shape only — a launch of an
/// engine whose whole weight file stands on the card (`judged_weights_bytes` gates on
/// `capabilities().weights_in_vram`, and a launch that offloads is not judged at all). Strata,
/// PolyStrata, vLLM and FreeToken place their weights by their own flags, so the preflight
/// answers `Unknown` for them **on every machine**, and `/switch` goes ahead without a word
/// (`docs/control-api.md`: the fit's divergence from the preflight). The row's verdict is not
/// `Unknown`: `launcher::fit` asks the engine's rule, which reads the placement the plan states —
/// the dense part and the experts of a Strata launch, the share a vLLM row takes of the card, the
/// `--gpu` of a FreeToken row that moves no weights. That divergence is the rule, not a bug: the row informs a
/// card and refuses nothing, and the refusal of a launch stays with the preflight's rules, which
/// this change does not move.
#[test]
fn the_preflight_judges_no_new_engine_launch_and_the_fit_judges_it_on_every_machine() {
    use crate::launcher::fit::tests;
    use crate::testkit::TempDir;

    // Every row of the per-engine fixture catalog, with the artifact its rule needs: a GGUF of an
    // exact dense part and expert part for the Strata family, a directory of an exact size for
    // vLLM and FreeToken.
    let temp = TempDir::new("fit-preflight-parity");
    let config = tests::catalog(&temp, "strata-auto", &[]);
    tests::write_draft_head(&config);
    for key in [
        "strata-auto",
        "strata-bare",
        "polystrata-test",
        "vllm-share",
        "vllm-remote",
        "freetoken-gpu",
        "freetoken-offload",
        "freetoken-bare",
    ] {
        let path = tests::artifact(&config, key);
        if key.starts_with("strata") || key.starts_with("polystrata") {
            tests::write_gguf(&path, 8_192, 4_096, 12 * GIB);
        } else if key == "freetoken-gpu" {
            // 200 GiB of weights are past the card and the host on every machine that reports
            // both, which is all the block rule of a launch with no sized cache can say.
            tests::write_dir(&path, 200 * 1_024 * MIB);
        } else if !key.contains("remote") {
            tests::write_dir(&path, 8_192 * MIB);
        }
        let (row, plan, _) = tests::figures_of(&config, key);
        let weights = row.artifact_bytes;
        let projector = projector_bytes(&plan);
        let shape = tests::artifact_facts(&path).1;
        let mut judged = 0;
        for memory in &machines() {
            let preflight = plan.preflight_shaped(weights, projector, shape, memory);
            assert_eq!(
                preflight.verdict,
                PreflightVerdict::Unknown,
                "{key}: the preflight judges no launch of this engine, on any machine"
            );
            assert!(
                !preflight.blocks(),
                "{key}: and refuses nothing it does not judge"
            );
            let verdict = row_fit(&row, memory).verdict;
            if verdict != FitVerdict::Unknown {
                judged += 1;
            }
        }
        // A row whose rule has its figures says something on the machines that report them, a
        // FreeToken row that names no card on the first. A Strata row whose plan states no
        // placement, an offloading FreeToken row whose placement no source gives, and a remote
        // artifact stay unknown everywhere: the rules guess nothing.
        let states_a_placement = key == "freetoken-bare"
            || (!key.contains("bare") && !key.contains("remote") && !key.contains("offload"));
        assert_eq!(
            judged > 0,
            states_a_placement,
            "{key}: judged {judged} of the machines"
        );
    }
}

fn board(model_pid: Option<u32>, model_memory_mib: Option<u32>) -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        available: true,
        cached: false,
        index: 0,
        name: "Synthetic Board".to_string(),
        gpu_utilization_pct: 25,
        memory_utilization_pct: 3,
        memory_total_mib: 32_607,
        memory_used_mib: 2_290,
        memory_free_mib: 30_317,
        temperature_c: 40,
        power_draw_w: 26.1,
        power_limit_w: 480.0,
        model_pid: model_pid.map(Pid::from),
        model_memory_mib,
        model_rss_mib: None,
        model_mapped_mib: None,
        model_disk_only_mib: None,
        approval_pid: None,
        approval_memory_mib: None,
        share: crate::protocol::gpu::ModelShareDto::default(),
        graphics_clock_mhz: None,
        memory_clock_mhz: None,
        throttle: None,
        energy_mj: None,
        processes: None,
    }))
}

fn unavailable(error: &str) -> GpuDto {
    GpuDto::Unavailable(GpuUnavailableDto::new(error))
}
