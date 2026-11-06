//! The cache of a model whose sliding-window layers hold other heads than its global ones, from a
//! synthetic model file: 48 layers in a repeating run of five sliding layers and one global one,
//! eight key/value heads of 256 values in a sliding layer and one head of 512 in a global one.
//! Sized as one block of 328 heads of 512 at the full context, as the estimate once did, the cache
//! of a 32,768-token launch came to 11,152 MiB at `q8_0`; the layers that slide hold a window and
//! the engine allocates 527.

use super::kv_precision::{CacheSide, CacheTypes, StatedCache};
use super::kv_shape::{Basis, Heads, KvShape, Window};
use super::kv_size::KvSize;
use crate::backend_kind::BackendKind;
use crate::model_file::gguf::{GgufFacts, SwaPattern, Want, read_from};
use crate::testkit::Gguf;
use crate::testkit::gguf::{BOOL, UINT32};
use std::io::BufReader;

const LAYERS: usize = 48;

/// The model: every sixth layer is global (one head of 512), the others slide over 1024 tokens
/// (eight heads of 256). Written the way the converter writes a model of this family: the heads
/// and the sliding flags per layer, the sizes of a head once for the global layers and once, with
/// the `_swa` suffix, for the sliding ones.
fn document() -> Gguf {
    let global = |layer: usize| layer % 6 == 5;
    let heads: Vec<i64> = (0..LAYERS).map(|l| if global(l) { 1 } else { 8 }).collect();
    let flags: Vec<u8> = (0..LAYERS).map(|l| u8::from(!global(l))).collect();
    Gguf::new()
        .string("general.architecture", "swamix")
        .number("swamix.block_count", 48)
        .number("swamix.embedding_length", 3_840)
        .number("swamix.attention.head_count", 16)
        .integers("swamix.attention.head_count_kv", UINT32, &heads)
        .number("swamix.attention.key_length", 512)
        .number("swamix.attention.value_length", 512)
        .number("swamix.attention.key_length_swa", 256)
        .number("swamix.attention.value_length_swa", 256)
        .number("swamix.attention.sliding_window", 1_024)
        .array("swamix.attention.sliding_window_pattern", BOOL, 48, &flags)
}

fn facts_of(document: &Gguf) -> GgufFacts {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata).expect("the document parses")
}

/// A llama.cpp launch that caches both sides at `q8_0`.
fn q8_0() -> StatedCache {
    let table = BackendKind::LlamaCpp.spec().kv_types;
    let side = |name, key| CacheSide::named(table, name, key).expect("the table names q8_0");
    StatedCache {
        types: Some(CacheTypes {
            key: side("q8_0", true),
            value: side("q8_0", false),
        }),
        table,
        rules: BackendKind::LlamaCpp.spec().kv_rules,
        ..StatedCache::default()
    }
}

#[test]
fn the_file_states_the_heads_and_the_flag_of_each_layer_and_the_head_of_a_sliding_one() {
    let facts = facts_of(&document());

    assert_eq!(
        facts.head_count_kv_layers.as_ref().map(Vec::len),
        Some(LAYERS)
    );
    assert_eq!(facts.sliding_layers.as_ref().map(Vec::len), Some(LAYERS));
    assert_eq!(facts.head_count_kv_sum, Some(40 * 8 + 8));
    assert_eq!(
        (facts.key_length_swa, facts.value_length_swa),
        (Some(256), Some(256))
    );
    assert_eq!(
        (facts.key_length, facts.value_length),
        (Some(512), Some(512))
    );
}

#[test]
fn the_shape_sizes_the_sliding_layers_apart_from_the_global_ones() {
    let shape = KvShape::of(&facts_of(&document())).expect("the file states a shape");

    assert_eq!(shape.basis, Basis::Model);
    assert_eq!(
        shape.heads,
        Heads::Total(328),
        "the heads of all the layers"
    );
    assert_eq!(
        (shape.key_head, shape.value_head),
        (512, 512),
        "a global layer's"
    );
    assert_eq!(
        shape.window,
        Some(Window {
            tokens: 1_024,
            heads: 320,
            key_head: 256,
            value_head: 256,
        })
    );
}

#[test]
fn the_cache_counts_the_sliding_layers_at_their_window_and_their_own_head() {
    let shape = KvShape::of(&facts_of(&document())).expect("the file states a shape");
    let size = KvSize::of(&q8_0(), &shape, 1).expect("q8_0 is known");

    // A global layer holds a head of 512 values of keys and of values for every token of the
    // context: 8 layers x 1 head x 1024 values x 32768 tokens at 34 bytes a block of 32.
    // A sliding layer holds 8 heads of 256 + 256 values over the 1536 cells (1024 + a 512 batch)
    // the engine allocates for its window: 40 layers.
    let global = 8 * 1_024 * 32_768 * 34 / 32;
    let sliding = 40 * 8 * 512 * 1_536 * 34 / 32;
    let mib = (global + sliding) / 1_048_576;
    assert_eq!(mib, 527, "the arithmetic of this test");
    assert_eq!(size.mib(32_768, 1), mib);
}

#[test]
fn a_cache_of_the_whole_model_at_the_full_context_was_twenty_times_too_large() {
    // The shape this model had before the sliding layers were counted apart: one block of
    // heads, no window.
    let block = KvShape {
        window: None,
        ..KvShape::of(&facts_of(&document())).expect("the file states a shape")
    };
    let was = KvSize::of(&q8_0(), &block, 1)
        .expect("q8_0 is known")
        .mib(32_768, 1);
    let is = KvSize::of(
        &q8_0(),
        &KvShape::of(&facts_of(&document())).expect("the file states a shape"),
        1,
    )
    .expect("q8_0 is known")
    .mib(32_768, 1);

    assert_eq!(
        was, 11_152,
        "328 heads of 1024 values, every token, 34 bytes a block of 32"
    );
    assert!(was > 20 * is, "{was} MiB against {is} MiB");
}

#[test]
fn a_context_inside_the_window_holds_the_context_in_every_layer() {
    let shape = KvShape::of(&facts_of(&document())).expect("the file states a shape");
    let size = KvSize::of(&q8_0(), &shape, 1).expect("q8_0 is known");

    // 512 tokens: the sliding layers hold the 512 they have, not the 1536 cells of a long one.
    let short = (8 * 1_024 + 40 * 8 * 512) * 512 * 34 / 32 / 1_048_576;
    assert_eq!(size.mib(512, 1), short);
}

#[test]
fn flags_and_heads_for_another_number_of_layers_than_the_file_has_state_no_window() {
    let short_flags = Gguf::new()
        .number("swamix.block_count", 48)
        .integers("swamix.attention.head_count_kv", UINT32, &[8; 48])
        .number("swamix.attention.key_length", 128)
        .number("swamix.attention.value_length", 128)
        .number("swamix.attention.sliding_window", 1_024)
        .array(
            "swamix.attention.sliding_window_pattern",
            BOOL,
            5,
            &[1, 1, 1, 1, 0],
        );

    let shape = KvShape::of(&facts_of(&short_flags)).expect("the file states a shape");

    assert_eq!(shape.heads, Heads::Even(8));
    assert_eq!(
        shape.window, None,
        "five flags are not the pattern of 48 layers"
    );
}

#[test]
fn a_model_whose_layers_hold_alike_is_sized_as_it_was() {
    // Every layer holds 8 heads of 128; one in six is global. The per-layer arrays agree with the
    // folded figures, and the window is the one the pattern alone gave.
    let alike = Gguf::new()
        .number("swamix.block_count", 48)
        .integers("swamix.attention.head_count_kv", UINT32, &[8; 48])
        .number("swamix.attention.key_length", 128)
        .number("swamix.attention.value_length", 128)
        .number("swamix.attention.sliding_window", 1_024)
        .integer("swamix.attention.sliding_window_pattern", UINT32, 6);

    let shape = KvShape::of(&facts_of(&alike)).expect("the file states a shape");

    assert_eq!(
        shape.window,
        Some(Window {
            tokens: 1_024,
            heads: 320,
            key_head: 128,
            value_head: 128,
        })
    );
}

#[test]
fn the_pattern_of_a_period_counts_the_sliding_heads_of_uneven_layers() {
    // Heads per layer 8, 8, 1: the third layer of every three is global (period 3).
    let heads: Vec<i64> = (0..9).map(|l| if l % 3 == 2 { 1 } else { 8 }).collect();
    let document = Gguf::new()
        .number("swamix.block_count", 9)
        .integers("swamix.attention.head_count_kv", UINT32, &heads)
        .number("swamix.attention.key_length", 128)
        .number("swamix.attention.value_length", 128)
        .number("swamix.attention.sliding_window", 256)
        .integer("swamix.attention.sliding_window_pattern", UINT32, 3);

    let shape = KvShape::of(&facts_of(&document)).expect("the file states a shape");

    assert_eq!(shape.heads, Heads::Total(6 * 8 + 3));
    assert_eq!(shape.window.map(|window| window.heads), Some(48));
}

#[test]
fn an_array_longer_than_the_detail_bound_is_folded_and_not_held() {
    let layers = usize::try_from(crate::model_file::gguf::MAX_LAYER_DETAIL).unwrap() + 1;
    let heads = vec![8; layers];
    let flags = vec![1_u8; layers];
    let facts = facts_of(
        &Gguf::new()
            .integers("swamix.attention.head_count_kv", UINT32, &heads)
            .array(
                "swamix.attention.sliding_window_pattern",
                BOOL,
                u64::try_from(layers).unwrap(),
                &flags,
            ),
    );

    assert_eq!(facts.head_count_kv_layers, None);
    assert_eq!(facts.sliding_layers, None);
    assert_eq!(
        facts.head_count_kv_sum,
        Some(8 * u64::try_from(layers).unwrap())
    );
    assert_eq!(
        facts.sliding_window_pattern,
        Some(SwaPattern::Layers {
            swa: u64::try_from(layers).unwrap(),
            of: u64::try_from(layers).unwrap()
        })
    );
}
