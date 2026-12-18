//! A candidate after `check` has accepted it: the typed facts the judge, the speed model and the
//! ranking read. Nothing here reads a file or the machine; the cache of the model is sized from the
//! header's own figures by the same code the daemon sizes a launch with (`launch::kv_shape`,
//! `launch::kv_size`), which is what makes the recommendation and the later `/models` verdict of the
//! same row agree.

use super::candidate::{
    CandidateExtra, CandidateFloor, CandidateHeader, CandidateKvHeads, CandidateLowRam,
    CandidatePrepare, CandidateProjector, PrepareNeed,
};
use super::curation::Curation;
use super::types::{Purpose, QualityTier};
use crate::backend_kind::basalt::BASALT_PACK_SUFFIX;
use crate::backend_kind::{BackendKind, ModelFormat};
use crate::launch::kv_precision::StatedCache;
use crate::launch::kv_shape::{Basis, KvShape};
use crate::launch::kv_size::KvSize;
use crate::model_file::gguf::{GgufFacts, LayerCounts};
use crate::product::vision::ReaderDownload;

/// One model with one engine that the setup may offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) summary: String,
    pub(crate) summary_de: String,
    pub(crate) backend: BackendKind,
    pub(crate) min_engine_version: Option<String>,
    pub(crate) quality: QualityTier,
    pub(crate) purposes: Vec<Purpose>,
    /// The memory (context) offered, in tokens.
    pub(crate) context: u32,
    /// Below this the pair is not offered.
    pub(crate) min_context: u32,
    pub(crate) repo: String,
    pub(crate) file: String,
    pub(crate) quant: String,
    pub(crate) licence: String,
    pub(crate) size_bytes: Option<u64>,
    pub(crate) sha256: Option<String>,
    /// The picture reader the model reads images with, when the candidate pins one.
    pub(crate) projector: Option<CandidateProjector>,
    pub(crate) header: CandidateHeader,
    pub(crate) extra: Vec<CandidateExtra>,
    pub(crate) prepare: Vec<CandidatePrepare>,
    pub(crate) row_args: Vec<String>,
    pub(crate) floor: Option<CandidateFloor>,
    /// The lower floor the pair runs at with arguments added to its row (`CandidateLowRam`).
    pub(crate) low_ram: Option<CandidateLowRam>,
    /// The maintainer's standing, lead and role statements; the default states none.
    pub(crate) curation: Curation,
}

/// The split of a mixture-of-experts model's weights: the tensors every token uses, and the routed
/// experts, `used` of `count` of which work on each token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Experts {
    pub(crate) dense_bytes: u64,
    pub(crate) count: u64,
    pub(crate) used: u64,
}

/// The weights file a model folder is named by: `.safetensors` (a Hugging Face folder) or `.bin` (an
/// Edge0 folder, whose experts are `experts.bin`).
pub(crate) fn is_folder_weights(file: &str) -> bool {
    file.ends_with(".safetensors") || file.ends_with(".bin")
}

/// The format of the candidate's primary file. A backend that accepts both GGUF and HF
/// folders uses the usual folder setup when its candidate names a safetensors shard.
pub(super) fn candidate_format(kind: BackendKind, file: &str) -> ModelFormat {
    if kind == BackendKind::Strata
        && crate::backends::strata_qwen4::main_pack(std::path::Path::new(file))
    {
        return ModelFormat::Own;
    }
    let format = kind.capabilities().profile.models;
    if format == ModelFormat::Gguf
        && file.ends_with(".safetensors")
        && crate::product::recipes::support_formats(kind)
            .contains(&crate::product::types::ModelFormat::HfDirectory)
    {
        return ModelFormat::Own;
    }
    format
}

impl Offer {
    /// Whether the installed engine meets this release's minimum build.
    pub(super) fn accepts_version(&self, installed: &str) -> bool {
        use crate::product::engine_recommendation::version_numbers;
        self.min_engine_version.as_deref().is_none_or(|minimum| {
            version_numbers(installed)
                .zip(version_numbers(minimum))
                .is_some_and(|(have, need)| have.len() == need.len() && have >= need)
        })
    }

    /// Whether the candidate lists `purpose`.
    pub(crate) fn lists(&self, purpose: Purpose) -> bool {
        self.purposes.contains(&purpose)
    }

    /// The model as a measurement names it: `owner/name/file`.
    pub(crate) fn model_key(&self) -> String {
        format!("{}/{}", self.repo, self.file)
    }

    /// What the engine reads.
    pub(crate) fn format(&self) -> ModelFormat {
        candidate_format(self.backend, &self.file)
    }

    /// Whether the model is a folder for an engine that reads its own format: a Hugging Face model
    /// folder (vLLM, FreeToken) named by a `.safetensors` weights file, or a released Edge0 folder
    /// named by its `experts.bin` ([`is_folder_weights`]). The setup downloads the file and every
    /// `extra` file (the other shards, the configuration and the tokenizer) into one folder, and the
    /// row names that folder.
    pub(crate) fn is_folder(&self) -> bool {
        self.format() == ModelFormat::Own && is_folder_weights(&self.file)
    }

    /// Whether the model is the one file of an engine that reads its own format: a Basalt pack,
    /// which holds weights, tokenizer, template, drafter and picture reader inside. One file with a
    /// size and a digest, so one button downloads it and writes the row that names it, as it does
    /// for a GGUF; `is_folder` is the other shape an engine of its own format takes.
    pub(crate) fn is_own_pack(&self) -> bool {
        self.format() == ModelFormat::Own
            && (self.file.ends_with(BASALT_PACK_SUFFIX) || self.is_strata_pack())
    }

    /// The native Qwen4 pack and its required companion files.
    pub(crate) fn is_strata_pack(&self) -> bool {
        self.backend == BackendKind::Strata
            && crate::backends::strata_qwen4::main_pack(std::path::Path::new(&self.file))
    }

    /// Whether the candidate states what one button needs from the hub: the size and the digest.
    pub(crate) fn has_download_facts(&self) -> bool {
        self.size_bytes.is_some() && self.sha256.is_some()
    }

    /// Whether the model is made ready for its engine by tool steps after the download.
    pub(crate) fn prepares(&self) -> bool {
        !self.prepare.is_empty()
    }

    /// Whether a required preparation step needs `need`, which the product fetches before the
    /// download. An optional step's needs are fetched right before it, and their failure is its own.
    pub(crate) fn needs(&self, need: PrepareNeed) -> bool {
        (self.prepare.iter()).any(|step| !step.optional && step.needs.contains(&need))
    }

    /// Whether any preparation step, optional ones included, needs `need`.
    pub(crate) fn any_step_needs(&self, need: PrepareNeed) -> bool {
        self.prepare.iter().any(|step| step.needs.contains(&need))
    }

    /// The picture reader to download for the model's images: the candidate's pin, in the model's
    /// own repository unless the pin names another.
    pub(crate) fn reader(&self) -> Option<ReaderDownload> {
        let pin = self.projector.as_ref()?;
        Some(ReaderDownload {
            repo: pin.repo.clone().unwrap_or_else(|| self.repo.clone()),
            file: pin.file.clone(),
            bytes: pin.size_bytes,
            sha256: pin.sha256.clone(),
        })
    }

    /// The size of the model: its first file and every further file (the other shards), in bytes.
    pub(crate) fn total_bytes(&self) -> Option<u64> {
        let extras =
            (self.extra.iter()).fold(0, |sum: u64, extra| sum.saturating_add(extra.size_bytes));
        self.size_bytes.map(|size| size.saturating_add(extras))
    }

    /// The experts of a mixture-of-experts model, when the header states them.
    pub(crate) fn experts(&self) -> Option<Experts> {
        Some(Experts {
            dense_bytes: self.header.dense_bytes?,
            count: self.header.expert_count?,
            used: self.header.expert_used_count?,
        })
    }

    /// llama.cpp keeps the PLE input tensor on the CPU, also when the layers run on the GPU.
    pub(crate) fn host_table_bytes(&self) -> u64 {
        match self.backend {
            BackendKind::LlamaCpp => self.header.table_bytes.unwrap_or(0),
            _ => 0,
        }
    }

    /// The bytes of the routed experts: every file less the dense part and the table (a per-layer
    /// lookup table is neither; the engine reads it from disk). Without a table the file less the
    /// dense part. `None` when the size or the dense part is not stated.
    pub(crate) fn expert_bytes(&self) -> Option<u64> {
        let table = self.header.table_bytes.unwrap_or(0);
        Some(
            (self.total_bytes()?)
                .saturating_sub(self.header.dense_bytes?)
                .saturating_sub(table),
        )
    }

    /// The cache of the model, from the header's figures, as the daemon sizes it at the engine's
    /// default precision (f16). `None` when the header states too little for a shape.
    pub(crate) fn shape(&self) -> Option<KvShape> {
        KvShape::of(&self.facts()).filter(|shape| shape.basis != Basis::Calibration)
    }

    /// The size of that cache, for the shape of the header.
    pub(crate) fn kv(&self) -> Option<KvSize> {
        KvSize::of(&StatedCache::default(), &self.shape()?, 1)
    }

    /// The header as the facts a model file states.
    fn facts(&self) -> GgufFacts {
        let header = &self.header;
        let (head_count_kv, head_count_kv_sum, head_count_kv_layers) = match &header.head_count_kv {
            Some(CandidateKvHeads::One(count)) => (Some(LayerCounts::Shared(*count)), None, None),
            Some(CandidateKvHeads::PerLayer(layers)) => kv_layers_of(layers),
            None => (None, None, None),
        };
        GgufFacts {
            context_length: header.context_length,
            block_count: header.block_count,
            key_length: header.key_length,
            value_length: header.value_length,
            head_count: header.head_count.map(LayerCounts::Shared),
            head_count_kv,
            head_count_kv_sum,
            head_count_kv_layers,
            sliding_window: header.sliding_window,
            kv_lora_rank: header.kv_lora_rank,
            full_attention_interval: header.full_attention_interval,
            ssm_conv_kernel: header.ssm_conv_kernel,
            ssm_state_size: header.ssm_state_size,
            ssm_group_count: header.ssm_group_count,
            ssm_inner_size: header.ssm_inner_size,
            ..GgufFacts::default()
        }
    }
}

/// The per-layer key/value heads folded as the GGUF reader folds them: the shared count when every
/// layer states one, the sum of all layers, and the list itself.
fn kv_layers_of(layers: &[u64]) -> (Option<LayerCounts>, Option<u64>, Option<Vec<u64>>) {
    let sum = layers
        .iter()
        .fold(0_u64, |total, count| total.saturating_add(*count));
    let shared = layers
        .first()
        .copied()
        .filter(|first| layers.iter().all(|count| count == first));
    let counts = shared.map_or(LayerCounts::Varies, LayerCounts::Shared);
    (Some(counts), Some(sum), Some(layers.to_vec()))
}
