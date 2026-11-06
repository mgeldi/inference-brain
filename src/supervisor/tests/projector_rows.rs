//! The rows of `GET /models` for the two things the estimate reads from beside the weights: the
//! vision projector the card holds, and the dimensions of the model file's own cache.
//!
//! The row build (`views.rs`) weighs the projector of the row's default launch and reads the
//! cache dimensions through the memo of `kv_shapes`, which reads the row's artifact once per
//! version of it. `kv_shapes.reads()` counts **artifact reads** — one per version, the walk of a
//! split GGUF's shards and of a directory included — and every count in this file is that.
//! The OOM preflight, the desktop preview and the fit all rest on the same two figures; the tests
//! of the first two sit in `launcher::fit_tests` (the parity) and `tests::preflight` (the
//! switch), this file holds the row's.

use super::model_rows::{args, catalog_daemon, model_mut, row_of};
use super::*;
use crate::testkit::Gguf;
use std::fs::OpenOptions;

const MIB: u64 = 1_048_576;
pub(super) const KEY: &str = "llama-test";
/// The row's catalog `context`: 153600 tokens.
const TOKENS: u64 = 153_600;
/// Weights of 1024 MiB, the allowance of 2048, and the cache of 153600 tokens at f16 on the
/// calibration: 16 KiB a token.
const CALIBRATED_BASE: u64 = 1_024 + 2_048 + 2_400;

/// A daemon whose `llama-test` keeps every layer on the card with `extra` arguments, names the
/// projector `vision/mmproj.gguf` and finds that file `projector_mib` MiB large (`None`: there
/// is none).
pub(super) fn vision_daemon(
    temp: &TempDir,
    projector_mib: Option<u64>,
    extra: &[&str],
) -> Supervisor {
    catalog_daemon(temp, |config| {
        let path = config.settings.model_dir.join("vision/mmproj.gguf");
        let model = model_mut(config, KEY);
        let mut launch = vec!["-ngl", "99", "-fit", "off"];
        launch.extend(extra);
        model.args = args(&launch);
        model.mmproj = Some("vision/mmproj.gguf".to_owned());
        if let Some(mib) = projector_mib {
            fs::create_dir_all(path.parent().expect("the projector has a folder"))
                .expect("create the projector's folder");
            fs::File::create(&path)
                .and_then(|file| file.set_len(mib * MIB))
                .expect("size the projector");
        }
    })
}

#[test]
fn a_vision_row_counts_the_projector_its_card_holds() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(4), &[]);

    assert_eq!(
        row_of(&daemon, KEY)["vram_estimate_mib"],
        CALIBRATED_BASE + 4,
        "the file's 4 MiB are part of what the row says the model needs"
    );
}

#[test]
fn a_projector_kept_in_system_memory_is_not_on_the_card() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(4), &["--no-mmproj-offload"]);

    assert_eq!(row_of(&daemon, KEY)["vram_estimate_mib"], CALIBRATED_BASE);
}

#[test]
fn a_vision_row_whose_projector_file_is_not_there_has_no_estimate() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, None, &[]);

    let row = row_of(&daemon, KEY);
    assert!(
        row["vram_estimate_mib"].is_null(),
        "a projector the card would hold that cannot be weighed is unknown, never a zero: {row}"
    );
    assert!(row["artifact_bytes"].is_u64(), "the weights were weighed");
}

/// A dense grouped-query model's metadata: `layers` layers of 8 key/value heads of 128 values
/// under 32 query heads, which is 4 KiB of f16 cache a token in each layer: 128 KiB at 32 layers.
pub(super) fn dense_model(layers: u64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "llama")
        .number("llama.context_length", 131_072)
        .number("llama.block_count", layers)
        .number("llama.embedding_length", 4_096)
        .number("llama.attention.head_count", 32)
        .number("llama.attention.head_count_kv", 8)
        .number("llama.attention.key_length", 128)
        .number("llama.attention.value_length", 128)
        .bytes()
}

/// Writes `metadata` at the head of the model file of `KEY` and sizes the file to `mib` MiB.
pub(super) fn write_model(daemon: &Supervisor, metadata: &[u8], mib: u64) {
    let model = daemon.config.model(KEY).expect("the fixture has the model");
    let path = daemon.config.settings.model_dir.join(&model.file);
    let mut file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .create(true)
        .open(path)
        .expect("open the model file");
    file.write_all(metadata).expect("write the metadata");
    file.set_len(mib * MIB).expect("size the model file");
}

#[test]
fn a_row_is_sized_from_the_cache_dimensions_its_model_file_states() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);
    write_model(&daemon, &dense_model(32), 1_024);

    // 32 layers x 8 heads x (128 + 128) values x 2 bytes = 128 KiB a token: 8 times the
    // calibration the file-less rows have.
    assert_eq!(
        TOKENS * 131_072 / MIB,
        19_200,
        "the arithmetic the row is held to"
    );
    assert_eq!(
        row_of(&daemon, KEY)["vram_estimate_mib"],
        1_024 + 2_048 + 19_200
    );
}

#[test]
fn a_split_model_file_is_weighed_and_read_once_as_a_whole() {
    // The memo keys on the **row's artifact path** and reads every shard of a split GGUF in one
    // pass (T-09G3): the size the row publishes is the sum of its shards, the cache dimensions
    // are the metadata of the shard the row names, and the weight split is the tensors of every
    // shard added up (`WeightBytes::sum`). `kv_shapes.reads()` counts **artifact reads** — one per
    // version, the shard walk and the directory weigh included — as it does everywhere here.
    const SPLIT: &str = "split";
    const SHARD_1: &str = "model-00001-of-00002.gguf";
    const SHARD_2: &str = "model-00002-of-00002.gguf";
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |config| {
        let model = model_mut(config, KEY);
        model.file = format!("{SPLIT}/{SHARD_1}");
        let models = config.settings.model_dir.join(SPLIT);
        std::fs::create_dir_all(&models).expect("the split model's folder");
        // Each shard states a tensor-info table of its own; the first states the dimensions the
        // cache is sized over: 16 layers of 8 key/value heads of 128 key and 128 value fields.
        std::fs::write(
            models.join(SHARD_1),
            Gguf::new()
                .string("general.architecture", "llama")
                .number("llama.block_count", 16)
                .number("llama.embedding_length", 4_096)
                .number("llama.attention.head_count", 32)
                .number("llama.attention.head_count_kv", 8)
                .number("llama.attention.key_length", 128)
                .number("llama.attention.value_length", 128)
                .tensor("token_embd.weight", &[1_024, 1_024], 1, 0)
                .bytes(),
        )
        .expect("write shard 1");
        std::fs::write(
            models.join(SHARD_2),
            Gguf::new()
                .string("general.architecture", "llama")
                .tensor("blk.0.ffn_gate_exps.weight", &[1_024, 1_024, 8], 1, 0)
                .bytes(),
        )
        .expect("write shard 2");
    });

    let row = row_of(&daemon, KEY);
    let shard = |name: &str| {
        std::fs::metadata(daemon.config.settings.model_dir.join(SPLIT).join(name))
            .expect("the shard is there")
            .len()
    };
    assert_eq!(
        row["artifact_bytes"],
        shard(SHARD_1) + shard(SHARD_2),
        "the size of a split artifact is the sum of its shards"
    );
    // Two artifacts of the fixture catalog are local and present: this row's split pair (read as
    // one artifact, in one pass over its shards) and NInfer's file. The FreeToken row's artifact
    // is a file where its engine requires a directory, so the row is `missing` and its artifact is
    // not read at all.
    let first_read = daemon.kv_shapes.reads();
    assert_eq!(
        first_read, 2,
        "the shards of one artifact cost one read of it, beside NInfer's file"
    );
    // 16 layers of 8 key/value heads of 128+128 values: 64 KiB a token at f16 over the row's
    // 153600 tokens of context is 9600 MiB, and the row caches both sides at q8_0 (0.53125 of it:
    // 5100 MiB). The row states no layer count, so the engine's fit puts it on the card and the
    // estimate is the resident one: the cache and the 2048 MiB allowance beside weights that
    // weigh 0 MiB (the shards are a few hundred bytes).
    assert_eq!(row["vram_estimate_mib"], 5_100 + 2_048, "{row}");

    // A shard replaced is a new version of the artifact, and the artifact is read again.
    std::fs::write(
        daemon.config.settings.model_dir.join(SPLIT).join(SHARD_2),
        Gguf::new().bytes(),
    )
    .expect("shrink shard 2");
    daemon.expire_availability_for_test();
    let after = row_of(&daemon, KEY);
    // `shard()` reads the metadata of the **first** shard too, and the first list already read
    // the artifact: recompute both after the replacement, so the sum is the current one.
    assert_eq!(
        after["artifact_bytes"],
        std::fs::metadata(daemon.config.settings.model_dir.join(SPLIT).join(SHARD_1))
            .expect("shard 1")
            .len()
            + std::fs::metadata(daemon.config.settings.model_dir.join(SPLIT).join(SHARD_2))
                .expect("shard 2")
                .len(),
        "the new sum of the shards"
    );
    assert_eq!(
        daemon.kv_shapes.reads(),
        first_read + 1,
        "a replaced shard is a new version of the artifact, and one read of it"
    );
}

#[test]
fn a_model_file_is_read_once_per_version_of_it() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);
    write_model(&daemon, &dense_model(32), 1_024);

    assert_eq!(
        row_of(&daemon, KEY)["vram_estimate_mib"],
        1_024 + 2_048 + 19_200
    );
    assert_eq!(
        daemon.kv_shapes.reads(),
        2,
        "the first list reads each local artifact of the fixture catalog once: this row's file \
         and NInfer's"
    );
    // The list is rebuilt per availability window; the file has not changed.
    for _ in 0..3 {
        daemon.expire_availability_for_test();
        row_of(&daemon, KEY);
    }
    assert_eq!(
        daemon.kv_shapes.reads(),
        2,
        "a file that has not changed is not read again"
    );

    // The file is replaced by a model of half the layers, and a different size: a new version.
    write_model(&daemon, &dense_model(16), 1_025);
    daemon.expire_availability_for_test();
    assert_eq!(
        row_of(&daemon, KEY)["vram_estimate_mib"],
        1_025 + 2_048 + 9_600,
        "16 layers: 64 KiB a token"
    );
    assert_eq!(
        daemon.kv_shapes.reads(),
        3,
        "the new version of the artifact is read again"
    );
}

#[test]
fn a_file_that_states_no_dimensions_is_sized_by_the_calibration_and_read_once() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);

    // The fixture's model file is empty: not a GGUF the reader can parse.
    assert_eq!(row_of(&daemon, KEY)["vram_estimate_mib"], CALIBRATED_BASE);
    daemon.expire_availability_for_test();
    assert_eq!(row_of(&daemon, KEY)["vram_estimate_mib"], CALIBRATED_BASE);
    assert_eq!(
        daemon.kv_shapes.reads(),
        2,
        "the failure is remembered with the version of the file that failed: this row's empty          file and NInfer's, one read each"
    );
}

#[test]
fn a_turbo_cache_is_sized_only_over_a_model_file_that_states_its_dimensions() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &["-ctk", "turbo3", "-ctv", "turbo3"]);
    assert!(
        row_of(&daemon, KEY)["vram_estimate_mib"].is_null(),
        "the rules of the TurboQuant cache need a ratio and a head the calibration does not have"
    );

    write_model(&daemon, &dense_model(32), 1_024);
    daemon.expire_availability_for_test();
    // Ratio 4 (32 query heads over 8): no raised key side. 2 x 32768 values at 50/128 bytes.
    assert_eq!(
        row_of(&daemon, KEY)["vram_estimate_mib"],
        1_024 + 2_048 + 3_750
    );
}

#[test]
fn a_cache_type_the_engine_does_not_name_leaves_the_row_without_an_estimate() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &["-ctk", "Q8_0"]);

    assert!(
        row_of(&daemon, KEY)["vram_estimate_mib"].is_null(),
        "llama-server refuses `Q8_0`: the estimate does not size it as q8_0, nor as f16"
    );
}
