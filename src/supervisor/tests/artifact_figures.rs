//! What the memo of an artifact's figures (`supervisor::kv_shapes`) says of the weights it reads
//! (T-09G3, fix round 1): a split GGUF is one split only when **every** shard parsed, a file that
//! states experts and holds none has no split, and a directory artifact is stamped by every file
//! the walk of it reaches.

use super::*;
use crate::supervisor::kv_shapes::ShapeMemo;
use crate::testkit::Gguf;

const F16: u32 = 1;

/// A shard that states the cache dimensions of the model, a dense matrix of 2 MiB, and
/// `experts` experts when it is given a count.
fn first_shard(experts: Option<u64>) -> Vec<u8> {
    let mut shard = Gguf::new()
        .string("general.architecture", "llama")
        .number("llama.block_count", 16)
        .number("llama.embedding_length", 4_096)
        .number("llama.attention.head_count", 32)
        .number("llama.attention.head_count_kv", 8)
        .number("llama.attention.key_length", 128)
        .number("llama.attention.value_length", 128);
    if let Some(count) = experts {
        shard = shard.number("llama.expert_count", count);
    }
    shard
        .tensor("token_embd.weight", &[1_024, 1_024], F16, 0)
        .bytes()
}

fn expert_shard() -> Vec<u8> {
    Gguf::new()
        .tensor("blk.0.ffn_gate_exps.weight", &[1_024, 1_024, 8], F16, 0)
        .bytes()
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
    fs::write(path, bytes).expect("write the file");
}

#[test]
fn a_split_whose_second_shard_does_not_parse_has_no_weights_and_keeps_its_dimensions() {
    // A shard the reader cannot parse is a part of the model that was not weighed; the sum of the
    // shards that did read is a model too small, which can turn into a `gpu` verdict.
    let temp = TempDir::new("artifact-figures");
    let first = temp.join("model-00001-of-00002.gguf");
    write(&first, &first_shard(None));
    write(
        &temp.join("model-00002-of-00002.gguf"),
        b"not a gguf at all",
    );

    let figures = ShapeMemo::default().figures_of(&first);
    assert_eq!(figures.weights, None, "one shard was not weighed");
    assert!(
        figures.shape.is_some(),
        "the dimensions are the first shard's"
    );
    assert!(figures.bytes.is_some(), "the size on disk is a fact of it");

    // The same split with both shards readable weighs.
    write(&temp.join("model-00002-of-00002.gguf"), &expert_shard());
    let figures = ShapeMemo::default().figures_of(&first);
    let weights = figures.weights.expect("both shards weigh");
    assert_eq!(weights.dense_bytes, 1_024 * 1_024 * 2);
    assert_eq!(weights.expert_bytes, 1_024 * 1_024 * 8 * 2);
}

#[test]
fn a_gguf_that_states_experts_and_holds_none_has_no_weights() {
    // `<arch>.expert_count` 512 with a dense-only tensor table: a ready-made pack keeps its
    // experts in a file of its own, and the dense part alone is not the model.
    let temp = TempDir::new("artifact-figures");
    let dense_only = temp.join("dense.gguf");
    write(&dense_only, &first_shard(Some(512)));
    assert_eq!(ShapeMemo::default().figures_of(&dense_only).weights, None);

    // The experts in the second shard satisfy the count of the first.
    let first = temp.join("model-00001-of-00002.gguf");
    write(&first, &first_shard(Some(8)));
    write(&temp.join("model-00002-of-00002.gguf"), &expert_shard());
    assert!(ShapeMemo::default().figures_of(&first).weights.is_some());

    // A dense model that states no experts, or states none, is its tensors.
    let dense = temp.join("zero.gguf");
    write(&dense, &first_shard(Some(0)));
    assert!(ShapeMemo::default().figures_of(&dense).weights.is_some());
}

#[test]
fn a_directory_changed_in_place_or_one_level_down_is_read_again() {
    // The stamp of a directory was its own metadata: a file rewritten in place moves its own
    // modification time and not the directory's, and a change one level down moves the
    // directory it is in and not the top one. Either left a stale size and weights until the
    // next restart.
    let temp = TempDir::new("artifact-figures");
    let model = temp.join("model");
    write(&model.join("model.safetensors"), &[0_u8; 100]);
    write(&model.join("shards/extra.json"), b"{}");
    let memo = ShapeMemo::default();
    assert_eq!(
        memo.figures_of(&model).weights.map(|w| w.dense_bytes),
        Some(100)
    );

    // In place: the same file, longer, the directory's own metadata untouched.
    fs::write(model.join("model.safetensors"), [0_u8; 200]).expect("rewrite in place");
    assert_eq!(
        memo.figures_of(&model).weights.map(|w| w.dense_bytes),
        Some(200),
        "a file rewritten in place is a new version"
    );

    // One level down: a weight file added in `shards/`, the top directory untouched.
    write(&model.join("shards/model-2.safetensors"), &[0_u8; 50]);
    assert_eq!(
        memo.figures_of(&model).weights.map(|w| w.dense_bytes),
        Some(250),
        "a change one level down is a new version"
    );
}

#[test]
fn a_model_folder_states_its_cache_dimensions_in_its_config() {
    // A vLLM or FreeToken folder has no GGUF header; its `config.json` states the layers and the
    // heads, so its row's cache is sized and the row is judged (WIN-163).
    let temp = TempDir::new("artifact-figures");
    let model = temp.join("folder");
    write(&model.join("model.safetensors"), &[0_u8; 100]);
    let memo = ShapeMemo::default();
    assert_eq!(
        memo.figures_of(&model).shape,
        None,
        "no config, no dimensions"
    );
    write(
        &model.join("config.json"),
        br#"{"num_hidden_layers": 36, "num_attention_heads": 32, "num_key_value_heads": 8, "head_dim": 128}"#,
    );
    let shape = memo
        .figures_of(&model)
        .shape
        .expect("the config states them");
    assert_eq!(shape.layers, 36);
}
