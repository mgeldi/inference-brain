//! The words of the pair recommendation as they cross to the window: for each purpose the top pair,
//! up to three alternatives with the role each plays, and the pair that is set up by hand.
//! `ProductSnapshot::pairs` carries them; `desktop/ui/src/api/pairs.ts` is the reader, and
//! `desktop/ui/src/api/wire/pairs.json`, written by `wire_tests`, is the proof that the two halves
//! agree.
//!
//! The types carry codes and figures, never a sentence: the window words them in its own language.
//! Nothing here is read from a file; the format of a candidate is `candidate`.

use crate::backend_kind::BackendKind;
use crate::product::InstallRoute;
use serde::{Deserialize, Serialize};

/// What the person mostly wants the model for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Chat, writing and questions.
    General,
    /// Programming.
    Coding,
}

/// How good the answers are, in the curator's order within the shipped list. Not a measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Basic,
    Good,
    Strong,
    VeryStrong,
}

/// Where the model's weights stand when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementKind {
    /// Every weight on the graphics card.
    Card,
    /// The shared parts on the card, the experts of a mixture-of-experts model in system memory.
    ExpertsInMemory,
    /// The processor alone, with the weights in system memory: on a PC with no card, and on a PC
    /// whose card cannot hold the model in any other way.
    Processor,
}

/// The part a pair plays in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairRole {
    Recommended,
    /// The maintainer's balanced pick of an engine for this PC's class (`by_engine` only).
    Balanced,
    BetterAnswers,
    Faster,
    LongerMemory,
    SmallerDownload,
    AlsoGood,
    /// A legacy pair that is all an engine has on this PC (`by_engine` only).
    OlderModel,
    ManualSetup,
}

/// Why the top pair is the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairLead {
    /// The best mix of answers, speed and memory among several that fit.
    BestBalance,
    /// The best answers among several that fit, at a speed this PC makes slow: the class `slow`,
    /// or a measured rate below the smooth line.
    BestButSlow,
    /// The only pair on the list that fits this PC.
    OnlyFit,
}

/// How fast an estimated pair answers, in words a person reads at a glance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedClass {
    Fast,
    Smooth,
    Slow,
}

/// The speed a pair is shown with: a measurement with where it was taken, or only a class. A
/// figure that nobody measured is never shown as tokens per second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairSpeed {
    /// A tuning recipe measured this model on this engine on hardware of this PC's class.
    Measured {
        tokens_per_second: f64,
        /// The engine build the figure was taken on.
        build: String,
        /// The compute flavour of the measured build, when the recipe names it.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        flavour: String,
        /// The figure is not for the build the person gets: the newest measured build speaks.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        build_differs: bool,
        /// `YYYY-MM-DD`.
        measured_on: String,
        /// The measured rig: card memory, card count and system memory, as the recipe states them.
        vram_mib: Option<u64>,
        gpu_count: Option<u32>,
        ram_mib: Option<u64>,
    },
    /// Worked out from the model's active bytes and declared bandwidths until a measurement on a PC
    /// of this class replaces it.
    Estimated { class: SpeedClass },
}

/// Where a pair runs on this PC and with how much memory (context).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub kind: PlacementKind,
    /// The memory (context) in tokens the pair is offered with.
    pub context: u32,
    /// The candidate's own context when the judge had to lower it; absent when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowered_from: Option<u32>,
    /// What stands on the card (the estimate's total, or dense + allowance + cache), MiB.
    pub card_mib: Option<u64>,
    /// What stands in system memory (experts, or the whole model on the processor), MiB.
    pub ram_mib: Option<u64>,
    /// The layers the engine is told to put on the card: `0` for a processor placement, so that a
    /// PC with a card the model does not fit runs it on the processor all the same (phase c writes
    /// it into the row as `gpu_layers`). Absent for the other placements: the engine's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_layers: Option<u32>,
    /// The pair runs in its low-RAM mode here (`judge::low_ram_applies`): the experts neither the
    /// card nor the RAM holds are read from the model's files on the SSD while it answers, and the
    /// window says so in one sentence.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub low_ram: bool,
}

/// How a pair gets set up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SetupRoute {
    /// One button installs the engine, downloads the model and starts it.
    OneButton,
    /// The person sets it up by hand, through "Choose manually".
    Manual { because: ManualBecause },
}

/// Why a pair is set up by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualBecause {
    /// The engine needs the model prepared for it, and the product cannot do that by itself yet.
    NeedsPreparedModel,
    /// The engine is set up by a guided walk, not by the product.
    EngineGuided,
    /// The engine is the person's own; the product only registers it.
    EngineAdopt,
}

/// A fact about this PC's state that the pair is offered despite. The window words it; a pair with
/// a caution ranks below every pair without one, and is never the top while one without exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairCaution {
    /// The host grants less Windows commit than the pair would charge (and keeps a margin for): a
    /// start may fail. `needs_mib` is the charge with the 4 GiB headroom beside it
    /// (`judge::COMMIT_HEADROOM_MIB`), rounded up, so it always reads above `free_mib`, the free
    /// commit rounded down; both to a quarter GiB so that the snapshot does not move with every
    /// program.
    CommitTight { needs_mib: u64, free_mib: u64 },
}

/// What the picture reader means for a pair that reads images: its size, whether the setup turns
/// images on by itself, and why not when it does not (`pairs::vision`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairVision {
    /// The reader's file, in bytes.
    pub bytes: u64,
    /// The setup turns images on: with the reader counted the pair is placed exactly as without it,
    /// and the disk has room for it.
    pub on: bool,
    /// The reader's file is already whole on this PC, so it adds nothing to the download.
    pub here: bool,
    /// Why images stay off, when they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<VisionCost>,
}

/// What the picture reader would cost this PC: the first thing that is no longer as without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VisionCost {
    /// The pair holds its place, with less memory (context): `from` tokens without the reader, `to`
    /// with it.
    LowersMemory { from: u32, to: u32 },
    /// The reader does not fit beside the model here: another place, a new caution, or none.
    NoRoom,
    /// The fit is the same, and the disk has no room for the reader's file.
    DiskShort,
}

/// What the setup of a pair whose model is here would still add (`Pair::upgrade`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairUpgrade {
    /// The catalog key of the row it brings up to date.
    pub key: String,
    /// What its steps not done fetch, in bytes (`CandidatePrepare::download_bytes`); `0` when they
    /// state none.
    pub download_bytes: u64,
    /// Whether the candidate's own line loads draft layers (`--mtp`): a model that runs without
    /// them while this is set lacks what the setup adds. A candidate with none (Swift IQ3_XXS) is
    /// offered for the other switches its row lacks, and there are no draft layers to point to.
    #[serde(default)]
    pub draft_layers: bool,
}

/// One model with one engine, as the window shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    /// The candidate's id; the key the model is requested under.
    pub id: String,
    pub label: String,
    pub summary: String,
    pub summary_de: String,
    pub role: PairRole,
    pub backend: BackendKind,
    /// The registered version, when the engine is installed in a catalog that is there. Empty when
    /// the registration states no version.
    pub engine_installed: Option<String>,
    /// The engine ranking's route for the backend.
    pub engine_route: InstallRoute,
    pub repo: String,
    pub file: String,
    pub quant: String,
    pub licence: String,
    pub size_bytes: Option<u64>,
    /// The catalog key of an available row of this repo and file; then the model is downloaded no
    /// more (`upgrade` says what its setup would still add).
    pub already_here: Option<String>,
    /// The model is here, set up and usable, and its setup would add what the candidate states now
    /// and the row lacks (Swift's draft layers): the row and the bytes the steps not done fetch.
    #[serde(default)]
    pub upgrade: Option<PairUpgrade>,
    pub quality: QualityTier,
    pub purposes: Vec<Purpose>,
    /// Absent for a manual pair: it is not judged.
    pub placement: Option<Placement>,
    pub speed: Option<PairSpeed>,
    /// Model bytes to download (0 when already here), and the seconds they take at the reference
    /// line rate `reference_mbit`: `ceil(bytes * 8 / (reference_mbit * 1_000_000))`.
    pub download_bytes: u64,
    /// Of `download_bytes`, what the preparation's steps fetch beside the model's files (Swift's
    /// draft layers, MTP), so the window can say it; `0` when they fetch nothing.
    #[serde(default)]
    pub prepare_bytes: u64,
    /// Of the model's files, the bytes already on this PC: whole in the models folder where the
    /// setup puts them (a folder fetched before, or by hand), or the part an interrupted setup left
    /// in the staging folder, which the next download continues from. The setup takes them as they
    /// are and `download_bytes` leaves them out. `0` when none is there.
    #[serde(default)]
    pub found_bytes: u64,
    pub download_seconds: u64,
    pub reference_mbit: u32,
    pub setup: SetupRoute,
    /// The top pair only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<PairLead>,
    /// The smallest card (MiB, reserve included) the pair fits at its minimum context as `card`,
    /// and the system memory (MiB, reserve included) it needs as `processor`: the hardware class.
    pub needs_card_mib: Option<u64>,
    pub needs_ram_mib: Option<u64>,
    /// What this PC's state speaks against, empty for a clean pair.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cautions: Vec<PairCaution>,
    /// What the recommendation of this pair rests on.
    #[serde(default)]
    pub basis: PickBasis,
    /// The picture reader of a judged pair that reads images; absent for any other pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<PairVision>,
}

/// What the recommendation of one pair rests on, the most honest first: a measurement on exactly
/// this rig, else a statement of the maintainer for this class, else an estimate. A measurement on
/// other hardware stays a comparison speed and never makes a pair `measured`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickBasis {
    /// Measured on this very rig (`Evidence::same_rig`).
    Measured,
    /// An applicable statement of the maintainer, no measurement on this rig.
    Curated,
    #[default]
    Estimated,
}

/// How many pairs of the list were left out, by cause.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    /// Needs more memory than this PC has.
    pub too_big: u32,
    /// Would answer too slowly to be worth offering.
    pub too_slow: u32,
    /// Needs more free disk space than there is.
    pub disk_short: u32,
    /// Its engine cannot be used on this PC.
    pub engine_unavailable: u32,
}

/// The memory a figure is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pool {
    Card,
    System,
}

/// Why a purpose has no pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "because", rename_all = "snake_case")]
pub enum NothingFits {
    /// Neither the card's memory nor the system memory could be read.
    MemoryUnread,
    /// The least demanding candidate needs more than the budget. `pool` is `system` when the system
    /// memory was read (the processor is the last place a model can run), else `card`; `needs_mib`
    /// is that candidate's whole need in that pool at its minimum context, `have_mib` the budget.
    TooSmall {
        label: String,
        pool: Pool,
        needs_mib: u64,
        have_mib: u64,
    },
    /// Every pair that fits needs more free disk space than there is.
    DiskShort {
        /// The best pair that fits the memory.
        label: String,
        /// What must be free for its download: the file and the margin a download leaves.
        needed_bytes: u64,
        free_bytes: u64,
    },
    /// No candidate can be judged for this purpose.
    NoCandidates,
}

/// The list for one purpose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PurposeList {
    pub purpose: Purpose,
    pub top: Option<Pair>,
    pub alternatives: Vec<Pair>,
    /// The same ranking by engine: for each engine with a pair that fits, its recommendation and
    /// alternatives, in the order of each engine's best pair. Empty from a producer that does not say.
    #[serde(default)]
    pub by_engine: Vec<EngineList>,
    /// At most one pair that is set up by hand, never judged.
    pub manual: Vec<Pair>,
    pub left_out: LeftOut,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nothing: Option<NothingFits>,
    /// The pairs `left_out.too_big` counts, one each, in file order: the way an engine is chosen by
    /// hand lists them after the ones that fit, with what they need (`needs_card_mib`,
    /// `needs_ram_mib`), never as a recommendation. Their `placement` is the place a setup would
    /// ask at the pair's least context, judged by nothing: the daemon's memory check at the start is
    /// the gate.
    #[serde(default)]
    pub too_big: Vec<Pair>,
}

/// One engine's recommendation for this machine, with its alternatives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EngineList {
    pub backend: BackendKind,
    pub top: Pair,
    pub alternatives: Vec<Pair>,
}

/// What the list was judged on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JudgedOn {
    Card,
    Processor { because: ProcessorBecause },
    Unknown,
}

/// Why the list was judged on the processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessorBecause {
    /// No graphics card was found (the graphics of a processor count only with 4 GiB of their own).
    NoCard,
    /// Cards were found, but none states its memory.
    CardMemoryUnknown,
}

/// The facts of this PC the judgement used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairMachine {
    pub judged_on: JudgedOn,
    /// The largest card's memory, MiB.
    pub card_mib: Option<u64>,
    pub cards: u32,
    pub ram_mib: Option<u64>,
    /// The free space of the disk the models folder is on, rounded down to a quarter of a GiB so
    /// that the snapshot does not change with every write.
    pub free_disk_bytes: Option<u64>,
}

/// What the speeds of the list rest on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairBasis {
    /// No pair shown has a measured speed.
    #[default]
    Estimated,
    /// At least one pair shown has a measured speed.
    Measured,
}

/// The recommendation `ProductSnapshot::pairs` carries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PairRecommendation {
    pub basis: PairBasis,
    pub machine: Option<PairMachine>,
    /// One per `Purpose`, in its order; empty from a producer that does not say.
    pub lists: Vec<PurposeList>,
    /// The candidate files of the data directory that could not be used, by file name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}
