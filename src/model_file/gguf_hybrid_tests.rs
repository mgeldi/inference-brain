//! The five keys of a hybrid-attention model, read by the one GGUF reader: the
//! `<arch>.full_attention_interval` that says which layers hold a KV cache, and the
//! `<arch>.ssm.*` dimensions of the recurrent state the other layers hold. They are **lenient**
//! fields like the other facts of the estimate: a value of a shape the reader does not know, a
//! negative one and an array leave the fact unknown and the file is read on, so a file the reader
//! took before is never refused because of a key only the cache sizing reads.

use super::gguf::{Want, read_from};
use crate::model_file::gguf::GgufFacts;
use crate::testkit::Gguf;
use crate::testkit::gguf::{FLOAT32, FLOAT64, INT8, INT64, UINT8, UINT16};
use std::io::BufReader;

fn facts(document: &Gguf) -> GgufFacts {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata).expect("the document parses")
}

#[test]
fn the_hybrid_keys_are_read_under_whatever_architecture_prefix_the_file_carries() {
    let facts = facts(
        &Gguf::new()
            .string("general.architecture", "qwen3next")
            .number("qwen3next.full_attention_interval", 4)
            .number("qwen3next.ssm.conv_kernel", 4)
            .number("qwen3next.ssm.state_size", 128)
            .number("qwen3next.ssm.group_count", 16)
            .number("qwen3next.ssm.inner_size", 6_144),
    );

    assert_eq!(facts.full_attention_interval, Some(4));
    assert_eq!(facts.ssm_conv_kernel, Some(4));
    assert_eq!(facts.ssm_state_size, Some(128));
    assert_eq!(facts.ssm_group_count, Some(16));
    assert_eq!(facts.ssm_inner_size, Some(6_144));
}

#[test]
fn every_integer_width_the_format_has_is_the_same_number() {
    let facts = facts(
        &Gguf::new()
            .integer("deepseek.full_attention_interval", UINT8, 4)
            .integer("deepseek.ssm.conv_kernel", UINT16, 4)
            .integer("deepseek.ssm.state_size", INT64, 128)
            .integer("deepseek.ssm.group_count", INT64, 16)
            .integer("deepseek.ssm.inner_size", INT64, 6_144),
    );

    assert_eq!(facts.full_attention_interval, Some(4));
    assert_eq!(
        (
            facts.ssm_conv_kernel,
            facts.ssm_state_size,
            facts.ssm_group_count,
            facts.ssm_inner_size
        ),
        (Some(4), Some(128), Some(16), Some(6_144))
    );
}

#[test]
fn a_hybrid_key_of_a_shape_the_reader_does_not_know_is_unknown() {
    // A string, a float, a per-layer array and three negative integers: none of them is a
    // dimension, and each leaves its fact unknown while the file is read on.
    let facts = facts(
        &Gguf::new()
            .string("qwen35.ssm.conv_kernel", "four")
            .entry("qwen35.ssm.state_size", FLOAT32, vec![0, 0, 0x80, 0x3f])
            .integers("qwen35.ssm.group_count", UINT16, &[16, 16, 16])
            .integer("qwen35.ssm.inner_size", INT8, -1)
            .integer("qwen35.full_attention_interval", INT8, -4)
            .number("qwen35.block_count", 64),
    );

    assert_eq!(facts.ssm_conv_kernel, None, "a string is no kernel");
    assert_eq!(facts.ssm_state_size, None, "a float is no state");
    assert_eq!(facts.ssm_group_count, None, "an array states no one count");
    assert_eq!(facts.ssm_inner_size, None, "a negative size is malformed");
    assert_eq!(
        facts.full_attention_interval, None,
        "a negative interval is malformed"
    );
    assert_eq!(
        facts.block_count,
        Some(64),
        "the reader walked past all of them"
    );
}

#[test]
fn a_hybrid_key_the_reader_cannot_use_leaves_the_file_readable() {
    // A width the reader has no use for: its bytes are stepped over, the fact stays unknown, and
    // the fields behind it are read as they always were.
    let facts = facts(
        &Gguf::new()
            .entry("qwen35.ssm.conv_kernel", FLOAT64, vec![0; 8])
            .number("qwen35.ssm.inner_size", 6_144)
            .number("qwen35.block_count", 48)
            .number("qwen35.attention.key_length", 256),
    );

    assert_eq!(facts.ssm_conv_kernel, None);
    assert_eq!(facts.ssm_inner_size, Some(6_144));
    assert_eq!(facts.block_count, Some(48));
    assert_eq!(facts.key_length, Some(256));
}

#[test]
fn a_file_that_states_none_of_the_hybrid_keys_leaves_every_one_unknown() {
    let facts = facts(
        &Gguf::new()
            .string("general.architecture", "llama")
            .number("llama.block_count", 32)
            .number("llama.attention.head_count_kv", 8)
            .number("llama.attention.key_length", 128)
            .number("llama.attention.value_length", 128),
    );

    assert_eq!(facts.full_attention_interval, None);
    assert_eq!(facts.ssm_conv_kernel, None);
    assert_eq!(facts.ssm_state_size, None);
    assert_eq!(facts.ssm_group_count, None);
    assert_eq!(facts.ssm_inner_size, None);
}

#[test]
fn a_key_named_like_the_hybrid_ones_is_not_the_hybrid_one() {
    // `<arch>.ssm.dt_rank` and a `.conv_kernel` the file names without the `ssm.` section are
    // facts no reader uses: stepped over, and they answer nothing.
    let facts = facts(
        &Gguf::new()
            .number("qwen35.ssm.dt_rank", 48)
            .number("qwen35.conv_kernel", 4)
            .number("qwen35.attention.full_attention_interval_x", 4)
            .number("qwen35.block_count", 64),
    );

    assert_eq!(facts.ssm_conv_kernel, None);
    assert_eq!(facts.full_attention_interval, None);
    assert_eq!(facts.block_count, Some(64));
}

#[test]
fn the_hybrid_keys_answer_nothing_for_the_facts_the_strict_readers_need() {
    // A key only the cache sizing reads never carries one of the five strict fields with it: a
    // file that states the hybrid keys and nothing else reads as a file that states nothing, and
    // the caller that sizes a cache from a file then keeps its calibration.
    let facts = facts(
        &Gguf::new()
            .number("qwen35.full_attention_interval", 4)
            .number("qwen35.ssm.conv_kernel", 4)
            .number("qwen35.ssm.state_size", 128)
            .number("qwen35.ssm.group_count", 16)
            .number("qwen35.ssm.inner_size", 6_144),
    );

    assert_eq!(facts.block_count, None);
    assert_eq!(facts.context_length, None);
    assert_eq!(facts.embedding_length, None);
    assert_eq!(facts.head_count_kv, None);
    assert_eq!(facts.key_length, None);
    assert_eq!(facts.value_length, None);
}
