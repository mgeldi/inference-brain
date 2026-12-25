//! The GGUF metadata of a model file, read no further than the caller asked.
//!
//! `read` is the entry for a caller holding a path; `read_from` is the same parser over any
//! `BufRead`, for a test that counts what the reader pulls; `read_counted` is `read` with the
//! number of bytes it pulled out of the file beside the metadata, which is the proof that a
//! multi-gigabyte artifact costs its metadata and nothing else. All three walk the header and the
//! key/value table **incrementally** through a `BufReader` and stop there: the tensor-info table
//! is read only for a caller that asks (`Want::TensorNames` for its names, `Want::TensorWeights`
//! for its names and the bytes of each tensor), and the tensor data is never opened at all.
//!
//! `named_gguf` is the test of a **name**, for a caller that counts model files and opens none of
//! them: `launcher::plan::file_facts` asks it before it reads, and `desktop::scan` uses it as the
//! whole of its count of a folder that belongs to another program.
//!
//! The file is not trusted. Every length it states is checked against a hard cap **before** it
//! sizes an allocation, a read buffer or a loop, and over a cap the answer is a typed
//! `GgufError`: never a panic, never an out-of-range slice.
//!
//! `context_probe` reads the context length and the attention dimensions for its estimate;
//! `launch::file_rules` reads the head size (R-02) and the MTP head (R-10); the fit of a
//! Strata-family `/models` row weighs the model's dense part and its routed experts
//! (`supervisor::kv_shapes` over `Want::TensorWeights`, and `model_file::gguf_weights` for what
//! one tensor costs); and the total parameters of a `/models` row (`general.size_label`,
//! `general.parameter_count` and the elements of the tensor table, which `model_file::parameters`
//! weighs against each other). A field the file does not state stays `None`, and `None` means
//! **unknown**: a rule that needs it says nothing.
//!
//! Two kinds of field. The five the context probe has always read are **strict**: a value that
//! is not an integer (or is negative) is an error, as it was before the reader moved here, so the
//! probe sees exactly what it always saw. The fields added for the file rules (the head counts,
//! which converters write once or **per layer** as an array, the MTP key, and the facts the
//! memory estimate sizes the KV cache from: the sliding window and which layers use it, the
//! latent rank of an MLA model, the interval with which a hybrid-attention model's layers attend
//! and the dimensions of the recurrent state the layers between them hold, the rope scaling's
//! original context) are **lenient**: a value of
//! a shape the reader does not know is stepped over and the field stays unknown, so a file the
//! probe could read before is never refused because of a key only the rules read.
//!
//! The chat template (`tokenizer.chat_template`) is a string of its own kind: **bounded**. A
//! template of at most [`MAX_TEMPLATE_BYTES`] that is text is kept; a longer one is stepped over
//! whole, so that one field never costs more than the bound in heap. It answers two questions —
//! [`GgufFacts::thinks`], whether the template asks the model to reason before it answers, and
//! [`GgufFacts::reads_images`], whether it names an image part — and a template that cannot be read
//! answers both with **unknown**, never with "does not think" or "does not read images".
//!
//! A per-layer array is stepped over **as it is read**, folded into the one number the rules ask
//! of it (`LayerCounts`): its elements never sit in memory, so the array cap bounds the bytes the
//! reader walks and not the heap it holds. Two arrays are also kept layer by layer, because the
//! cache of a sliding-window model cannot be told apart from them folded: the key/value heads of
//! each layer and the flag of each layer that slides. Only an array of at most
//! [`MAX_LAYER_DETAIL`] layers is kept so; a longer one is folded alone, and the cache is then
//! sized from the folded figures where they suffice.
//!
//! The type numbers are the GGUF format's (`UINT8` … `FLOAT64`), the layout v2 and v3 (a
//! tensor dimension is 64-bit in both: ggml's `gguf.cpp` reads an `int64_t` for every version it
//! accepts and refuses v1, the only version with 32-bit dimensions).

use crate::file_memo::FileMemo;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};

use super::gguf_layers::WeightLayers;
use super::gguf_weights::{self, WeightBytes};

/// The most bytes the header, the key/value table and the tensor-info names may take.
const MAX_METADATA_BYTES: u64 = 128 * 1024 * 1024;
/// The most bytes one string field of the file may state.
const MAX_STRING_BYTES: u64 = 16 * 1024 * 1024;
/// The most elements one array field may state.
pub(crate) const MAX_ARRAY_ELEMENTS: u64 = 16 * 1024 * 1024;
/// The most layers a per-layer array may state and still be kept layer by layer
/// ([`GgufFacts::head_count_kv_layers`], [`GgufFacts::sliding_layers`]). A model has well under a
/// hundred; the bound is what a file cannot make a reader hold more than.
pub(crate) const MAX_LAYER_DETAIL: u64 = 1024;
/// The most bytes of chat template the reader keeps. Its template is searched for two words and
/// kept by no caller, so one longer than this is stepped over whole and the model's thinking stays
/// **unknown** — never "does not think", which a file that was not read cannot state.
pub(crate) const MAX_TEMPLATE_BYTES: u64 = 256 * 1024;
/// The most bytes of `general.size_label` the reader keeps ("512x56B" is 7). A longer one is not a
/// size class and is stepped over whole.
pub(crate) const MAX_LABEL_BYTES: u64 = 64;
/// The most bytes of `general.name` the reader keeps: a model's name, never a paragraph.
pub(crate) const MAX_NAME_BYTES: u64 = 128;
/// The most `general.base_model.<n>` entries of each kind the reader keeps: a fine-tune names its
/// base model or a few, never a list.
pub(crate) const MAX_BASE_MODELS: usize = 8;
/// The block a model that thinks reasons in, as the template of one writes it.
const THINK_BLOCK: &str = "<think>";
/// The switch a template tests for the same, which a request sets: the words a converter's template
/// carries for a model that can think.
const THINK_SWITCH: &str = "enable_thinking";
/// The same two in the harmony format (gpt-oss), which has no `<think>`: the channel the model
/// reasons in before its answer, and the level a request sets.
const HARMONY_BLOCK: &str = "<|channel|>analysis";
const HARMONY_SWITCH: &str = "reasoning_effort";
/// The words of a chat template that name an image: the part a message carries (`'image'`,
/// `"image"`, `image_url`) and the token that stands for one in the prompt (`<image>`, `<|image`,
/// `[IMG]`, `<start_of_image>`, `<|vision_start|>`). A text-only template names none of them.
const IMAGE_WORDS: [&str; 8] = [
    "'image'",
    "\"image\"",
    "image_url",
    "<image>",
    "<|image",
    "[IMG]",
    "<start_of_image>",
    "<|vision_start|>",
];
/// The most tensors a header may state.
pub(crate) const MAX_TENSORS: u64 = 1024 * 1024;
/// The most dimensions one tensor-info record may state (ggml's own maximum is 4). A `usize`,
/// because the limit is the length of the row a record's dimensions are read into; a file's own
/// count is stated as the `u64` the format gives it.
const MAX_TENSOR_DIMS: usize = 8;
/// The block a value the reader does not use is stepped over in.
const CHUNK: usize = 64 * 1024;

// The GGUF type numbers.
const UINT8: u32 = 0;
const INT8: u32 = 1;
const UINT16: u32 = 2;
const INT16: u32 = 3;
const UINT32: u32 = 4;
const INT32: u32 = 5;
const FLOAT32: u32 = 6;
const BOOL: u32 = 7;
const STRING: u32 = 8;
const ARRAY: u32 = 9;
const UINT64: u32 = 10;
const INT64: u32 = 11;
const FLOAT64: u32 = 12;

/// How far the reader goes; the further read is the greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Want {
    /// The header and the key/value table, and no further.
    Metadata,
    /// The key/value table and the names in the tensor-info table.
    TensorNames,
    /// The tensor-info table read whole: its names, and the bytes of every tensor added up by
    /// where the Strata engines place them ([`WeightBytes`]). The tensor **data** stays closed.
    TensorWeights,
}

/// Why a GGUF file could not be read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GgufError {
    #[error("not a GGUF file")]
    NotGguf,
    #[error("unsupported GGUF version: {0}")]
    UnsupportedVersion(u32),
    #[error("GGUF offset overflow")]
    OffsetOverflow,
    #[error("unexpected EOF while reading GGUF metadata")]
    UnexpectedEof,
    #[error("GGUF string too large")]
    StringTooLarge,
    #[error("GGUF string was not utf-8: {0}")]
    NotUtf8(#[source] std::string::FromUtf8Error),
    #[error("metadata integer field has unsupported type {0}")]
    UnsupportedIntegerType(u32),
    #[error("metadata integer field is negative: {0}")]
    NegativeInteger(i64),
    #[error("unsupported GGUF metadata type: {0}")]
    UnsupportedMetadataType(u32),
    #[error("GGUF metadata is larger than {limit} bytes")]
    MetadataTooLarge { limit: u64 },
    #[error("GGUF array states {count} elements, more than {limit}")]
    ArrayTooLarge { count: u64, limit: u64 },
    #[error("GGUF header states {count} tensors, more than {limit}")]
    TensorCountTooLarge { count: u64, limit: u64 },
    #[error("GGUF tensor states {count} dimensions, more than {limit}")]
    TensorDimsTooLarge { count: u64, limit: usize },
    #[error("open {}: {source}", .path.display())]
    Open {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("read GGUF metadata: {0}")]
    Read(#[source] std::io::Error),
}

/// An integer the file states for the layers of the model: once, for all of them, or per layer
/// as an array (a hybrid or sliding-window model writes its head counts that way).
///
/// Only what the consumers ask of it is kept, as one of two states: `Shared` when every layer that
/// has attention states the same number, `Varies` when the entries state more than one number, or
/// none of them states one — then no single number describes the model, and a rule that needs one
/// must say nothing. A per-layer array is **folded while its elements are read**: the reader holds
/// the running answer, never the elements, so the 16 Mi entries the array cap allows cost one
/// number and not a vector of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerCounts {
    /// Every layer that has attention states this count.
    Shared(u64),
    /// The layers state more than one count, or no layer states one.
    Varies,
}

impl LayerCounts {
    /// One value for every layer.
    pub(crate) fn one(value: u64) -> Self {
        Fold::default().add(value).counts()
    }

    /// A value per layer, in layer order, folded to what the consumers need.
    #[cfg(test)]
    pub(crate) fn per_layer(values: Vec<u64>) -> Self {
        values.into_iter().fold(Fold::default(), Fold::add).counts()
    }

    /// The one value the layers that have any share: `None` when the layers do not agree.
    pub(crate) fn shared(self) -> Option<u64> {
        match self {
            Self::Shared(count) => Some(count),
            Self::Varies => None,
        }
    }
}

/// Which layers of a model are sliding-window layers, as the file states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwaPattern {
    /// One layer in every `n` is a global layer, the others slide (`0`: every layer slides).
    Every(u64),
    /// A flag per layer: `swa` of the `of` layers slide.
    Layers { swa: u64, of: u64 },
}

/// What a per-layer count field states: the counts as the consumers fold them, the sum of the
/// layers when the field was an array (a single number says nothing of the layer count), and the
/// count of each layer when the array was short enough to keep.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LayerRead {
    counts: LayerCounts,
    sum: Option<u64>,
    per_layer: Option<Vec<u64>>,
}

/// What a sliding-window pattern field states: the pattern as the consumers fold it, and the flag
/// of each layer when the field was an array short enough to keep.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowRead {
    pattern: SwaPattern,
    flags: Option<Vec<bool>>,
}

/// The running answer of a per-layer array, folded one element at a time: the state a reader
/// carries while it walks the array, in a fixed size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fold {
    /// No element has stated a count yet.
    #[default]
    Empty,
    /// Every element that stated one stated this number.
    Same(u64),
    /// The elements stated more than one number.
    Varies,
}

impl Fold {
    /// One element of the array. A layer without attention states 0 and takes no part.
    fn add(self, value: u64) -> Self {
        if value == 0 {
            return self;
        }
        match self {
            Self::Empty => Self::Same(value),
            Self::Same(first) if first == value => self,
            Self::Same(_) | Self::Varies => Self::Varies,
        }
    }

    /// The head count the array adds up to, once every element has been folded in.
    fn counts(self) -> LayerCounts {
        match self {
            Self::Same(value) => LayerCounts::Shared(value),
            Self::Empty | Self::Varies => LayerCounts::Varies,
        }
    }
}

/// Which text of a base-model entry a key holds.
#[derive(Clone, Copy)]
enum BaseModelPart {
    /// `general.base_model.<n>.repo_url`.
    RepoUrl,
    /// `general.base_model.<n>.name`.
    Name,
}

/// The part a key `general.base_model.<n>.repo_url` or `.name` holds, `<n>` being digits.
fn base_model_part(key: &str) -> Option<BaseModelPart> {
    let (index, part) = key.strip_prefix("general.base_model.")?.split_once('.')?;
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    match part {
        "repo_url" => Some(BaseModelPart::RepoUrl),
        "name" => Some(BaseModelPart::Name),
        _ => None,
    }
}

/// What a model file states, as far as the estimate and the file rules read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GgufFacts {
    /// The context the model supports.
    pub(crate) context_length: Option<u64>,
    /// The layers the KV cache is sized over.
    pub(crate) block_count: Option<u64>,
    /// The width of an embedding.
    pub(crate) embedding_length: Option<u64>,
    /// `clip.vision.projection_dim`: what a picture reader (an `mmproj` file) projects its image
    /// tokens to, which is the embedding width of the text model it belongs to. A file that states
    /// none, or a zero (what the older converters wrote), is unknown.
    pub(crate) projection_dim: Option<u64>,
    /// The fields one attention head holds, for keys: the head size R-02 divides.
    pub(crate) key_length: Option<u64>,
    /// The fields one attention head holds, for values.
    pub(crate) value_length: Option<u64>,
    /// The file identifies itself as an adapter to apply to full model weights.
    pub(crate) adapter_only: bool,
    /// `general.architecture`: the prefix the keys of the file carry.
    pub(crate) architecture: Option<String>,
    /// The pre-tokenizer family the converter named in `tokenizer.ggml.pre`.
    pub(crate) pre_tokenizer: Option<String>,
    /// The file already supplies its own minimum-probability sampling threshold.
    pub(crate) has_min_p: bool,
    /// `tokenizer.chat_template`: the conversation the file tells a client to build. Kept only when
    /// it is a string of at most [`MAX_TEMPLATE_BYTES`] that is text; `None` says the reader could
    /// not read it, which is **unknown** and never an absence of a template.
    pub(crate) chat_template: Option<String>,
    /// `general.file_type`: llama.cpp's `llama_ftype` of the file, the quantisation the converter
    /// or `llama-quantize` wrote (`17` is Q5_K_M); `model_file::quant` names it.
    pub(crate) file_type: Option<u32>,
    /// `general.size_label`: the size class the converter wrote (`27B`, `35B-A3B`, `8x7B`). Kept
    /// only when it is text of at most [`MAX_LABEL_BYTES`]; `model_file::parameters` reads it.
    pub(crate) size_label: Option<String>,
    /// `general.name`: the model's name as the converter wrote it (`Qwen3 4B`). Kept only when it is
    /// text of at most [`MAX_NAME_BYTES`]; the name of a row registered from the file reads it.
    pub(crate) name: Option<String>,
    /// `general.base_model.<n>.repo_url`: the addresses of the models this one was made from, in
    /// the file's order, at most [`MAX_BASE_MODELS`] of at most [`MAX_NAME_BYTES`] bytes each. A
    /// longer address, and one that is not text, is left out: the list says what the file states,
    /// and a file that states none leaves it empty.
    pub(crate) base_model_repos: Vec<String>,
    /// `general.base_model.<n>.name`: the names of the same, bounded the same way.
    pub(crate) base_model_names: Vec<String>,
    /// `general.parameter_count`: the total parameters, when a converter states them as a number.
    pub(crate) parameter_count: Option<u64>,
    /// The elements of every tensor of the file added up (the product of each tensor's dimensions),
    /// whatever its quantisation: the parameters this file stores. Read for [`Want::TensorNames`]
    /// and deeper, `None` for a shallower read.
    pub(crate) tensor_elements: Option<u64>,
    /// The attention heads of a layer.
    pub(crate) head_count: Option<LayerCounts>,
    /// The key/value heads of a layer (grouped-query attention).
    pub(crate) head_count_kv: Option<LayerCounts>,
    /// The key/value heads of **all** the layers added up, when the file states them per layer
    /// as an array. A layer without attention (a recurrent one) adds 0; this is the one figure
    /// the cache of a hybrid model is sized from, which `head_count_kv` folds away.
    pub(crate) head_count_kv_sum: Option<u64>,
    /// The key/value heads of **each** layer, in layer order, when the file states them as an
    /// array of at most [`MAX_LAYER_DETAIL`] layers. A model whose sliding-window layers hold
    /// other heads than its global ones cannot be sized from the folded figures: the heads of the
    /// layers that slide come from here, beside [`Self::sliding_layers`].
    pub(crate) head_count_kv_layers: Option<Vec<u64>>,
    /// `<arch>.attention.sliding_window`: the tokens a sliding-window layer attends to.
    pub(crate) sliding_window: Option<u64>,
    /// `<arch>.attention.sliding_window_pattern`: which layers are sliding-window layers, when the
    /// file states it (a number or a per-layer array). Many architectures state none: the engine
    /// then has the pattern in its own code, and the file does not say.
    pub(crate) sliding_window_pattern: Option<SwaPattern>,
    /// The same pattern layer by layer (`true`: the layer slides), when the file states it as an
    /// array of at most [`MAX_LAYER_DETAIL`] layers.
    pub(crate) sliding_layers: Option<Vec<bool>>,
    /// `<arch>.attention.key_length_swa` and `.value_length_swa`: the size of a key head and of a
    /// value head of the layers that slide, when they differ from the others'
    /// ([`Self::key_length`], [`Self::value_length`]).
    pub(crate) key_length_swa: Option<u64>,
    pub(crate) value_length_swa: Option<u64>,
    /// `<arch>.attention.kv_lora_rank`: stated by a model with multi-head latent attention (MLA),
    /// whose cache is a latent vector and has no value side.
    pub(crate) kv_lora_rank: Option<u64>,
    /// `<arch>.full_attention_interval`: stated by a **hybrid-attention** model (qwen35,
    /// qwen3next and their kin), whose layers attend in every `n`-th one and hold a KV cache in
    /// those alone. Layer `i` (0-based) attends when `(i + 1) % n == 0` — the rule of
    /// `qwen35.cpp` / `qwen3next.cpp`, which marks the rest recurrent.
    pub(crate) full_attention_interval: Option<u64>,
    /// `general.alignment`: the alignment of the tensor data, 32 when the file states none.
    pub(crate) alignment: Option<u64>,
    /// The bytes the file must hold for every tensor's data to lie inside it: the end of the
    /// tensor-info table rounded up to the alignment, plus the furthest end of a tensor (its
    /// offset and its size). Read for [`Want::TensorNames`] and deeper; `None` for a shallower
    /// read and when a tensor's size has no figure. A file shorter than this is truncated.
    pub(crate) data_end: Option<u64>,
    /// `<arch>.ssm.conv_kernel`, `.ssm.state_size`, `.ssm.group_count` and `.ssm.inner_size`:
    /// the dimensions of the fixed recurrent state a recurrent layer holds per sequence
    /// (`launch::kv_shape::recurrent_state_f32`). A model of the architectures above states them;
    /// a file that states only some of them states no state.
    pub(crate) ssm_conv_kernel: Option<u64>,
    pub(crate) ssm_state_size: Option<u64>,
    pub(crate) ssm_group_count: Option<u64>,
    pub(crate) ssm_inner_size: Option<u64>,
    /// `<arch>.rope.scaling.original_context_length`: the context a rope-scaled model was trained
    /// at before the scaling, as the converter wrote it.
    pub(crate) rope_original_context: Option<u64>,
    /// `<arch>.nextn_predict_layers`: the MTP head the metadata announces.
    pub(crate) nextn_predict_layers: Option<u64>,
    /// `<arch>.expert_count`: the routed experts a mixture-of-experts model states. A file that
    /// states some and holds no routed-expert tensor keeps them in another file.
    pub(crate) expert_count: Option<u64>,
    /// The second witness of an MTP head: a tensor named `blk.<n>.nextn.*`. `None` when the
    /// tensor-info names were not read, which is an unknown and never an absence.
    pub(crate) nextn_tensor: Option<bool>,
    /// Whether this file holds the per-layer token-embedding table (`per_layer_token_embd`), which
    /// a split model keeps in one shard of its choosing. `None` when the names were not read.
    pub(crate) ple_table: Option<bool>,
    /// The bytes of the model's weights, split into the dense part and the routed experts: read
    /// for [`Want::TensorWeights`] only, and `None` both for a shallower read and for a file whose
    /// tensors are not all weighable (a quantisation type the format's table leaves out, a tensor
    /// whose values are not a whole number of blocks of its type). The weights of a model are
    /// never a part-known sum: one tensor that costs no figure leaves the whole split a `None`.
    pub(crate) weights: Option<WeightBytes>,
    /// The same tensors added up **layer by layer**: the bytes of each `blk.<n>` of the model, of
    /// each draft (MTP) block above it, and of the tensors that name no block. Read for
    /// [`Want::TensorWeights`] only, and `None` for a shallower read, for a file that states no
    /// layer count (or a count too many to keep one row each), and for a file whose tensors are
    /// not all weighable — the same rule as [`Self::weights`], and for the same reason: the layers
    /// of a model are never a part-known sum. This is what prices a placement option of a launch
    /// that offloads (`desktop::preview_costs`).
    pub(crate) weight_layers: Option<WeightLayers>,
}

impl GgufFacts {
    /// The size of one attention head, for keys: what the file states for keys, else the
    /// embedding divided over the heads. `None` when the file states neither.
    ///
    /// llama.cpp sets each side's head to `n_embd / n_head` (`llama_model::load_hparams` in
    /// `src/llama-model.cpp`) and lets `attention.key_length` override the key side only, so the
    /// key side never takes the value length, nor the value side the key length.
    pub(crate) fn key_head_size(&self) -> Option<u64> {
        self.key_length.or_else(|| self.head_from_embedding())
    }

    /// The same, for values, from `attention.value_length`.
    pub(crate) fn value_head_size(&self) -> Option<u64> {
        self.value_length.or_else(|| self.head_from_embedding())
    }

    /// The embedding divided over the heads: what one head holds when the file states no head
    /// size of its own. `None` when the file states no embedding, no head count, heads that
    /// differ from layer to layer, or a division that is not exact (an architecture that sizes
    /// its heads by its own rule states them itself).
    fn head_from_embedding(&self) -> Option<u64> {
        let embedding = self.embedding_length?;
        let heads = self.head_count.and_then(LayerCounts::shared)?;
        embedding.is_multiple_of(heads).then(|| embedding / heads)
    }

    /// The 35B Qwen4 trunk, including conversions with one embedded multi-token prediction layer.
    /// Qwen3.8 Flash Next shares its architecture string but has different geometry and tokenizer.
    pub(crate) fn is_qwen4_35b_a3b(&self) -> bool {
        self.architecture.as_deref() == Some("qwen4exp")
            && self.pre_tokenizer.as_deref() == Some("qwen4")
            && self.embedding_length == Some(2048)
            && self.expert_count == Some(256)
            && matches!(
                (self.block_count, self.nextn_predict_layers),
                (Some(40), None | Some(0)) | (Some(41), Some(1))
            )
    }

    /// Whether the file holds an MTP head: `Some(true)` when the metadata announces one or a
    /// tensor witnesses one, `Some(false)` only when both were read and neither is there, and
    /// `None` when the file has said nothing either way.
    pub(crate) fn has_mtp_head(&self) -> Option<bool> {
        let announced = self.nextn_predict_layers.is_some_and(|layers| layers > 0);
        if announced || self.nextn_tensor == Some(true) {
            return Some(true);
        }
        // The metadata announced nothing: only names that were read can say "no head".
        self.nextn_tensor.filter(|witnessed| !*witnessed)
    }

    /// Whether the model thinks before answering, as its own chat template says: `Some(true)` when
    /// the template speaks of thinking — the block a model is trained to reason in, or the switch a
    /// request sets for the same — and `Some(false)` when a template was read and speaks of
    /// neither. `None` is **unknown**: the file states no template, states one of a shape the
    /// reader does not take, is not text, or is longer than [`MAX_TEMPLATE_BYTES`]. A template that
    /// speaks of thinking is the file's own statement of what it asks the model to do, which is why
    /// an unread one says nothing and a short one is enough to answer.
    pub(crate) fn thinks(&self) -> Option<bool> {
        let template = self.chat_template.as_deref()?;
        Some(
            [THINK_BLOCK, THINK_SWITCH, HARMONY_BLOCK, HARMONY_SWITCH]
                .iter()
                .any(|words| template.contains(words)),
        )
    }

    /// Whether this is a Mistral 5 Nano file whose chat template lacks the marks the model thinks
    /// in (`backends::llama_template`): a stand-in the converter wrote, not the publisher's.
    pub(crate) fn lacks_mistral5_template(&self) -> bool {
        self.architecture.as_deref() == Some("nemochonk")
            && (self.chat_template.as_deref()).is_some_and(|template| !template.contains("[THINK]"))
    }

    /// Whether the model's own chat template names an image part or token: `Some(true)` when it
    /// does. Never `Some(false)`: a template that names none is no proof the model reads none
    /// (MiniCPM-V, InternVL and Phi-3.5-vision write their image tokens in the prompt the client
    /// builds, and their templates carry none of the words), so the answer is **unknown** (`None`)
    /// for them, for a file that states no template and for one whose template the reader does not
    /// keep. A reader file beside the model or in its repository decides for those.
    pub(crate) fn reads_images(&self) -> Option<bool> {
        let template = self.chat_template.as_deref()?;
        IMAGE_WORDS
            .iter()
            .any(|word| template.contains(word))
            .then_some(true)
    }
}

/// One record of the tensor-info table, as far as the readers of it use it.
struct TensorRecord {
    name: String,
    /// The dimensions the record stated, in the file's order, in a fixed row: at most
    /// [`MAX_TENSOR_DIMS`] of them, and [`Self::dims`] of them stated.
    shape: [u64; MAX_TENSOR_DIMS],
    dims: usize,
    /// The ggml type the tensor is quantised to: the numbering of the format's table of quantised
    /// types (`model_file::gguf_weights`).
    type_id: u32,
    /// Where the tensor's data starts, counted from the start of the data section.
    offset: u64,
}

impl TensorRecord {
    /// The values this tensor holds: the product of its dimensions, saturating.
    fn elements(&self) -> u64 {
        self.shape[..self.dims]
            .iter()
            .fold(1_u64, |product, dim| product.saturating_mul(*dim))
    }

    /// The bytes of this tensor, from its shape and its type: `None` when no figure says them.
    fn bytes(&self) -> Option<u64> {
        gguf_weights::tensor_bytes(&self.shape[..self.dims], self.type_id)
    }
}

/// Is `path` named like a GGUF file? Its **name** only: nothing is opened, and a file with this
/// name may still be another thing. `desktop::scan` counts the models of another program's folder
/// by this test and by their size, and never opens one; a caller that reads the metadata checks
/// this first so that a folder of models is walked, not parsed.
pub(crate) fn named_gguf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"))
}

/// What one walk of the tensor-info table found: whether a tensor is an MTP head or the per-layer
/// token-embedding table, the weights as [`GgufFacts::weights`] and [`GgufFacts::weight_layers`] keep them, and the elements of every
/// tensor added up.
struct TensorScan {
    head: bool,
    table: bool,
    weights: Option<WeightBytes>,
    layers: Option<WeightLayers>,
    elements: u64,
    /// The furthest end of a tensor in the data section (offset plus size), `None` when a tensor's
    /// size has no figure.
    extent: Option<u64>,
}

/// One tensor of a weighing read: its bytes to the dense/expert split, and to the layer table
/// where the file's layers are being kept. A tensor that costs no figure ends **both** splits: a
/// part-known sum is never a price.
fn weigh_record(
    record: &TensorRecord,
    weights: &mut WeightBytes,
    layers: &mut Option<WeightLayers>,
    known: &mut bool,
) {
    let Some(bytes) = record.bytes() else {
        *known = false;
        *layers = None;
        return;
    };
    weights.add(&record.name, bytes);
    if let Some(layers) = layers.as_mut() {
        layers.note(&record.name, bytes);
    }
}

/// The metadata of `path`, read no further than `want` asks, and once per version of the file.
pub(crate) fn read(path: &Path, want: Want) -> Result<GgufFacts, GgufError> {
    static METADATA: FileMemo<GgufFacts> = FileMemo::new();
    static NAMES: FileMemo<GgufFacts> = FileMemo::new();
    static WEIGHTS: FileMemo<GgufFacts> = FileMemo::new();
    let memo = match want {
        Want::Metadata => &METADATA,
        Want::TensorNames => &NAMES,
        Want::TensorWeights => &WEIGHTS,
    };
    memo.try_of(&[path], || Ok(read_counted(path, want)?.0))
}

/// `read`, with the number of bytes the reader pulled out of the file beside the metadata.
pub(crate) fn read_counted(path: &Path, want: Want) -> Result<(GgufFacts, u64), GgufError> {
    let file = File::open(path).map_err(|source| GgufError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(CHUNK, Counted { file, pulled: 0 });
    let facts = read_from(&mut reader, want)?;
    Ok((facts, reader.into_inner().pulled))
}

/// The parser over any buffered reader: a file, a byte slice, a counting wrapper.
pub(crate) fn read_from<R: BufRead>(reader: &mut R, want: Want) -> Result<GgufFacts, GgufError> {
    let mut file = Gguf::new(reader);
    file.header()?;
    let mut facts = file.metadata()?;
    if want >= Want::TensorNames {
        let scan = file.tensor_scan(want, facts.block_count)?;
        facts.nextn_tensor = Some(scan.head);
        facts.ple_table = Some(scan.table);
        facts.weights = scan.weights;
        facts.weight_layers = scan.layers;
        facts.tensor_elements = Some(scan.elements);
        facts.data_end = scan.extent.and_then(|extent| {
            if extent == 0 {
                // No tensor holds data: nothing lies past the table, padding included.
                return Some(file.consumed);
            }
            let alignment = facts.alignment.filter(|value| *value > 0).unwrap_or(32);
            file.consumed
                .checked_next_multiple_of(alignment)?
                .checked_add(extent)
        });
    }
    Ok(facts)
}

/// The shape is in the first header; routed experts and input embeddings can occupy any shard.
pub(crate) fn read_weight_shards(path: &Path) -> Vec<Option<GgufFacts>> {
    crate::backend_kind::artifacts::artifact_files(path)
        .iter()
        .map(|shard| read(shard, Want::TensorWeights).ok())
        .collect()
}

/// The weights of a model held in `shards` (the reads of every file of a split GGUF, in shard
/// order), as one split: the shards' parts summed, **only** when every shard's tensors were all
/// weighed, and only when the whole holds the experts the first shard's metadata states
/// ([`WeightBytes::holds_the_experts_of`]). A shard that failed to parse, or holds a tensor no
/// figure costs, leaves the whole `None`: the weights of a model are never a part-known sum, and
/// a missing shard is not a model with fewer tensors.
pub(crate) fn weights_of_shards(
    shards: &[impl std::borrow::Borrow<GgufFacts>],
) -> Option<WeightBytes> {
    let parts = shards
        .iter()
        .map(|facts| facts.borrow().weights)
        .collect::<Option<Vec<WeightBytes>>>()?;
    let mut weights = WeightBytes::sum(&parts)?;
    let first = shards.first()?.borrow();
    weights.qwen4_35b = first.is_qwen4_35b_a3b();
    let experts = first.expert_count;
    weights.holds_the_experts_of(experts).then_some(weights)
}

/// A file read, counting the bytes pulled out of it.
struct Counted {
    file: File,
    pulled: u64,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, std::io::Error> {
        let taken = self.file.read(buf)?;
        self.pulled = self
            .pulled
            .saturating_add(u64::try_from(taken).unwrap_or(u64::MAX));
        Ok(taken)
    }
}

/// The walk of one document: the fields are read as they come and the bytes of a field the
/// readers do not use are stepped over in blocks, so the whole parse holds one chunk at a time.
struct Gguf<'a, R: BufRead> {
    reader: &'a mut R,
    /// The version the header stated (2 or 3: the reader refuses any other).
    version: u32,
    /// The tensor count the header stated, read only for a caller that wants the names.
    tensors: u64,
    /// The number of key/value pairs the header stated.
    entries: u64,
    /// The bytes read so far, counted against the cap of the section.
    consumed: u64,
    /// The block a value the reader does not use is stepped over in: one allocation for the
    /// whole parse, and never a size taken from the file.
    scratch: [u8; CHUNK],
}

impl<R: BufRead> Gguf<'_, R> {
    fn new(reader: &mut R) -> Gguf<'_, R> {
        Gguf {
            reader,
            version: 0,
            tensors: 0,
            entries: 0,
            consumed: 0,
            scratch: [0; CHUNK],
        }
    }

    /// The header: the magic, the version, the tensor count and the key/value count.
    fn header(&mut self) -> Result<(), GgufError> {
        if &self.array::<4>()? != b"GGUF" {
            return Err(GgufError::NotGguf);
        }
        self.version = self.u32()?;
        if self.version != 2 && self.version != 3 {
            return Err(GgufError::UnsupportedVersion(self.version));
        }
        let tensors = self.u64()?;
        if tensors > MAX_TENSORS {
            return Err(GgufError::TensorCountTooLarge {
                count: tensors,
                limit: MAX_TENSORS,
            });
        }
        self.tensors = tensors;
        self.entries = self.u64()?;
        Ok(())
    }

    /// The key/value table, in the file's order.
    fn metadata(&mut self) -> Result<GgufFacts, GgufError> {
        let mut facts = GgufFacts::default();
        for _ in 0..self.entries {
            let key = self.string()?;
            self.field(&key, &mut facts)?;
        }
        Ok(facts)
    }

    /// One key/value pair: the field a reader uses is taken for its value, every other one is
    /// stepped over whole.
    fn field(&mut self, key: &str, facts: &mut GgufFacts) -> Result<(), GgufError> {
        let typ = self.u32()?;
        if matches!(key, "general.type" | "adapter.type") && typ == STRING {
            let value = self.bounded_text(MAX_LABEL_BYTES)?;
            facts.adapter_only |= matches!(
                (key, value.as_deref()),
                ("general.type", Some("adapter")) | ("adapter.type", Some("lora"))
            );
            return Ok(());
        }
        if key == "general.architecture" {
            // A name of any other type is not one: unknown, and the value is stepped over.
            if typ == STRING {
                facts.architecture = Some(self.string()?);
                return Ok(());
            }
            return self.skip_value(typ);
        }
        if key == "tokenizer.ggml.pre" && typ == STRING {
            facts.pre_tokenizer = self.bounded_text(MAX_LABEL_BYTES)?;
            return Ok(());
        }
        if key == "general.sampling.min_p" {
            facts.has_min_p = matches!(typ, FLOAT32 | FLOAT64);
            return self.skip_value(typ);
        }
        if key == "general.size_label" {
            if typ == STRING {
                facts.size_label = self.bounded_text(MAX_LABEL_BYTES)?;
                return Ok(());
            }
            return self.skip_value(typ);
        }
        if key == "general.name" {
            if typ == STRING {
                facts.name = self.bounded_text(MAX_NAME_BYTES)?;
                return Ok(());
            }
            return self.skip_value(typ);
        }
        if let Some(part) = base_model_part(key) {
            return self.base_model(part, typ, facts);
        }
        if key == "tokenizer.chat_template" {
            if typ == STRING {
                facts.chat_template = self.chat_template()?;
                return Ok(());
            }
            // A template of any other type is not one the rule can read: unknown, and its bytes are
            // stepped over so that the keys behind it are reached.
            return self.skip_value(typ);
        }
        if key == "general.alignment" {
            facts.alignment = self.optional_integer(typ)?;
            return Ok(());
        }
        match Fact::named(key) {
            Some(fact) => self.take(fact, typ, facts),
            None => self.skip_value(typ),
        }
    }

    /// One text of a `general.base_model.<n>` entry: kept in its list while the list has room.
    /// Anything that is not short text is stepped over, and the keys behind it are reached.
    fn base_model(
        &mut self,
        part: BaseModelPart,
        typ: u32,
        facts: &mut GgufFacts,
    ) -> Result<(), GgufError> {
        if typ != STRING {
            return self.skip_value(typ);
        }
        let text = self.bounded_text(MAX_NAME_BYTES)?;
        let list = match part {
            BaseModelPart::RepoUrl => &mut facts.base_model_repos,
            BaseModelPart::Name => &mut facts.base_model_names,
        };
        if let Some(text) = text.filter(|_| list.len() < MAX_BASE_MODELS) {
            list.push(text);
        }
        Ok(())
    }

    /// The value of `fact`, whose type the file stated as `typ`.
    fn take(&mut self, fact: Fact, typ: u32, facts: &mut GgufFacts) -> Result<(), GgufError> {
        match fact {
            Fact::ContextLength => facts.context_length = Some(self.integer(typ)?),
            Fact::BlockCount => facts.block_count = Some(self.integer(typ)?),
            Fact::EmbeddingLength => facts.embedding_length = Some(self.integer(typ)?),
            Fact::ProjectionDim => keep(
                &mut facts.projection_dim,
                self.optional_integer(typ)?.filter(|width| *width > 0),
            ),
            Fact::KeyLength => facts.key_length = Some(self.integer(typ)?),
            Fact::ValueLength => facts.value_length = Some(self.integer(typ)?),
            Fact::HeadCount => keep(
                &mut facts.head_count,
                self.layer_counts(typ)?.map(|read| read.counts),
            ),
            Fact::HeadCountKv => {
                if let Some(read) = self.layer_counts(typ)? {
                    facts.head_count_kv = Some(read.counts);
                    keep(&mut facts.head_count_kv_sum, read.sum);
                    facts.head_count_kv_layers = read.per_layer;
                }
            }
            Fact::SlidingWindow => keep(&mut facts.sliding_window, self.optional_integer(typ)?),
            Fact::SlidingWindowPattern => {
                if let Some(read) = self.window_pattern(typ)? {
                    facts.sliding_window_pattern = Some(read.pattern);
                    facts.sliding_layers = read.flags;
                }
            }
            Fact::KeyLengthSwa => keep(&mut facts.key_length_swa, self.optional_integer(typ)?),
            Fact::ValueLengthSwa => keep(&mut facts.value_length_swa, self.optional_integer(typ)?),
            Fact::KvLoraRank => keep(&mut facts.kv_lora_rank, self.optional_integer(typ)?),
            Fact::FullAttentionInterval => keep(
                &mut facts.full_attention_interval,
                self.optional_integer(typ)?,
            ),
            Fact::SsmConvKernel => keep(&mut facts.ssm_conv_kernel, self.optional_integer(typ)?),
            Fact::SsmStateSize => keep(&mut facts.ssm_state_size, self.optional_integer(typ)?),
            Fact::SsmGroupCount => keep(&mut facts.ssm_group_count, self.optional_integer(typ)?),
            Fact::SsmInnerSize => keep(&mut facts.ssm_inner_size, self.optional_integer(typ)?),
            Fact::RopeOriginalContext => keep(
                &mut facts.rope_original_context,
                self.optional_integer(typ)?,
            ),
            Fact::NextnPredictLayers => {
                keep(&mut facts.nextn_predict_layers, self.optional_integer(typ)?);
            }
            Fact::ExpertCount => keep(&mut facts.expert_count, self.optional_integer(typ)?),
            Fact::ParameterCount => keep(&mut facts.parameter_count, self.optional_integer(typ)?),
            Fact::FileType => keep(
                &mut facts.file_type,
                self.optional_integer(typ)?
                    .and_then(|number| u32::try_from(number).ok()),
            ),
        }
        Ok(())
    }

    /// The tensor-info table, in one walk: whether one of its names is an MTP head, and, for
    /// [`Want::TensorWeights`], the bytes of its tensors added up by where the Strata engines
    /// place them and layer by layer (`model_file::gguf_layers`, for a model of `block_count`
    /// layers). The walk always goes over the whole table, so a tensor that costs no figure
    /// leaves the **names** answered and both splits unknown.
    fn tensor_scan(
        &mut self,
        want: Want,
        block_count: Option<u64>,
    ) -> Result<TensorScan, GgufError> {
        let weigh = want == Want::TensorWeights;
        let mut head = false;
        let mut table = false;
        let mut weights = WeightBytes::default();
        let mut layers = weigh.then(|| WeightLayers::read(block_count)).flatten();
        let mut known = true;
        let mut elements = 0_u64;
        let mut extent = Some(0_u64);
        for _ in 0..self.tensors {
            let record = self.tensor_record()?;
            head |= is_nextn_tensor(&record.name);
            table |= gguf_weights::is_ple_table(&record.name);
            elements = elements.saturating_add(record.elements());
            let end = record
                .bytes()
                .and_then(|bytes| record.offset.checked_add(bytes));
            extent = extent.zip(end).map(|(furthest, end)| furthest.max(end));
            if weigh {
                weigh_record(&record, &mut weights, &mut layers, &mut known);
            }
        }
        Ok(TensorScan {
            head,
            table,
            weights: weigh.then_some(weights).filter(|_| known),
            layers,
            elements,
            extent,
        })
    }

    /// One tensor-info record: its name, its dimensions, its quantisation type and its offset in
    /// the data. The offset is read and not used: it is the record's last field, and the bytes of
    /// a tensor are what its type and dimensions say.
    fn tensor_record(&mut self) -> Result<TensorRecord, GgufError> {
        let name = self.string()?;
        let stated = self.u32()?;
        let dims = usize::try_from(stated).map_err(|_| GgufError::TensorDimsTooLarge {
            count: u64::from(stated),
            limit: MAX_TENSOR_DIMS,
        })?;
        if dims > MAX_TENSOR_DIMS {
            return Err(GgufError::TensorDimsTooLarge {
                count: u64::from(stated),
                limit: MAX_TENSOR_DIMS,
            });
        }
        // A dimension is 64-bit in every version this reader accepts (ggml's `gguf.cpp` reads an
        // `int64_t` for v2 and v3 alike); the type is 32-bit and the offset 64-bit.
        let mut shape = [0_u64; MAX_TENSOR_DIMS];
        for dim in &mut shape[..dims] {
            *dim = self.u64()?;
        }
        let type_id = self.u32()?;
        // The offset is the record's last field: where the tensor's data starts in the data
        // section, which the bounds of the file are checked against (`GgufFacts::data_end`).
        let offset = self.u64()?;
        Ok(TensorRecord {
            name,
            shape,
            dims,
            type_id,
            offset,
        })
    }

    /// The whole of one string field: its length, checked against the cap before it sizes a
    /// buffer, and its bytes.
    fn string(&mut self) -> Result<String, GgufError> {
        let len = self.u64()?;
        if len > MAX_STRING_BYTES {
            return Err(GgufError::StringTooLarge);
        }
        let size = usize::try_from(len).map_err(|_| GgufError::StringTooLarge)?;
        let mut bytes = vec![0u8; size];
        fill(self.reader, &mut bytes, &mut self.consumed)?;
        String::from_utf8(bytes).map_err(GgufError::NotUtf8)
    }

    /// The chat template, **bounded**: a template of more than [`MAX_TEMPLATE_BYTES`] is stepped
    /// over whole and stays `None` (unknown), so the reader never holds more than the bound for a
    /// field it only searches, and a file of a template it refuses to keep is read on. Bytes that
    /// are not text answer the same way, having been read already.
    fn chat_template(&mut self) -> Result<Option<String>, GgufError> {
        let len = self.u64()?;
        if len > MAX_TEMPLATE_BYTES {
            return self.skip(len).map(|()| None);
        }
        let size = usize::try_from(len).map_err(|_| GgufError::StringTooLarge)?;
        let mut bytes = vec![0u8; size];
        fill(self.reader, &mut bytes, &mut self.consumed)?;
        Ok(String::from_utf8(bytes).ok())
    }

    /// A short text (`general.size_label`, `general.name`), **bounded**: text of at most `max` bytes
    /// is kept, anything longer or not text is unknown, and the bytes are read or stepped over so
    /// the keys behind it are reached.
    fn bounded_text(&mut self, max: u64) -> Result<Option<String>, GgufError> {
        let len = self.u64()?;
        if len > max {
            return self.skip(len).map(|()| None);
        }
        let size = usize::try_from(len).map_err(|_| GgufError::StringTooLarge)?;
        let mut bytes = vec![0u8; size];
        fill(self.reader, &mut bytes, &mut self.consumed)?;
        Ok(String::from_utf8(bytes).ok())
    }

    /// The value of an integer field, of any of the widths the format has.
    fn integer(&mut self, typ: u32) -> Result<u64, GgufError> {
        Ok(match typ {
            UINT8 => u64::from(self.array::<1>()?[0]),
            INT8 => non_negative(i64::from(i8::from_le_bytes(self.array()?)))?,
            UINT16 => u64::from(u16::from_le_bytes(self.array()?)),
            INT16 => non_negative(i64::from(i16::from_le_bytes(self.array()?)))?,
            UINT32 => u64::from(self.u32()?),
            INT32 => non_negative(i64::from(i32::from_le_bytes(self.array()?)))?,
            UINT64 => self.u64()?,
            INT64 => non_negative(i64::from_le_bytes(self.array()?))?,
            _ => return Err(GgufError::UnsupportedIntegerType(typ)),
        })
    }

    /// The value of a lenient integer field: the integer when the field has one of the widths the
    /// format has, and unknown when it has another shape (a string, a float, an array) or is
    /// negative. Whatever it is, its bytes are stepped over.
    fn optional_integer(&mut self, typ: u32) -> Result<Option<u64>, GgufError> {
        match self.integer(typ) {
            Ok(value) => Ok(Some(value)),
            // The bytes of a negative integer are read already; those of another type are not.
            Err(GgufError::NegativeInteger(_)) => Ok(None),
            Err(GgufError::UnsupportedIntegerType(_)) => self.skip_value(typ).map(|()| None),
            Err(error) => Err(error),
        }
    }

    /// The value of a per-layer integer field: one number, or an array of them. A field of any
    /// other shape, and an array with a negative element, is unknown. The array is folded as it
    /// is read: every element is read, and only the answer (and the sum of the layers) is kept,
    /// beside the count of each layer when there are at most [`MAX_LAYER_DETAIL`] of them.
    fn layer_counts(&mut self, typ: u32) -> Result<Option<LayerRead>, GgufError> {
        if typ != ARRAY {
            return Ok(self.optional_integer(typ)?.map(|value| LayerRead {
                counts: LayerCounts::one(value),
                sum: None,
                per_layer: None,
            }));
        }
        let (element, count) = self.array_header()?;
        if !is_integer(element) {
            self.skip_elements(element, count)?;
            return Ok(None);
        }
        // The elements are read one by one, so a count the file lies about costs a short read and
        // never an allocation: nothing is kept beyond the fold.
        let mut fold = Fold::default();
        let mut sum = 0_u64;
        let mut known = true;
        let detailed = count <= MAX_LAYER_DETAIL;
        let mut layers = Vec::new();
        for _ in 0..count {
            match self.integer(element) {
                Ok(value) => {
                    fold = fold.add(value);
                    sum = sum.saturating_add(value);
                    layers.extend(detailed.then_some(value));
                }
                Err(GgufError::NegativeInteger(_)) => known = false,
                Err(error) => return Err(error),
            }
        }
        Ok(known.then_some(LayerRead {
            counts: fold.counts(),
            sum: Some(sum),
            per_layer: detailed.then_some(layers),
        }))
    }

    /// The value of the sliding-window pattern: a number (one layer in every `n` is global), or a
    /// flag per layer (a boolean or an integer, non-zero for a sliding layer). Any other shape is
    /// unknown, and its bytes are stepped over.
    fn window_pattern(&mut self, typ: u32) -> Result<Option<WindowRead>, GgufError> {
        if typ != ARRAY {
            return Ok(self
                .optional_integer(typ)?
                .map(SwaPattern::Every)
                .map(|pattern| WindowRead {
                    pattern,
                    flags: None,
                }));
        }
        let (element, count) = self.array_header()?;
        if element != BOOL && !is_integer(element) {
            self.skip_elements(element, count)?;
            return Ok(None);
        }
        let mut swa = 0_u64;
        let mut known = true;
        let detailed = count <= MAX_LAYER_DETAIL;
        let mut flags = Vec::new();
        for _ in 0..count {
            let flag = if element == BOOL {
                Ok(u64::from(self.array::<1>()?[0]))
            } else {
                self.integer(element)
            };
            match flag {
                Ok(value) => {
                    swa = swa.saturating_add(u64::from(value != 0));
                    flags.extend(detailed.then_some(value != 0));
                }
                Err(GgufError::NegativeInteger(_)) => known = false,
                Err(error) => return Err(error),
            }
        }
        Ok(known.then_some(WindowRead {
            pattern: SwaPattern::Layers { swa, of: count },
            flags: detailed.then_some(flags),
        }))
    }

    /// The value of a field no reader uses, stepped over whole.
    fn skip_value(&mut self, typ: u32) -> Result<(), GgufError> {
        if typ == ARRAY {
            let (element, count) = self.array_header()?;
            return self.skip_elements(element, count);
        }
        self.skip_scalar(typ)
    }

    /// The element type and the element count of an array, the count checked against the cap
    /// before anything is read or sized from it.
    fn array_header(&mut self) -> Result<(u32, u64), GgufError> {
        let element = self.u32()?;
        let count = self.u64()?;
        if count > MAX_ARRAY_ELEMENTS {
            return Err(GgufError::ArrayTooLarge {
                count,
                limit: MAX_ARRAY_ELEMENTS,
            });
        }
        Ok((element, count))
    }

    /// `count` elements of `element`, stepped over. Elements of a fixed width are one stretch of
    /// `count * width` bytes (at most 16 Mi * 8, so the product cannot overflow), taken in blocks;
    /// strings carry their own lengths and are stepped over one by one.
    fn skip_elements(&mut self, element: u32, count: u64) -> Result<(), GgufError> {
        if count == 0 {
            return Ok(());
        }
        if let Some(width) = fixed_width(element) {
            return self.skip(count.saturating_mul(width));
        }
        for _ in 0..count {
            self.skip_scalar(element)?;
        }
        Ok(())
    }

    /// One value of a known type, by its width; a string carries its own length.
    fn skip_scalar(&mut self, typ: u32) -> Result<(), GgufError> {
        match fixed_width(typ) {
            Some(width) => self.skip(width),
            None if typ == STRING => self.skip_string(),
            None => Err(GgufError::UnsupportedMetadataType(typ)),
        }
    }

    /// A string value: its length is capped before its bytes are stepped over.
    fn skip_string(&mut self) -> Result<(), GgufError> {
        let len = self.u64()?;
        if len > MAX_STRING_BYTES {
            return Err(GgufError::StringTooLarge);
        }
        self.skip(len)
    }

    /// The fixed-size fields.
    fn u32(&mut self) -> Result<u32, GgufError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, GgufError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], GgufError> {
        let mut bytes = [0u8; N];
        fill(self.reader, &mut bytes, &mut self.consumed)?;
        Ok(bytes)
    }

    /// Steps over `len` bytes, in blocks: no length read from the file is ever turned into one
    /// allocation. A stretch that would pass the cap of the section is refused before any of it
    /// is read.
    fn skip(&mut self, len: u64) -> Result<(), GgufError> {
        let end = self
            .consumed
            .checked_add(len)
            .ok_or(GgufError::OffsetOverflow)?;
        if end > MAX_METADATA_BYTES {
            return Err(GgufError::MetadataTooLarge {
                limit: MAX_METADATA_BYTES,
            });
        }
        let block = u64::try_from(CHUNK).map_err(|_| GgufError::OffsetOverflow)?;
        let mut left = len;
        while left > 0 {
            let chunk = usize::try_from(left.min(block)).map_err(|_| GgufError::OffsetOverflow)?;
            fill(self.reader, &mut self.scratch[..chunk], &mut self.consumed)?;
            left =
                left.saturating_sub(u64::try_from(chunk).map_err(|_| GgufError::OffsetOverflow)?);
        }
        Ok(())
    }
}

/// Reads exactly `buf.len()` bytes and counts them: past the cap of the section the file is
/// refused, whatever it goes on to state.
fn fill<R: BufRead>(reader: &mut R, buf: &mut [u8], consumed: &mut u64) -> Result<(), GgufError> {
    reader
        .read_exact(buf)
        .map_err(|source| match source.kind() {
            ErrorKind::UnexpectedEof => GgufError::UnexpectedEof,
            _ => GgufError::Read(source),
        })?;
    let taken = u64::try_from(buf.len()).map_err(|_| GgufError::OffsetOverflow)?;
    *consumed = consumed
        .checked_add(taken)
        .ok_or(GgufError::OffsetOverflow)?;
    if *consumed > MAX_METADATA_BYTES {
        return Err(GgufError::MetadataTooLarge {
            limit: MAX_METADATA_BYTES,
        });
    }
    Ok(())
}

/// A fact of the file a metadata key names. The first five are strict (the context probe's own:
/// a value that is not an integer is an error); the rest are lenient (see the module header).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fact {
    ContextLength,
    BlockCount,
    EmbeddingLength,
    ProjectionDim,
    KeyLength,
    ValueLength,
    KeyLengthSwa,
    ValueLengthSwa,
    HeadCount,
    HeadCountKv,
    NextnPredictLayers,
    SlidingWindow,
    SlidingWindowPattern,
    KvLoraRank,
    FullAttentionInterval,
    SsmConvKernel,
    SsmStateSize,
    SsmGroupCount,
    SsmInnerSize,
    RopeOriginalContext,
    ExpertCount,
    FileType,
    ParameterCount,
}

/// The key suffix that names every fact the reader uses, in the order they are tested, with the
/// unprefixed spelling older converters wrote for a field (`Some`, the context probe's own five)
/// where it has one. A data table: a key the rules read is one row here and one arm of
/// [`Fact::take`], and no chain of `if` to keep in order.
const NAMED_KEYS: &[(&str, Option<&str>, Fact)] = &[
    (
        ".context_length",
        Some("context_length"),
        Fact::ContextLength,
    ),
    (".block_count", Some("block_count"), Fact::BlockCount),
    (
        ".embedding_length",
        Some("embedding_length"),
        Fact::EmbeddingLength,
    ),
    (".vision.projection_dim", None, Fact::ProjectionDim),
    (".attention.key_length", None, Fact::KeyLength),
    (".attention.value_length", None, Fact::ValueLength),
    (".attention.key_length_swa", None, Fact::KeyLengthSwa),
    (".attention.value_length_swa", None, Fact::ValueLengthSwa),
    (".attention.head_count_kv", None, Fact::HeadCountKv),
    (".attention.head_count", None, Fact::HeadCount),
    (".nextn_predict_layers", None, Fact::NextnPredictLayers),
    (".expert_count", None, Fact::ExpertCount),
    (".attention.sliding_window", None, Fact::SlidingWindow),
    (
        ".attention.sliding_window_pattern",
        None,
        Fact::SlidingWindowPattern,
    ),
    (".attention.kv_lora_rank", None, Fact::KvLoraRank),
    (
        ".full_attention_interval",
        None,
        Fact::FullAttentionInterval,
    ),
    (".ssm.conv_kernel", None, Fact::SsmConvKernel),
    (".ssm.state_size", None, Fact::SsmStateSize),
    (".ssm.group_count", None, Fact::SsmGroupCount),
    (".ssm.inner_size", None, Fact::SsmInnerSize),
    (
        ".rope.scaling.original_context_length",
        None,
        Fact::RopeOriginalContext,
    ),
];

impl Fact {
    /// The fact `key` names, `None` for a key no reader uses. A key is matched by its suffix, with
    /// whatever architecture prefix it carries (`qwen35.block_count`), as the context probe has
    /// always read it; the probe's five also by the unprefixed spelling older converters wrote.
    /// `general.file_type` and `general.parameter_count` are the format's own keys and are matched
    /// whole.
    fn named(key: &str) -> Option<Self> {
        if key == "general.file_type" {
            return Some(Self::FileType);
        }
        if key == "general.parameter_count" {
            return Some(Self::ParameterCount);
        }
        NAMED_KEYS
            .iter()
            .find(|(suffix, bare, _)| key.ends_with(suffix) || bare.is_some_and(|bare| key == bare))
            .map(|(_, _, fact)| *fact)
    }
}

/// `value` into `slot` when the file stated one: a key that leaves its fact unknown does not
/// erase what an earlier key of the same fact stated.
fn keep<T>(slot: &mut Option<T>, value: Option<T>) {
    if value.is_some() {
        *slot = value;
    }
}

/// The width of a value of type `typ` that has one; a string and an array have none.
fn fixed_width(typ: u32) -> Option<u64> {
    match typ {
        UINT8 | INT8 | BOOL => Some(1),
        UINT16 | INT16 => Some(2),
        UINT32 | INT32 | FLOAT32 => Some(4),
        UINT64 | INT64 | FLOAT64 => Some(8),
        _ => None,
    }
}

/// Whether `typ` is one of the integer types of the format.
fn is_integer(typ: u32) -> bool {
    matches!(
        typ,
        UINT8 | INT8 | UINT16 | INT16 | UINT32 | INT32 | UINT64 | INT64
    )
}

/// `blk.<n>.nextn.*`: a tensor of the MTP head, the second witness R-10 accepts.
fn is_nextn_tensor(name: &str) -> bool {
    let mut parts = name.split('.');
    parts.next() == Some("blk") && parts.nth(1) == Some("nextn")
}

/// A signed metadata integer as the unsigned number every caller wants; a negative one is a
/// malformed file.
fn non_negative(value: i64) -> Result<u64, GgufError> {
    u64::try_from(value).map_err(|_| GgufError::NegativeInteger(value))
}
