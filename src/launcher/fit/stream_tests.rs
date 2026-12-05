//! The Stream rule's verdicts: FreeToken rows, whose `--gpu` is a device index and whose
//! placement knobs say where the weights stand.
//!
//! A row that states none of the knobs that move weights off the card (`--moe-strategy`,
//! `--moe-cache-size`, `--memory-ratio`, `--ple-backend`) stands on its card, the one `--gpu`
//! names or the first: the resident rule judges it, the preflight's block rule on the weights
//! included. A row that states any of those knobs is placed by a rule nobody has sourced and a
//! row that carries `--device` is unreadable (no source documents it): both `unknown`, never a
//! guess. A FreeToken artifact is a directory with no model dimensions to size a cache from, so
//! the cache of a row is the estimate's calibration.

use super::stream;
use super::tests::{self, MIB, catalog, parts, roomy, verdict_of, write_dir};
use crate::backend_kind::BackendKind;
use crate::launcher::preflight::Holding;
use crate::protocol::models::{FitVerdict, ModelRowDto};
use crate::testkit::TempDir;

/// The fixture's FreeToken row `key`, loading a directory artifact of `mib` MiB.
fn freetoken(temp: &TempDir, key: &str, mib: u64) -> ModelRowDto {
    let config = catalog(temp, key, &[]);
    write_dir(&tests::artifact(&config, key), mib * MIB);
    tests::figures_of(&config, key).0
}

#[test]
fn a_freetoken_gpu_row_is_a_resident_launch_judged_with_the_estimates_cache() {
    // `--gpu 0` and no placement knob: the weights stand on the card and the resident rule judges
    // them. The cache of a directory (no model dimensions) is the estimate's calibration.
    let temp = TempDir::new("fit-stream");
    let row = freetoken(&temp, "freetoken-gpu", 20_480);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(
        fit.verdict,
        FitVerdict::Gpu,
        "the weights and the cache fit the card"
    );
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(20_480),
        "the weights on the card"
    );
    assert_eq!(split.weights_ram_mib, Some(0));
    assert!(
        split.kv_mib.is_some(),
        "the cache of a directory is the calibration's"
    );
    assert_eq!(
        split.overhead_mib,
        Some(2_048),
        "the CUDA allowance, on a launch that has a card"
    );

    // The block rule stands on the two totals and no cache: 100 GiB of weights over a 32 GiB card
    // and a 64 GiB host fit nowhere, whatever the cache is.
    let huge = freetoken(&temp, "freetoken-gpu", 102_400);
    assert_eq!(
        verdict_of(&huge, &roomy()).verdict,
        FitVerdict::DoesNotFit,
        "the weights are past the card and the host together"
    );
}

#[test]
fn a_freetoken_row_that_moves_weights_off_the_card_is_unknown() {
    // The owner's FreeToken rows state `--gpu 0 --memory-ratio 0.85 --moe-strategy offload
    // --moe-cache-size 2048 --ple-backend disk`: an offloading mixture-of-experts launch. `--gpu`
    // is the device index, not "all weights are resident"; read as the latter the row was
    // `does_not_fit` for a launch that runs.
    let temp = TempDir::new("fit-stream");
    let row = freetoken(&temp, "freetoken-offload", 40_960);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(
        fit.split.is_none(),
        "a row no rule places has no parts to place"
    );
    // Each knob alone moves the row out of the resident rule.
    for knob in [
        ["--moe-strategy", "offload"],
        ["--moe-cache-size", "2048"],
        ["--memory-ratio", "0.85"],
        ["--ple-backend", "disk"],
    ] {
        let mut config = catalog(&temp, "freetoken-gpu", &["--gpu", "0"]);
        tests::model_mut(&mut config, "freetoken-gpu")
            .args
            .extend(knob.map(str::to_owned));
        write_dir(&tests::artifact(&config, "freetoken-gpu"), 4_096 * MIB);
        let row = tests::figures_of(&config, "freetoken-gpu").0;
        assert_eq!(
            verdict_of(&row, &roomy()).verdict,
            FitVerdict::Unknown,
            "{knob:?}"
        );
    }
}

#[test]
fn a_freetoken_row_that_carries_device_is_unknown_even_with_gpu() {
    // `--device` is in no knob table, no adapter and no document of this repository: a row that
    // carries it (`--device cpu` beside the `--gpu 0` the adapter adds for a host with a card) is
    // unreadable, not a CPU row and not a card row. The abbreviation the engine's parser reads
    // as the option counts the same.
    let temp = TempDir::new("fit-stream");
    let row = freetoken(&temp, "freetoken-device", 4_096);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Unknown);
    assert!(
        fit.split.is_none(),
        "a row no rule places has no parts: it is not the card row its `--gpu` would make it"
    );

    let mut config = catalog(&temp, "freetoken-gpu", &[]);
    tests::model_mut(&mut config, "freetoken-gpu").args =
        ["--gpu", "0", "--devic", "cpu"].map(str::to_owned).to_vec();
    write_dir(&tests::artifact(&config, "freetoken-gpu"), 4_096 * MIB);
    let abbreviated = tests::figures_of(&config, "freetoken-gpu").0;
    assert!(
        verdict_of(&abbreviated, &roomy()).split.is_none(),
        "the abbreviation the engine's parser reads as `--device` is the same option"
    );
}

#[test]
fn the_abbreviated_gpu_is_read_as_the_rows_card() {
    // `--gp 0`: argparse reads the unambiguous abbreviation as `--gpu`, and the adapter's
    // reserved-option match reads it that way, so the row stands on its card like the full
    // spelling.
    let temp = TempDir::new("fit-stream");
    let abbreviated = freetoken(&temp, "freetoken-abbrev", 20_480);
    let full = freetoken(&temp, "freetoken-gpu", 20_480);
    assert_eq!(
        verdict_of(&abbreviated, &roomy()).split,
        full.fit_launch.map(|launch| launch.split),
        "the abbreviation reads as the option, and the row is placed the same way"
    );
}

#[test]
fn a_freetoken_row_that_states_no_gpu_is_judged_on_the_first_card() {
    // The adapter adds no `--gpu` when the host names no GPU, and the row states none: a CUDA
    // engine that names no device runs on the first, so the row is judged there.
    let temp = TempDir::new("fit-stream");
    let row = freetoken(&temp, "freetoken-bare", 4_096);
    let fit = verdict_of(&row, &roomy());
    assert_eq!(fit.verdict, FitVerdict::Gpu);
    assert_eq!(parts(&fit).weights_gpu_mib, Some(4_096));
}

#[test]
fn a_freetoken_row_with_no_artifact_verdicts_unknown() {
    // Nothing on disk: a card row has no weights to fit.
    let temp = TempDir::new("fit-stream");
    let config = catalog(&temp, "freetoken-gpu", &[]);
    let row = tests::figures_of(&config, "freetoken-gpu").0;
    assert_eq!(verdict_of(&row, &roomy()).verdict, FitVerdict::Unknown);
}

#[test]
fn a_freetoken_launch_the_adapter_places_on_a_card_states_its_placement() {
    // The host's `gpu` setting is the adapter's own: a row with no `--gpu` of its own gets one
    // when the host names a card, and the fit reads the **built command** — the card the engine
    // will really run on, not the row's text. Nothing else in the row moves weights, so it is
    // judged as a resident launch: its weights on the card and the CUDA allowance, and
    // `vram_estimate_mib` published.
    let temp = TempDir::new("fit-stream");
    let mut config = catalog(&temp, "freetoken-bare", &[]);
    config.host.gpu = Some(0);
    write_dir(&tests::artifact(&config, "freetoken-bare"), 4_096 * MIB);
    let plan = tests::plan(&config, "freetoken-bare");
    let facts = tests::facts(&plan, None, None);
    assert!(
        facts.flags.on_the_card,
        "the adapter wrote `--gpu 0` on the command the row did not carry"
    );
    assert!(facts.weights_on_the_card(BackendKind::FreeToken));

    let row = tests::figures_of(&config, "freetoken-bare").0;
    let fit = verdict_of(&row, &roomy());
    let split = parts(&fit);
    assert_eq!(
        split.weights_gpu_mib,
        Some(4_096),
        "the whole artifact on the card"
    );
    assert_eq!(split.weights_ram_mib, Some(0));
    assert_eq!(
        split.overhead_mib,
        Some(2_048),
        "the allowance a card launch pays"
    );
    assert!(
        split.kv_mib.is_some(),
        "the cache of a directory is the calibration's"
    );
    assert!(
        row.vram_estimate_mib.is_some(),
        "and the estimate is published on it, as every engine's is"
    );

    // The host's card beside a row that offloads: the adapter's `--gpu` does not make the launch
    // resident.
    let mut offloading = catalog(&temp, "freetoken-offload", &[]);
    offloading.host.gpu = Some(0);
    write_dir(
        &tests::artifact(&offloading, "freetoken-offload"),
        4_096 * MIB,
    );
    let plan = tests::plan(&offloading, "freetoken-offload");
    let facts = tests::facts(&plan, None, None);
    assert!(!facts.flags.on_the_card);
    assert!(!facts.weights_on_the_card(BackendKind::FreeToken));

    // The rule's own reading of the placement.
    let plan = tests::plan(&config, "freetoken-bare");
    let facts = tests::facts(&plan, None, None);
    assert!(
        stream::figures(&facts).is_some(),
        "a launch on a card is judged"
    );
}

#[test]
fn a_freetoken_gpu_row_judged_on_a_machine_that_reports_less_verdicts_unknown() {
    // The block rule needs the card's total and the host's memory; the rest of the resident
    // rule needs a budget and a cache nobody sized. A board the host did not read leaves the
    // launch unjudged.
    let temp = TempDir::new("fit-stream");
    let row = freetoken(&temp, "freetoken-gpu", 20_480);
    let no_board = tests::machine(None, None, Holding::Absent, Some(65_536));
    assert_eq!(verdict_of(&row, &no_board).verdict, FitVerdict::Unknown);
    let huge = freetoken(&temp, "freetoken-gpu", 102_400);
    let no_budget = tests::machine(Some(32_768), None, Holding::Absent, Some(65_536));
    assert_eq!(
        verdict_of(&huge, &no_budget).verdict,
        FitVerdict::DoesNotFit,
        "the weights alone exceed the machine"
    );
    assert_eq!(
        verdict_of(&huge, &no_board).verdict,
        FitVerdict::Unknown,
        "no card read: the block rule has no total to add to the host's memory"
    );
}

#[test]
fn qwen_gguf_ple_stays_off_the_card_and_only_pinned_tables_need_host_ram() {
    use crate::model_file::gguf::{self, Want};
    use crate::testkit::Gguf;

    let temp = TempDir::new("freetoken-qwen-ple");
    let key = "freetoken-bare";
    let paths = [
        temp.write(
            "custom-00001-of-00002.gguf",
            Gguf::new()
                .string("general.architecture", "qwen4exp")
                .string("tokenizer.ggml.pre", "qwen4")
                .number("qwen4exp.embedding_length", 2048)
                .number("qwen4exp.expert_count", 256)
                .number("qwen4exp.block_count", 40)
                .tensor("blk.0.ffn_gate_exps.weight", &[1024], 1, 0)
                .tensor("output.weight", &[20 * 1024 * MIB / 2], 1, 0)
                .bytes(),
        ),
        temp.write(
            "custom-00002-of-00002.gguf",
            Gguf::new()
                .tensor("per_layer_token_embd.weight", &[12 * 1024 * MIB / 2], 1, 0)
                .bytes(),
        ),
    ];
    let shards = paths.map(|path| gguf::read(&path, Want::TensorWeights).unwrap());
    let weights = gguf::weights_of_shards(&shards).unwrap();
    let mut machine = roomy();
    machine.ram_total_mib = Some(8 * 1024);
    for (policy, ram, verdict) in [
        (None, 0, FitVerdict::Gpu),
        (Some("disk"), 0, FitVerdict::Gpu),
        (Some("pinned"), 12 * 1024, FitVerdict::DoesNotFit),
    ] {
        let args = policy.map(|word| ["--ple-backend", word]);
        let config = catalog(
            &temp,
            key,
            args.as_ref().map_or(&[], |args| args.as_slice()),
        );
        let facts = tests::facts(&tests::plan(&config, key), None, Some(weights));
        let placed =
            super::launch_figures(BackendKind::FreeToken, Some(weights.total()), false, &facts);
        let split = placed.split.unwrap();
        assert_eq!(
            (split.weights_gpu_mib, split.weights_ram_mib),
            (Some(20 * 1024), Some(ram))
        );
        assert_eq!(
            super::rules::verdict(placed.rule.unwrap(), &split, &machine),
            verdict
        );
    }
}
