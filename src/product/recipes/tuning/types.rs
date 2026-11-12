//! The shape of a tuning recipe file, exactly as the parser reads it: one struct per table, each
//! rejecting a key the format does not have. What these types cannot express — that the provenance
//! must say something, that no value may name a file of this machine — is the loader's, in
//! `super::check`.
//!
//! A recipe is a **public** model, an engine build, the knob values that were measured on that
//! pair, and the provenance of the measurement. The file names a model repository and a file
//! inside it (`model.file` is a path from the repository's root), never a path of a machine, and
//! it carries no experiment result.

use serde::{Deserialize, Serialize};
use std::fmt;

/// What a recipe is: an example of the format, or a measurement. A file that states no status is
/// an example, never a measurement: the loader refuses to present an unlabelled number as one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecipeStatus {
    #[default]
    Example,
    Measured,
}

impl RecipeStatus {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Example => "example",
            Self::Measured => "measured",
        }
    }
}

impl fmt::Display for RecipeStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

/// The words `gpu_layers` takes when it is not a count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerWord {
    All,
    Auto,
}

/// Layers on the GPU: a count, `all`, or `auto` (the engine's own choice). The engine's other
/// spellings are the count of the layers it means, not a word in this format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LayerCount {
    Count(u32),
    Word(LayerWord),
}

impl fmt::Display for LayerCount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count(layers) => write!(formatter, "{layers}"),
            Self::Word(LayerWord::All) => formatter.write_str("all"),
            Self::Word(LayerWord::Auto) => formatter.write_str("auto"),
        }
    }
}

/// The model a recipe is for, by its public repository reference: `owner/name` and a file inside
/// it. No path of any machine appears here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelRef {
    /// The public repository, `owner/name`.
    pub repo: String,
    /// The artifact's name inside that repository, not a path.
    pub file: String,
    /// The quantisation the file is in, as its name says it.
    #[serde(default)]
    pub quant: String,
    /// The size of the file, in bytes, as the repository publishes it. Absent when the recipe does
    /// not say: a window then shows the size as unknown and never estimates it from the quant.
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

/// The engine and the build the recipe was measured on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineRef {
    /// A backend kind of this crate: `llama-cpp`, `strata`, …
    pub backend: String,
    /// The engine build, as the engine names it (`b11574`).
    pub build: String,
    /// The build flavour (`cpu`, `vulkan`, …). Empty means the engine's default.
    #[serde(default)]
    pub flavour: String,
}

/// The knob values a recipe states. Every one is optional: a recipe says only what it measured,
/// and a key the format does not have is refused rather than ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knobs {
    /// Context tokens the pair was measured at.
    #[serde(default)]
    pub context: Option<u32>,
    /// Layers on the GPU.
    #[serde(default)]
    pub gpu_layers: Option<LayerCount>,
    /// Parallel slots the server is asked for.
    #[serde(default)]
    pub parallel: Option<u32>,
    /// Prompt batch.
    #[serde(default)]
    pub batch: Option<u32>,
    /// CPU threads.
    #[serde(default)]
    pub threads: Option<u32>,
    /// KV cache quantisation, as the engine spells it.
    #[serde(default)]
    pub kv_cache: Option<String>,
    /// The reasoning budget, in tokens.
    #[serde(default)]
    pub reasoning_budget: Option<u32>,
    /// Sampling temperature, as written.
    #[serde(default)]
    pub temperature: Option<String>,
    /// Nucleus threshold, as written.
    #[serde(default)]
    pub top_p: Option<String>,
    /// Candidates kept, as written.
    #[serde(default)]
    pub top_k: Option<String>,
    /// Smallest relative probability kept, as written.
    #[serde(default)]
    pub min_p: Option<String>,
}

impl Knobs {
    /// The knobs the recipe states, as the words a front end shows: the key the file uses and the
    /// value as written, in the order of the struct.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let mut entries = Vec::new();
        for (key, value) in [
            ("context", self.context.map(|value| value.to_string())),
            (
                "gpu_layers",
                self.gpu_layers.map(|layers| layers.to_string()),
            ),
            ("parallel", self.parallel.map(|value| value.to_string())),
            ("batch", self.batch.map(|value| value.to_string())),
            ("threads", self.threads.map(|value| value.to_string())),
            ("kv_cache", self.kv_cache.clone()),
            (
                "reasoning_budget",
                self.reasoning_budget.map(|value| value.to_string()),
            ),
            ("temperature", self.temperature.clone()),
            ("top_p", self.top_p.clone()),
            ("top_k", self.top_k.clone()),
            ("min_p", self.min_p.clone()),
        ] {
            if let Some(value) = value {
                entries.push((key, value));
            }
        }
        entries
    }
}

/// Where a recipe's numbers came from. All four parts are required: a number without them is an
/// anecdote, and the loader refuses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// The day of the measurement, `YYYY-MM-DD`.
    pub measured_on: String,
    /// The machine, in words a person would write: "one 32 GB GPU".
    pub hardware: String,
    /// The backend and its revision, as the engine reports it.
    pub backend_revision: String,
    /// How it was measured: what was asked, how often, and what was taken.
    pub method: String,
    /// The device memory of the card the measurement is for, in MiB. Auto-fit needs it: without it
    /// a recipe is not fitted onto another card, and says so.
    #[serde(default)]
    pub vram_mib: Option<u64>,
    /// How many cards the measurement used. With `vram_mib` and `ram_mib` it is the machine as
    /// numbers, so a window words it in its own language; `hardware` stays the English text.
    #[serde(default)]
    pub gpu_count: Option<u32>,
    /// The system memory of the machine the measurement is for, in MiB.
    #[serde(default)]
    pub ram_mib: Option<u64>,
}

/// How fast the pair answered when it was measured: the figure the first-run recommendation
/// compares engines by. Only a recipe whose status is `measured` may state it (an example's number
/// is invented), and it is a measurement of one machine on one day, never a guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Throughput {
    /// Generated tokens per second, as the method of the provenance took it.
    pub decode_tokens_per_second: f64,
}

/// A "needs build X" mark: what the recipe requires beyond the pinned build, and the values that
/// work on the upstream build when the pair has them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    /// The build or feature the recipe needs, as the engine names it.
    pub build: String,
    /// Why the recipe needs it. The loader refuses a mark without a reason.
    #[serde(default)]
    pub reason: String,
    /// The knob values that work without that build. Empty means there is no upstream fallback.
    #[serde(default)]
    pub upstream_fallback: Knobs,
}

/// One tuning recipe: the file's every table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The recipe's key: `owner/name`-shaped as a catalog key, and the name an error calls it by.
    pub id: String,
    /// The short words a card shows.
    #[serde(default)]
    pub label: String,
    /// What the recipe is for, in a sentence.
    #[serde(default)]
    pub summary: String,
    /// The same sentence in German. A window in German shows it where the file has it and the
    /// English `summary` where it has not.
    #[serde(default)]
    pub summary_de: String,
    /// Example, or measurement. Absent reads as `example`.
    #[serde(default)]
    pub status: RecipeStatus,
    pub model: ModelRef,
    pub engine: EngineRef,
    #[serde(default)]
    pub knobs: Knobs,
    /// How fast the pair answered, when the recipe states it: the evidence the first-run
    /// recommendation of an engine reads. Absent for a recipe that states none.
    #[serde(default)]
    pub throughput: Option<Throughput>,
    /// Required by the loader, so that its refusal can name the recipe instead of the parser.
    pub provenance: Option<Provenance>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
}
