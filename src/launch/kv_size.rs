//! The bytes of a launch's KV cache: the cache types it states over the dimensions of the model
//! it loads.
//!
//! A cache is sized the way the engine allocates it: per layer, `kv_heads x head` values of keys
//! and of values per token, each at the cost of its type's block (`launch::kv_precision`), over
//! the layers the model file states **hold a cache** (`launch::kv_shape`: all of them, save for a
//! hybrid-attention model, whose file states the interval with which its layers attend). That is
//! one or a few **tiers** of
//! layers that cache alike: the sliding-window layers hold a window and not the whole context,
//! and the first and last layers of a TurboQuant cache hold their values at another precision —
//! of those ends, only the layers that attend, which is what [`KvShape::caching_in`] answers for
//! a hybrid model. Beside the tiers stands the model's **recurrent state**: a fixed number of f32
//! per sequence for every layer that holds no cache, once per stream of the cache and never per
//! token.
//! [`KvSize::mib`] adds the tiers over the tokens of the launch and the state over its streams.
//! The arithmetic is whole numbers
//! (`u128`), so a launch that caches at f16 on the calibrated shape is exactly `tokens / 64` MiB,
//! the figure the estimate has always given.
//!
//! The engine does not always allocate the types a launch states. The TurboQuant build of
//! llama.cpp pads a turbo head to a multiple of 128, raises the key side to `q8_0` at a high
//! grouped-query ratio, and caches the edge layers' values of `turbo2` at `q8_0`
//! (`EngineSpec::kv_rules`, with the source named at the table). A rule that needs a fact the
//! shape does not have (the ratio, the layer count, an even number of heads) makes the cache
//! **unknown** (`None`), as does a launch whose environment names a variable that changes the
//! rule. An unknown cache stops the estimate; it is never a guess.
//!
//! A leaf of the launch types, like `kv_precision` and `kv_shape`, which it reads.

use super::kv_precision::{CacheSide, CacheTypes, StatedCache};
use super::kv_shape::{Basis, Heads, KvShape};

const BYTES_PER_MIB: u128 = 1_048_576;
/// The sliding-window cache is padded to this many cells (`llama-kv-cache-iswa.cpp`).
const SWA_PAD: u64 = 256;
/// The most tiers a cache has: the layers split in two, by a window or by the edge layers.
const MAX_TIERS: usize = 2;

/// Layers that cache alike: `heads` key/value heads together, at one type per side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tier {
    heads: u64,
    key: CacheSide,
    value: CacheSide,
    key_head: u64,
    value_head: u64,
    /// The cells the tier holds at most, `None` for the whole context.
    cap: Option<u64>,
}

impl Tier {
    /// The bytes of one token as a fraction `(numerator, denominator)`: the values of each side,
    /// padded as the engine pads a head of that type, at the cost of the type's block.
    fn bytes_per_token(&self) -> (u128, u128) {
        let values = |side: &CacheSide, head: u64| {
            let padded = head
                .checked_next_multiple_of(side.pads_head_to)
                .unwrap_or(head);
            u128::from(self.heads).saturating_mul(u128::from(padded))
        };
        let (key, value) = (&self.key.cost, &self.value.cost);
        let numerator = values(&self.key, self.key_head)
            .saturating_mul(u128::from(key.bytes))
            .saturating_mul(u128::from(value.elements))
            .saturating_add(
                values(&self.value, self.value_head)
                    .saturating_mul(u128::from(value.bytes))
                    .saturating_mul(u128::from(key.elements)),
            );
        let denominator = u128::from(key.elements).saturating_mul(u128::from(value.elements));
        (numerator, denominator)
    }

    /// The bytes the tier holds for a cache of `tokens` cells.
    fn bytes(&self, tokens: u64) -> u128 {
        let cells = self.cap.map_or(tokens, |cap| cap.min(tokens));
        let (numerator, denominator) = self.bytes_per_token();
        u128::from(cells)
            .saturating_mul(numerator)
            .checked_div(denominator)
            .unwrap_or(0)
    }
}

/// The cache of one launch, as the tiers of layers that cache alike, beside the fixed recurrent
/// state of the layers that do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KvSize {
    tiers: [Option<Tier>; MAX_TIERS],
    /// The bytes of the model's recurrent state for **this** cache: the state of one sequence
    /// (`KvShape::recurrent_bytes`) once for every stream the cache runs. It does not grow with
    /// the context, and `mib` multiplies it by the cache's copies as it multiplies the tiers.
    recurrent: u128,
}

impl KvSize {
    /// The cache the launch `stated` allocates over the model `shape`, with `sequences` streams of
    /// the context (a sliding-window cache holds a window per stream, and every stream of a
    /// hybrid model holds its own recurrent state). `None` when the cache is
    /// unknown: a type the engine's table does not name, a rule of the engine that needs a fact
    /// the shape lacks, or an environment that changes the rule.
    pub(crate) fn of(stated: &StatedCache, shape: &KvShape, sequences: u64) -> Option<Self> {
        let types = stated.types?;
        let (types, edge) = engine_rules(stated, shape, types)?;
        let value_heads = |tier_value: CacheSide| Tier {
            heads: shape.kv_heads(),
            key: types.key,
            value: tier_value,
            key_head: shape.key_head,
            value_head: shape.value_head,
            cap: None,
        };
        let mut tiers = [None; MAX_TIERS];
        match (edge, shape.window.filter(|_| !stated.swa_full)) {
            (Some(edge), _) => {
                let Heads::Even(per_layer) = shape.heads else {
                    return None;
                };
                // The engine raises the first and the last `edge.each_end` layers **of the model**;
                // of those, only the layers that attend hold a cache, and the tiers add up the
                // heads of the layers that hold one.
                let caching = shape.kv_layers();
                let edge_layers = shape
                    .caching_in(0, edge.each_end)
                    .saturating_add(
                        shape.caching_in(shape.layers.saturating_sub(edge.each_end), shape.layers),
                    )
                    .min(caching);
                tiers[0] = Some(Tier {
                    heads: per_layer.saturating_mul(caching - edge_layers),
                    ..value_heads(types.value)
                });
                tiers[1] = Some(Tier {
                    heads: per_layer.saturating_mul(edge_layers),
                    ..value_heads(edge.value)
                });
            }
            (None, Some(window)) => {
                // The sliding layers hold the heads and the head sizes the shape states for them;
                // the others are the rest of the model, at the shape's own head sizes.
                tiers[0] = Some(Tier {
                    heads: shape.kv_heads().saturating_sub(window.heads),
                    ..value_heads(types.value)
                });
                tiers[1] = Some(Tier {
                    heads: window.heads,
                    key_head: window.key_head,
                    value_head: window.value_head,
                    cap: Some(window_cells(window.tokens, stated.ubatch, sequences)),
                    ..value_heads(types.value)
                });
            }
            (None, None) => tiers[0] = Some(value_heads(types.value)),
        }
        Some(Self {
            tiers,
            recurrent: u128::from(shape.recurrent_bytes)
                .saturating_mul(u128::from(sequences.max(1))),
        })
    }

    /// The cache of `copies` replicas of a cache of `tokens` cells, in whole MiB. Every replica
    /// holds the tiers and the recurrent state of its own streams.
    pub(crate) fn mib(&self, tokens: u64, copies: u64) -> u64 {
        let bytes: u128 = self
            .tiers
            .iter()
            .flatten()
            .map(|tier| tier.bytes(tokens))
            .fold(0, u128::saturating_add)
            .saturating_add(self.recurrent);
        let total = bytes.saturating_mul(u128::from(copies.max(1)));
        u64::try_from(total / BYTES_PER_MIB).unwrap_or(u64::MAX)
    }
}

/// The cells of a sliding-window cache: the window and the physical batch, per stream, padded
/// (`llama-kv-cache-iswa.cpp`: `GGML_PAD(min(size, n_swa * seqs + n_ubatch), 256)`). Taken per
/// stream whether or not the cache is unified, which is the larger of the two, so the estimate
/// never holds fewer cells than the engine does.
fn window_cells(window: u64, ubatch: u64, sequences: u64) -> u64 {
    window
        .saturating_add(ubatch)
        .checked_next_multiple_of(SWA_PAD)
        .unwrap_or(u64::MAX)
        .saturating_mul(sequences.max(1))
}

/// The layers at the ends of the model whose values the engine caches at a higher precision:
/// `each_end` of them at the start of the model and `each_end` at its end
/// (`llama_kv_cache_turbo_layer_adaptive_type_v`: `il < 2 || il >= n_layer - 2`).
#[derive(Clone, Copy)]
struct EdgeLayers {
    each_end: u64,
    value: CacheSide,
}

/// Applies the engine's rules to the types a launch states: the types the engine really
/// allocates, and the edge layers whose values it raises. `None` where a rule applies and the
/// shape cannot say how.
fn engine_rules(
    stated: &StatedCache,
    shape: &KvShape,
    types: CacheTypes,
) -> Option<(CacheTypes, Option<EdgeLayers>)> {
    let rules = &stated.rules;
    let has_value = shape.basis != Basis::Mla;
    let mut types = types;
    if let Some(rule) = rules.asymmetric_key
        && has_value
        && rule.types.contains(&types.key.name)
        && types.key.name == types.value.name
    {
        if stated.env_changes_rules {
            return None;
        }
        // The key side is raised from layer 0's ratio; a shape that cannot give one cannot say.
        if shape.gqa? >= rule.gqa_at_least {
            types.key = CacheSide::named(stated.table, rule.key_becomes, true)?;
        }
    }
    let mut edge = None;
    if let Some(rule) = rules.edge_value
        && has_value
        && types.value.name == rule.value_type
    {
        if stated.env_changes_rules || shape.basis != Basis::Model {
            return None;
        }
        if shape.layers >= rule.min_layers {
            edge = Some(EdgeLayers {
                each_end: rule.edge_layers,
                value: CacheSide::named(stated.table, rule.becomes, false)?,
            });
            // The sliding layers and the edge layers overlap at places the file does not state.
            if shape.window.is_some() {
                return None;
            }
        }
    }
    // A type whose head the engine pads can only be sized over a real head; an MLA cache has no
    // value side to pad.
    let pads = types.key.pads_head_to > 1 || (has_value && types.value.pads_head_to > 1);
    if pads && shape.basis != Basis::Model {
        return None;
    }
    Some((types, edge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::backend_kind::knobs::ElementBytes;
    use crate::launch::kv_shape::Window;

    const MIB: u64 = 1_048_576;

    fn llama() -> StatedCache {
        StatedCache {
            table: BackendKind::LlamaCpp.spec().kv_types,
            rules: BackendKind::LlamaCpp.spec().kv_rules,
            ..StatedCache::default()
        }
    }

    /// A llama.cpp launch that states `key` and `value`.
    fn stating(key: &str, value: &str) -> StatedCache {
        let table = BackendKind::LlamaCpp.spec().kv_types;
        StatedCache {
            types: Some(CacheTypes {
                key: CacheSide::named(table, key, true).expect("the table names the key type"),
                value: CacheSide::named(table, value, false)
                    .expect("the table names the value type"),
            }),
            ..llama()
        }
    }

    /// A dense model: 32 layers of 8 key/value heads of 128 values, 32 query heads. Every layer
    /// of it caches, and it states no recurrent state.
    fn dense() -> KvShape {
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

    fn mib_of(stated: &StatedCache, shape: &KvShape, tokens: u64) -> Option<u64> {
        KvSize::of(stated, shape, 1).map(|size| size.mib(tokens, 1))
    }

    #[test]
    fn the_calibration_at_f16_is_the_figure_the_estimate_has_always_given() {
        for tokens in [0, 1, 63, 64, 65, 8_192, 262_144, 1_000_003] {
            assert_eq!(
                mib_of(&llama(), &KvShape::CALIBRATION, tokens),
                Some(tokens / 64),
                "{tokens} tokens: 16 KiB each"
            );
        }
        // Replicas each hold the whole of it.
        let size = KvSize::of(&llama(), &KvShape::CALIBRATION, 1).expect("f16 is known");
        assert_eq!(size.mib(262_144, 4), 4 * 4_096);
        assert_eq!(size.mib(262_144, 0), 4_096, "no copies stated is one");
    }

    #[test]
    fn a_quantised_cache_is_the_ratio_of_its_blocks_on_the_calibration() {
        // q8_0 both sides: 34 bytes of 32 values against 2 of 1, so 0.53125 of the f16 cache.
        assert_eq!(
            mib_of(&stating("q8_0", "q8_0"), &KvShape::CALIBRATION, 262_144),
            Some(2_176)
        );
        // Only the key side: 34/32 + 2 against 2 + 2.
        assert_eq!(
            mib_of(&stating("q8_0", "f16"), &KvShape::CALIBRATION, 262_144),
            Some(3_136)
        );
        assert_eq!(
            mib_of(&stating("f32", "f32"), &KvShape::CALIBRATION, 262_144),
            Some(8_192)
        );
        assert_eq!(
            mib_of(&stating("q4_0", "q4_0"), &KvShape::CALIBRATION, 262_144),
            Some(1_152),
            "18 bytes of 32 values on each side"
        );
    }

    #[test]
    fn a_model_is_sized_from_its_layers_heads_and_head_sizes() {
        // 32 layers x 8 heads x (128 + 128) values x 2 bytes = 128 KiB a token at f16: 8 times the
        // calibration, which is what a dense grouped-query model costs.
        assert_eq!(mib_of(&llama(), &dense(), 131_072), Some(16_384));
        assert_eq!(
            mib_of(&stating("q8_0", "q8_0"), &dense(), 131_072),
            Some(8_704)
        );
        // A model of one layer and one head of 4096 values is the calibration itself.
        let calibrated = KvShape {
            layers: 1,
            heads: Heads::Even(1),
            key_head: 4_096,
            value_head: 4_096,
            ..dense()
        };
        assert_eq!(mib_of(&llama(), &calibrated, 65_536), Some(1_024));
    }

    #[test]
    fn a_layer_with_no_heads_holds_nothing() {
        // Hybrid: 8 layers, two attend with 4 heads each.
        let hybrid = KvShape {
            layers: 8,
            heads: Heads::Total(8),
            gqa: None,
            ..dense()
        };
        // 8 heads x 256 values x 2 bytes = 4 KiB a token at f16.
        assert_eq!(mib_of(&llama(), &hybrid, 262_144), Some(1_024));
    }

    #[test]
    fn a_sliding_window_layer_holds_a_window_and_not_the_context() {
        let windowed = KvShape {
            window: Some(Window {
                tokens: 1_000,
                heads: 28 * 8,
                key_head: 128,
                value_head: 128,
            }),
            ..dense()
        };
        let stated = llama();
        // 4 global layers over 131072 tokens; 28 sliding layers over (1000 + 512) padded to 1536
        // cells. 32 layers, 8 heads, 256 values, 2 bytes: 4096 bytes a token a layer.
        let global = 4 * 4_096 * 131_072 / MIB;
        let sliding = 28 * 4_096 * 1_536 / MIB;
        assert_eq!(mib_of(&stated, &windowed, 131_072), Some(global + sliding));
        assert!(
            global + sliding < 16_384,
            "less than the same model with no window"
        );
        // A context shorter than the window holds the context.
        assert_eq!(
            mib_of(&stated, &windowed, 1_000),
            mib_of(&stated, &dense(), 1_000)
        );
        // Each stream holds its own window.
        let two = KvSize::of(&stated, &windowed, 2)
            .expect("known")
            .mib(131_072, 1);
        assert_eq!(two, global + 28 * 4_096 * 3_072 / MIB);
        // `--swa-full` keeps the whole context for every layer, and a bigger batch a bigger window.
        let full = StatedCache {
            swa_full: true,
            ..stated
        };
        assert_eq!(
            mib_of(&full, &windowed, 131_072),
            mib_of(&stated, &dense(), 131_072)
        );
        let batch = StatedCache {
            ubatch: 2_048,
            ..stated
        };
        assert!(
            mib_of(&batch, &windowed, 131_072) > mib_of(&stated, &windowed, 131_072),
            "a window beside a 2048-token batch is larger"
        );
    }

    #[test]
    fn a_window_over_layers_that_hold_unequal_heads_is_sized_from_the_heads_it_states() {
        // 100 key/value heads together, 60 of them in the sliding layers: the other 40 are the
        // global layers'. 128-value heads at f16 are 512 bytes a head a token.
        let uneven = KvShape {
            heads: Heads::Total(100),
            window: Some(Window {
                tokens: 1_000,
                heads: 60,
                key_head: 128,
                value_head: 128,
            }),
            ..dense()
        };
        // 40 heads over 4096 tokens; 60 heads over (1000 + 512) padded to 1536 cells.
        let global = 40 * 512 * 4_096 / MIB;
        let sliding = 60 * 512 * 1_536 / MIB;
        assert_eq!(mib_of(&llama(), &uneven, 4_096), Some(global + sliding));
    }

    #[test]
    fn sliding_layers_with_smaller_heads_than_the_global_layers_are_sized_at_their_own() {
        // The sliding layers: 8 heads together of 64 values; the global ones: 2 heads of 256.
        let split = KvShape {
            layers: 4,
            heads: Heads::Total(10),
            key_head: 256,
            value_head: 256,
            gqa: None,
            window: Some(Window {
                tokens: 1_000,
                heads: 8,
                key_head: 64,
                value_head: 64,
            }),
            ..dense()
        };
        // 2 x (256 + 256) values x 2 bytes a token over 8192 tokens, and
        // 8 x (64 + 64) values x 2 bytes a token over 1536 cells.
        let global = 2 * 1_024 * 8_192 / MIB;
        let sliding = 8 * 256 * 1_536 / MIB;
        assert_eq!(mib_of(&llama(), &split, 8_192), Some(global + sliding));
    }

    #[test]
    fn mla_has_no_value_cache_so_a_value_type_saves_nothing() {
        let mla = KvShape::MLA;
        let f16 = mib_of(&llama(), &mla, 262_144);
        assert_eq!(f16, Some(4_096), "the calibrated 16 KiB a token at f16");
        assert_eq!(
            mib_of(&stating("f16", "q4_0"), &mla, 262_144),
            f16,
            "the engine allocates no V cache for MLA"
        );
        assert!(mib_of(&stating("q8_0", "f16"), &mla, 262_144) < f16);
    }

    // ---- The TurboQuant rules, from llama-kv-cache.cpp of the b10465 build. ----

    /// A model of 32 layers with `heads` key/value heads of `head` values each and 32 query heads.
    fn grouped(heads: u64, head: u64) -> KvShape {
        KvShape {
            heads: Heads::Even(heads),
            key_head: head,
            value_head: head,
            gqa: Some(32 / heads),
            ..dense()
        }
    }

    #[test]
    fn a_turbo_head_is_padded_to_a_multiple_of_128() {
        // turbo3 is 50 bytes of 128 values. A head of 128 needs no padding; a head of 64 is
        // stored as 128, twice the values.
        let aligned = mib_of(&stating("turbo3", "f16"), &grouped(8, 128), 131_072);
        let padded = mib_of(&stating("turbo3", "f16"), &grouped(8, 64), 131_072);
        // 32 x 8 x 128 values of keys at 50/128 bytes plus 32 x 8 x 128 values at 2 bytes.
        let keys = 32 * 8 * 128 * 50 / 128;
        let values = 32 * 8 * 128 * 2;
        assert_eq!(aligned, Some(131_072 * (keys + values) / MIB));
        assert_eq!(
            padded,
            Some(131_072 * (keys + 32 * 8 * 64 * 2) / MIB),
            "the key head of 64 is stored as 128 values; the f16 value head is not padded"
        );
        // A head of 192 is padded to 256.
        let odd = mib_of(&stating("turbo3", "f16"), &grouped(8, 192), 131_072);
        assert_eq!(
            odd,
            Some(131_072 * (32 * 8 * 256 * 50 / 128 + 32 * 8 * 192 * 2) / MIB)
        );
    }

    #[test]
    fn the_key_side_is_raised_to_q8_0_at_a_high_grouped_query_ratio() {
        // 8 key/value heads over 32 query heads: ratio 4, no raise.
        let low = grouped(8, 128);
        let at_four = mib_of(&stating("turbo3", "turbo3"), &low, 131_072);
        assert_eq!(
            at_four,
            Some(131_072 * (32 * 8 * 128 * 50 / 128 * 2) / MIB),
            "turbo3 on both sides at ratio 4"
        );
        // 4 key/value heads over 32 query heads: ratio 8, K is q8_0.
        let high = grouped(4, 128);
        let at_eight = mib_of(&stating("turbo3", "turbo3"), &high, 131_072);
        let keys = 32 * 4 * 128 * 34 / 32;
        let values = 32 * 4 * 128 * 50 / 128;
        assert_eq!(at_eight, Some(131_072 * (keys + values) / MIB));
        // The raise needs both sides to state the same turbo type.
        let mixed = mib_of(&stating("turbo3", "turbo4"), &high, 131_072);
        let mixed_keys = 32 * 4 * 128 * 50 / 128;
        let mixed_values = 32 * 4 * 128 * 66 / 128;
        assert_eq!(mixed, Some(131_072 * (mixed_keys + mixed_values) / MIB));
        // Ratio 6 is the threshold: 32 query heads over 5 key/value heads is 6 (integer division).
        assert!(
            mib_of(&stating("turbo2", "turbo2"), &grouped(5, 128), 4_096).is_some(),
            "the threshold is a ratio of 6 or more"
        );
        let at_six = KvShape {
            gqa: Some(6),
            ..grouped(5, 128)
        };
        let below = KvShape {
            gqa: Some(5),
            ..at_six
        };
        assert!(
            mib_of(&stating("turbo4", "turbo4"), &at_six, 131_072)
                > mib_of(&stating("turbo4", "turbo4"), &below, 131_072),
            "q8_0 keys cost more than turbo4 keys"
        );
    }

    #[test]
    fn the_first_and_last_layers_of_a_turbo2_value_cache_are_q8_0() {
        // 32 layers: 4 edge layers cache their values at q8_0 (34/32), 28 at turbo2 (34/128).
        let shape = grouped(8, 128);
        let size = mib_of(&stating("f16", "turbo2"), &shape, 131_072).expect("known");
        let keys = 32 * 8 * 128 * 2;
        let edge = 4 * 8 * 128 * 34 / 32;
        let rest = 28 * 8 * 128 * 34 / 128;
        assert_eq!(size, 131_072 * (keys + edge + rest) / MIB);
        // Fewer than 8 layers: no edge rule.
        let small = KvShape { layers: 6, ..shape };
        let plain = mib_of(&stating("f16", "turbo2"), &small, 131_072).expect("known");
        assert_eq!(
            plain,
            131_072 * (6 * 8 * 128 * 2 + 6 * 8 * 128 * 34 / 128) / MIB
        );
        // Unevenly distributed heads cannot place the edge layers.
        let uneven = KvShape {
            heads: Heads::Total(200),
            ..shape
        };
        assert_eq!(mib_of(&stating("f16", "turbo2"), &uneven, 131_072), None);
    }

    #[test]
    fn a_turbo_cache_is_unknown_where_no_shape_can_give_the_rules_their_facts() {
        for stated in [
            stating("turbo3", "turbo3"),
            stating("turbo3", "f16"),
            stating("f16", "turbo2"),
        ] {
            assert_eq!(
                mib_of(&stated, &KvShape::CALIBRATION, 131_072),
                None,
                "{:?}: the calibration has no ratio, no layers and no head to pad",
                stated.types
            );
        }
        // A ratio the file cannot give.
        let no_ratio = KvShape {
            gqa: None,
            ..dense()
        };
        assert_eq!(mib_of(&stating("turbo3", "turbo3"), &no_ratio, 4_096), None);
        // A turbo key over an f16 value needs no ratio: it states two different types.
        assert!(mib_of(&stating("turbo3", "f16"), &no_ratio, 4_096).is_some());
    }

    #[test]
    fn an_environment_that_changes_the_turbo_rules_leaves_the_cache_unknown() {
        let changed = |key: &str, value: &str, shape: &KvShape| {
            let stated = StatedCache {
                env_changes_rules: true,
                ..stating(key, value)
            };
            mib_of(&stated, shape, 4_096)
        };
        assert_eq!(changed("turbo3", "turbo3", &grouped(4, 128)), None);
        assert_eq!(changed("f16", "turbo2", &dense()), None);
        // A cache the rules do not touch is the same cache whatever the environment says.
        assert!(changed("q8_0", "q8_0", &dense()).is_some());
        assert!(changed("turbo3", "f16", &dense()).is_some());
    }

    #[test]
    fn mla_skips_the_turbo_rules_that_need_a_value_cache_and_a_head_it_does_not_have() {
        // llama-kv-cache.cpp: "skip auto-asymmetric for MLA", and no V cache to give an edge rule
        // anything to raise. But a turbo key pads the latent head, whose size the stand-in does
        // not state, so the cache is unknown rather than a guess.
        let mla = KvShape::MLA;
        assert_eq!(mib_of(&stating("turbo3", "turbo3"), &mla, 131_072), None);
        assert_eq!(mib_of(&stating("turbo3", "f16"), &mla, 131_072), None);
        assert_eq!(
            mib_of(&stating("f16", "turbo2"), &mla, 131_072),
            mib_of(&llama(), &mla, 131_072)
        );
    }

    #[test]
    fn a_ninfer_cache_is_sized_by_its_planes() {
        // `k8v4`: an fp8 key plane of 258 bytes and an nvfp4 value plane of 144 per head of 256.
        let table = BackendKind::NInfer.spec().kv_types;
        let row = table.iter().find(|row| row.name == "k8v4").expect("k8v4");
        assert_eq!(
            row.k,
            ElementBytes {
                bytes: 258,
                elements: 256
            }
        );
        let ninfer = StatedCache {
            types: Some(CacheTypes {
                key: CacheSide::named(table, "k8v4", true).expect("named"),
                value: CacheSide::named(table, "k8v4", false).expect("named"),
            }),
            table,
            ..StatedCache::default()
        };
        let shape = KvShape {
            key_head: 256,
            value_head: 256,
            ..grouped(4, 256)
        };
        // 32 layers x 4 heads: (258 + 144) bytes per head of 256 values per token.
        assert_eq!(
            mib_of(&ninfer, &shape, 262_144),
            Some(262_144 * (32 * 4 * (258 + 144)) / MIB)
        );
    }
}
