//! The format of a candidates file (`pairs/candidates.toml`, or a `*.toml` of `<data root>/pairs`):
//! the keys the parser reads, exactly. Every table refuses a key it does not know. `check` reads
//! the values after the parse, so that a refusal can name the candidate and the field instead of
//! the parser's offset. `docs/configuration.md` ("Model and engine pairs") is the reference for
//! these structs, and `tests/test_docs_drift.py` compares its tables with them.

use serde::Deserialize;

/// One candidates file: its schema and its candidates.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidatesFile {
    /// The version of this format: 1.
    pub(crate) schema: u32,
    pub(crate) candidate: Vec<Candidate>,
}

/// One model with one engine that the setup may offer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Candidate {
    /// A catalog key; becomes the requested model key.
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) summary: String,
    #[serde(default)]
    pub(crate) summary_de: String,
    pub(crate) backend: String,
    pub(crate) quality: String,
    pub(crate) purposes: Vec<String>,
    /// The memory (context) offered, in tokens.
    pub(crate) context: u64,
    /// Below this the pair is not offered.
    pub(crate) min_context: u64,
    pub(crate) model: CandidateModel,
    #[serde(default)]
    pub(crate) header: CandidateHeader,
}

/// The hub's facts about the file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateModel {
    pub(crate) repo: String,
    pub(crate) file: String,
    #[serde(default)]
    pub(crate) quant: String,
    pub(crate) licence: String,
    pub(crate) size_bytes: Option<u64>,
    pub(crate) sha256: Option<String>,
}

/// The GGUF header's own figures, by the names of its keys.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct CandidateHeader {
    pub(crate) context_length: Option<u64>,
    pub(crate) block_count: Option<u64>,
    pub(crate) head_count: Option<u64>,
    pub(crate) head_count_kv: Option<u64>,
    pub(crate) key_length: Option<u64>,
    pub(crate) value_length: Option<u64>,
    pub(crate) dense_bytes: Option<u64>,
    pub(crate) expert_count: Option<u64>,
    pub(crate) expert_used_count: Option<u64>,
    pub(crate) sliding_window: Option<u64>,
    pub(crate) kv_lora_rank: Option<u64>,
}
