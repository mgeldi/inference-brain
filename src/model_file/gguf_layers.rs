//! The bytes of a model's tensors, **layer by layer**: what a launch that moves layers moves.
//!
//! The estimate sizes a launch from the size of its file on disk, and the fit's rules say where a
//! launch that offloads puts its weights only as "not on the card" (the share the engine moves up
//! is no figure the daemon had). Pricing a placement option — "4 of 48 layers on the GPU", "the
//! MoE experts in system memory", "Auto-Fit, which moves layers until the card fits" — needs the
//! bytes of each layer, and only the file's own tensor-info table holds them.
//!
//! [`WeightLayers::read`] is the builder: the GGUF reader calls it once per read of
//! [`super::gguf::Want::TensorWeights`], `note`ing every tensor whose type and dimensions cost a
//! figure, and the whole answer is `None` — never a part-known sum — for a file whose tensors are
//! not all weighable, whose layer count the metadata states above [`super::MAX_LAYER_DETAIL`], or
//! that states no layer count at all.
//!
//! A tensor's place follows its **name components**: `blk.<n>.*` is layer `n` of the model
//! (`n < block_count`) or one of its draft (MTP) blocks (`n >= block_count`, the spelling of
//! `blk.<n>.nextn.*` R-10 accepts); anything that names no block is a tensor of the whole model —
//! the embeddings, the output, the norms — and the per-layer token-embedding table, which a launch
//! never stands on the card. Inside a layer, `is_expert_tensor` tells the routed experts (which an
//! expert offload moves) from the dense weights (which only a layer offload moves).
//!
//! The bytes of a layer are what its tensors cost, and the file's alignment padding between them
//! is not: [`WeightLayers::accounts_for`] compares the sum with the size the artifact states, and
//! a file whose tensors do not account for it (a split GGUF of which this is one shard, a pack that
//! keeps its experts in another file) has no price for a placement option.

use super::gguf::MAX_LAYER_DETAIL;
use super::gguf_weights::{is_expert_tensor, is_ple_table};

/// The share of an artifact's size the tensor table may fall short of and still be the file's own
/// weights: gguf pads every tensor to `general.alignment` (32 bytes by default), and a file of a
/// thousand tensors is padded by tens of kilobytes. Two percent of the file is far above that and
/// far below the difference a shard of a split model makes.
const TOLERANCE_PERCENT: u64 = 2;

/// The bytes of one layer of the model, by the part of the launch that carries them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayerBytes {
    /// The weights every token runs through: the attention, the shared expert, the norms. A layer
    /// offload moves these with the layer; an expert offload leaves them.
    pub(crate) dense: u64,
    /// The routed experts of the layer, which `--cpu-moe` and `--n-cpu-moe` leave in system memory.
    pub(crate) expert: u64,
}

impl LayerBytes {
    /// The whole layer.
    pub(crate) fn total(&self) -> u64 {
        self.dense.saturating_add(self.expert)
    }

    /// One tensor of the layer: the routed experts when its name names them, the dense weights
    /// when it does not.
    fn add(&mut self, name: &str, bytes: u64) {
        if is_expert_tensor(name) {
            self.expert = self.expert.saturating_add(bytes);
        } else {
            self.dense = self.dense.saturating_add(bytes);
        }
    }
}

/// The bytes of a model's weights, layer by layer, beside the tensors that name no layer and the
/// draft (MTP) blocks that stand above the model's own layer count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WeightLayers {
    /// The layers of the model, in the order their names number them: `layers[n]` is `blk.<n>`.
    layers: Vec<LayerBytes>,
    /// The draft blocks, indexed from the model's last layer: `draft[0]` is `blk.<block_count>`.
    draft: Vec<LayerBytes>,
    /// The tensors that name no block, and the per-layer token-embedding table: the weights of the
    /// model as a whole, which a layer offload leaves on the card and an expert offload never moves.
    shared: LayerBytes,
    /// The tensors added up.
    tensors: u64,
}

impl WeightLayers {
    /// The reader of one file's tensor table, for a model of `block_count` layers. `None` when the
    /// file states no count, or a count too many to keep one row each: a placement option of such
    /// a model has no price, and the page says so.
    pub(crate) fn read(block_count: Option<u64>) -> Option<Self> {
        let layers = block_count?;
        (layers <= MAX_LAYER_DETAIL).then_some(())?;
        let count = usize::try_from(layers).ok()?;
        Some(Self {
            layers: vec![LayerBytes::default(); count],
            draft: Vec::new(),
            shared: LayerBytes::default(),
            tensors: 0,
        })
    }

    /// One tensor of the file: to its layer when its name numbers one below the model's count, to
    /// the draft blocks when it numbers one at or above it, and to the model as a whole when it
    /// names no block at all.
    pub(crate) fn note(&mut self, name: &str, bytes: u64) {
        self.tensors = self.tensors.saturating_add(1);
        if is_ple_table(name) {
            self.shared.add(name, bytes);
            return;
        }
        let Some(block) = block_of(name) else {
            self.shared.add(name, bytes);
            return;
        };
        if block < self.layers.len() {
            // The layer's own weights, dense and routed.
            self.layers[block].add(name, bytes);
            return;
        }
        let index = block - self.layers.len();
        if index >= usize::try_from(MAX_LAYER_DETAIL).unwrap_or(usize::MAX) {
            // A draft block far above the model: nothing in the launch's placement moves it, so it
            // joins the weights of the whole.
            self.shared.add(name, bytes);
            return;
        }
        while self.draft.len() <= index {
            self.draft.push(LayerBytes::default());
        }
        self.draft[index].add(name, bytes);
    }

    /// The whole file's weights: every layer, the draft blocks and the tensors that name none.
    pub(crate) fn total(&self) -> u64 {
        self.parts().saturating_add(self.shared.total())
    }

    /// The bytes of the layers and draft blocks, added up.
    fn parts(&self) -> u64 {
        self.layers
            .iter()
            .chain(self.draft.iter())
            .fold(0_u64, |sum, layer| sum.saturating_add(layer.total()))
    }

    /// The routed experts of every layer of the model: what `--cpu-moe` leaves in system memory.
    pub(crate) fn experts(&self) -> u64 {
        self.layers
            .iter()
            .fold(0_u64, |sum, layer| sum.saturating_add(layer.expert))
    }

    /// The layers of the model, counted.
    pub(crate) fn layers(&self) -> u64 {
        u64::try_from(self.layers.len()).unwrap_or(u64::MAX)
    }

    /// The bytes of the model's layers in the half-open range `from .. to`, clamped to the file:
    /// what a launch that keeps the last `n` layers on the card moves into system memory.
    pub(crate) fn moved(&self, from: u64, to: u64) -> u64 {
        let last = self
            .layers
            .len()
            .min(usize::try_from(to).unwrap_or(usize::MAX));
        let first = usize::try_from(from).unwrap_or(usize::MAX).min(last);
        self.layers[first..last]
            .iter()
            .fold(0_u64, |sum, layer| sum.saturating_add(layer.total()))
    }

    /// The experts of the model's layers in the half-open range `from .. to`: what `--n-cpu-moe`
    /// leaves in system memory for the first `n` layers.
    pub(crate) fn moved_experts(&self, from: u64, to: u64) -> u64 {
        let last = self
            .layers
            .len()
            .min(usize::try_from(to).unwrap_or(usize::MAX));
        let first = usize::try_from(from).unwrap_or(usize::MAX).min(last);
        self.layers[first..last]
            .iter()
            .fold(0_u64, |sum, layer| sum.saturating_add(layer.expert))
    }

    /// The bytes of the draft (MTP) blocks a launch that drafts `depth` tokens loads: one block a
    /// drafted token, and no block the file does not hold.
    pub(crate) fn draft_used(&self, depth: u64) -> u64 {
        let last = self
            .draft
            .len()
            .min(usize::try_from(depth).unwrap_or(usize::MAX));
        self.draft[..last]
            .iter()
            .fold(0_u64, |sum, layer| sum.saturating_add(layer.total()))
    }

    /// Whether these tensors are the weights of a file of `file_bytes`: the sum of the tensors is
    /// the file, within its alignment padding. A split artifact read shard by shard, a pack that
    /// keeps its experts in a file of its own, and a file the reader counted twice are not, and
    /// price no placement option.
    pub(crate) fn accounts_for(&self, file_bytes: u64) -> bool {
        let total = self.total();
        if total == 0 || file_bytes < total {
            return false;
        }
        let slack = file_bytes - total;
        slack <= file_bytes / TOLERANCE_PERCENT
    }
}

/// The block a tensor's name numbers: `blk.<n>.*` is `n`, anything else is none. The name's own
/// components decide, the way `is_expert_tensor` reads them.
fn block_of(name: &str) -> Option<usize> {
    let mut parts = name.split('.');
    if parts.next() != Some("blk") {
        return None;
    }
    let block = parts.next()?.parse::<u64>().ok()?;
    usize::try_from(block).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of four layers, 1 MiB of dense weight and 2 MiB of experts in each, two MiB of
    /// embeddings, and one draft block of a MiB.
    fn model() -> WeightLayers {
        let mut layers = WeightLayers::read(Some(4)).expect("a file that states its layers");
        layers.note("token_embd.weight", 1_048_576);
        layers.note("output.weight", 1_048_576);
        for layer in 0..4 {
            layers.note(&format!("blk.{layer}.attn_q.weight"), 1_048_576);
            layers.note(&format!("blk.{layer}.ffn_gate_exps.weight"), 2_097_152);
        }
        layers.note("blk.4.nextn.eh_proj.weight", 1_048_576);
        layers
    }

    #[test]
    fn a_tensor_lands_in_the_layer_its_name_numbers() {
        let layers = model();
        assert_eq!(layers.layers(), 4);
        assert_eq!(layers.total(), 4 * 3_145_728 + 2_097_152 + 1_048_576);
        assert_eq!(layers.experts(), 4 * 2_097_152);
        assert_eq!(
            layers.draft_used(4),
            1_048_576,
            "the head sits above the model"
        );
        assert_eq!(
            layers.moved(0, 2),
            2 * 3_145_728,
            "two layers, dense and routed"
        );
        assert_eq!(layers.moved_experts(0, 2), 2 * 2_097_152);
    }

    #[test]
    fn the_head_is_paid_for_as_many_blocks_as_the_file_holds() {
        let layers = model();
        assert_eq!(layers.draft_used(0), 0);
        assert_eq!(layers.draft_used(1), 1_048_576);
        assert_eq!(layers.draft_used(8), 1_048_576, "the file holds one block");
    }

    #[test]
    fn a_file_that_states_no_layers_prices_nothing() {
        assert!(WeightLayers::read(None).is_none());
        let over = MAX_LAYER_DETAIL + 1;
        assert!(WeightLayers::read(Some(over)).is_none());
    }

    #[test]
    fn a_shard_of_a_split_model_does_not_account_for_its_file() {
        let layers = model();
        let whole = layers.total();
        assert!(layers.accounts_for(whole + whole / 100));
        assert!(
            !layers.accounts_for(whole * 4),
            "three shards the reader did not open"
        );
        assert!(
            !layers.accounts_for(whole - 1),
            "a file smaller than its tensors"
        );
    }
}
