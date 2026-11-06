//! The dimensions of a model's KV cache, read off the model file's metadata.
//!
//! The memory estimate used to count 16 KiB of cache per token for every model, one calibration
//! constant (`launch::estimate`). A model file states what the cache of that model really is, and
//! this module reads it: which of its layers hold a cache at all (a hybrid model states the
//! interval with which its layers attend, and its recurrent layers hold none), the key/value heads
//! of a layer, the size of a key head and of a value head, the sliding window of
//! the layers that use one, the grouped-query ratio the TurboQuant build reads, and the fixed
//! recurrent state of the layers that hold no cache. The sizing is
//! `launch::kv_size`; this module reads no file (`model_file::gguf` does, for a caller that holds
//! no lock) and answers from the [`GgufFacts`] it is given.
//!
//! **What is modelled.** A model whose file states its layers, its key/value heads and its head
//! sizes is sized exactly: every layer that attends holds `kv_heads x head` values of keys and of
//! values per token. Layers with no key/value heads add nothing. A **hybrid-attention** model
//! (qwen35, qwen3next and their kin) states `<arch>.full_attention_interval = n` and holds a cache
//! in the layers where `(i + 1) % n == 0` alone — the rule of `qwen35.cpp` / `qwen3next.cpp`, which
//! marks the rest recurrent — so only those `layers / n` layers count in the per-token term, and
//! the rest hold a fixed state per sequence instead: `(conv_kernel - 1) x (inner_size +
//! 2 x group_count x state_size) + state_size x inner_size` f32 of the file's own `ssm.*`
//! dimensions, which is llama.cpp's `r` and `s` cache of the layer
//! (`llama_hparams::n_embd_r()` and `n_embd_s()`), counted **once per slot** and never per token.
//! Sliding-window layers are capped at their window, but only where the file states both the
//! window and which layers slide (`SwaPattern`); many architectures keep the pattern in the
//! engine's code, and the file then says nothing, so every layer is counted at the full context,
//! which over-estimates. The sliding layers of a model may hold other heads and smaller heads than
//! its global layers (a 48-layer
//! model with 40 sliding layers of 8 heads of 256 and 8 global layers of 1 head of 512): where
//! the file states the heads of each layer beside the flag of each layer, and the size of a head
//! of the sliding layers (`attention.key_length_swa`), the two kinds of layer are sized apart.
//!
//! **What is not.** A model with multi-head latent attention (MLA: DeepSeek, Kimi, GLM-4.7) caches
//! a latent vector with no value side; it is not modelled, and the estimate keeps its calibrated
//! 16 KiB a token for it, counting the key side only (a value type saves nothing there, because
//! the engine allocates no V cache). A model that states no `full_attention_interval` states no
//! rule for which of its layers recurrent, and no state is counted for it; a file that leaves out
//! a dimension of the state (`ssm.conv_kernel`, `ssm.inner_size`, `ssm.group_count`,
//! `ssm.state_size`) states no state either. A file
//! that states too little (no layer count, no head counts, no head size) has no shape, and the
//! launch is then sized by the calibration constant, which is a figure for one measured model and
//! not for this one. [`Basis`] says which of the three a shape is, and the sizing refuses to
//! answer for a cache type whose rules need a fact only a real shape has.
//!
//! A leaf of the launch types: it names `model_file` and nothing else.

use crate::model_file::gguf::{GgufFacts, LayerCounts, SwaPattern};

/// What the key/value heads of the layers add up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heads {
    /// Every layer holds this many key/value heads.
    Even(u64),
    /// The layers hold this many key/value heads together, unevenly (a hybrid model: only some
    /// layers attend).
    Total(u64),
}

/// The layers that attend over a window and not over the whole context, and what they hold. The
/// layers that do not slide are the rest of the model: its [`KvShape::kv_heads`] less
/// [`Self::heads`], at the head sizes of the shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    /// The tokens a sliding layer attends to.
    pub(crate) tokens: u64,
    /// The key/value heads of the sliding layers added up.
    pub(crate) heads: u64,
    /// The values in one key head and in one value head of a sliding layer.
    pub(crate) key_head: u64,
    pub(crate) value_head: u64,
}

/// Where a shape comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Basis {
    /// The dimensions the model file states.
    Model,
    /// A model with multi-head latent attention: not modelled, the calibrated figure for its key
    /// side alone.
    Mla,
    /// No file was read, or it states too little: the calibrated figure of one measured model.
    Calibration,
}

/// The cache of one model: values per token, in the pieces the engine's rules read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KvShape {
    pub(crate) basis: Basis,
    /// The layers of the model (0 where a shape is a calibration).
    pub(crate) layers: u64,
    /// `<arch>.full_attention_interval`: `n > 0` for a hybrid-attention model, whose layer `i`
    /// (0-based) attends — and so holds a KV cache — only when `(i + 1) % n == 0`. `0`: the file
    /// states no interval, and every layer of the model caches. A `u16` and not the file's `u64`:
    /// a shape is carried **by value** into the preflight's `PreflightAsk`, whose variant clippy
    /// measures, and no model has more than a few thousand layers — an interval above
    /// `u16::MAX` leaves no layer attending, which is what saturating at it answers.
    pub(crate) full_attention_interval: u16,
    /// The bytes of the fixed recurrent state the model's **recurrent** layers hold for one
    /// sequence, as f32 rows ([`recurrent_state_f32`]). `0` when the file states no interval,
    /// which is no statement of which layers hold one, or not every dimension of the state. A
    /// `u32` for the same room: no hybrid model's state of one sequence comes near 4 GiB, and a
    /// file whose dimensions say so saturates at it — the largest figure the estimate carries,
    /// never a zero.
    pub(crate) recurrent_bytes: u32,
    pub(crate) heads: Heads,
    /// The values in one key head and in one value head (0 on a side the model does not cache).
    pub(crate) key_head: u64,
    pub(crate) value_head: u64,
    /// The grouped-query ratio `n_head / n_head_kv` of layer 0, as the engine computes it
    /// (integer division); `None` unless every layer holds the same number of key/value heads.
    pub(crate) gqa: Option<u64>,
    pub(crate) window: Option<Window>,
}

/// The values one token of the calibrated model holds on each side: 4096 of keys and 4096 of
/// values, which at f16 are the 16 KiB a token the estimate was measured with.
const CALIBRATED_SIDE_VALUES: u64 = 4_096;

/// The bytes of one f32: the type the engine allocates **both** caches of a recurrent layer as
/// (`GGML_TYPE_F32` for `type_r` and `type_s` of the recurrent memory, `llama-model.cpp`).
const F32_BYTES: u64 = 4;

impl Default for KvShape {
    fn default() -> Self {
        Self::CALIBRATION
    }
}

impl KvShape {
    /// The calibration: one measured model, 4096 values of keys and of values per token.
    pub(crate) const CALIBRATION: Self = Self {
        basis: Basis::Calibration,
        layers: 0,
        full_attention_interval: 0,
        recurrent_bytes: 0,
        heads: Heads::Total(1),
        key_head: CALIBRATED_SIDE_VALUES,
        value_head: CALIBRATED_SIDE_VALUES,
        gqa: None,
        window: None,
    };

    /// The MLA stand-in: the calibration's 16 KiB a token at f16 held on the key side alone.
    pub(crate) const MLA: Self = Self {
        basis: Basis::Mla,
        layers: 0,
        full_attention_interval: 0,
        recurrent_bytes: 0,
        heads: Heads::Total(1),
        key_head: 2 * CALIBRATED_SIDE_VALUES,
        value_head: 0,
        gqa: None,
        window: None,
    };

    /// The shape `facts` state, `None` when the file states too little to size a cache from:
    /// the caller then keeps [`Self::CALIBRATION`].
    pub(crate) fn of(facts: &GgufFacts) -> Option<Self> {
        if facts.kv_lora_rank.is_some() {
            return Some(Self::MLA);
        }
        let layers = facts.block_count.filter(|layers| *layers > 0)?;
        let heads = heads_of(facts, layers)?;
        let gqa = match (heads, facts.head_count) {
            (Heads::Even(kv), Some(LayerCounts::Shared(query))) => Some(query / kv),
            _ => None,
        };
        let (key_head, value_head) = (facts.key_head_size()?, facts.value_head_size()?);
        // An interval of 0 states a rule the engine cannot run (`(i + 1) % 0`): it marks no
        // layer recurrent, as the file states no pattern at all. A wider one than a `u16` holds
        // is saturated: it leaves no layer of any model attending, and so does `u16::MAX`.
        let interval = facts
            .full_attention_interval
            .map(|interval| u16::try_from(interval).unwrap_or(u16::MAX))
            .filter(|interval| *interval > 0)
            .unwrap_or(0);
        let span = Span {
            layers,
            caching: caching_layers(layers, interval),
        };
        Some(Self {
            basis: Basis::Model,
            layers,
            full_attention_interval: interval,
            recurrent_bytes: recurrent_state_bytes(facts, layers, interval),
            heads,
            key_head,
            value_head,
            gqa,
            window: window_of(facts, span, heads, key_head, value_head),
        })
    }

    /// The layers of the model that hold a KV cache: all of them, save for a hybrid-attention
    /// model that states `full_attention_interval = n` and attends in every `n`-th one —
    /// `layers / n` of them.
    pub(crate) fn kv_layers(&self) -> u64 {
        caching_layers(self.layers, self.full_attention_interval)
    }

    /// Whether the layer `layer` (0-based, of the model's own layer order) attends and so holds a
    /// cache. The engine's rule, not a guess of it: `qwen35.cpp` and `qwen3next.cpp` mark the
    /// layers recurrent with `is_recr[i] = (i + 1) % full_attn_interval != 0`. The sizing counts
    /// the attending layers in closed form ([`Self::kv_layers`], [`Self::caching_in`]); this is the
    /// rule those divisions stand for, which the tests assert layer by layer.
    #[cfg(test)]
    pub(crate) fn attends(&self, layer: u64) -> bool {
        layer < self.layers
            && match self.full_attention_interval {
                0 => true,
                n => (layer + 1).is_multiple_of(u64::from(n)),
            }
    }

    /// The layers that attend with a layer index in `from..to`, capped at the model's layers: the
    /// `from..to` of them, less the `(to - from) / n` that the interval of `n` marks recurrent
    /// (the same division as [`Self::kv_layers`], over a stretch of the layer numbers). Where an
    /// engine's per-layer rule places itself at the ends of the model, this is how many of the
    /// layers it raises really hold a cache.
    pub(crate) fn caching_in(&self, from: u64, to: u64) -> u64 {
        let to = to.min(self.layers);
        if to <= from {
            return 0;
        }
        match self.full_attention_interval {
            0 => to - from,
            n => to / u64::from(n) - from / u64::from(n),
        }
    }

    /// The key/value heads of the layers that hold a cache, added up.
    pub(crate) fn kv_heads(&self) -> u64 {
        match self.heads {
            Heads::Even(per_layer) => per_layer.saturating_mul(self.kv_layers()),
            Heads::Total(total) => total,
        }
    }
}

/// The layers of a model of `layers` layers that hold a KV cache, given the interval its file
/// states (`0`: every layer caches).
fn caching_layers(layers: u64, interval: u16) -> u64 {
    match interval {
        0 => layers,
        n => layers / u64::from(n),
    }
}

/// The f32 values one **recurrent** (non-attending) layer of a hybrid model holds for **one
/// sequence**: llama.cpp's conv cache `r` and ssm cache `s`, one row of each per sequence —
/// `llama_hparams::n_embd_r()` and `n_embd_s()` (`src/llama-hparams.cpp`), and the recurrent
/// memory of a hybrid model is allocated with `max(1, n_seq_max)` cells, one per stream
/// (`llama-model.cpp`), which is what `launch::kv_size` multiplies by.
///
/// ```text
/// n_embd_r = (conv_kernel - 1) * (inner_size + 2 * group_count * state_size)
/// n_embd_s = state_size * inner_size
/// ```
///
/// The `r` row is the conv state of the k, v and the extra gate of the layer, less the column
/// that is shifted out each step; the `s` row is the delta-net state. The gated-delta-net
/// architectures that state `ssm.*` (qwen35, qwen3next and their kin) are the ones this counts.
pub(crate) const fn recurrent_state_f32(
    conv_kernel: u64,
    inner_size: u64,
    group_count: u64,
    state_size: u64,
) -> u64 {
    let conv = conv_kernel.saturating_sub(1).saturating_mul(
        inner_size.saturating_add(2_u64.saturating_mul(group_count).saturating_mul(state_size)),
    );
    conv.saturating_add(state_size.saturating_mul(inner_size))
}

/// The bytes of the state of **one sequence** over every recurrent layer of the model:
/// [`recurrent_state_f32`] at f32, taken for the layers that do not attend. `0` — nothing is
/// stated — where the file states no interval, which is no statement of which layers hold a
/// state, or where it leaves out a dimension the state is made of. The `u32` of
/// [`KvShape::recurrent_bytes`]: a state of more than 4 GiB per sequence saturates at it, which
/// is the largest figure the estimate carries and never a zero.
fn recurrent_state_bytes(facts: &GgufFacts, layers: u64, interval: u16) -> u32 {
    let recurrent = layers.saturating_sub(caching_layers(layers, interval));
    let bytes = match (
        facts.ssm_conv_kernel,
        facts.ssm_inner_size,
        facts.ssm_group_count,
        facts.ssm_state_size,
    ) {
        (Some(conv_kernel), Some(inner_size), Some(group_count), Some(state_size)) => recurrent
            .saturating_mul(recurrent_state_f32(
                conv_kernel,
                inner_size,
                group_count,
                state_size,
            ))
            .saturating_mul(F32_BYTES),
        _ => 0,
    };
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

/// The key/value heads of the model: the one number every layer states, or the sum of the layers
/// when they state more than one. `None` when the file states no head counts or states none that
/// attends.
fn heads_of(facts: &GgufFacts, layers: u64) -> Option<Heads> {
    let counts = facts.head_count_kv?;
    let heads = match (counts, facts.head_count_kv_sum) {
        // One number for every layer.
        (LayerCounts::Shared(per_layer), None) => Heads::Even(per_layer),
        // A number per layer, all alike: every layer attends with them.
        (LayerCounts::Shared(per_layer), Some(sum)) if sum == per_layer.saturating_mul(layers) => {
            Heads::Even(per_layer)
        }
        (_, Some(sum)) => Heads::Total(sum),
        (LayerCounts::Varies, None) => return None,
    };
    match heads {
        Heads::Even(0) | Heads::Total(0) => None,
        _ => Some(heads),
    }
}

/// The two layer counts the cache arithmetic needs of a model: every layer of it, and the layers
/// that hold a cache — the second is the first divided by the `full_attention_interval` of a
/// hybrid-attention model, and equal to it for a model that states none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    layers: u64,
    caching: u64,
}

/// The sliding layers, when the file states the window and which layers slide, and the heads of
/// those layers can be counted apart from the others'. The engine's `set_swa_pattern(n)`: layer
/// `il` slides when `il % n < n - 1`, so one in `n` is global, and `n = 0` makes every layer
/// slide. The sliding layers hold the head sizes the file states for them
/// (`attention.key_length_swa`, `attention.value_length_swa`), else those of the other layers.
/// A pattern can only speak of layers that hold a cache at all, so the period is read over
/// [`Span::caching`]; the flag-per-layer form, which the file states for every layer of the
/// model, is read over [`Span::layers`] and gives no window for a hybrid model, whose file marks
/// no layer sliding that the interval says does not attend.
fn window_of(
    facts: &GgufFacts,
    span: Span,
    heads: Heads,
    key_head: u64,
    value_head: u64,
) -> Option<Window> {
    let tokens = facts.sliding_window.filter(|window| *window > 0)?;
    let (sliding, sliding_heads) = sliding_layers_of(facts, span, heads)?;
    (sliding > 0 && sliding_heads > 0).then_some(Window {
        tokens,
        heads: sliding_heads,
        key_head: facts.key_length_swa.unwrap_or(key_head),
        value_head: facts.value_length_swa.unwrap_or(value_head),
    })
}

/// How many layers slide and the key/value heads they hold together. From the heads and the flag
/// of each layer where the file states both for every layer, whatever the heads are; else from
/// the pattern alone when every layer holds the same heads (so that the layers can be counted
/// apart); else not at all.
fn sliding_layers_of(facts: &GgufFacts, span: Span, heads: Heads) -> Option<(u64, u64)> {
    if let Some(per_layer) = facts
        .head_count_kv_layers
        .as_deref()
        .filter(|per_layer| u64::try_from(per_layer.len()).is_ok_and(|len| len == span.layers))
    {
        let slides = sliding_flags(facts, span.layers)?;
        return Some(
            slides
                .iter()
                .zip(per_layer)
                .filter(|(slides, _)| **slides)
                .fold((0_u64, 0_u64), |(count, heads), (_, layer)| {
                    (count.saturating_add(1), heads.saturating_add(*layer))
                }),
        );
    }
    let Heads::Even(per_layer) = heads else {
        return None;
    };
    let sliding = match facts.sliding_window_pattern? {
        SwaPattern::Every(0) => span.caching,
        SwaPattern::Every(period) => span.caching - span.caching / period,
        // A flag per layer of the model, and the interval says which of them attend at all: the
        // two statements cannot be combined without the heads of each layer.
        SwaPattern::Layers { .. } if span.caching != span.layers => return None,
        SwaPattern::Layers { swa, of } if of == span.layers => swa,
        SwaPattern::Layers { .. } => return None,
    };
    Some((sliding, per_layer.saturating_mul(sliding)))
}

/// Whether each of the `layers` layers slides, for a model small enough to be named layer by layer
/// (`MAX_LAYER_DETAIL`): the flags the file states, or the layers the period of a pattern makes
/// slide. `None` where the file states no pattern for this many layers.
fn sliding_flags(facts: &GgufFacts, layers: u64) -> Option<Vec<bool>> {
    match facts.sliding_window_pattern? {
        SwaPattern::Every(0) => Some(vec![true; usize::try_from(layers).ok()?]),
        SwaPattern::Every(period) => Some(
            (0..layers)
                .map(|layer| layer % period < period - 1)
                .collect(),
        ),
        SwaPattern::Layers { of, .. } if of == layers => facts.sliding_layers.clone(),
        SwaPattern::Layers { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dense grouped-query model: 32 layers, 32 query heads over 8 key/value heads of 128.
    fn dense() -> GgufFacts {
        GgufFacts {
            block_count: Some(32),
            embedding_length: Some(4_096),
            key_length: Some(128),
            value_length: Some(128),
            head_count: Some(LayerCounts::one(32)),
            head_count_kv: Some(LayerCounts::one(8)),
            ..GgufFacts::default()
        }
    }

    #[test]
    fn a_dense_model_holds_the_same_heads_in_every_layer() {
        let shape = KvShape::of(&dense()).expect("the file states a shape");
        assert_eq!(shape.basis, Basis::Model);
        assert_eq!(shape.layers, 32);
        assert_eq!(shape.heads, Heads::Even(8));
        assert_eq!((shape.key_head, shape.value_head), (128, 128));
        assert_eq!(shape.kv_heads(), 256, "32 layers of 8 heads");
        assert_eq!(shape.gqa, Some(4), "32 query heads over 8 key/value heads");
        assert_eq!(shape.window, None);
    }

    #[test]
    fn a_head_size_the_file_does_not_state_is_the_embedding_over_the_heads() {
        let facts = GgufFacts {
            key_length: None,
            value_length: None,
            ..dense()
        };
        let shape = KvShape::of(&facts).expect("the embedding gives the head");
        assert_eq!((shape.key_head, shape.value_head), (128, 128));
    }

    #[test]
    fn a_hybrid_model_caches_only_the_layers_that_attend() {
        // 8 layers, every fourth attends with 4 key/value heads of 256: two layers cache.
        let facts = GgufFacts {
            block_count: Some(8),
            key_length: Some(256),
            value_length: Some(256),
            head_count: Some(LayerCounts::per_layer(vec![0, 0, 0, 16, 0, 0, 0, 16])),
            head_count_kv: Some(LayerCounts::per_layer(vec![0, 0, 0, 4, 0, 0, 0, 4])),
            head_count_kv_sum: Some(8),
            ..GgufFacts::default()
        };
        let shape = KvShape::of(&facts).expect("the file states a shape");
        assert_eq!(shape.heads, Heads::Total(8));
        assert_eq!(shape.kv_heads(), 8);
        assert_eq!(
            shape.gqa, None,
            "layer 0 has no attention: no ratio to read"
        );
    }

    #[test]
    fn a_per_layer_array_of_equal_counts_is_an_even_model() {
        let facts = GgufFacts {
            head_count_kv: Some(LayerCounts::per_layer(vec![8; 32])),
            head_count_kv_sum: Some(256),
            ..dense()
        };
        assert_eq!(
            KvShape::of(&facts).map(|shape| shape.heads),
            Some(Heads::Even(8))
        );
    }

    #[test]
    fn a_sliding_window_is_counted_only_where_the_file_states_which_layers_slide() {
        let windowed = GgufFacts {
            sliding_window: Some(1_024),
            ..dense()
        };
        assert_eq!(
            KvShape::of(&windowed).map(|shape| shape.window),
            Some(None),
            "a window without a pattern: the engine knows which layers, the file does not"
        );
        // One layer in six is global: 32 - 32 / 6 = 27 slide.
        let every = GgufFacts {
            sliding_window_pattern: Some(SwaPattern::Every(6)),
            ..windowed.clone()
        };
        assert_eq!(
            KvShape::of(&every).and_then(|shape| shape.window),
            Some(Window {
                tokens: 1_024,
                heads: 27 * 8,
                key_head: 128,
                value_head: 128,
            })
        );
        // A flag per layer.
        let flags = GgufFacts {
            sliding_window_pattern: Some(SwaPattern::Layers { swa: 24, of: 32 }),
            ..windowed.clone()
        };
        assert_eq!(
            KvShape::of(&flags)
                .and_then(|shape| shape.window)
                .map(|w| w.heads),
            Some(24 * 8)
        );
        // Flags for another number of layers than the file has: not a pattern of this model.
        let wrong = GgufFacts {
            sliding_window_pattern: Some(SwaPattern::Layers { swa: 3, of: 5 }),
            ..windowed
        };
        assert_eq!(KvShape::of(&wrong).and_then(|shape| shape.window), None);
    }

    #[test]
    fn every_layer_sliding_and_none_sliding_are_the_two_ends_of_the_pattern() {
        let all = GgufFacts {
            sliding_window: Some(512),
            sliding_window_pattern: Some(SwaPattern::Every(0)),
            ..dense()
        };
        assert_eq!(
            KvShape::of(&all).and_then(|s| s.window).map(|w| w.heads),
            Some(32 * 8)
        );
        let none = GgufFacts {
            sliding_window: Some(512),
            sliding_window_pattern: Some(SwaPattern::Every(1)),
            ..dense()
        };
        assert_eq!(KvShape::of(&none).and_then(|shape| shape.window), None);
    }

    #[test]
    fn a_model_with_latent_attention_is_the_calibration_for_its_key_side_alone() {
        let mla = GgufFacts {
            kv_lora_rank: Some(512),
            ..dense()
        };
        let shape = KvShape::of(&mla).expect("the file states MLA");
        assert_eq!(shape.basis, Basis::Mla);
        assert_eq!(
            shape.value_head, 0,
            "the engine allocates no V cache for MLA"
        );
        assert_eq!(
            shape.key_head, 8_192,
            "the calibrated 16 KiB a token at f16, on the key side"
        );
    }

    #[test]
    fn a_file_that_states_too_little_has_no_shape() {
        assert_eq!(KvShape::of(&GgufFacts::default()), None);
        for broken in [
            GgufFacts {
                block_count: None,
                ..dense()
            },
            GgufFacts {
                block_count: Some(0),
                ..dense()
            },
            GgufFacts {
                head_count_kv: None,
                ..dense()
            },
            GgufFacts {
                head_count_kv: Some(LayerCounts::one(0)),
                ..dense()
            },
            GgufFacts {
                key_length: None,
                embedding_length: None,
                ..dense()
            },
        ] {
            assert_eq!(KvShape::of(&broken), None, "{broken:?}");
        }
        assert_eq!(KvShape::default().basis, Basis::Calibration);
    }
}
