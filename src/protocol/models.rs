//! The body of `GET /models`: the catalog the daemon runs on, with what is on disk for each
//! model.
//!
//! Like [`super::status`], one type for the daemon and its clients; the files in
//! `tests/fixtures/protocol/` pin the bytes. A reader is tolerant: a missing key or a `null`
//! where the type has no `Option` reads as the default, and a key this build does not know is
//! ignored. The two documents the daemon writes from its own state — `history_persistence` and
//! each row's `performance_history` — are tolerant in the wider way, of
//! [`super::history`]: a document this build does not read as its own stays the document.
//!
//! The document carries the catalog's `[roles]` table beside the rows: the names a client
//! of the inference port may write in a request's `model`, each with the model it dispatches to
//! and the mode it asks of it. A key the rows do not name, the table is empty.
//!
//! Each row also carries a `fit` object: the verdict on the row's launch against the
//! machine and the parts of the estimate where the launch places them. The list carries beside the
//! rows the one `fit_machine` object those verdicts were judged against. Both are the control
//! plane's, not the model list cache's: the plane writes them from the board sample of the same
//! publish, which is why a client of the cached document (the supervisor's own listing) reads
//! `null`, and a client of an older daemon with it. The machine's figures move with every MiB of
//! free memory and stand once per list, never on a row: a row that repeated them would change on
//! every publish and the list could never be held back from a client (`models_rev`). The dashboard
//! serves the same object a second time beside its `gpu` part, where a held list does not
//! hold it back: that copy is the card as of the poll, the one inside `models` the card as of the
//! list.
use super::de::null_default;
use super::history::{HistoryPersistenceDto, PerformanceHistoryDto};
use super::status::wire_enum;
use crate::backend_kind::fit_rules::ResolvedRule;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

wire_enum! {
    /// Whether a model can start now.
    Availability {
        Available = "available",
        /// The weights are fetched by the backend; nothing is checked on disk.
        Remote = "remote",
        /// The weights are not where the catalog says.
        Missing = "missing",
        /// The weights are there but the backend's program is not.
        BackendMissing = "backend-missing",
        /// The row is archived: its card is kept as a reference and its data was deleted on
        /// purpose. `available` is `false`, and the row is never listed to the public port.
        Archived = "archived",
    }
}

wire_enum! {
    /// How the launch of one `/models` row stands against the machine the daemon reads, judged by
    /// the daemon and not by the client. A launch that keeps its weights on the card is
    /// judged as the OOM preflight (`launcher::preflight`) judges the same launch: `gpu` is its
    /// "fits", `does_not_fit` its warning or its block. A launch that offloads part of its weights
    /// is the verdict's own rule, which the preflight does not apply (it lets such a switch go
    /// ahead): `does_not_fit` for weights past the card and the host memory together or for a cache
    /// and an allowance past the card's budget, `system_memory` otherwise.
    FitVerdict {
        /// The weights stay on the card, and the estimate stands within the memory the launch
        /// will have once the model that runs now gives its own back.
        Gpu = "gpu",
        /// The launch keeps part of its weights in system memory, the weights are within the card
        /// and the memory of the host together, and the cache and the engine's allowance stand
        /// within the card's budget.
        SystemMemory = "system_memory",
        /// More than the machine can place: what the card must hold (the estimate, or for an
        /// offload the cache and the allowance) is past the card's budget, or the weights are past
        /// the card and the host memory together.
        DoesNotFit = "does_not_fit",
    }
}

/// What one row's launch places where: the `fit` object of a `GET /models` row, written by the
/// control plane. `launcher::fit` judges it; `desktop::preview` draws the same finding on
/// a rail.
///
/// With no card read the verdict is [`FitVerdict::Unknown`], and a launch the estimate says
/// nothing about carries no split. The parts of the split add up to the row's `vram_estimate_mib`
/// for a launch that keeps its weights on the card, because they are the same arithmetic over the
/// same plan (`launch::estimate`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct FitDto {
    /// The verdict on the row's launch.
    #[serde(deserialize_with = "null_default")]
    pub verdict: FitVerdict,
    /// The parts of the estimate and where the launch puts them; `null` for a row the daemon has
    /// nothing to place (no weights on disk, an engine whose weights do not sit on the card).
    pub split: Option<FitSplitDto>,
    /// Set on a Pack row that RAM and VRAM hold but whose launch charges more Windows commit than
    /// the host has free: the row starts only if Windows grows the page file, and leaves almost no
    /// reservation for other programs. The verdict stays the placement's; absent where the host
    /// reports no commit (Linux), where the commit suffices and for every other rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_tight: Option<FitCommitDto>,
    /// Set on a Pack row that the card holds and that states a `--vram-reserve-mib` below the floor
    /// the setup writes for this card (`launcher::fit::screen_reserve`). The verdict stays the
    /// placement's; absent where the row states no reserve, the card is unread, or the rule has no
    /// such reserve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserve_short: Option<FitReserveDto>,
}

/// The reserve a Pack row states and the floor of its card, in MiB: the notice that a hand-written
/// row keeps less for the desktop and the browser than the setup does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FitReserveDto {
    pub stated_mib: u64,
    pub floor_mib: u64,
}

/// What a launch charges the host's commit and what the host still has free, in MiB (the shape of
/// the pair recommendation's `commit_tight` caution).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FitCommitDto {
    pub needs_mib: u64,
    pub free_mib: u64,
}

/// The parts of a row's launch, beside the rule that placed them: the typed hand-off from the
/// supervisor's row build to the control plane (`#[serde(skip)]`, never a wire field), which
/// judges it with `launcher::fit`. A row the plane reads with no hand-off (`null`) has nothing
/// to compare with the card and answers `unknown`.
///
/// The rule is the engine's fit data (`backend_kind::fit_rules`) with the launch's own figures
/// read into it: the resident rule needs the parts alone, the Pack, Share and Stream rules judge
/// the parts of a placement the estimate does not count, and they say **which** placement the
/// parts are, so the plane judges a Strata row's dense part and its experts by Strata's rule and
/// not by llama.cpp's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FitLaunch {
    /// The parts of the launch, placed where its rule says they stand.
    pub split: FitSplitDto,
    /// The rule that placed them.
    pub rule: ResolvedRule,
}

/// The machine the verdicts of one model list were judged against: the `fit_machine` object of
/// `GET /models`, beside the rows. Each figure is `null` when the host did not report it,
/// never a zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct FitMachineDto {
    /// The device memory a launch will have: what is free on the card, plus what the model that
    /// runs now holds on it, capped at the card — a restart gives that memory back (the reading of
    /// the profile preview's rail). `null` when the board was not read, and when a model
    /// runs whose holding the host did not report: the budget is then unknown.
    pub gpu_budget_mib: Option<u64>,
    /// The whole card, `null` when the board was not read.
    pub gpu_total_mib: Option<u64>,
    /// The device memory the model that runs now holds on the card, which the budget counts as
    /// free. `null` for a card with no model on it and for a model whose holding the host did not
    /// report: the two are not told apart here, and `GET /status` names the model that runs.
    pub gpu_held_by_model_mib: Option<u64>,
}

/// The parts of a row's estimate, in MiB, placed where its launch puts them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct FitSplitDto {
    /// The weights the card holds. `null` for a launch that offloads weights: the file's size
    /// says nothing about the share the engine moves up, so the daemon states none.
    pub weights_gpu_mib: Option<u64>,
    /// The weights system memory holds: `0` for a launch that keeps every weight on the card, and
    /// the size of the file on disk for one that offloads them. A launch of an engine that splits
    /// the model over the card and system memory (the Pack rule) adds the engine's own host part.
    pub weights_ram_mib: Option<u64>,
    /// The KV cache of the launch, which stands on the card: the context tokens the default
    /// launch's plan keeps (a shared pool counts its sized pool, a replicating engine one cache
    /// per slot), the figure the OOM preflight estimates with, **at the types the launch caches
    /// at and over the dimensions of the model file** (layers, key/value heads, head sizes, the
    /// sliding window of the layers that use one). A model whose file states too little is sized
    /// by a calibration of 16 KiB a token at f16, which is one measured model's cache and not
    /// this one's. `null` when the cache cannot be sized: a cache type the engine's table does
    /// not name, or a TurboQuant cache over a model whose file was not read — the verdict is then
    /// `unknown`.
    pub kv_mib: Option<u64>,
    /// The vision projector the card holds: the size of the `mmproj` file a launch loads onto the
    /// GPU, `0` for a launch that names none or keeps it in system memory, and `null` when the
    /// launch loads one whose file was not weighed — the estimate then says nothing, and the
    /// verdict is `unknown`. It stands on the card whatever the launch does with its weights, so
    /// it is stated for a launch that offloads them too.
    pub projector_mib: Option<u64>,
    /// The engine's own allowance, for the CUDA context and the compute buffers: the fixed part
    /// of the estimate, which stands on the card whatever the launch does with its weights, so it
    /// is stated for a launch that offloads them too.
    pub overhead_mib: Option<u64>,
}

wire_enum! {
    /// A built-in table of runtime modes (`ib mode`), by the word the catalog writes for it. A
    /// client that previews what a mode sets reads the table from this. The model row's
    /// `runtime_mode_profile` is the profile's **name**: a catalog may declare a profile of
    /// its own, and a name this build has no table of its own for is [`Self::Unknown`] to a client.
    RuntimeModeProfile {
        Qwen = "qwen",
        Qwen38 = "qwen38",
        Qwen40b = "qwen40b",
    }
}

impl RuntimeModeProfile {
    /// The built-in profile the word `word` names: [`Self::Unknown`] for any other name, which is
    /// what a profile of the catalog is to a client, as a word of a newer daemon always was. The
    /// words are the enum's own, so a new variant needs no second list;
    /// `runtime_modes::profile_wire_tests` pins this to the words the daemon writes.
    pub(crate) fn from_word(word: &str) -> Self {
        match word {
            word if word == Self::Qwen.as_str() => Self::Qwen,
            word if word == Self::Qwen38.as_str() => Self::Qwen38,
            word if word == Self::Qwen40b.as_str() => Self::Qwen40b,
            _ => Self::Unknown,
        }
    }
}

/// `GET /models`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ModelsDto {
    #[serde(deserialize_with = "null_default")]
    pub default_model: String,
    /// Whether the speed history can be written.
    pub history_persistence: HistoryPersistenceDto,
    #[serde(deserialize_with = "null_default")]
    pub models: Vec<ModelRowDto>,
    /// The catalog's `[roles]` table, in name order: every role name, the model it dispatches to
    /// and the mode it asks of it. Additive: a document written by a build without it
    /// reads as the empty table, and the table is what the gateway routes a name by (R-7). A
    /// `null` reads as that empty table too, as every other collection of this document does.
    #[serde(deserialize_with = "null_default")]
    pub roles: BTreeMap<String, RoleDto>,
    /// The machine the rows' `fit` verdicts were judged against, as of the publish that wrote this
    /// list. `null` from a daemon that serves the list without judging it: the
    /// supervisor's own cached document and every older daemon.
    pub fit_machine: Option<FitMachineDto>,
}

/// One `[roles]` entry, as the document states it. The name is the key of the table; it is a name
/// a client sends in a request's `model`, and the pair it carries is the whole of what the role
/// asks for: the model of the catalog, and a mode of that model's table (`null` when the role
/// names its model alone).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RoleDto {
    #[serde(deserialize_with = "null_default")]
    pub model: String,
    /// The runtime mode the role asks for.
    pub mode: Option<String>,
}

/// The origin one row was downloaded from: the `source` object of a `GET /models` row, the catalog's
/// `[models.source]` as the daemon writes it. A client that offers "download again" asks the hub for
/// `repo` at `revision`, takes the `files`, and verifies each against the `sha256` of the same
/// position. `repo` and `files` are what a source without digests carries; the two digests lists
/// are then empty, and the download verifies against the digest the hub publishes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SourceDto {
    /// The repository as `owner/name`.
    #[serde(deserialize_with = "null_default")]
    pub repo: String,
    /// The commit or tag it was taken at; `null` when the catalog recorded none.
    pub revision: Option<String>,
    /// The paths inside the repository, in the order the download asked for them.
    #[serde(deserialize_with = "null_default")]
    pub files: Vec<String>,
    /// The SHA-256 of each file, in the order of `files`; empty when none was recorded.
    #[serde(deserialize_with = "null_default")]
    pub sha256: Vec<String>,
}

/// One entry of the catalog.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ModelRowDto {
    #[serde(deserialize_with = "null_default")]
    pub key: String,
    #[serde(deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(deserialize_with = "null_default")]
    pub file: String,
    pub model_ref: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub alias: String,
    #[serde(deserialize_with = "null_default")]
    pub purpose: String,
    #[serde(deserialize_with = "null_default")]
    pub context: u32,
    /// What the launch states about its slots; `null` when the backend picks its own.
    pub parallel_slots: Option<u32>,
    pub slot_context: Option<u32>,
    /// How many requests the launch runs at once: the slot count it states, else the engine's
    /// own default; `null` when the engine does not say.
    pub effective_slots: Option<u32>,
    /// How the context is shared between those slots: `split_evenly`, `shared_pool` or
    /// `replicated`; `null` when the engine does not divide its context, and for a replicating
    /// engine whose launch states no count.
    pub slot_policy: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub quant: String,
    #[serde(deserialize_with = "null_default")]
    pub kv: String,
    #[serde(deserialize_with = "null_default")]
    pub backend: String,
    #[serde(deserialize_with = "null_default")]
    pub backend_kind: String,
    /// The engine the backend runs: `llama-cpp`, `vllm`, `ninfer`, `freetoken` or `strata`.
    /// PolyStrata keeps its `backend_kind` and is the `strata` family.
    #[serde(deserialize_with = "null_default")]
    pub engine_family: String,
    #[serde(deserialize_with = "null_default")]
    pub backend_runtime: String,
    pub backend_program: Option<String>,
    /// Whether a stop of a model of this row saves the model's state: the catalog's
    /// `[settings].prompt_cache`, the row's own `prompt_cache` and the backend's capability all
    /// say yes (`Config::prompt_cache_enabled`). A launch that states several slots is a worker
    /// pool, which is never snapshotted whatever this says. A client reads a daemon without the
    /// field as `false`.
    #[serde(deserialize_with = "null_default")]
    pub prompt_cache_enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub hint: String,
    #[serde(deserialize_with = "null_default")]
    pub traits: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub capabilities: Vec<String>,
    /// Whether the default launch reads images (`launch::vision::reads`): `true` when its command
    /// loads a reader (the projector of llama.cpp and Strata, the flag of NInfer), `false` when
    /// the engine can be told to and the launch does not, or the engine reads no images, and
    /// `null` when the engine decides by the model whether it does, and for a row whose launch
    /// does not resolve. The key is always there; a client of an older daemon reads it as `null`.
    pub vision: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub routing_status: String,
    #[serde(deserialize_with = "null_default")]
    pub preferred_roles: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub task_horizons: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub architecture: String,
    pub active_parameters_b: Option<u32>,
    /// The model's **total** parameters in billions, as the header of its GGUF file states them
    /// (`general.size_label`, else a parameter count, else the sum of its tensors): what a model
    /// can do is its total, while `active_parameters_b` is what a token reads of a mixture of
    /// experts. Absent when the artifact is no GGUF, is not here, or states no size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_parameters_b: Option<f64>,
    #[serde(deserialize_with = "null_default")]
    pub speed_tier: String,
    #[serde(deserialize_with = "null_default")]
    pub availability: Availability,
    #[serde(deserialize_with = "null_default")]
    pub available: bool,
    /// The second the row was archived, as UTC RFC 3339: `null` for a row that is not archived.
    /// It arrives with `availability: "archived"`, which is how a client tells a kept card from a
    /// row whose file simply went missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    /// The bytes the archive deleted: `null` for a row that is not archived, `0` for one whose
    /// artifact was already gone, and for one whose file stayed because another row uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freed_bytes: Option<u64>,
    /// The origin a download recorded, and the origin an archive confirmed: `null` for a row that
    /// names none. It is the fact of the row, not only of an archived one — a card that still has
    /// its weights says where they came from too — and it is what "download again" is asked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceDto>,
    #[serde(deserialize_with = "null_default")]
    pub artifact_available: bool,
    #[serde(deserialize_with = "null_default")]
    pub backend_executable: bool,
    pub local_path: Option<String>,
    /// What the weights take on disk; `null` for a remote model or one that is not there.
    pub artifact_bytes: Option<u64>,
    /// Whether the default-preset launch keeps part of the weights in system RAM, so that the
    /// size of the file is no estimate of the VRAM.
    #[serde(deserialize_with = "null_default")]
    pub offloads_weights: bool,
    /// The VRAM, in MiB, a launch of a model that has never run is expected to need: its weights
    /// on disk, a fixed allowance and the KV cache of the default launch (the OOM preflight's own
    /// estimate; `context` when the launch does not resolve). `null` when the weights are not
    /// known, when the backend keeps them outside VRAM, and when the launch offloads them.
    pub vram_estimate_mib: Option<u64>,
    /// How the row's launch stands against the machine the daemon reads: the verdict a card
    /// draws and the parts of the estimate where the launch places them. The control plane writes
    /// it from the board sample it publishes, so the row list's cache costs no GPU read.
    /// `null` from a daemon that serves the list without judging it — the supervisor's own cached
    /// document, and every older daemon — and a client then judges the row from
    /// `vram_estimate_mib` and the capacity it reads itself.
    pub fit: Option<FitDto>,
    /// The parts of the default launch's estimate beside the **rule** the supervisor worked them
    /// out with, as the engine's fit data states it for this launch: the one input of the row's
    /// `fit` that is a fact of the launch and not of the machine, so the plane compares the parts
    /// with the card and does no arithmetic of its own — and judges them by the rule that made
    /// them, which for a Strata, PolyStrata, vLLM or FreeToken row is not the resident rule the
    /// preflight uses. Not a wire field: it is the cached row's typed hand-off to the
    /// plane, and `fit.split` is what a client reads.
    #[serde(skip)]
    pub fit_launch: Option<FitLaunch>,
    /// The row's model and engine are on this PC and its default launch still cannot start as it
    /// is set up: the adapter refuses its arguments (a Strata row without its pack) or a file the
    /// launch names is missing (an Edge0 folder without one of its members). Not a wire field: the
    /// routing view leaves such a row out of the public port (`supervisor::views::routing_view`).
    #[serde(skip)]
    pub start_refused: bool,
    /// The name of the runtime mode profile this model's `ib mode` launch is rebuilt from: `null`
    /// for a model that has none, because it names no profile or its backend does not apply a mode
    /// by restarting. The built-in names are `qwen`, `qwen38` and `qwen40b`; a catalog declares
    /// profiles of its own, and their names are published as the catalog wrote them.
    pub runtime_mode_profile: Option<String>,
    /// What was measured of the model under its profile.
    pub performance_history: PerformanceHistoryDto,
}
