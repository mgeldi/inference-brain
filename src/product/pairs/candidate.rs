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
    pub(crate) min_engine_version: Option<String>,
    pub(crate) quality: String,
    pub(crate) purposes: Vec<String>,
    /// The memory (context) offered, in tokens.
    pub(crate) context: u64,
    /// Below this the pair is not offered.
    pub(crate) min_context: u64,
    pub(crate) model: CandidateModel,
    /// The picture reader of a model that reads images; the setup downloads it only when it fits
    /// easily (`pairs::vision`).
    pub(crate) projector: Option<CandidateProjector>,
    #[serde(default)]
    pub(crate) header: CandidateHeader,
    /// Further files of the model that the preparation reads (`{extraN}`); prepared formats only.
    #[serde(default)]
    pub(crate) extra: Vec<CandidateExtra>,
    /// The tool steps that make the model ready for its engine; prepared formats only.
    #[serde(default)]
    pub(crate) prepare: Vec<CandidatePrepare>,
    /// Arguments of the model's row, with the same placeholders; prepared formats only.
    #[serde(default)]
    pub(crate) row_args: Vec<String>,
    /// The memory the pair needs at the least: a table of [`CandidateFloor`]. Required of a
    /// prepared format, allowed of a model folder (Edge0) and of a pack of an engine's own format
    /// (a Basalt `.basalt` file). The figures of a pack are measurements, published the way this
    /// repository publishes a measurement — the hardware (one RTX 5090, 91 GiB of system memory),
    /// the backend revision (Basalt 0.4.1), the configuration (the published pack as the engine
    /// loads it) and the method (the memory the pack holds when it is ready, read from the load)
    /// — each named beside its figures in the file. From a pack's floor the pair's hardware class
    /// follows whole: its card figure is `memory_mib` less `ram_mib`.
    pub(crate) floor: Option<CandidateFloor>,
    /// A lower floor at which the pair still runs, with arguments added to its row (Strata's
    /// low-RAM mode); the pair must state `floor` too.
    pub(crate) low_ram: Option<CandidateLowRam>,
    /// Whether the maintainer still stands behind the model: `current` (absent) or `legacy`.
    pub(crate) standing: Option<String>,
    /// Where the pair may be the overall top: `anywhere` (absent) or `where_backed`.
    pub(crate) leads: Option<String>,
    /// The maintainer's statements of the pair's role on a class of hardware.
    #[serde(default)]
    pub(crate) curated: Vec<CandidateCurated>,
}

/// One statement of the maintainer: on a PC with at least this card and this system memory the pair
/// plays `role`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateCurated {
    /// `speed`, `balanced` or `quality`.
    pub(crate) role: String,
    pub(crate) card_mib: u64,
    pub(crate) ram_mib: u64,
    /// `YYYY-MM-DD`.
    pub(crate) stated_on: String,
    /// How the window labels a pair the statement backs: `maintainer` (the default, "the
    /// maintainer's recommendation") or `estimated`, for a statement the maintainer agreed to as
    /// an order but has not given as his own judgement of the class yet.
    #[serde(default)]
    pub(crate) label: Option<String>,
}

/// One further file of the model, with the hub's facts about it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateExtra {
    pub(crate) file: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: String,
}

/// One step of the preparation: a tool of the engine's runtime, its arguments, and the file it makes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidatePrepare {
    pub(crate) tool: String,
    #[serde(default)]
    pub(crate) args: Vec<String>,
    pub(crate) makes: String,
    /// What the step needs that no runtime the product installs carries, and that the product
    /// fetches itself (`product::gguf_py`): before anything else of the setup for a required step,
    /// right before the step for an optional one.
    #[serde(default)]
    pub(crate) needs: Vec<PrepareNeed>,
    /// A step the model runs without: when it fails, it and the optional steps after it are left
    /// undone and the model is ready all the same; a row argument that names its files falls back
    /// at the start (Strata's draft layers, `backends::strata_mtp`). Optional steps come last.
    #[serde(default)]
    pub(crate) optional: bool,
    /// What the step fetches from the network, in bytes, where the curator states it (Strata's
    /// `mtp_fetch.py`): what an upgrade that runs this step says it downloads, and the whole of the
    /// bar the step's progress is shown on (the bytes below the folder of its `makes`).
    #[serde(default)]
    pub(crate) download_bytes: Option<u64>,
}

/// Something a preparation tool needs beside the engine's runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PrepareNeed {
    /// llama.cpp's `gguf-py` package, which Strata's tools import from `STRATA_GGUF_PY`: the
    /// product fetches it pinned and sets the variable for the steps.
    GgufPy,
}

/// What a machine must have for the pair: system memory, and system memory plus the largest card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateFloor {
    pub(crate) ram_mib: u64,
    pub(crate) memory_mib: u64,
}

/// The low-RAM floor of a pair: on a machine below its `floor` but at or above this one, the row
/// gets `row_args` as well (Strata's `--resident-experts`: system memory holds only the experts the
/// card's cache does not, and the engine reads the rest from the file).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateLowRam {
    pub(crate) ram_mib: u64,
    pub(crate) memory_mib: u64,
    pub(crate) row_args: Vec<String>,
}

impl CandidateLowRam {
    /// The floor this low-RAM floor stands for.
    pub(crate) fn floor(&self) -> CandidateFloor {
        CandidateFloor {
            ram_mib: self.ram_mib,
            memory_mib: self.memory_mib,
        }
    }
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

/// The hub's facts about the picture reader (the projector file) a model needs to read images.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidateProjector {
    /// The repository of the file, when it is not the model's own.
    pub(crate) repo: Option<String>,
    pub(crate) file: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: String,
}

/// The key/value heads of a layer: one number for every layer, or a list per layer in layer order
/// (a layer without attention states 0).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub(crate) enum CandidateKvHeads {
    One(u64),
    PerLayer(Vec<u64>),
}

/// The GGUF header's own figures, by the names of its keys.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct CandidateHeader {
    pub(crate) context_length: Option<u64>,
    pub(crate) block_count: Option<u64>,
    pub(crate) head_count: Option<u64>,
    pub(crate) head_count_kv: Option<CandidateKvHeads>,
    pub(crate) key_length: Option<u64>,
    pub(crate) value_length: Option<u64>,
    pub(crate) dense_bytes: Option<u64>,
    /// The bytes of a lookup table that is neither dense nor an expert (a per-layer embedding
    /// table): it sits in system memory and costs a token one row.
    pub(crate) table_bytes: Option<u64>,
    pub(crate) expert_count: Option<u64>,
    pub(crate) expert_used_count: Option<u64>,
    pub(crate) sliding_window: Option<u64>,
    pub(crate) kv_lora_rank: Option<u64>,
    /// A hybrid-attention model attends in every n-th layer alone (`full_attention_interval`);
    /// the other layers hold the fixed recurrent state the four `ssm_*` figures size.
    pub(crate) full_attention_interval: Option<u64>,
    pub(crate) ssm_conv_kernel: Option<u64>,
    pub(crate) ssm_state_size: Option<u64>,
    pub(crate) ssm_group_count: Option<u64>,
    pub(crate) ssm_inner_size: Option<u64>,
}
