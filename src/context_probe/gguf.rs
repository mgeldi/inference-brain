//! The GGUF metadata a context estimate needs: the context length a model supports and the
//! attention dimensions its KV cache is sized from.
//!
//! The reading is `crate::model_file::gguf`, the bounded GGUF reader the launch rules share: this
//! module asks it for the key/value table of the model file, keeps the five fields the estimate
//! uses in the `GgufMetadata` it hands on, and turns them into MiB per token. A model file of any
//! size costs its metadata and nothing else, because the reader stops at the key/value table and
//! the estimate never needed more. `read_gguf_metadata` is the entry;
//! `read_gguf_metadata_from_bytes` is the same parse over bytes a test wrote.
//!
//! The bytes are not trusted: a short read, an unsupported version or type, an over-long string
//! or a negative integer is a `GgufError`, never a panic or an out-of-range slice.
//! `kv_mib_per_token_from_metadata` turns the dimensions and the catalog's `kv` string
//! (`K=q8_0,V=turbo4`) into MiB per token.

use super::error::{GgufError, ProbeError};
use crate::backend_kind::knobs::Knob;
use crate::config::ModelConfig;
use crate::launch::max_context::{self, RopeWords};
use crate::launch::resolve::typed_row;
use crate::model_file::gguf::{GgufFacts, Want, read_counted};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct GgufMetadata {
    pub context_length: Option<u64>,
    pub block_count: Option<u64>,
    pub embedding_length: Option<u64>,
    pub key_length: Option<u64>,
    pub value_length: Option<u64>,
    /// `<arch>.rope.scaling.original_context_length`: where a `yarn` scaling starts from when the
    /// launch states no original context.
    pub rope_original_context: Option<u64>,
}

impl GgufMetadata {
    /// The most context the row `model` can serve: the length the file states, widened by the rope
    /// scaling the row itself applies (`launch::max_context`), which is what a search of the
    /// context may go up to. The file's own length where the row stretches nothing. `None` for a
    /// file that states no length.
    pub(super) fn row_ceiling(&self, model: &ModelConfig) -> Option<u64> {
        let facts = GgufFacts {
            context_length: self.context_length,
            rope_original_context: self.rope_original_context,
            ..GgufFacts::default()
        };
        let spec = model.backend_kind().spec();
        let profile = model.profile.clone().unwrap_or_default();
        // The row's typed profile, then its raw arguments, which come later and outrank it.
        let mut args = typed_row(spec, &model.key, &profile, &model.args)
            .map(|typed| typed.args)
            .unwrap_or_default();
        args.extend(model.args.iter().cloned());
        let values = crate::launch::knobs::values_of(spec, &args);
        let stated = |field: &str| {
            values
                .iter()
                .rev()
                .find(|value| value.knob == Knob::Rope && value.field == field)
                .map(|value| value.value.as_str())
        };
        max_context::of_words(
            RopeWords {
                scaling: stated("scaling"),
                scale: stated("scale"),
                original_context: stated("original_context"),
                fixed_original: spec.caps.rope_original_fixed,
            },
            &facts,
        )
        .map(|ceiling| ceiling.tokens)
    }
}

impl From<&GgufFacts> for GgufMetadata {
    /// The fields the estimate reads, out of all the facts of the file.
    fn from(facts: &GgufFacts) -> Self {
        Self {
            context_length: facts.context_length,
            block_count: facts.block_count,
            embedding_length: facts.embedding_length,
            key_length: facts.key_length,
            value_length: facts.value_length,
            rope_original_context: facts.rope_original_context,
        }
    }
}

pub(super) fn read_gguf_metadata(path: &Path) -> Result<GgufMetadata, ProbeError> {
    let (facts, _bytes_read) =
        read_counted(path, Want::Metadata).map_err(|source| match source {
            GgufError::Open { path, source } => ProbeError::ReadModel { path, source },
            source => ProbeError::Gguf(source),
        })?;
    Ok(GgufMetadata::from(&facts))
}

/// The same parse over bytes a test wrote: the probe's own entry reads a file, and the shape of
/// the bytes is what the context-probe tests state (they are Unix-only, like the fixtures).
#[cfg(all(test, unix))]
pub(super) fn read_gguf_metadata_from_bytes(
    bytes: &[u8],
) -> Result<GgufMetadata, super::error::GgufError> {
    let facts = crate::model_file::gguf::read_from(&mut &bytes[..], Want::Metadata)?;
    Ok(GgufMetadata::from(&facts))
}

pub(super) fn kv_mib_per_token_from_metadata(metadata: &GgufMetadata, kv: &str) -> Option<f64> {
    let layers = metadata.block_count? as f64;
    let key_dim = metadata.key_length.or(metadata.embedding_length)? as f64;
    let value_dim = metadata.value_length.or(metadata.embedding_length)? as f64;
    let key_bytes = kv_cache_bytes(kv, "K").unwrap_or(1.0);
    let value_bytes = kv_cache_bytes(kv, "V").unwrap_or(1.0);
    Some((layers * ((key_dim * key_bytes) + (value_dim * value_bytes))) / 1_048_576.0)
}

fn kv_cache_bytes(kv: &str, key: &str) -> Option<f64> {
    let value = kv.split(',').find_map(|part| {
        let (part_key, part_value) = part.split_once('=')?;
        (part_key.trim() == key).then(|| part_value.trim().to_ascii_lowercase())
    })?;
    Some(match value.as_str() {
        "f16" | "bf16" => 2.0,
        "q8_0" | "q8_1" | "q8" => 1.0,
        "q4_0" | "q4_1" | "q4" | "iq4_nl" | "tq4_0" | "tq4_1" | "turbo4" => 0.5,
        "turbo3" | "tq3_0" | "tq3_1" => 0.375,
        _ if value.contains("8") => 1.0,
        _ if value.contains("4") => 0.5,
        _ if value.contains("3") => 0.375,
        _ => return None,
    })
}
