//! The words of the recommendation as they cross to the window: one `EngineRank` per engine, the
//! `Reason` codes behind its place, the `InstallRoute` that says how it gets onto the PC, and the
//! `RankingBasis` that says what the order rests on. `ProductSnapshot::engine_ranking` carries them;
//! `desktop/ui/src/api/schemas.ts` is the reader, and `desktop/ui/src/api/wire/ranking.json`,
//! written by `wire_tests`, is the proof that the two halves agree.
//!
//! The types carry codes and figures, never a sentence: the window words them in its own language.

use crate::backend_kind::{BackendKind, GpuVendor};
use serde::{Deserialize, Serialize};

/// What the order of the engines rests on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RankingBasis {
    /// No measurement applies to this PC: the order follows what each engine declares itself to be
    /// built for, on the facts of this machine.
    #[default]
    Declared,
    /// At least one engine was measured against another on the same model on comparable hardware,
    /// and the order follows the measurement where there is one.
    Measured,
    /// The directory of the recipes that hold the measurements could not be read, so the order is the
    /// declared one.
    Unreadable,
}

/// Why an engine cannot be used on this PC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "because", rename_all = "snake_case")]
pub enum Unavailable {
    /// The product has no way to run it on this system.
    Platform,
    /// It needs a graphics card it can use, and this PC has none: `vendors` are the makers it
    /// works with (empty: any).
    NeedsGpu { vendors: Vec<GpuVendor> },
}

/// How an engine gets onto the PC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstallRoute {
    /// The product downloads and installs the tested version.
    Automatic,
    /// The person has the engine already; the product registers it where it stands.
    Adopt,
    /// A manual setup the Engines screen walks through, in `layer` (`WSL2`).
    Guided { layer: String },
    /// It cannot run here.
    Unavailable(Unavailable),
}

impl InstallRoute {
    /// Whether the engine can be used on this PC at all.
    pub fn is_available(&self) -> bool {
        !matches!(self, Self::Unavailable(_))
    }
}

/// One reason behind an engine's place. A strength is what the engine is built for; a caution is
/// something the person should know before choosing it; a measurement carries its figure and the
/// engine build it was taken on, so a newer build's figure reads differently from an older one's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Reason {
    /// Measured on comparable hardware, and the fastest of the engines measured on the same model.
    /// `build_differs` is set when the figure is not for the build the person gets (the one the
    /// product installs, or the one registered): the newest measured build speaks instead.
    MeasuredFastest {
        build: String,
        tokens_per_second: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        build_differs: bool,
    },
    /// Measured on comparable hardware, and slower than `fastest` on the same model.
    MeasuredSlower {
        build: String,
        tokens_per_second: f64,
        fastest: BackendKind,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        build_differs: bool,
    },
    /// Declared: reads almost every model.
    ReadsMostModels,
    /// Declared: built for large mixture-of-experts models whose experts wait in system memory, and
    /// this PC has the memory for that.
    MoeOffload,
    /// Declared: fast on one card, with its own model format.
    SingleCard,
    /// Declared: built for many requests at the same time.
    ManyRequests,
    /// Declared: small and frugal rather than fast.
    Frugal,
    /// Caution: built for large mixture-of-experts models, but this PC has too little system memory
    /// for the experts to wait in.
    MoeNeedsMemory,
    /// Caution: the available hardware information is insufficient to judge expert offload.
    MoeMemoryUnknown,
    /// Caution: this PC has a graphics card, and this engine cannot use it: it runs on the processor.
    RunsOnProcessor,
    /// Caution: the product found no graphics card on this PC (it reads NVIDIA cards only), so the
    /// engine runs on the processor.
    NoGpuFound,
    /// Caution: the model needs files prepared for the engine, not the GGUF file alone.
    PreparedModels,
    /// Caution: the engine reads its own model format, not the GGUF files the setup offers.
    OwnModelFormat,
}

/// One engine's place in the recommendation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EngineRank {
    pub backend: BackendKind,
    /// The place among every engine, from 1: the ones that can be used first.
    pub place: u32,
    /// Whether this is the recommendation: the first engine that can be used. At most one.
    pub recommended: bool,
    /// How it gets onto the PC.
    pub route: InstallRoute,
    /// The reasons for the place, the strongest first: a measurement, what the engine is built for.
    pub reasons: Vec<Reason>,
    /// What the person should know before choosing it: caveats, not reasons to choose it.
    #[serde(default)]
    pub cautions: Vec<Reason>,
}

/// Every engine of the product, in order of recommendation, and what the order rests on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EngineRanking {
    pub basis: RankingBasis,
    pub engines: Vec<EngineRank>,
    /// The recipe files that could not be read and were left out of the evidence, by file name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}
