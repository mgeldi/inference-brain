//! The Share rule's verdicts: vLLM rows, judged against the share of the card the row asks for.
//!
//! The share is `--gpu-memory-utilization` of the **whole** card, read off the built command in
//! the `--flag value`, the `--flag=value` and the underscore spelling vLLM's parser maps to the
//! dashed one; a row that states none takes the engine's 0.9, which the daemon assumes and
//! `docs/configuration.md` names. The weights are the files of the one format the local artifact
//! holds, the cache is the estimate's figure over **the model file's own dimensions**, and the
//! allowance is the same 2048 MiB every engine pays for its context and compute buffers.
//!
//! The rows that reach the arithmetic load a GGUF file (vLLM serves one), whose dimensions size a
//! 4096-token cache at f16 (128 MiB). A directory states no dimensions: its cache is the
//! calibration's guess, and the rule says only what is certain without it.
//!
//! The machine is a 32768 MiB card with 30000 MiB free — a share of 0.9 (29491 MiB) the launch
//! will have — and 65536 MiB of system memory. Every branch has its row, the `system_memory` one
//! the protocol fixtures do not reach included.

use super::tests::{self, MIB, catalog, parts, roomy, verdict_of, write_dir, write_gguf};
use crate::launcher::preflight::Holding;
use crate::protocol::models::{FitVerdict, ModelRowDto};
use crate::testkit::TempDir;

/// The fixture's vLLM row `key` loading a GGUF of `mib` MiB, whose dimensions size the cache.
fn vllm(temp: &TempDir, key: &str, mib: u64) -> ModelRowDto {
    vllm_with(temp, key, &[], mib)
}

/// The same row with `args` for its arguments (none: the fixture's), over a GGUF of `mib` MiB.
fn vllm_with(temp: &TempDir, key: &str, args: &[&str], mib: u64) -> ModelRowDto {
    let mut config = catalog(temp, key, args);
    tests::model_mut(&mut config, key).file = "vllm/model.gguf".to_owned();
    write_gguf(&tests::artifact(&config, key), mib, 0, 64 * MIB);
    tests::figures_of(&config, key).0
}

/// The fixture's vLLM row `key` loading a directory of `mib` MiB: one `.bin` file, no dimensions.
fn vllm_dir(temp: &TempDir, key: &str, mib: u64) -> ModelRowDto {
    let config = catalog(temp, key, &[]);
    write_dir(&tests::artifact(&config, key), mib * MIB);
    tests::figures_of(&config, key).0
}

/// The card's 0.9 share of 32768 MiB, in whole MiB.
const SHARE_MIB: u64 = 32_768 * 900 / 1_000;

#[test]
fn a_vllm_launch_inside_its_share_verdicts_gpu() {
    // 20480 MiB of weights, the cache of a 4096-token context over the file's dimensions (128
    // MiB at f16), the allowance of 2048: 22656 inside the 29491 MiB the engine took for itself,
    // and the share is within the 30000 MiB the launch will have.
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-share", 20_480);
    let fit = verdict_of(&row, &roomy());

    assert_eq!(fit.verdict, FitVerdict::Gpu);
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(20_480),
        "the whole launch is on the card"
    );
    assert_eq!(split.weights_ram_mib, Some(0), "and nothing offloaded");
    assert_eq!(
        split.kv_mib,
        Some(128),
        "the cache of the row's context over the file's dimensions, at f16"
    );
    assert_eq!(split.projector_mib, Some(0));
    assert_eq!(
        split.overhead_mib,
        Some(2_048),
        "the allowance, inside the share"
    );
    assert_eq!(SHARE_MIB, 29_491, "the share the comment states");
    assert!(
        row.vram_estimate_mib.is_none(),
        "the row publishes no resident estimate: vLLM places its weights by its share, not by the file"
    );
}

#[test]
fn the_inline_spelling_and_the_default_share_are_read_the_same_way() {
    // The harness catalog writes `--gpu-memory-utilization=0.85` inline and the launcher writes
    // `--gpu-memory-utilization 0.90` split: both are read, and a row that states nothing takes
    // the engine's own default, 0.9.
    let temp = TempDir::new("fit-share");
    let inline = vllm(&temp, "vllm-inline", 20_480);
    assert_eq!(
        parts(&verdict_of(&inline, &roomy())).weights_gpu_mib,
        Some(20_480)
    );
    // 0.85 of the card is 27852 MiB: the launch fits it as it fits the 0.9.
    assert_eq!(verdict_of(&inline, &roomy()).verdict, FitVerdict::Gpu);
    let default = vllm(&temp, "vllm-default", 20_480);
    assert_eq!(verdict_of(&default, &roomy()).verdict, FitVerdict::Gpu);
    // A launch that needs the 0.9 share and not the 0.85 one tells the two readings apart:
    // 27000 MiB of weights with the cache and the allowance is 29176 — inside 29491, past 27852.
    let between = vllm(&temp, "vllm-share", 27_000);
    assert_eq!(verdict_of(&between, &roomy()).verdict, FitVerdict::Gpu);
    let inline_tight = vllm(&temp, "vllm-inline", 27_000);
    assert_eq!(
        verdict_of(&inline_tight, &roomy()).verdict,
        FitVerdict::DoesNotFit,
        "the row asked for less of the card and the launch does not live inside it"
    );
}

#[test]
fn a_vllm_launch_past_its_share_verdicts_does_not_fit() {
    // vLLM does not offload by default: a launch that is past the share it asked for has
    // nowhere else for the weights, and the row says so.
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-share", 30_000);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::DoesNotFit);
    assert_eq!(
        parts(&fit).weights_gpu_mib,
        Some(30_000),
        "the parts stand where the row states them; the verdict says the share does not hold them"
    );
}

#[test]
fn a_share_larger_than_the_memory_the_launch_will_has_verdicts_does_not_fit() {
    // The card is 32768 MiB and only 20000 are free: the 0.9 share the row asked for is a share
    // of the card the launch will not get.
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-share", 4_096);
    let busy = tests::machine(Some(32_768), Some(20_000), Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &busy).verdict, FitVerdict::DoesNotFit);
    // The same launch on a card whose running model gives its memory back fits: 29491 of 32768.
    let restart = tests::machine(
        Some(32_768),
        Some(20_000),
        Holding::Known(12_768),
        Some(65_536),
    );
    assert_eq!(
        verdict_of(&row, &restart).verdict,
        FitVerdict::Gpu,
        "the budget is what is free plus what the model that runs holds, capped at the card"
    );
    // The desktop holds a little more than the share leaves (29491 asked, 29300 free): no red
    // card for what is within the allowance; the launch is judged inside its share.
    let desktop = tests::machine(Some(32_768), Some(29_300), Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &desktop).verdict, FitVerdict::Gpu);
}

#[test]
fn a_vllm_offload_the_host_holds_verdicts_system_memory_and_the_rest_does_not_fit() {
    // The branch no protocol fixture reaches: `--cpu-offload-gb 12` keeps 12288 MiB of a 30000
    // MiB launch in system memory, and what stands on the card — 17712 of weights, 128 of cache
    // and the 2048 allowance — lives inside the share.
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-offload", 30_000);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(30_000 - 12_288),
        "the card's part of the weights"
    );
    assert_eq!(
        split.weights_ram_mib,
        Some(12_288),
        "the offload, in whole GiB"
    );

    // A host that cannot hold the offload: the launch has nowhere for the 12288 MiB.
    let small_ram = tests::machine(Some(32_768), Some(30_000), Holding::Absent, Some(8_000));
    assert_eq!(verdict_of(&row, &small_ram).verdict, FitVerdict::DoesNotFit);

    // The card's part past the share, offload included: 40000 MiB of weights leave 27712 on the
    // card beside 128 of cache and 2048 of allowance, past 29491.
    let huge = vllm(&temp, "vllm-offload", 40_000);
    assert_eq!(verdict_of(&huge, &roomy()).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn a_vllm_row_with_a_remote_model_ref_verdicts_unknown_and_no_split() {
    // A model the backend fetches: the daemon has no bytes of it, so the share has nothing to
    // hold it against. The row keeps `artifact_bytes: null` and says nothing.
    let temp = TempDir::new("fit-share");
    let config = catalog(&temp, "vllm-remote", &[]);
    let row = tests::figures_of(&config, "vllm-remote").0;
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
    assert!(
        row.artifact_bytes.is_none(),
        "a remote reference states no size"
    );
}

#[test]
fn a_vllm_cache_the_estimate_cannot_size_verdicts_unknown() {
    // vLLM declares no cache type: a row that states `--kv-cache-dtype fp8` states a cache the
    // estimate cannot size, and the share has no cache figure to judge. The weights it does know
    // stay stated.
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-kv-dtype", 4_096);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    let split = parts(&fit);
    assert_eq!(split.kv_mib, None, "never a guess of f16");
    assert_eq!(
        split.weights_gpu_mib,
        Some(4_096),
        "the weights were weighed"
    );
}

#[test]
fn a_vllm_row_with_no_card_figure_verdicts_unknown() {
    let temp = TempDir::new("fit-share");
    let row = vllm(&temp, "vllm-share", 4_096);
    // No board: no card total to take a share of, and no budget to compare the share with.
    let no_board = tests::machine(None, None, Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &no_board).verdict, FitVerdict::Unknown);
    // The total read and the free figure not: the share has a figure, the budget has none.
    let no_budget = tests::machine(Some(32_768), None, Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &no_budget).verdict, FitVerdict::Unknown);
    // A card whose running model holds an amount the host did not report leaves the budget
    // unknown the same way, as it does for the resident rule and the preflight.
    let unreadable = tests::machine(
        Some(32_768),
        Some(30_000),
        Holding::Unreadable,
        Some(65_536),
    );
    assert_eq!(verdict_of(&row, &unreadable).verdict, FitVerdict::Unknown);
}

#[test]
fn a_share_the_row_states_above_the_card_verdicts_unknown() {
    // `--gpu-memory-utilization` takes a decimal of the card: a row that states something else
    // states no share, and the daemon does not guess one. The arguments are the row's own, so
    // the test writes them.
    let temp = TempDir::new("fit-share");
    let row = vllm_with(
        &temp,
        "vllm-share",
        &["--gpu-memory-utilization", "1.5", "--max-model-len", "4096"],
        4_096,
    );
    assert_eq!(
        verdict_of(&row, &roomy()).verdict,
        FitVerdict::Unknown,
        "a share outside the card is no share"
    );
}

#[test]
fn a_directory_artifact_states_no_cache_so_only_a_floor_past_the_share_is_certain() {
    // A directory has no model dimensions: the cache would be the calibration's 16 KiB a token,
    // one measured model's. A 128k-context row of a bigger model would read `gpu` there while
    // vLLM refuses to start because `max_model_len` does not fit its cache. So the cache is
    // unstated, and the rule says what the weights, the allowance and the projector prove alone:
    // a floor of 20480 + 2048 inside the 29491 MiB share is `unknown`, one of 30000 + 2048 is
    // past it however small the cache is.
    let temp = TempDir::new("fit-share");
    let fits = vllm_dir(&temp, "vllm-share", 20_480);
    let fit = verdict_of(&fits, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    let split = parts(&fit);
    assert_eq!(split.kv_mib, None, "never the calibration's guess");
    assert_eq!(split.weights_gpu_mib, Some(20_480));

    let past = vllm_dir(&temp, "vllm-share", 30_000);
    assert_eq!(verdict_of(&past, &roomy()).verdict, FitVerdict::DoesNotFit);
}

#[test]
fn a_directory_with_two_weight_formats_has_no_weights_figure() {
    // The directory's size counts both copies and the engine loads one: no sum is the weights.
    let temp = TempDir::new("fit-share");
    let config = catalog(&temp, "vllm-share", &[]);
    let directory = tests::artifact(&config, "vllm-share");
    write_dir(&directory, 20_480 * MIB);
    std::fs::File::create(directory.join("model.safetensors"))
        .and_then(|file| file.set_len(20_480 * MIB))
        .expect("a second copy");
    let row = tests::figures_of(&config, "vllm-share").0;
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(fit.split.is_none(), "{fit:?}");
    assert_eq!(
        row.artifact_bytes,
        Some(2 * 20_480 * MIB),
        "the size on disk stays the directory's"
    );
}

#[test]
fn the_underscore_spellings_of_vllms_flags_are_read() {
    // vLLM's parser maps `--gpu_memory_utilization` to the dashed option. Unread, the share fell
    // back to the 0.9 default and `--cpu_offload_gb` was no offload.
    let temp = TempDir::new("fit-share");
    let narrow = vllm_with(
        &temp,
        "vllm-share",
        &["--gpu_memory_utilization", "0.85"],
        27_000,
    );
    assert_eq!(
        verdict_of(&narrow, &roomy()).verdict,
        FitVerdict::DoesNotFit,
        "27000 MiB of weights are past the 0.85 share the row asked for"
    );
    let offload = vllm_with(
        &temp,
        "vllm-share",
        &["--gpu-memory-utilization", "0.90", "--cpu_offload_gb=12"],
        30_000,
    );
    let fit = verdict_of(&offload, &roomy());
    assert_eq!(fit.verdict, FitVerdict::SystemMemory);
    assert_eq!(parts(&fit).weights_ram_mib, Some(12_288));
}

#[test]
fn a_model_spread_over_several_cards_or_an_unreadable_offload_is_unknown() {
    // Tensor or pipeline parallelism above one cuts the weights across cards: comparing the
    // whole of them with one card is a false `does_not_fit`. A `--cpu-offload-gb 0.5` is no
    // whole GiB the daemon can place, and no offload either.
    let temp = TempDir::new("fit-share");
    for args in [
        &["--tensor-parallel-size", "2"][..],
        &["--tensor_parallel_size=2"],
        &["-tp", "2"],
        &["--pipeline-parallel-size", "2"],
        &["--tensor-parallel-size", "auto"],
        &["--cpu-offload-gb", "0.5"],
    ] {
        let row = vllm_with(&temp, "vllm-share", args, 4_096);
        assert_eq!(
            verdict_of(&row, &roomy()).verdict,
            FitVerdict::Unknown,
            "{args:?}"
        );
    }
    // One card, spelled out, is the ordinary launch.
    let single = vllm_with(&temp, "vllm-share", &["--tensor-parallel-size", "1"], 4_096);
    assert_eq!(verdict_of(&single, &roomy()).verdict, FitVerdict::Gpu);
}
