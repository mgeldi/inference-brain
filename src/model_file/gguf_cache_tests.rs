//! The facts of a model file that the memory estimate sizes the KV cache from: the key/value
//! heads of all the layers added up, the sliding window and the layers that use it, the latent
//! rank of an MLA model, and the original context of a rope-scaled one. All are lenient: a shape
//! the reader does not know leaves the fact unknown and the rest of the file reads as ever.

use super::gguf::{GgufError, GgufFacts, LayerCounts, SwaPattern, Want, read_from};
use crate::testkit::Gguf;
use crate::testkit::gguf::{BOOL, FLOAT32, INT32, STRING, UINT32};
use std::io::BufReader;

fn facts_from(document: &Gguf) -> Result<GgufFacts, GgufError> {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata)
}

#[test]
fn the_kv_heads_of_a_hybrid_model_add_up_over_the_layers_that_attend() {
    // 8 layers, every fourth one attends with 4 key/value heads: the layer counts fold to the one
    // number the layers agree on, the sum is the 8 heads the cache holds.
    let facts = facts_from(
        &Gguf::new()
            .string("general.architecture", "hybrid")
            .number("hybrid.block_count", 8)
            .integers(
                "hybrid.attention.head_count_kv",
                UINT32,
                &[0, 0, 0, 4, 0, 0, 0, 4],
            ),
    )
    .expect("the document parses");
    assert_eq!(facts.head_count_kv, Some(LayerCounts::one(4)));
    assert_eq!(facts.head_count_kv_sum, Some(8));
}

#[test]
fn a_single_head_count_states_no_sum_because_it_does_not_state_the_layers() {
    let facts = facts_from(&Gguf::new().number("llama.attention.head_count_kv", 8))
        .expect("the document parses");
    assert_eq!(facts.head_count_kv, Some(LayerCounts::one(8)));
    assert_eq!(facts.head_count_kv_sum, None);
}

#[test]
fn the_sliding_window_and_its_pattern_are_read_in_both_of_their_shapes() {
    let every = facts_from(
        &Gguf::new()
            .number("gemma3.attention.sliding_window", 1_024)
            .integer("gemma3.attention.sliding_window_pattern", UINT32, 6),
    )
    .expect("the document parses");
    assert_eq!(every.sliding_window, Some(1_024));
    assert_eq!(every.sliding_window_pattern, Some(SwaPattern::Every(6)));

    // A flag per layer: two of the five layers are global.
    let flags = facts_from(&Gguf::new().array(
        "gemma3n.attention.sliding_window_pattern",
        BOOL,
        5,
        &[1, 1, 0, 1, 0],
    ))
    .expect("the document parses");
    assert_eq!(
        flags.sliding_window_pattern,
        Some(SwaPattern::Layers { swa: 3, of: 5 })
    );
}

#[test]
fn a_pattern_of_a_shape_the_reader_does_not_know_is_unknown_and_the_next_key_reads() {
    let facts = facts_from(
        &Gguf::new()
            .entry(
                "x.attention.sliding_window_pattern",
                FLOAT32,
                1.5_f32.to_le_bytes().to_vec(),
            )
            .number("x.attention.sliding_window", 512),
    )
    .expect("the document parses");
    assert_eq!(facts.sliding_window_pattern, None);
    assert_eq!(facts.sliding_window, Some(512));

    // An array of strings is stepped over whole.
    let strings = facts_from(
        &Gguf::new()
            .array(
                "x.attention.sliding_window_pattern",
                STRING,
                1,
                b"\x01\x00\x00\x00\x00\x00\x00\x00a",
            )
            .number("x.attention.kv_lora_rank", 512),
    )
    .expect("the document parses");
    assert_eq!(strings.sliding_window_pattern, None);
    assert_eq!(strings.kv_lora_rank, Some(512));
}

#[test]
fn a_negative_pattern_flag_leaves_the_pattern_unknown() {
    let facts =
        facts_from(&Gguf::new().integers("x.attention.sliding_window_pattern", INT32, &[1, -1, 0]))
            .expect("the document parses");
    assert_eq!(facts.sliding_window_pattern, None);
}

#[test]
fn the_latent_rank_of_an_mla_model_and_the_original_context_of_a_scaled_one_are_read() {
    let facts = facts_from(
        &Gguf::new()
            .number("deepseek2.attention.kv_lora_rank", 512)
            .number("deepseek2.rope.scaling.original_context_length", 4_096)
            .number("deepseek2.context_length", 163_840),
    )
    .expect("the document parses");
    assert_eq!(facts.kv_lora_rank, Some(512));
    assert_eq!(facts.rope_original_context, Some(4_096));
    assert_eq!(facts.context_length, Some(163_840));
    // The array shape is not a number: unknown, and the bytes are stepped over.
    let odd = facts_from(&Gguf::new().array("x.attention.kv_lora_rank", BOOL, 2, &[1, 0]))
        .expect("the document parses");
    assert_eq!(odd.kv_lora_rank, None);
}
