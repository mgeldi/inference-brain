//! The bytes of a model's weights, split the way the Strata engines place them: the dense part,
//! the routed experts and the per-layer token-embedding table.
//!
//! A GGUF names every tensor, its shape, its quantisation type and its offset. That is enough to
//! weigh the parts of a model without opening a byte of its data: the bytes of one tensor are
//! `values / block × bytes_of_block`, whole numbers, and the values of a tensor are the product
//! of its dimensions. This module owns the two facts that arithmetic needs — what one block of a
//! quantisation type costs, and which tensor names belong to the experts of a mixture-of-experts
//! model — and `model_file::gguf` walks the tensor-info table with them.
//!
//! **The cost of a type** is the GGUF format's own table of the ggml quantisation types
//! (`GGML_QUANT_SIZES` in the format's `gguf-py/gguf/constants.py`, which mirrors the block
//! structs of ggml's `ggml-quants.h`): the type's id, the values one block holds, and the bytes
//! one block costs. `QK_K` is 256. The table is checked against `GGML_QUANT_SIZES` of the two
//! llama.cpp TurboQuant checkouts the workstation builds from (`059232e20` and `fca3093c9`, both of
//! which list the types 41, 42, 45 and 46 beside the older ones). A type the table does not name
//! costs nothing here: the answer is no figure, never a guess, and the row that loads such a file
//! is **not judged** (it is not read as a dense file either: `fit::pack` answers `unknown`).
//!
//! **Which tensors are experts** is the format's naming of the model tensors: a routed expert
//! matrix is `blk.<n>.ffn_gate_exps`, `ffn_up_exps`, `ffn_down_exps`, `ffn_gate_up_exps`,
//! `ffn_norm_exps`, and the chunked form `ffn_gate_chexps`, `ffn_up_chexps`, `ffn_down_chexps`;
//! the last component of such a name ends in `_exps` or `_chexps`. `ffn_gate_shexp` and its kin
//! are the **shared** expert, which every token runs through and no engine caches: dense, as are
//! the router (`ffn_gate_inp`), the attention, the embeddings and the norms. The name's remaining
//! components (`blk.<n>`, `weight`) never match.
//!
//! **The per-layer token-embedding table** is the third part. A model with per-layer embeddings
//! (PLE) ships one table, `per_layer_token_embd.weight`, of one row per vocabulary entry; the
//! Strata engine never puts it on the card. Its own help (`strata --help`, 0.1.55):
//!
//! > `--ple-io direct|mmap|ram  n-gram table reads (plan v0.3 P2). direct (default): unbuffered SSD
//! > reads, the table never enters RAM or the file cache; mmap: A/B arm; ram: the whole table
//! > locked in RAM at start`
//!
//! So the table is counted where the row's `--ple-io` puts it (`fit::pack`), and never in the
//! dense part. The tensors beside it (`per_layer_model_proj`, `per_layer_proj_norm`, and the
//! per-block `inp_gate`/`proj`/`post_norm`) are small and dense.
//!
//! A leaf of the file formats: it names no other module of the crate.

/// One row of the format's table: `(type id, values of one block, bytes of one block)`.
///
/// The ids are the ggml numbering the GGUF tensor-info table writes, and the sizes are the
/// format's `GGML_QUANT_SIZES`: F32 (1, 4), F16 (1, 2), Q4_0 (32, 18), Q4_1 (32, 20),
/// Q5_0 (32, 22), Q5_1 (32, 24), Q8_0 (32, 34), Q8_1 (32, 40), Q2_K (256, 84),
/// Q3_K (256, 110), Q4_K (256, 144), Q5_K (256, 176), Q6_K (256, 210), Q8_K (256, 292),
/// IQ2_XXS (256, 66), IQ2_XS (256, 74), IQ3_XXS (256, 98), IQ1_S (256, 50), IQ4_NL (32, 18),
/// IQ3_S (256, 110), IQ2_S (256, 82), IQ4_XS (256, 136: `2 + 2 + QK_K / 2 + QK_K / 64`),
/// I8 (1, 1), I16 (1, 2), I32 (1, 4), I64 (1, 8), F64 (1, 8), IQ1_M (256, 56), BF16 (1, 2),
/// TQ1_0 (256, 54), TQ2_0 (256, 66), MXFP4 (32, 17), NVFP4 (64, 36), Q1_0 (128, 18), Q2_0 (64,
/// 18: a half-float delta and 64 two-bit codes), TQ3_1S (32, 16), TQ4_1S (32, 20).
#[rustfmt::skip]
const QUANT_SIZES: &[(u32, u64, u64)] = &[
    (0, 1, 4),     // F32
    (1, 1, 2),     // F16
    (2, 32, 18),   // Q4_0
    (3, 32, 20),   // Q4_1
    (6, 32, 22),   // Q5_0
    (7, 32, 24),   // Q5_1
    (8, 32, 34),   // Q8_0
    (9, 32, 40),   // Q8_1
    (10, 256, 84), // Q2_K
    (11, 256, 110), // Q3_K
    (12, 256, 144), // Q4_K
    (13, 256, 176), // Q5_K
    (14, 256, 210), // Q6_K
    (15, 256, 292), // Q8_K
    (16, 256, 66),  // IQ2_XXS
    (17, 256, 74),  // IQ2_XS
    (18, 256, 98),  // IQ3_XXS
    (19, 256, 50),  // IQ1_S
    (20, 32, 18),   // IQ4_NL
    (21, 256, 110), // IQ3_S
    (22, 256, 82),   // IQ2_S
    (23, 256, 136),  // IQ4_XS
    (24, 1, 1),      // I8
    (25, 1, 2),      // I16
    (26, 1, 4),      // I32
    (27, 1, 8),      // I64
    (28, 1, 8),      // F64
    (29, 256, 56),   // IQ1_M
    (30, 1, 2),      // BF16
    (34, 256, 54),   // TQ1_0
    (35, 256, 66),   // TQ2_0
    (39, 32, 17),    // MXFP4
    (40, 64, 36),    // NVFP4
    (41, 128, 18),   // Q1_0
    (42, 64, 18),    // Q2_0
    (45, 32, 16),    // TQ3_1S
    (46, 32, 20),    // TQ4_1S
];

/// The values one block of `type_id` holds and the bytes that block costs, `None` for a type the
/// format's table leaves out here.
fn block_of(type_id: u32) -> Option<(u64, u64)> {
    QUANT_SIZES
        .iter()
        .find(|(id, _, _)| *id == type_id)
        .map(|&(_, values, bytes)| (values, bytes))
}

/// The bytes of one tensor of `dims` and `type_id`: `None` when no figure says them — a type the
/// table does not name, a tensor that states no dimension, a dimension of zero, a **first**
/// dimension (the contiguous row of ggml's layout) that is not a whole number of blocks of its
/// type, or a product that does not fit.
///
/// ggml sizes a tensor row by row: `ggml_row_size(type, ne[0])` is `ne[0] / block × bytes` of the
/// type, and is a figure only for a row that is a whole number of blocks — the shape gguf-py
/// refuses for a quantised tensor (`quant_shape_to_byte_shape`). The tensor's bytes are that row
/// over its other dimensions.
pub(crate) fn tensor_bytes(dims: &[u64], type_id: u32) -> Option<u64> {
    let (block, bytes) = block_of(type_id)?;
    let (row, rest) = dims.split_first()?;
    if *row == 0 || row % block != 0 {
        return None;
    }
    let mut total = row.checked_div(block)?.checked_mul(bytes)?;
    for dim in rest {
        total = total.checked_mul(*dim)?;
    }
    (total > 0).then_some(total)
}

/// Is `name` one of the routed experts of a mixture-of-experts model? The test is the tensor's
/// own **name components**, dot-separated: `blk.5.ffn_gate_exps.weight` has the component
/// `ffn_gate_exps`, which ends in `exps` behind a name of its own. The shared expert
/// (`ffn_gate_shexp`) ends in `shexp` and is dense; so is everything the model runs for every
/// token.
pub(crate) fn is_expert_tensor(name: &str) -> bool {
    let suffix = "exps";
    name.split('.')
        .any(|part| part.len() > suffix.len() + 1 && part.ends_with(suffix))
}

/// Is `name` the per-layer token-embedding table (PLE), which Strata reads from the file by
/// `--ple-io` and never places on the card? Its **name components** only: `per_layer_token_embd`
/// as a component of its own, so `per_layer_model_proj` and the per-block gates do not match.
pub(crate) fn is_ple_table(name: &str) -> bool {
    name.split('.').any(|part| part == "per_layer_token_embd")
}

/// The bytes of a model's weights, placed where the Strata engines place them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WeightBytes {
    /// Whether the entry metadata identifies the Qwen4 35B-A3B model geometry and tokenizer.
    pub(crate) qwen4_35b: bool,
    /// The part every token runs through: the attention, the embeddings, the norms, the router
    /// and the shared expert. The card holds this.
    pub(crate) dense_bytes: u64,
    /// The routed experts. A GPU expert cache holds a share of them and system memory the rest.
    pub(crate) expert_bytes: u64,
    /// The per-layer token-embedding table (`per_layer_token_embd.weight`): read from the SSD,
    /// mapped, or locked in RAM as the row's `--ple-io` says, and on the card in no case.
    pub(crate) table_bytes: u64,
    /// The tensors added up. A file of none has no weights to place.
    pub(crate) tensors: u64,
}

impl WeightBytes {
    /// One tensor of the model: its bytes to the experts when its name names a routed expert, to
    /// the table when it is the per-layer token-embedding table, to the dense part for every
    /// other tensor.
    pub(crate) fn add(&mut self, name: &str, bytes: u64) {
        let part = if is_expert_tensor(name) {
            &mut self.expert_bytes
        } else if is_ple_table(name) {
            &mut self.table_bytes
        } else {
            &mut self.dense_bytes
        };
        *part = part.saturating_add(bytes);
        self.tensors = self.tensors.saturating_add(1);
    }

    /// The same weights of `shards`, summed: a split GGUF holds its tensors in every shard, and
    /// each shard's table is read once. `None` when the parts do not add up in a `u64`.
    pub(crate) fn sum(shards: &[Self]) -> Option<Self> {
        shards.iter().try_fold(Self::default(), |total, shard| {
            Some(Self {
                qwen4_35b: total.qwen4_35b || shard.qwen4_35b,
                dense_bytes: total.dense_bytes.checked_add(shard.dense_bytes)?,
                expert_bytes: total.expert_bytes.checked_add(shard.expert_bytes)?,
                table_bytes: total.table_bytes.checked_add(shard.table_bytes)?,
                tensors: total.tensors.checked_add(shard.tensors)?,
            })
        })
    }

    /// All the weights of the model: dense, experts and table added up.
    pub(crate) fn total(&self) -> u64 {
        self.dense_bytes
            .saturating_add(self.expert_bytes)
            .saturating_add(self.table_bytes)
    }

    /// Whether these weights are the whole model's, given the expert count its metadata states
    /// (`<arch>.expert_count`): a file that says it has experts and holds no routed-expert tensor
    /// keeps them somewhere the daemon did not look (a ready-made pack's own `experts.bin`), and
    /// its dense part alone is not a model to place. A file that states no count, or states
    /// none, is judged by its tensors.
    pub(crate) fn holds_the_experts_of(&self, expert_count: Option<u64>) -> bool {
        expert_count.is_none_or(|count| count == 0 || self.expert_bytes > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The type ids of the table, for a test that reads one row each.
    const F16: u32 = 1;
    const Q4_0: u32 = 2;
    const Q8_0: u32 = 8;
    const Q4_K: u32 = 12;
    const IQ2_S: u32 = 22;
    const IQ4_XS: u32 = 23;
    const Q1_0: u32 = 41;
    const Q2_0: u32 = 42;
    const TQ3_1S: u32 = 45;
    const TQ4_1S: u32 = 46;

    #[test]
    fn a_tensor_is_its_values_over_the_block_of_its_type() {
        // 4096 × 4096 values of F16: two bytes a value.
        assert_eq!(tensor_bytes(&[4_096, 4_096], F16), Some(4_096 * 4_096 * 2));
        // The same shape at Q4_0: 18 bytes of 32 values, a whole 128 of them.
        assert_eq!(
            tensor_bytes(&[4_096, 4_096], Q4_0),
            Some(4_096 * 4_096 / 32 * 18)
        );
        // Q8_0 of the same, and a K-quant over its 256.
        assert_eq!(
            tensor_bytes(&[4_096, 4_096], Q8_0),
            Some(4_096 * 4_096 / 32 * 34)
        );
        assert_eq!(
            tensor_bytes(&[4_096, 4_096], Q4_K),
            Some(4_096 * 4_096 / 256 * 144)
        );
        // A three-dimensional expert tensor: the experts are values like any other.
        assert_eq!(
            tensor_bytes(&[1_024, 2_048, 64], IQ2_S),
            Some(1_024 * 2_048 * 64 / 256 * 82)
        );
    }

    #[test]
    fn the_types_real_packs_use_are_in_the_table_with_ggml_block_sizes() {
        // `GGML_QUANT_SIZES` of the TurboQuant checkouts: Q1_0 (128, 2 + 16), Q2_0 (64, 2 + 16),
        // TQ3_1S (32, 2 + 2 + 12), TQ4_1S (32, 2 + 2 + 16), IQ4_XS (256, 2 + 2 + 128 + 4).
        // A [4096, 64] tensor is 64 rows of 4096 values.
        assert_eq!(
            tensor_bytes(&[4_096, 64], Q1_0),
            Some(4_096 / 128 * 18 * 64)
        );
        assert_eq!(tensor_bytes(&[4_096, 64], Q2_0), Some(4_096 / 64 * 18 * 64));
        assert_eq!(
            tensor_bytes(&[4_096, 64], TQ3_1S),
            Some(4_096 / 32 * 16 * 64)
        );
        assert_eq!(
            tensor_bytes(&[4_096, 64], TQ4_1S),
            Some(4_096 / 32 * 20 * 64)
        );
        assert_eq!(
            tensor_bytes(&[4_096, 64], IQ4_XS),
            Some(4_096 / 256 * 136 * 64),
            "136 bytes a block, not 138"
        );
        // A Q2_0 expert tensor of three dimensions (the shape of a real `ffn_down_exps`): 512
        // experts of 2048 rows of 512 values.
        assert_eq!(
            tensor_bytes(&[512, 2_048, 512], Q2_0),
            Some(512 / 64 * 18 * 2_048 * 512)
        );
    }

    #[test]
    fn a_cost_the_table_does_not_name_states_no_figure() {
        // A type id the format's table has no row for here, and one it names with no size.
        for type_id in [4, 5, 31, 100, u32::MAX] {
            assert_eq!(tensor_bytes(&[4_096, 4_096], type_id), None, "{type_id}");
        }
    }

    #[test]
    fn a_row_that_is_not_a_whole_number_of_blocks_states_no_figure() {
        // ggml sizes a tensor by its contiguous row: `ne[0] / block × bytes` of the type, and
        // gguf-py refuses a row that is not a whole number of blocks. 4097 rows of 4096 at Q4_0
        // is such a shape, and 130 values at a 256-block type is one row of it.
        assert_eq!(tensor_bytes(&[4_097, 4_096], Q4_0), None);
        assert_eq!(tensor_bytes(&[130], Q4_K), None);
        // A whole number of blocks is the row over the rest of the shape.
        assert_eq!(
            tensor_bytes(&[4_096, 4_096], IQ2_S),
            Some(4_096 / 256 * 82 * 4_096),
            "256 values a block, 82 bytes a block, over 4096 rows"
        );
        assert_eq!(
            tensor_bytes(&[4_096, 4_096], Q4_0),
            Some(4_096 * 4_096 / 32 * 18)
        );
        // A one-dimensional tensor (a norm's vector) is weighable at a type of one value a block.
        assert_eq!(tensor_bytes(&[4_096], F16), Some(8_192));
        assert_eq!(tensor_bytes(&[4_096], Q4_K), Some(4_096 / 256 * 144));
        // No dimension, and a dimension of zero: no shape, so no figure.
        assert_eq!(tensor_bytes(&[], F16), None);
        assert_eq!(tensor_bytes(&[0, 4_096], F16), None);
        assert_eq!(tensor_bytes(&[4_096, 0], F16), None);
        // A product that does not fit is no figure either.
        assert_eq!(tensor_bytes(&[u64::MAX, u64::MAX], F16), None);
    }

    #[test]
    fn the_routed_experts_are_exps_and_the_shared_one_is_not() {
        for name in [
            "blk.0.ffn_gate_exps.weight",
            "blk.12.ffn_up_exps.weight",
            "blk.12.ffn_down_exps.weight",
            "blk.3.ffn_gate_up_exps.weight",
            "blk.3.ffn_norm_exps.weight",
            "blk.7.ffn_gate_chexps.weight",
            "blk.7.ffn_down_chexps.weight",
            "v.blk.2.ffn_up_exps.weight",
        ] {
            assert!(is_expert_tensor(name), "{name}");
        }
        for name in [
            "blk.0.ffn_gate.weight",
            "blk.0.ffn_up_shexp.weight",
            "blk.0.ffn_down_shexp.weight",
            "blk.0.ffn_gate_inp.weight",
            "blk.0.attn_q.weight",
            "blk.0.attn_norm.weight",
            "token_embd.weight",
            "output.weight",
            "blk.0.nextn.predict.weight",
            "exp_probs_b.bias",
            "ffn",
        ] {
            assert!(!is_expert_tensor(name), "{name}");
        }
    }

    #[test]
    fn the_split_of_a_mixture_is_the_two_parts_and_their_sum() {
        let expert = tensor_bytes(&[1_024, 2_048, 8], Q4_K).expect("weighable");
        let dense = tensor_bytes(&[4_096, 4_096], Q4_K).expect("weighable");
        let shards = [
            WeightBytes {
                dense_bytes: dense,
                expert_bytes: 3 * expert,
                table_bytes: 0,
                qwen4_35b: false,
                tensors: 4,
            },
            WeightBytes {
                dense_bytes: 0,
                expert_bytes: expert,
                table_bytes: 0,
                qwen4_35b: false,
                tensors: 1,
            },
        ];
        let all = WeightBytes::sum(&shards).expect("the shards add up");
        assert_eq!(all.table_bytes, 0, "a model with no table has none");
        assert_eq!(all.expert_bytes, 4 * expert);
        assert_eq!(all.dense_bytes, dense);
        assert_eq!(all.tensors, 5);
        assert_eq!(
            all.dense_bytes + all.expert_bytes,
            dense + 4 * expert,
            "the two parts are the whole of the weights"
        );
    }

    #[test]
    fn the_per_layer_token_embedding_table_is_a_part_of_its_own() {
        // Strata reads this table by `--ple-io`; it is never on the card. Only the table's own
        // tensor is the table: the projection and the per-block gates beside it are dense.
        assert!(is_ple_table("per_layer_token_embd.weight"));
        for name in [
            "per_layer_model_proj.weight",
            "per_layer_proj_norm.weight",
            "blk.3.inp_gate.weight",
            "blk.3.post_norm.weight",
            "token_embd.weight",
            "blk.0.ffn_gate_exps.weight",
        ] {
            assert!(!is_ple_table(name), "{name}");
        }
        let mut weights = WeightBytes::default();
        weights.add("token_embd.weight", 10);
        weights.add("per_layer_token_embd.weight", 1_000);
        weights.add("blk.0.ffn_down_exps.weight", 100);
        weights.add("per_layer_model_proj.weight", 1);
        assert_eq!(weights.dense_bytes, 11, "the projection is dense");
        assert_eq!(weights.expert_bytes, 100);
        assert_eq!(weights.table_bytes, 1_000, "the table is its own part");
        assert_eq!(weights.tensors, 4);
        let two = WeightBytes::sum(&[weights, weights]).expect("adds up");
        assert_eq!(two.table_bytes, 2_000, "a split file's table is summed");
    }

    #[test]
    fn a_file_that_states_experts_and_holds_none_is_not_the_whole_model() {
        let dense_only = WeightBytes {
            dense_bytes: 5,
            tensors: 1,
            ..WeightBytes::default()
        };
        let mixture = WeightBytes {
            expert_bytes: 9,
            ..dense_only
        };
        // `<arch>.expert_count` 512 and no `_exps` tensor: the experts are in another file.
        assert!(!dense_only.holds_the_experts_of(Some(512)));
        assert!(mixture.holds_the_experts_of(Some(512)));
        // A dense model, and a file that states no count, are judged by their tensors.
        assert!(dense_only.holds_the_experts_of(Some(0)));
        assert!(dense_only.holds_the_experts_of(None));
    }
}
