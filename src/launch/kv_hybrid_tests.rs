//! The cache of a **hybrid-attention** model, from a synthetic `qwen35` file: 64 layers in which
//! every fourth one attends (`full_attention_interval = 4`) with 4 key/value heads of 256 values,
//! and 48 that hold no cache at all. Counted over all 64 layers, a 131,072-token context at f16
//! came to 32,768 MiB; the 16 layers that attend hold 64 KiB a token, which is 8,192 MiB, and the
//! 48 recurrent layers add a state of 149 MiB **per sequence**, not per token.
//!
//! The figures are those of a 27B hybrid model of that family. The arithmetic is the engine's:
//! `llama-model.cpp` allocates the recurrent memory of a hybrid model with f32 rows sized by
//! `llama_hparams::n_embd_r()` and `n_embd_s()` (`src/llama-hparams.cpp`), one row per sequence,
//! and the layers of `full_attention_interval` come from `qwen35.cpp` / `qwen3next.cpp`.

use super::estimate::{EstimateInput, FIXED_MIB};
use super::kv_precision::{CacheSide, CacheTypes, StatedCache};
use super::kv_shape::{Basis, Heads, KvShape, Window, recurrent_state_f32};
use super::kv_size::KvSize;
use super::projector::ProjectorBytes;
use crate::backend_kind::BackendKind;
use crate::model_file::gguf::{GgufFacts, Want, read_from};
use crate::testkit::Gguf;
use std::io::BufReader;

const MIB: u64 = 1_048_576;
/// The context a 128k launch serves.
const TOKENS: u64 = 131_072;
/// The layers the model states, of which 16 attend and 48 are recurrent.
const LAYERS: u64 = 64;
const ATTENDING: u64 = 16;
const RECURRENT: u64 = LAYERS - ATTENDING;
/// The f32 values one recurrent layer holds for one sequence, of the file's own dimensions.
const STATE_F32: u64 = recurrent_state_f32(4, 6_144, 16, 128);
/// The bytes of that over the 48 recurrent layers of one sequence, at f32 as the engine allocates.
const STATE_BYTES: u64 = RECURRENT * STATE_F32 * 4;

/// The keys of the hybrid layers, which the tests take away one by one.
const HYBRID_KEYS: [&str; 5] = [
    "qwen35.full_attention_interval",
    "qwen35.ssm.conv_kernel",
    "qwen35.ssm.state_size",
    "qwen35.ssm.group_count",
    "qwen35.ssm.inner_size",
];

/// Every integer the file states, in the order it states them.
fn stated() -> Vec<(&'static str, u64)> {
    vec![
        ("qwen35.context_length", 262_144),
        ("qwen35.block_count", 64),
        ("qwen35.embedding_length", 5_120),
        ("qwen35.attention.head_count", 16),
        ("qwen35.attention.head_count_kv", 4),
        ("qwen35.attention.key_length", 256),
        ("qwen35.attention.value_length", 256),
        ("qwen35.full_attention_interval", 4),
        ("qwen35.ssm.conv_kernel", 4),
        ("qwen35.ssm.state_size", 128),
        ("qwen35.ssm.group_count", 16),
        ("qwen35.ssm.inner_size", 6_144),
    ]
}

/// A file over those integers, with `extra` appended and the keys in `omit` left out of the
/// ones the file states by default. `extra` is appended as it stands, so a test that replaces a
/// key omits it and names it again.
fn document(extra: &[(&str, u64)], omit: &[&str]) -> Gguf {
    let mut document = Gguf::new().string("general.architecture", "qwen35");
    for (key, value) in stated().into_iter().filter(|(key, _)| !omit.contains(key)) {
        document = document.number(key, value);
    }
    for (key, value) in extra.iter().copied() {
        document = document.number(key, value);
    }
    document
}

/// The hybrid model's file, and the same file with the keys of its hybrid layers taken away.
fn hybrid() -> Gguf {
    document(&[], &[])
}

fn plain() -> Gguf {
    document(&[], &HYBRID_KEYS)
}

fn facts(document: &Gguf) -> GgufFacts {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata).expect("the document parses")
}

fn shape(document: &Gguf) -> KvShape {
    KvShape::of(&facts(document)).expect("the file states a shape")
}

/// A llama.cpp launch that caches both sides at the type the engine's table names.
fn caching(key: &str, value: &str) -> StatedCache {
    let table = BackendKind::LlamaCpp.spec().kv_types;
    StatedCache {
        types: Some(CacheTypes {
            key: CacheSide::named(table, key, true).expect("the table names the key type"),
            value: CacheSide::named(table, value, false).expect("the table names the value type"),
        }),
        table,
        rules: BackendKind::LlamaCpp.spec().kv_rules,
        ..StatedCache::default()
    }
}

fn mib(document: &Gguf, stated: &StatedCache, sequences: u64, tokens: u64) -> Option<u64> {
    KvSize::of(stated, &shape(document), sequences).map(|size| size.mib(tokens, 1))
}

#[test]
fn the_file_states_the_interval_and_the_dimensions_of_its_recurrent_layers() {
    let facts = facts(&hybrid());

    assert_eq!(facts.full_attention_interval, Some(4));
    assert_eq!(facts.ssm_conv_kernel, Some(4));
    assert_eq!(facts.ssm_state_size, Some(128));
    assert_eq!(facts.ssm_group_count, Some(16));
    assert_eq!(facts.ssm_inner_size, Some(6_144));
}

#[test]
fn only_every_fourth_layer_holds_a_cache() {
    let shape = shape(&hybrid());

    assert_eq!(shape.basis, Basis::Model);
    assert_eq!((shape.layers, shape.full_attention_interval), (64, 4));
    assert_eq!(shape.kv_layers(), 16, "the layers 3, 7, 11 ... 63");
    assert!(
        !shape.attends(2),
        "the third layer of a run is a recurrent one"
    );
    assert!(shape.attends(3), "the fourth of every run attends");
    assert!(shape.attends(63), "and so does the last of 64 layers");
    assert_eq!(
        shape.heads,
        Heads::Even(4),
        "the heads a layer that attends holds"
    );
    assert_eq!(shape.kv_heads(), 64, "16 attending layers of 4 heads");
    assert_eq!(shape.gqa, Some(4), "16 query heads over 4 key/value heads");
}

#[test]
fn the_attending_layers_hold_64_kib_a_token_at_f16() {
    // 16 layers x 4 heads x (256 + 256) values x 2 bytes = 65_536 bytes a token, over 131_072
    // tokens, beside the state of the one sequence the launch runs.
    assert_eq!(
        ATTENDING * 4 * 512 * 2,
        65_536,
        "the arithmetic of this test"
    );
    assert_eq!(
        mib(&hybrid(), &StatedCache::default(), 1, TOKENS),
        Some((TOKENS * 65_536 + STATE_BYTES) / MIB)
    );
    assert_eq!(
        mib(&hybrid(), &StatedCache::default(), 1, TOKENS),
        Some(8_341)
    );
    assert_eq!(
        mib(&hybrid(), &StatedCache::default(), 1, 0),
        Some(149),
        "the state alone: 48 layers of 3,268,608 bytes"
    );
    // A quantised type scales the per-token term alone: the state is f32 whatever the launch
    // caches at, and 0.53125 of 8,192 is 4,352.
    assert_eq!(
        mib(&hybrid(), &caching("q8_0", "q8_0"), 1, TOKENS),
        Some(4_501),
        "4,352 MiB of q8_0 cache and the same state"
    );
}

#[test]
fn counting_every_layer_gave_four_times_the_cache() {
    let shape = shape(&hybrid());
    // The shape of the same file with the interval unread: every one of its 64 layers caches.
    let every_layer = KvShape {
        full_attention_interval: 0,
        recurrent_bytes: 0,
        ..shape
    };
    let stated = StatedCache::default();
    let was = KvSize::of(&stated, &every_layer, 1)
        .expect("f16 is known")
        .mib(TOKENS, 1);
    let is = KvSize::of(&stated, &shape, 1)
        .expect("f16 is known")
        .mib(TOKENS, 1);

    assert_eq!(was, 32_768, "256 KiB a token over 131_072 tokens");
    assert_eq!(is - STATE_BYTES / MIB, 8_192, "64 KiB a token");
    assert_eq!(was, 4 * (is - STATE_BYTES / MIB));
}

#[test]
fn the_recurrent_state_of_a_slot_is_the_engines_conv_and_ssm_rows() {
    // `n_embd_r()`: (conv_kernel - 1) x (inner_size + 2 x group_count x state_size);
    // `n_embd_s()`: state_size x inner_size. Both rows are f32, and one row per sequence
    // (`llama-model.cpp` gives the recurrent memory `max(1, n_seq_max)` cells).
    assert_eq!(recurrent_state_f32(4, 6_144, 16, 128), 30_720 + 786_432);
    assert_eq!(recurrent_state_f32(4, 6_144, 16, 128) * 4, 3_268_608);
    assert_eq!(STATE_BYTES, 48 * 3_268_608, "48 recurrent layers");
    assert_eq!(STATE_BYTES / MIB, 149);
    assert_eq!(u64::from(shape(&hybrid()).recurrent_bytes), STATE_BYTES);
}

#[test]
fn the_state_is_counted_once_per_slot_and_not_per_token() {
    let shape = shape(&hybrid());
    let stated = StatedCache::default();

    // Four streams of one cache: the per-token term does not move, the state is held by each.
    for sequences in [1_u64, 2, 4, 8] {
        let size = KvSize::of(&stated, &shape, sequences).expect("f16 is known");
        assert_eq!(
            size.mib(TOKENS, 1),
            (TOKENS * 65_536 + sequences * STATE_BYTES) / MIB,
            "{sequences} slots"
        );
    }
    // A context twice as long doubles the per-token term and leaves the state alone.
    let one = KvSize::of(&stated, &shape, 1).expect("f16 is known");
    let deep = one.mib(TOKENS * 2, 1);
    assert_eq!(
        deep - one.mib(TOKENS, 1),
        8_192,
        "only the per-token term grows"
    );
}

#[test]
fn every_replica_of_the_context_holds_its_own_state() {
    let size = KvSize::of(&StatedCache::default(), &shape(&hybrid()), 1).expect("f16 is known");
    let bytes = TOKENS * 65_536 + STATE_BYTES;

    for copies in [1_u64, 2, 4] {
        assert_eq!(
            size.mib(TOKENS, copies),
            (bytes * copies) / MIB,
            "{copies} slots"
        );
    }
}

#[test]
fn a_model_without_the_keys_is_byte_for_byte_unchanged() {
    let plain = shape(&plain());

    assert_eq!(plain.full_attention_interval, 0);
    assert_eq!(plain.kv_layers(), LAYERS, "every layer of it caches");
    assert_eq!(plain.recurrent_bytes, 0, "no state is invented for it");
    assert_eq!(
        plain.kv_heads(),
        256,
        "64 layers of 4 heads, as it always was"
    );

    // The same launch sized over the file with the keys and over one without them is the same
    // figure: nothing that does not state an interval moves.
    let hybrid = shape(&hybrid());
    let stated = StatedCache::default();
    for tokens in [512_u64, 8_192, TOKENS, 262_144] {
        let as_a_plain_model = KvSize::of(&stated, &plain, 1)
            .expect("known")
            .mib(tokens, 1);
        let over_the_hybrid = KvSize::of(
            &stated,
            &KvShape {
                full_attention_interval: 0,
                recurrent_bytes: 0,
                ..hybrid
            },
            1,
        )
        .expect("known")
        .mib(tokens, 1);
        assert_eq!(as_a_plain_model, over_the_hybrid, "{tokens} tokens");
    }
}

#[test]
fn an_interval_of_one_is_the_model_that_states_none() {
    let every = document(
        &[("qwen35.full_attention_interval", 1)],
        &["qwen35.full_attention_interval"],
    );

    assert_eq!(
        shape(&every).kv_layers(),
        LAYERS,
        "every layer of it attends"
    );
    assert_eq!(
        shape(&every).recurrent_bytes,
        0,
        "and none of it is recurrent"
    );
    for sequences in [1_u64, 3] {
        assert_eq!(
            mib(&every, &StatedCache::default(), sequences, TOKENS),
            mib(&plain(), &StatedCache::default(), sequences, TOKENS),
            "{sequences} slots: one figure"
        );
    }
}

#[test]
fn the_state_keys_alone_add_nothing() {
    // The dimensions of a recurrent layer without the rule that says which layers hold one:
    // an absent interval marks no layer recurrent, and so does this.
    let document = document(&[], &["qwen35.full_attention_interval"]);
    let keys_only = shape(&document);

    assert_eq!(keys_only.full_attention_interval, 0);
    assert_eq!(keys_only.recurrent_bytes, 0);
    assert_eq!(keys_only, shape(&plain()), "the state keys change nothing");
}

#[test]
fn a_stated_interval_of_zero_is_no_rule() {
    // A file that states 0 states a rule the engine cannot run (`(i + 1) % 0` is no test); no
    // layer is marked recurrent by it and the cache stays the model's whole.
    let document = document(
        &[("qwen35.full_attention_interval", 0)],
        &["qwen35.full_attention_interval"],
    );

    assert_eq!(facts(&document).full_attention_interval, Some(0));
    assert_eq!(shape(&document).kv_layers(), LAYERS);
    assert_eq!(shape(&document).recurrent_bytes, 0);
}

#[test]
fn the_state_needs_every_dimension_it_is_made_of() {
    for key in [
        "qwen35.ssm.conv_kernel",
        "qwen35.ssm.state_size",
        "qwen35.ssm.group_count",
        "qwen35.ssm.inner_size",
    ] {
        let document = document(&[], &[key]);
        assert_eq!(shape(&document).recurrent_bytes, 0, "{key} is missing");
    }
}

#[test]
fn the_window_of_a_hybrid_model_is_counted_over_the_layers_that_attend() {
    // The sliding pattern speaks of layers that hold a cache at all: with one layer in every
    // three global, 11 of the 16 attending layers slide.
    let document = document(
        &[
            ("qwen35.attention.sliding_window", 1_024),
            ("qwen35.attention.sliding_window_pattern", 3),
        ],
        &[],
    );
    let shape = shape(&document);

    assert_eq!(
        shape.window,
        Some(Window {
            tokens: 1_024,
            heads: 44,
            key_head: 256,
            value_head: 256,
        })
    );
    let global = (64 - 44) * 512 * 2 * TOKENS;
    let sliding = 44 * 512 * 2 * 1_536;
    assert_eq!(
        mib(&document, &StatedCache::default(), 1, TOKENS),
        Some((global + sliding + STATE_BYTES) / MIB)
    );
}

#[test]
fn the_edge_layers_of_a_hybrid_cache_are_the_attending_ones_at_the_ends() {
    // The engine raises the values of the first 2 and the last 2 layers of a `turbo2` cache
    // (`llama_kv_cache_turbo_layer_adaptive_type_v`); of those, only the model's last layer
    // holds a cache — its first two are recurrent and allocate nothing.
    let shape = shape(&hybrid());

    assert_eq!(
        shape.caching_in(0, 2),
        0,
        "the first two layers are recurrent"
    );
    assert_eq!(shape.caching_in(62, 64), 1, "the last of 64 layers attends");
    let keys = ATTENDING * 4 * 256 * 2;
    let rest = (ATTENDING - 1) * 4 * 256 * 34 / 128;
    let edge = 4 * 256 * 34 / 32;
    assert_eq!(
        mib(&hybrid(), &caching("f16", "turbo2"), 1, TOKENS),
        Some((TOKENS * (keys + rest + edge) + STATE_BYTES) / MIB)
    );
}

#[test]
fn the_memory_estimate_of_the_launch_is_the_cache_and_the_state() {
    // The daemon's preflight, the fit of a row and the window's preview all fill this one input:
    // a 128k launch of the model at f16 over one slot.
    let input = EstimateInput {
        kind: BackendKind::LlamaCpp,
        weights_bytes: Some(12 * 1_024 * MIB),
        offloads_weights: false,
        weights_on_the_card: true,
        tokens: TOKENS,
        copies: 1,
        kv: KvSize::of(&StatedCache::default(), &shape(&hybrid()), 1),
        projector: ProjectorBytes::Absent,
    };
    let parts = input.parts();

    assert_eq!(parts.kv_mib, Some(8_341), "8,192 of cache and 149 of state");
    assert_eq!(
        parts.total_mib,
        Some(12_288 + FIXED_MIB + 8_341),
        "the row shows a quarter of the 32 GiB it showed"
    );
}
