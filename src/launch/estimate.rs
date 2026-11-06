//! The VRAM a model that has never run is expected to need.
//!
//! The daemon computes it once per `/models` row and publishes it as `vram_estimate_mib`, so
//! every client shows the same figure and none restates the arithmetic. The row's figure is the
//! OOM preflight's, and the desktop preview's rail is the same arithmetic again: one entry,
//! [`EstimateInput`], which every consumer fills from the launch's plan. The parts are the
//! weights on disk, a fixed 2 GiB for the CUDA context and the compute buffers, the KV cache of
//! the context ([`KvSize`]) and the vision projector when the launch loads one onto the card
//! ([`ProjectorBytes`]).
//!
//! **The cache.** It is sized from the model file's own dimensions where the caller read them
//! (`launch::kv_shape`: the layers that hold a cache, the key/value heads, the head sizes, the
//! sliding window of the layers that use one) at the precision the launch caches at
//! (`launch::kv_precision`), the way the engine allocates it (`launch::kv_size`). Without a file
//! it is the calibration: 16 KiB
//! a token at f16, the cache of the one model measured (a 22.1 GiB NInfer 27B at 262k context
//! peaked 6 GiB above its weights, which the 2 GiB allowance and 16 KiB a token give for it),
//! scaled by the cache types. That constant is one model's: a dense grouped-query model such as
//! Llama-3.1-8B holds 128 KiB a token, eight times as much, and a client shows the figure as `≈`.
//! Latent-attention (MLA) models are not modelled and get the calibration for their key side. A
//! **hybrid-attention** model — one that states `full_attention_interval`, qwen35 and qwen3next and
//! their kin — caches in the layers that attend alone, and the `kv_mib` the rail shows also carries
//! the fixed state of the layers that do not: once per slot, never per token.
//!
//! A part that was not read stops the whole figure and is never a zero: weights that are not
//! known, weights the launch keeps in system RAM, an engine whose weights do not stand on the
//! card, a projector the card holds whose file cannot be weighed, and a cache the estimate cannot
//! size (a cache type the engine's table does not name, a TurboQuant cache over a model whose
//! file was not read).

use super::kv_size::KvSize;
use super::projector::ProjectorBytes;
use crate::backend_kind::BackendKind;

/// The CUDA context and compute buffers a model needs whatever its size. The fit's rules count
/// the same allowance for a launch they place by hand (T-09G3), so it is the one statement.
pub(crate) const FIXED_MIB: u64 = 2_048;
const BYTES_PER_MIB: u64 = 1_048_576;

/// Everything one estimate counts, as the plan of one launch states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EstimateInput {
    /// The engine of the launch.
    pub(crate) kind: BackendKind,
    /// The size on disk of its weights, `None` when it was not read.
    pub(crate) weights_bytes: Option<u64>,
    /// Whether the launch keeps part of its weights in system RAM.
    pub(crate) offloads_weights: bool,
    /// Whether **this launch** stands its weights on the card: the answer of the engine's fit rule
    /// as the plan reads it (T-09G3), not the engine's `weights_in_vram`. A FreeToken row the
    /// adapter put on the card (its command carries `--gpu`) is a resident launch and is counted
    /// here; the row that states `--device cpu`, and every engine that places its weights
    /// outside the resident estimate, are not.
    pub(crate) weights_on_the_card: bool,
    /// The context tokens one KV cache of the launch holds.
    pub(crate) tokens: u64,
    /// How many such caches there are: an engine that replicates its context has one per slot.
    pub(crate) copies: u64,
    /// The cache the launch allocates, `None` when the estimate cannot size it.
    pub(crate) kv: Option<KvSize>,
    /// The vision projector the card holds, as far as its file was weighed.
    pub(crate) projector: ProjectorBytes,
}

impl EstimateInput {
    /// The estimate in the figures a rail shows one by one. `weights_mib` and `total_mib` are
    /// `None` for a launch the estimate says nothing about (a backend whose weights are not on
    /// the card, a launch that keeps part of them in system RAM, weights that were not read);
    /// `projector_mib` is `None` when the card holds a projector whose file was not read, and
    /// `kv_mib` when the cache cannot be sized. `engine_mib` is the allowance only where the
    /// whole estimate applies.
    pub(crate) fn parts(&self) -> EstimateParts {
        let kv_mib = self.kv.map(|size| size.mib(self.tokens, self.copies));
        let judged = self.weights_on_the_card && !self.offloads_weights;
        let weights_mib = judged
            .then_some(self.weights_bytes.filter(|bytes| *bytes > 0))
            .flatten()
            .map(|bytes| bytes / BYTES_PER_MIB);
        let projector_mib = self.projector.mib();
        EstimateParts {
            weights_mib,
            kv_mib,
            projector_mib,
            engine_mib: weights_mib.map_or(0, |_| FIXED_MIB),
            total_mib: match (weights_mib, kv_mib, projector_mib) {
                (Some(weights), Some(kv), Some(projector)) => {
                    Some(weights + FIXED_MIB + kv + projector)
                }
                _ => None,
            },
        }
    }

    /// The whole figure, for the tests that compare estimates by it: [`Self::parts`]' total.
    #[cfg(test)]
    pub(crate) fn total_mib(&self) -> Option<u64> {
        self.parts().total_mib
    }
}

/// The parts of an estimate, in MiB, as [`EstimateInput::parts`] works them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EstimateParts {
    /// The weights on disk, `None` when the estimate says nothing about them.
    pub(crate) weights_mib: Option<u64>,
    /// The KV cache of the context, at the launch's precision, over its slots when each of them
    /// holds the whole of it, beside the fixed recurrent state of a hybrid model's non-caching
    /// layers for every stream of the cache; `None` when the estimate cannot size it.
    pub(crate) kv_mib: Option<u64>,
    /// The vision projector the card holds, `Some(0)` for a launch whose card holds none and
    /// `None` when its file was not read.
    pub(crate) projector_mib: Option<u64>,
    /// The fixed allowance for the CUDA context and the compute buffers.
    pub(crate) engine_mib: u64,
    /// The whole estimate: weights, allowance, cache and projector; `None` when any part of it
    /// is not known.
    pub(crate) total_mib: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::launch::kv_precision::{CacheSide, CacheTypes, StatedCache};
    use crate::launch::kv_shape::KvShape;

    const GIB: u64 = 1_073_741_824;

    /// The f16 cache on the calibration: 16 KiB a token.
    fn f16() -> Option<KvSize> {
        KvSize::of(&StatedCache::default(), &KvShape::CALIBRATION, 1)
    }

    /// The estimate of a llama.cpp launch of `context` tokens over one GiB of weights, at the
    /// calibrated f16 cache.
    fn input(weights_bytes: Option<u64>, context: u64) -> EstimateInput {
        EstimateInput {
            kind: BackendKind::LlamaCpp,
            weights_bytes,
            offloads_weights: false,
            // The engine's answer: llama.cpp and NInfer stand every weight on the card. A test
            // of an engine that does not, and of a launch the row places in system memory, says
            // so where it builds the input (T-09G3).
            weights_on_the_card: true,
            tokens: context,
            copies: 1,
            kv: f16(),
            projector: ProjectorBytes::Absent,
        }
    }

    /// The same launch, 131072 tokens over one GiB, with `key` on the key side and `value` on
    /// the value side (words of llama.cpp's table), over the calibration.
    fn cached(key: &str, value: &str) -> EstimateInput {
        let table = BackendKind::LlamaCpp.spec().kv_types;
        let stated = StatedCache {
            types: Some(CacheTypes {
                key: CacheSide::named(table, key, true).expect("the table names the key type"),
                value: CacheSide::named(table, value, false)
                    .expect("the table names the value type"),
            }),
            table,
            ..StatedCache::default()
        };
        EstimateInput {
            kv: KvSize::of(&stated, &KvShape::CALIBRATION, 1),
            ..input(Some(GIB), 131_072)
        }
    }

    #[test]
    fn vram_estimate_matches_the_former_tui_arithmetic() {
        // 4096 MiB of weights, 65536 tokens of context: 4096 + 2048 + 1024.
        assert_eq!(input(Some(4 * GIB), 65_536).total_mib(), Some(7_168));
        // The measured model: 22.1 GiB of weights at 262144 tokens, 6 GiB above them.
        let ninfer = EstimateInput {
            kind: BackendKind::NInfer,
            ..input(Some(22_630 * BYTES_PER_MIB), 262_144)
        };
        assert_eq!(ninfer.total_mib(), Some(22_630 + 2_048 + 4_096));
        // A model without a context is still the weights and the fixed part.
        assert_eq!(input(Some(GIB), 0).total_mib(), Some(1_024 + 2_048));
        // Weights are counted in whole MiB: a part of one is dropped.
        assert_eq!(input(Some(GIB + 1_000), 0).total_mib(), Some(1_024 + 2_048));
        // No weights, no estimate: a remote model, a missing file, an empty one.
        for weights in [None, Some(0)] {
            assert_eq!(input(weights, 262_144).total_mib(), None);
        }
        // A backend whose weights are not in VRAM has none either.
        // An engine whose weights do not stand on the card: the per-launch answer of its rule
        // says so, and the estimate counts nothing.
        let freetoken = EstimateInput {
            kind: BackendKind::FreeToken,
            weights_on_the_card: false,
            ..input(Some(121 * GIB), 262_144)
        };
        assert_eq!(freetoken.total_mib(), None);
        // Weights that are partly in system RAM: the file's size is not what the card holds.
        for kind in [BackendKind::LlamaCpp, BackendKind::NInfer] {
            let offloading = EstimateInput {
                kind,
                offloads_weights: true,
                ..input(Some(69 * GIB), 131_072)
            };
            assert_eq!(offloading.total_mib(), None, "{kind:?}");
        }
    }

    #[test]
    fn replicated_slots_each_hold_the_whole_context() {
        // 20000 MiB of weights, 4 replicas of a 262144-token cache: 4 x 4096 MiB.
        let four = EstimateInput {
            copies: 4,
            ..input(Some(20_000 * BYTES_PER_MIB), 262_144)
        };
        assert_eq!(four.total_mib(), Some(20_000 + 2_048 + 4 * 4_096));
        // One copy, or none stated, is the plain estimate.
        for copies in [0, 1] {
            let same = EstimateInput {
                copies,
                ..input(Some(20_000 * BYTES_PER_MIB), 262_144)
            };
            assert_eq!(
                same.total_mib(),
                input(Some(20_000 * BYTES_PER_MIB), 262_144).total_mib()
            );
        }
    }

    #[test]
    fn the_cache_of_a_quantised_launch_is_smaller_than_the_f16_one() {
        // The same 131072-token context: 2048 MiB at f16, and what the ggml blocks make of it.
        let f16 = cached("f16", "f16");
        let q8 = cached("q8_0", "q8_0");
        let q4 = cached("q4_0", "q4_0");
        assert_eq!(
            f16.parts().kv_mib,
            Some(2_048),
            "16 KiB a token, as the estimate was"
        );
        assert_eq!(
            q8.parts().kv_mib,
            Some(1_088),
            "34 bytes of 32 values on both sides: 0.53125 of 2048"
        );
        assert_eq!(
            q4.parts().kv_mib,
            Some(576),
            "18 bytes of 32 values on both sides: 0.28125 of 2048"
        );
        assert_eq!(
            q8.total_mib(),
            Some(1_024 + 2_048 + 1_088),
            "the total follows the cache; the weights and the allowance do not move"
        );
        assert_eq!(
            q4.parts().weights_mib,
            f16.parts().weights_mib,
            "the cache precision says nothing about the weights"
        );
    }

    #[test]
    fn one_side_quantised_scales_only_that_side() {
        let key_only = cached("q8_0", "f16");
        let value_only = cached("f16", "q8_0");
        assert_eq!(
            key_only.parts().kv_mib,
            Some(1_568),
            "(34/32 + 2/1) over the f16 pair"
        );
        assert_eq!(
            key_only.parts().kv_mib,
            value_only.parts().kv_mib,
            "K and V apart, in either order: the cache is the sum of its sides"
        );
    }

    #[test]
    fn a_cache_the_estimate_cannot_size_stops_the_whole_figure() {
        // A cache type the engine's table does not name: the cache part has no figure, so neither
        // has the total, and the parts that were read stay read.
        let unknown = EstimateInput {
            kv: None,
            ..input(Some(GIB), 8_192)
        };
        let parts = unknown.parts();
        assert_eq!(parts.kv_mib, None, "never a guess of f16");
        assert_eq!(parts.total_mib, None);
        assert_eq!(parts.weights_mib, Some(1_024));
        assert_eq!(parts.projector_mib, Some(0));
        assert_eq!(parts.engine_mib, 2_048);
    }

    #[test]
    fn a_projector_on_the_card_is_part_of_the_estimate() {
        let base = input(Some(GIB), 8_192);
        let with = EstimateInput {
            projector: ProjectorBytes::Known(1_024 * BYTES_PER_MIB),
            ..base
        };
        assert_eq!(
            base.parts().projector_mib,
            Some(0),
            "a card that holds none"
        );
        assert_eq!(base.parts().total_mib, Some(1_024 + 2_048 + 128));
        assert_eq!(
            with.parts().projector_mib,
            Some(1_024),
            "the file's bytes, in whole MiB"
        );
        assert_eq!(
            with.parts().total_mib,
            Some(1_024 + 2_048 + 128 + 1_024),
            "the total grows by exactly the projector"
        );
    }

    #[test]
    fn an_unweighed_projector_leaves_the_estimate_saying_nothing() {
        // A vision row whose projector file is missing: the rail has no figure to draw, and the
        // fit verdict is `unknown`. The parts that are known stay known.
        let input = EstimateInput {
            projector: ProjectorBytes::Unknown,
            ..input(Some(GIB), 8_192)
        };
        let parts = input.parts();
        assert_eq!(parts.weights_mib, Some(1_024), "the weights were read");
        assert_eq!(
            parts.kv_mib,
            Some(128),
            "the cache is a fact of the context"
        );
        assert_eq!(parts.engine_mib, 2_048);
        assert_eq!(parts.projector_mib, None, "its file was not");
        assert_eq!(
            parts.total_mib, None,
            "and the whole figure is unknown, never a guess"
        );
    }

    #[test]
    fn a_launch_the_estimate_judges_nothing_states_no_projector() {
        // Weights in system RAM: the whole estimate is silent, projector included, and the cache
        // of the context stays a fact of the context.
        let offloading = EstimateInput {
            offloads_weights: true,
            projector: ProjectorBytes::Known(1_024 * BYTES_PER_MIB),
            ..input(Some(GIB), 8_192)
        };
        let parts = offloading.parts();
        assert_eq!(parts.weights_mib, None);
        assert_eq!(parts.total_mib, None);
        assert_eq!(parts.kv_mib, Some(128));
    }
}
