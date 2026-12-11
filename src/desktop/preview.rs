//! The profile preview of one model row: what a window shows before it saves an edit.
//!
//! Start at [`profile_preview`]. It takes the catalog of the app's configuration, a model key and
//! the knob edits the window is staging, and answers with the numbers and the facts of the row as
//! it would be: the VRAM estimate in its parts — the weights, the engine's allowance, the KV cache
//! **of the model's own dimensions at the types the edited launch caches at** and the vision
//! projector its card holds — the
//! ceiling of the row's own model (`max_context`, from its file, widened by the rope scaling the
//! launch applies), the card and the RAM as the caller measured them, a
//! verdict, every declared knob as editable, locked with its reason, or held by a raw argument,
//! the effective command with the flags an edit overrides struck and the new ones marked, the
//! precedence ladder, the warnings of the rules that need a fact of the model file, the one-time
//! argv diff of a first lift, and the identity change of the edit.
//!
//! The estimate is not a second opinion of the daemon's: [`estimate`] fills the same
//! `launcher::preflight::LaunchFacts` the OOM preflight judges the same plan with, and the
//! `launcher::fit_tests` parity matrix holds the two to one another, so a preset that changes the
//! cache type moves the rail, the row's `vram_estimate_mib` and the switch's warning by the
//! same figure. The model file is read **once** (the findings of the file rules and the facts the
//! cache and the ceiling are sized from are one read).
//!
//! It is `ib profile set`'s dry run and the `/models` row facts, run on a candidate catalog
//! *text*: the catalog file is read, the weights file's metadata is read, the projector the launch
//! loads is weighed, and **nothing is written**
//! — no catalog, no state file, no daemon call, no process. That is the invariant a caller must
//! keep: a preview never has an effect. The machine's memory is a fact the caller hands in
//! ([`MachineMemory::sample`] reads it off the daemon's dashboard by the model list's rule, so the
//! preview counts what the running model holds as coming free); `profile_preview` itself costs no
//! GPU helper run.
//!
//! The lift works on the file's own values, never on the loaded catalog: `${model_dir}` and
//! `${config_dir}` are expanded in the loaded one, and a machine path must not reach the file. The
//! after side is the rewritten text loaded the way the daemon will load it, so what is shown (paths
//! expanded) is what would run, and a text that would not load is refused.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::backend_kind::knobs::{Knob, KnobDecl, Precedence, ValueRule};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ConfigError, ModelConfig};
use crate::config_edit::PreparedConfigEdit;
use crate::host_config::ParsedCatalog;
use crate::launch::argv::{has_option, option_occurrences, wrapped_occurrences};
use crate::launch::follow::{Followed, follow_memory};
use crate::launch::knobs::{KnobSource, PrecedenceNote, RowKeys};
use crate::launch::kv_shape::KvShape;
use crate::launch::lift::{KnobEdit as LiftEdit, LiftError, Refusal, lift};
use crate::launch::max_context::{self, ModelCeiling};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::projector::ProjectorBytes;
use crate::launch::resolve::{profile_name, typed_row};
use crate::launch::{ArgSource, LaunchError, LaunchRequest};
use crate::launcher::fit::{board_holding, ram_margin};
use crate::launcher::identity::identity_diff;
use crate::launcher::plan::file_facts::read_metadata;
use crate::launcher::preflight::{projector_bytes, weights_on_disk};
use crate::model_file::gguf::GgufFacts;
use crate::model_profile::{WeightPlacement, weight_placement};
use crate::product::Cause;
use crate::profile_edit::{self, Lifted, PreparedText};
use crate::protocol::gpu::BoardMemory;

use super::preview_edits::StagedEdits;
use super::preview_reach::{ContextReach, reach_of};
use super::preview_reader::{self, StagedReader};
use super::side_by_side;
use super::untyped;

/// Where the window sends a person whose knob is locked: the row's raw arguments, which is the
/// Expert screen's own field. A link is a stable word, never a sentence.
const RAW_LINK: &str = "raw-args";

/// One knob the window wants to change: the field as the catalog names it (`sampling.temperature`,
/// `context_per_slot`, `placement.gpu_layers`) and the word for its value, as the catalog writes
/// it. The pair `profile_edit` takes, which `ProductAction::ApplyProfileEdits` carries too.
pub use crate::profile_edit::KnobEdit;

/// Who stated a value of a knob, lowest rank first. `Row` is the row's typed profile, which the
/// window edits; `Raw` is the row's own `args`, which outrank it in the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A raw argument of the catalog row.
    Raw,
    /// The row's typed profile.
    Row,
    /// The preset the launch uses.
    Preset,
    /// The request, or the runtime mode it carries.
    Request,
    /// No source stated it: the adapter's own, or what the engine does when nothing says.
    Default,
}

impl From<KnobSource> for Source {
    fn from(source: KnobSource) -> Self {
        match source {
            KnobSource::Raw => Self::Raw,
            KnobSource::Row => Self::Row,
            KnobSource::Preset => Self::Preset,
            KnobSource::Request => Self::Request,
            KnobSource::Default => Self::Default,
        }
    }
}

impl From<ArgSource> for Source {
    fn from(source: ArgSource) -> Self {
        match source {
            ArgSource::Model => Self::Raw,
            ArgSource::Preset => Self::Preset,
            ArgSource::Request => Self::Request,
        }
    }
}

/// The memory of the host the preview judges against, as far as it was reported. Every figure is
/// `None` when the host did not say: a card with no driver, a RAM figure the kernel did not give.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineMemory {
    /// Device memory of the card a model starts on.
    pub gpu_total_mib: Option<u64>,
    /// What is free on it now.
    pub gpu_free_mib: Option<u64>,
    /// What the model that is running holds: a restart frees it, so it counts as available and is
    /// shown as `held` on the rail. `None` when no model runs or what it holds cannot be read.
    pub gpu_held_by_model_mib: Option<u64>,
    /// System memory in all.
    pub ram_total_mib: Option<u64>,
    /// System memory the host reports as available.
    pub ram_free_mib: Option<u64>,
}

impl MachineMemory {
    /// The device memory a restart of the row's launch will have: what is free, plus what the model
    /// that is running holds, never more than the card. `None` when the free figure is unknown.
    pub fn available_mib(&self) -> Option<u64> {
        let free = self.gpu_free_mib?;
        Some(
            free.saturating_add(self.gpu_held_by_model_mib.unwrap_or(0))
                .min(self.gpu_total_mib.unwrap_or(u64::MAX)),
        )
    }

    /// The card and the model's holding of `board` (the daemon's dashboard), and the host's
    /// memory: the machine a preview judges against. The holding is the model list's rule
    /// (`launcher::fit::board_holding`), a switch unloads the running model, so its memory is not
    /// "other programs". A board the daemon could not read, or a daemon that answers nothing, leaves
    /// every GPU figure unknown, which is a verdict of `Unknown` and never a `nofit`.
    pub(crate) fn sample(board: &BoardMemory) -> Self {
        Self {
            gpu_total_mib: board.memory_total_mib,
            gpu_free_mib: board.memory_free_mib,
            gpu_held_by_model_mib: board_holding(board).mib(),
            ram_total_mib: crate::platform::machine::memory_total().map(bytes_to_mib),
            ram_free_mib: crate::platform::machine::memory_available().map(bytes_to_mib),
        }
    }
}

/// Where a preview reads from: the catalog file it edits and the machine it judges against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewSource {
    catalog: PathBuf,
    machine: MachineMemory,
}

impl PreviewSource {
    pub fn new(catalog: impl Into<PathBuf>, machine: MachineMemory) -> Self {
        Self {
            catalog: catalog.into(),
            machine,
        }
    }

    pub fn catalog(&self) -> &Path {
        &self.catalog
    }

    pub fn machine(&self) -> &MachineMemory {
        &self.machine
    }
}

/// The estimate of a launch that has never run, in the parts a rail draws. The arithmetic is
/// `launch::estimate`'s, the one the daemon publishes as `/models`' `vram_estimate_mib` and the
/// OOM preflight judges with: the weights on disk, a fixed allowance for the engine's own context
/// and buffers, the KV cache of the context **sized from the model file's dimensions at the types
/// the launch caches it at** (the Simple presets' `q8_0` is about half of the `f16` one; a file
/// that states too little is sized by a calibration of 16 KiB a token), and the vision projector
/// when the launch loads one onto the card. Nothing here restates it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Estimate {
    /// The weights on disk, `None` when the estimate says nothing about them: a backend whose
    /// weights are not on the card, a launch that keeps part of them in system RAM, a file that is
    /// not there.
    pub weights_mib: Option<u64>,
    /// The KV cache of the context, at the launch's cache types, over its slots when each of them
    /// holds the whole of it. `None` when the cache cannot be sized: a cache type the engine's
    /// table does not name (never counted as f16), or a TurboQuant cache over a model file that
    /// was not read. The whole estimate says nothing then.
    pub kv_mib: Option<u64>,
    /// The vision projector the card holds, in MiB: `Some(0)` for a launch that names none, or
    /// keeps it in system memory, and `None` when the launch loads a projector onto the card
    /// whose file is not there — a missing projector is unknown, never zero, and the whole
    /// estimate says nothing then.
    pub projector_mib: Option<u64>,
    /// The fixed allowance for the engine's context and compute buffers.
    pub engine_mib: u64,
    /// What the estimate does not name; nothing today, so a launch that needs more shows it.
    pub other_mib: u64,
    /// The whole estimate: `None` whenever the weights, the cache, or the projector the card holds,
    /// are not known.
    pub total_mib: Option<u64>,
}

/// How much context the row's model can serve: the length its own file states, widened by the
/// rope scaling the launch applies. A window stops its ladder of context sizes here; `None` is a
/// model file that said nothing, which is an unknown and never a small number, and a client then
/// keeps the ladder it has always shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaxContext {
    /// The tokens the launch can serve.
    pub tokens: u64,
    /// The launch's rope scaling takes the model past the length its file states.
    pub widened_by_rope_scaling: bool,
}

/// How the launch stands against the card. `Tight` is an estimate the free memory does not cover
/// and an empty card would; `NoFit` is one the whole card does not cover. The daemon's own preflight
/// (`launcher::preflight`) is the guard that refuses a switch; this is the rail's words, and it
/// never blocks anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Verdict {
    /// The estimate fits what the launch will have.
    Fits {
        /// The device memory the launch will have, in MiB.
        free_mib: u64,
    },
    /// The estimate exceeds what is free now, and an empty card would hold it. Also a launch that
    /// leaves the layer count to llama.cpp's own fit and whose estimate is past the whole card:
    /// the engine moves layers to system memory instead of failing.
    Tight {
        /// The device memory the launch will have, in MiB.
        free_mib: u64,
    },
    /// The estimate exceeds the whole card. The word is the mockup's: `nofit`.
    #[serde(rename = "nofit")]
    NoFit {
        /// How far the estimate is above the card, in MiB.
        shortfall_mib: u64,
    },
    /// Not enough is known to say: no estimate, or no card.
    Unknown,
}

/// Why a preview cannot answer, in words a window can show.
#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    /// The catalog could not be read, or does not load.
    #[error("cannot read the catalog {}: {source}", .path.display())]
    Catalog {
        /// The catalog of the app's configuration.
        path: PathBuf,
        #[source]
        /// The catalog layer's own error, kept whole.
        source: Cause,
    },
    /// The rewritten catalog does not load the way the daemon will load it.
    #[error("the catalog with the edit does not load: {source}")]
    Candidate {
        #[source]
        /// The catalog layer's own error.
        source: Cause,
    },
    /// The text edit the lift needs was refused: the file cannot be rewritten byte for byte.
    #[error("the catalog cannot be rewritten to show this edit: {source}")]
    Text {
        #[source]
        /// The text edit's own error.
        source: Cause,
    },
    /// The key names no row of the catalog.
    #[error("model {model} is not in the catalog")]
    UnknownModel {
        /// The key the window asked for.
        model: String,
    },
    /// The row is in the file, and another layer defines it: a preview of the file's row would
    /// show what does not run.
    #[error("model {model} is defined in the user catalog, not in the catalog being edited")]
    Shadowed {
        /// The row the file states.
        model: String,
    },
    /// The field is not one this engine declares, so nothing can be previewed for it.
    #[error("model {model} has no field `{field}`; the fields of {engine} are: {known}")]
    UnknownField {
        /// The row the edit is for.
        model: String,
        /// The field the window named.
        field: String,
        /// The engine of the row.
        engine: &'static str,
        /// The fields it declares, as the catalog names them.
        known: String,
    },
    /// The lift refused to move the arguments the edit needs, so the edit is not a spelling change.
    #[error("model {model}: {source}")]
    Lift {
        /// The row the edit is for.
        model: String,
        #[source]
        /// The lift's own error, kept whole.
        source: Cause,
    },
    /// More raw arguments are typed than a launch line holds.
    #[error(
        "{count} raw arguments are too many to preview; a launch line has at most {max} (a pasted file or log is not one)"
    )]
    TooManyArguments {
        /// How many tokens were typed.
        count: usize,
        /// The most a preview takes: [`MAX_ARGS`].
        max: usize,
    },
    /// The raw arguments typed are longer, taken together, than a launch line is.
    #[error(
        "the raw arguments are {bytes} bytes, too long to preview; a launch line has at most {max} bytes (a pasted file or log is not one)"
    )]
    ArgumentsTooLong {
        /// The bytes of all the tokens typed.
        bytes: usize,
        /// The most a preview takes: [`MAX_ARGS_BYTES`].
        max: usize,
    },
    /// More candidate launches than a preview answers for. The list is what prices the options
    /// of a page in one read of the model file, and a window asks for the options it draws.
    #[error("{count} options are too many to price at once; a page prices at most {max}")]
    TooManyCandidates {
        /// How many candidates were asked for.
        count: usize,
        /// The most one call answers: [`preview_costs::MAX_COST_CANDIDATES`].
        max: usize,
    },
    /// A typed raw argument states an option Inference Brain sets itself: the words of
    /// `backends::managed::ManagedArgument`.
    #[error(transparent)]
    Managed(Cause),
    /// A typed raw argument names an option the installed engine does not have: the engine would
    /// refuse it and the start would fail after the model that serves was stopped.
    #[error(
        "the raw argument `{option}` was refused: the installed engine does not know it, and would not start with it. Check the spelling or remove it"
    )]
    UnknownOption {
        /// The option as typed, without an inline value.
        option: String,
    },
    /// The launch of the row does not resolve, so there is nothing to preview.
    #[error("model {model}: {source}")]
    Launch {
        /// The row whose launch failed.
        model: String,
        #[source]
        /// The adapter's own error.
        source: Cause,
    },
}

/// The shared lift path's refusal, in the preview's words: the field, the lift and the text edit
/// are the preview's own doors; a refusal only `apply` makes (a schema v1 file, a catalog that
/// would not load) rides as the text edit's, because the preview shows what an edit would do to
/// the text, and the file's version is the first reason the answer is "nothing".
impl From<profile_edit::ProfileEditError> for PreviewError {
    fn from(error: profile_edit::ProfileEditError) -> Self {
        match error {
            profile_edit::ProfileEditError::UnknownField {
                model,
                field,
                engine,
                known,
            } => Self::UnknownField {
                model,
                field,
                engine,
                known,
            },
            profile_edit::ProfileEditError::Lift { model, source } => Self::Lift {
                model,
                source: Cause::new(source),
            },
            profile_edit::ProfileEditError::Text { source } => Self::Text {
                source: Cause::new(source),
            },
            other => Self::Text {
                source: Cause::new(other),
            },
        }
    }
}

/// Bytes of a file as whole MiB, the way the estimate counts them: a part of a MiB is dropped.
fn bytes_to_mib(bytes: u64) -> u64 {
    bytes / 1_048_576
}

/// What the window may do with one knob.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum KnobGate {
    /// A typed edit of the field is a spelling change the lift accepts.
    Editable,
    /// The lift refuses it: the reason is its own sentence, `link` names where to change it.
    Locked {
        /// Why the field cannot take a typed edit, as the lift words it.
        reason: String,
        /// The refusal as a stable word (`launch::lift::LiftError::refusal`), so that a window
        /// words its own page: `order_not_representable`, `carrier_in_tail`, `slot_count_unstated`,
        /// `slot_count_unreadable`, `no_typed_form`, `raw_outranks_key`, `ambiguous_abbreviation`,
        /// `unknown_field`, `value_refused`. `other` for a refusal this build has no word for.
        #[serde(default)]
        code: String,
        /// The profile field the refusal names, when it names one: the words of the code fill it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        /// The raw option the refusal names, when it names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        option: Option<String>,
        /// The control the window sends a person to instead: `raw-args`.
        link: String,
    },
    /// A raw argument of the row states the same setting and counts, because it comes later in
    /// the command: the typed control is the row's own, and shows the argument that holds it.
    SetByRaw {
        /// The option as the row wrote it.
        arg: String,
    },
}

/// One knob of the engine, as the row states it and as the window may change it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnobState {
    /// The field as the catalog names it (`sampling.temperature`), which is what an edit names.
    pub name: String,
    /// The knob the engine declares it under (`sampling`).
    pub knob: String,
    /// The fields of the knob that write this place of the profile, in the order declared.
    pub fields: Vec<String>,
    /// The value the launch runs with, as the command writes it; `None` when nothing states it and
    /// the engine has no default.
    pub value: Option<String>,
    /// Who stated it.
    pub source: Option<Source>,
    /// The words of the value rule, for a control that offers them: the value's `describe()`.
    pub takes: String,
    /// What the window may do with it.
    pub gate: KnobGate,
    /// The figure is bounded by the memory of the row and the row states one above it, so the
    /// launch carries the bound (`value`) and not the figure: it follows the memory.
    #[serde(default, skip_serializing_if = "is_false")]
    pub follows_memory: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl KnobState {
    /// Whether the field is locked: only a locked field carries a reason.
    pub fn is_locked(&self) -> bool {
        matches!(self.gate, KnobGate::Locked { .. })
    }
}

/// One visible piece of the effective command: an option with its value, and what to make of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgSpan {
    /// The tokens as the command writes them, one option and its value together.
    pub text: String,
    /// Who stated it: the row's arguments, its profile, the preset, the request, or no one.
    pub source: Source,
    /// The command states the option again later and that one counts: this span is overridden.
    pub struck: bool,
    /// The row's own `args` do not state it: the profile, the preset, a mode, or the adapter put
    /// it in the command.
    pub added: bool,
}

/// One rung of the precedence ladder: what a source stated, and whether it counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrecedenceRow {
    /// The knob the engine declares, `""` for a row of the ladder that names no knob.
    pub knob: String,
    /// The field of that knob, as the engine spells it.
    pub field: String,
    /// The value, as the command writes it.
    pub value: String,
    /// Who stated it.
    pub source: Source,
    /// Whether this is the reading the launch runs with.
    pub counts: bool,
    /// What the command does with it, when that is not simply "it counts".
    pub note: Option<String>,
}

/// A warning of the rules that tie options together, or judge them against a fact of the model
/// file: `R-02`, `R-09`, `R-10`. A warning changes nothing about the launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanWarning {
    /// The rule's number, as the knob mapping names it.
    pub rule: String,
    /// What the launch states that breaks it, in the line's words.
    pub detail: String,
    /// Why the rule holds.
    pub why: String,
}

/// What the row's arguments become, once, when a first typed edit lifts raw arguments into the
/// profile: the window shows this before it saves, because the row's text changes forever.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgvDiff {
    /// The `args` as the file states them.
    pub from: Vec<String>,
    /// The `args` as the edited row states them.
    pub to: Vec<String>,
    /// What left `args`, one entry per occurrence as it was written.
    pub lifted: Vec<String>,
}

/// The two ids an edit moves: the speed history keys the launch by, and the prompt cache by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityChange {
    /// The speed-history profile id, before and after.
    pub profile_id: IdPair,
    /// The prompt-cache identity, before and after.
    pub cache_id: IdPair,
}

/// One id before and after, and whether it moved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdPair {
    /// As the row is.
    pub from: String,
    /// As the edit leaves it.
    pub to: String,
    /// The two differ.
    pub changed: bool,
}

/// The whole preview of a row: the numbers, the states and the words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfilePreview {
    /// The key of the row the preview is for.
    pub model: String,
    /// The revision of the catalog text this preview was made from (`profile_edit::catalog_revision`).
    /// `ProductAction::ApplyProfileEdits` carries it back as `catalog_revision`, and the apply is
    /// refused when the file is not that text any more: what the person confirmed, the argv diff
    /// and the identity change included, is what gets written.
    #[serde(default)]
    pub catalog_revision: String,
    /// The engine it runs on, as the catalog names the backend.
    pub engine: String,
    /// For a backend whose raw options can split or replicate the context, the launch's total
    /// for the legacy catalog key. The editable knob itself always shows tokens per request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_context: Option<u32>,
    /// The estimate of a launch that has never run.
    pub estimate: Estimate,
    /// The most context the row's model can serve, from its own file: where a window's ladder of
    /// context sizes stops. `None` when the file states no length, which is an unknown.
    pub max_context: Option<MaxContext>,
    /// The launch's declared slot limit, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_slots: Option<u32>,
    /// How far the row's memory may reach, by the evidence of `pairs/context.toml`: the length the
    /// file states, how the launch's own rope words stand to the product, the matched family and
    /// the stops past the trained length where the table has a record for this model and engine.
    /// Absent when the file states no length, so a document written without the member is the same
    /// document (the window then behaves as it did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_reach: Option<ContextReach>,
    /// The card as the caller measured it.
    pub gpu: GpuFacts,
    /// The system memory as the caller measured it.
    pub ram: RamFacts,
    /// How the launch stands against the card.
    pub verdict: Verdict,
    /// Every field the engine declares, as the row states it and as the window may change it.
    pub knobs: Vec<KnobState>,
    /// The command the launch runs, in the pieces the window draws.
    pub effective_args: Vec<ArgSpan>,
    /// The ladder of what stated each value.
    pub precedence: Vec<PrecedenceRow>,
    /// The rules the launch breaks.
    pub warnings: Vec<PlanWarning>,
    /// The one-time argv diff a first lift makes, `None` for a preview that changes nothing.
    pub lift_required: Option<ArgvDiff>,
    /// The ids the edit moves, `None` when it moves neither.
    pub identity_change: Option<IdentityChange>,
    /// The raw arguments no typed field holds: each option the row's `args` state that the engine
    /// has no knob for, with the values it takes, as written. They go to the engine as written
    /// and nothing in the typed profile can change them. See [`super::untyped`]. Absent from the
    /// document when there are none, so a document written without the field is the same document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untyped_args: Vec<String>,
    /// The daemon's fit of this launch (`fit` of a `/models` row, `preview_fit`): the parts the
    /// engine's rule places and the verdict on them. What the window judges a launch by where the
    /// estimate says nothing (a launch that keeps experts in system memory). Absent when the rule
    /// has nothing to place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fit: Option<crate::protocol::models::FitDto>,
}

/// The system memory as the caller measured it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RamFacts {
    /// In all.
    pub total_mib: Option<u64>,
    /// What the host reports as available.
    pub free_mib: Option<u64>,
    /// What every judgement of system memory keeps free of any model, MiB
    /// ([`crate::launcher::fit::ram_margin::reserve_mib`] of the total; `None` with it): the page
    /// compares what the programs running now leave after the launch with it and holds no number.
    pub reserve_mib: Option<u64>,
}

/// The card as the caller measured it: what the rail draws, figure for figure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuFacts {
    /// Device memory of the card a model starts on.
    pub total_mib: Option<u64>,
    /// What is free on it now.
    pub free_mib: Option<u64>,
    /// What the model that is running holds, which a restart frees.
    pub held_by_model_mib: Option<u64>,
}

impl MachineMemory {
    /// The system memory figures, named as the answer names them.
    pub(crate) fn ram_facts(&self) -> RamFacts {
        RamFacts {
            total_mib: self.ram_total_mib,
            free_mib: self.ram_free_mib,
            reserve_mib: self.ram_total_mib.map(ram_margin::reserve_mib),
        }
    }

    /// The card figures, named as the answer names them.
    pub(crate) fn gpu_facts(&self) -> GpuFacts {
        GpuFacts {
            total_mib: self.gpu_total_mib,
            free_mib: self.gpu_free_mib,
            held_by_model_mib: self.gpu_held_by_model_mib,
        }
    }
}

/// The catalog as a preview reads it. `read` opens the catalog file, loads it the way the
/// daemon does, and takes the row twice: as the daemon sees it (paths expanded) and as the file
/// states it, which is what a lift works on. The prepared edit comes back beside it: publishing is
/// not this module's business, and the preview only needs the version stamp to build its candidate.
pub(crate) struct Catalog {
    pub(crate) config: Config,
    /// The row as the loaded catalog states it.
    pub(crate) row: ModelConfig,
    /// The same row as the file states it, placeholders unexpanded.
    pub(crate) file: ModelConfig,
    /// The file's text.
    pub(crate) original: String,
    /// The text the edits are made on: the file's, or the file's with the raw arguments the
    /// window is still typing in the row's `args` (see [`Self::stage_args`]).
    pub(crate) text: String,
    /// `original` parsed for the edits, made beside the load (`read`); handed over once, by
    /// [`Self::prepared_text`], while `text` is still `original`.
    document: Option<PreparedText>,
}

impl Catalog {
    pub(crate) fn read(
        source: &PreviewSource,
        model_key: &str,
    ) -> Result<(Self, PreparedConfigEdit), PreviewError> {
        let path = source.catalog();
        let prepared =
            PreparedConfigEdit::read(path).map_err(|error| catalog_failure(path, error))?;
        let original = prepared.original().to_owned();
        // the two reads of the text do not depend on each other: the editable document the edits
        // are made on is parsed (and its first edit's work done) while the loader reads the rows
        let (document, loaded) = side_by_side::both(
            || {
                // a text that does not parse is refused where the document is asked for
                // (`prepared_text`), which parses again
                PreparedText::parse(original.clone())
                    .ok()
                    .inspect(PreparedText::warm)
            },
            || load_parsed(path, &original),
        );
        let (config, parsed) = loaded.map_err(|error| catalog_failure(path, error))?;
        let row = config
            .resolve_model(model_key)
            .map_err(|_| PreviewError::UnknownModel {
                model: model_key.to_owned(),
            })?
            .clone();
        let file = parsed
            .models()
            .iter()
            .find(|model| model.key == row.key)
            .cloned()
            .ok_or(PreviewError::Shadowed {
                model: row.key.clone(),
            })?;
        Ok((
            Self {
                config,
                file,
                text: original.clone(),
                original,
                row,
                document,
            },
            prepared,
        ))
    }

    /// The text the edits are made on, parsed for them: every candidate of a list is derived from
    /// the one parse (`profile_edit::PreparedText`). The parse `read` made is the one handed over
    /// while the text is the file's own; staged arguments make another text, parsed here.
    pub(crate) fn prepared_text(&mut self) -> Result<PreparedText, PreviewError> {
        if self.text == self.original
            && let Some(document) = self.document.take()
        {
            return Ok(document);
        }
        PreparedText::parse(self.text.clone()).map_err(|error| {
            profile_edit::ProfileEditError::Text {
                source: error.into(),
            }
            .into()
        })
    }

    /// Puts the raw arguments being typed in place of the row's `args`, in the text the edits are
    /// made on and in the row as the file states it. The file itself is not touched, and the
    /// revision of the answer stays the file's. The saved plan the identity change is measured
    /// against stays the saved one.
    fn stage_args(&mut self, args: &[String]) -> Result<(), PreviewError> {
        let spec = self.row.backend_kind().spec();
        if let Some(refusal) = crate::backends::managed::managed_option(spec, args, &self.file.args)
        {
            return Err(PreviewError::Managed(Cause::new(refusal)));
        }
        // An option the installed engine does not know stops the start after the model
        // that serves was stopped. The engine's files say so cheaply; the row's own are kept.
        let typed: Vec<String> = args
            .iter()
            .filter(|arg| !self.file.args.contains(arg))
            .cloned()
            .collect();
        if let Some(option) = self
            .config
            .backend_runtime(&self.row)
            .ok()
            .and_then(|runtime| {
                crate::backends::builds::options::unknown_option(spec, runtime, &typed)
            })
        {
            return Err(PreviewError::UnknownOption { option });
        }
        self.text = profile_edit::with_args(&self.original, &self.file.key, args)
            .map_err(|source| profile_edit::ProfileEditError::Text { source })?;
        self.file.args = args.to_vec();
        Ok(())
    }
}

/// The catalog text `original` of the file at `path`, parsed once and loaded as the daemon loads
/// it, with the parse beside the load: the file's own rows are what a lift works on.
fn load_parsed(path: &Path, original: &str) -> Result<(Config, ParsedCatalog), ConfigError> {
    let parsed = ParsedCatalog::of_file(path, original)?;
    let config = Config::load_parsed(path, parsed.clone())?;
    Ok((config, parsed))
}

/// The catalog failure of a read that named no row: the words name the file.
pub(super) fn catalog_failure(
    path: &Path,
    error: impl std::error::Error + Send + Sync + 'static,
) -> PreviewError {
    PreviewError::Catalog {
        path: path.to_path_buf(),
        source: Cause::new(error),
    }
}

/// The plan of a row that describes itself and starts nothing: the built command as the adapter
/// renders it, exactly what `ib dry-run` prints for the row.
pub(super) fn preview_plan(config: &Config, row: &ModelConfig) -> Result<LaunchPlan, PreviewError> {
    let request = LaunchRequest {
        model: row.key.clone(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .map_err(|source: LaunchError| PreviewError::Launch {
        model: row.key.clone(),
        source: Cause::new(source),
    })
}

/// Who stated each value, by the list of arguments it came from, and the readings of the sources
/// together. The four lists are the ones the plan was resolved from, held here so that a span can
/// say where its option came from.
struct Stated {
    /// The row's typed profile, rendered into arguments.
    typed: Vec<String>,
    /// The row's raw `args`.
    raw: Vec<String>,
    /// The preset's arguments.
    preset: Vec<String>,
    /// The notes the typed render makes: a knob whose typed field the raw arguments state too.
    notes: Vec<PrecedenceNote>,
    /// The typed figures the launch lowered to the memory of the row (`launch::follow`).
    followed: Vec<Followed>,
}

impl Stated {
    fn of(config: &Config, row: &ModelConfig) -> Result<Self, PreviewError> {
        let spec = row.backend_kind().spec();
        let profile = row.profile.clone().unwrap_or_default();
        // The figures the memory bounds are lowered to it, as the launch renders them.
        let (profile, followed) = follow_memory(spec, &profile, row.context);
        let typed = typed_row(spec, &row.key, &profile, &row.args).map_err(|source| {
            PreviewError::Launch {
                model: row.key.clone(),
                source: Cause::new(source),
            }
        })?;
        let preset = config
            .presets
            .get(&config.settings.default_preset)
            .cloned()
            .unwrap_or_default();
        Ok(Self {
            notes: typed.notes,
            typed: typed.args,
            raw: row.args.clone(),
            preset,
            followed,
        })
    }

    /// Whether the launch lowered the typed figure of the field `knob`.`field` to the memory.
    fn follows(&self, knob: Knob, field: &str) -> bool {
        self.followed
            .iter()
            .any(|lowered| (lowered.knob, lowered.field) == (knob, field))
    }

    /// Who stated the option `flag` with `value`: the request beats the preset, the row's raw
    /// arguments beat its typed profile, and an option no source wrote is the engine's own.
    fn source(&self, option: Option<&str>, flag: &str, value: Option<&str>) -> Source {
        let states = |args: &[String]| states(args, option, flag, value);
        if states(&self.preset) {
            return Source::Preset;
        }
        if states(&self.raw) {
            return Source::Raw;
        }
        if states(&self.typed) {
            return Source::Row;
        }
        Source::Default
    }

    /// Whether the row's own `args` state the option.
    fn is_raw(&self, option: Option<&str>, flag: &str, value: Option<&str>) -> bool {
        states(&self.raw, option, flag, value)
    }
}

/// Whether `args` state `flag` with `value` (`None` for a flag that stands alone), in either
/// spelling, or behind `wrapper` for an option the engine's command line carries word by word.
fn states(args: &[String], wrapper: Option<&str>, flag: &str, value: Option<&str>) -> bool {
    if let Some(wrapper) = wrapper {
        return wrapped_occurrences(args, wrapper, &[flag])
            .into_iter()
            .any(|one| value.is_none() || one.value == value);
    }
    match value {
        Some(wanted) => option_occurrences(args, &[flag])
            .into_iter()
            .any(|(_, stated)| stated == Some(wanted)),
        None => has_option(args, flag),
    }
}

/// Everything one answer is built from: what the row is, what the edits made of it, the two plans,
/// the metadata of the file that plan names, and the sources that stated the values.
struct Built<'a> {
    source: &'a PreviewSource,
    catalog: &'a Catalog,
    lifted: &'a Lifted,
    /// The catalog with the edit applied, loaded the way the daemon loads it.
    after: &'a Config,
    /// The row as that catalog states it.
    row: &'a ModelConfig,
    /// The plan of the row as the file has it; `None` when the saved row cannot launch, which the
    /// staged edit may be the repair of (a PolyStrata row without its tokenizer, a bad raw option).
    before: Option<LaunchPlan>,
    /// The plan of the edited row, with the findings of the rules that read the weights file.
    plan: LaunchPlan,
    /// What the weights file of that launch states, read **once** here (the findings of the file
    /// rules and these facts are one read, `judge_and_read_model_file`) for the row's ceiling and
    /// the dimensions of its cache. `None` when the launch names no GGUF, when the file is not
    /// there, and when it cannot be parsed: an unknown, which is no figure and never a zero. This
    /// is the file's bounded key/value table (and the tensor names only for a launch that asks for
    /// an MTP head).
    facts: Option<GgufFacts>,
    /// The header of a model folder or native pack when the
    /// launch names no GGUF: the length the model was trained at, and nothing the estimate reads.
    header: Option<GgufFacts>,
    stated: Stated,
    /// The projector the estimate and the fit count: the staged picture reader when the window
    /// states one (`preview_reader`), else the one the plan's own command loads.
    projector: ProjectorBytes,
}

/// The most raw arguments a preview over typed arguments takes: far more than any launch line, and
/// far less than a pasted file, whose every keystroke would re-render the catalog text and scan the
/// knobs again.
pub const MAX_ARGS: usize = 1024;

/// The most bytes all the typed tokens may hold together.
pub const MAX_ARGS_BYTES: usize = 64 * 1024;

/// Refuses raw arguments larger than a launch line can be, in words, before any of them is parsed,
/// rendered into the catalog text or scanned.
fn check_args(args: &[String]) -> Result<(), PreviewError> {
    if args.len() > MAX_ARGS {
        return Err(PreviewError::TooManyArguments {
            count: args.len(),
            max: MAX_ARGS,
        });
    }
    let bytes = args.iter().map(String::len).sum::<usize>();
    if bytes > MAX_ARGS_BYTES {
        return Err(PreviewError::ArgumentsTooLong {
            bytes,
            max: MAX_ARGS_BYTES,
        });
    }
    Ok(())
}

/// The preview of the row `model_key` with `edits` applied, and nothing written.
pub fn profile_preview(
    source: &PreviewSource,
    model_key: &str,
    edits: &[KnobEdit],
) -> Result<ProfilePreview, PreviewError> {
    profile_preview_over(source, model_key, edits, None)
}

/// [`profile_preview`] over the raw arguments the window is still typing: with `args` the row's
/// `args` are those tokens, the typed `edits` lift out of them the way a save of both would, and
/// the whole answer (the effective command, the conflicts, the warnings of the rules, the ids the
/// edit moves, the arguments no typed field holds) is about the row as it would then be. Nothing is
/// saved, and the answer's `catalog_revision` is still the file's. `None` is the row as it is
/// saved, which is what [`profile_preview`] answers.
///
/// # Errors
///
/// [`PreviewError::TooManyArguments`] and [`PreviewError::ArgumentsTooLong`] for `args` of more
/// than [`MAX_ARGS`] tokens or [`MAX_ARGS_BYTES`] bytes, refused before anything is read; the
/// other [`PreviewError`]s as for [`profile_preview`].
pub fn profile_preview_over(
    source: &PreviewSource,
    model_key: &str,
    edits: &[KnobEdit],
    args: Option<&[String]>,
) -> Result<ProfilePreview, PreviewError> {
    profile_preview_staged(source, model_key, edits, args, None)
}

/// [`profile_preview_over`] with the picture reader the window has staged but not applied
/// (`preview_reader::StagedReader`): the estimate and the fit count its bytes (on) or none (off)
/// where the saved row's own command would count the projector it names. `None` is the row as it
/// is saved.
///
/// # Errors
///
/// As for [`profile_preview_over`].
pub fn profile_preview_staged(
    source: &PreviewSource,
    model_key: &str,
    edits: &[KnobEdit],
    args: Option<&[String]>,
    reader: Option<StagedReader>,
) -> Result<ProfilePreview, PreviewError> {
    profile_preview_edited(
        source,
        model_key,
        &StagedEdits::setting(edits),
        args,
        reader,
    )
}

/// [`profile_preview_staged`] with the fields that leave the row beside the fields to set
/// ([`StagedEdits`]): the `unset` fields are taken out of the row first (their raw occurrences out
/// of `args`, their typed place cleared), then `set` is applied, and the answer is about the row as
/// that leaves it. This is what the Memory slider sends to go back below a model's trained length.
///
/// # Errors
///
/// As for [`profile_preview_over`]; a field to leave that the engine does not declare, or the
/// memory itself, is [`PreviewError::UnknownField`].
pub fn profile_preview_edited(
    source: &PreviewSource,
    model_key: &str,
    edits: &StagedEdits,
    args: Option<&[String]>,
    reader: Option<StagedReader>,
) -> Result<ProfilePreview, PreviewError> {
    if let Some(args) = args {
        check_args(args)?;
    }
    let (mut catalog, prepared) = Catalog::read(source, model_key)?;
    if let Some(args) = args {
        catalog.stage_args(args)?;
    }
    let lifted = profile_edit::lift_all_with(
        catalog.row.backend_kind().spec(),
        &catalog.file,
        &edits.unset,
        &edits.set,
    )?;
    let candidate = catalog
        .prepared_text()?
        .candidate_text(&catalog.file, &lifted)?;
    let after =
        prepared
            .loaded_parsed(candidate.parsed)
            .map_err(|error| PreviewError::Candidate {
                source: Cause::new(error),
            })?;
    let row = after
        .resolve_model(model_key)
        .map_err(|error| PreviewError::Candidate {
            source: Cause::new(error),
        })?;
    // A saved row that cannot launch is refused through `plan` when nothing is staged; staged
    // arguments that repair it preview, with no ids to move from.
    // best effort: the saved row's plan only says which ids an edit moves
    let before = preview_plan(&catalog.config, &catalog.row).ok();
    let mut plan = preview_plan(&after, row)?;
    let facts = plan.judge_and_read_model_file();
    // Model folders and native Basalt packs also state a length in their own metadata.
    let header = facts
        .is_none()
        .then(|| {
            super::model_header::native_facts(&plan)
                .map(|facts| (*facts).clone())
                .or_else(|| read_metadata(&plan))
        })
        .flatten();
    let stated = Stated::of(&after, row)?;
    let projector = preview_reader::counted(reader, &plan);
    Ok(assemble(&Built {
        source,
        catalog: &catalog,
        lifted: &lifted,
        after: &after,
        row,
        before,
        plan,
        facts,
        header,
        stated,
        projector,
    }))
}

/// The answer, from the parts.
fn assemble(parts: &Built<'_>) -> ProfilePreview {
    let estimate = estimate(parts);
    let machine = *parts.source.machine();
    let knobs = knob_states(parts);
    let file = parts.facts.as_ref().or(parts.header.as_ref());
    ProfilePreview {
        catalog_context: match parts.plan.spec().caps.slot_context {
            crate::backend_kind::capabilities::SlotContext::SplitOrReplicated { .. } => parts
                .plan
                .command_states(Knob::Slots, "ceiling")
                .and_then(|value| value.parse().ok()),
            _ => None,
        },
        model: parts.row.key.clone(),
        catalog_revision: profile_edit::catalog_revision(&parts.catalog.original),
        engine: parts.row.backend_kind().as_str().to_owned(),
        estimate,
        max_context: file
            .and_then(|facts| max_context::of_plan(&parts.plan, facts))
            .map(MaxContext::from),
        max_slots: parts.plan.admission().hard_limit,
        context_reach: reach_of(parts.row, &parts.plan, file, &knobs),
        gpu: machine.gpu_facts(),
        ram: machine.ram_facts(),
        verdict: verdict(&estimate, &machine, auto_fit(&parts.plan)),
        knobs,
        effective_args: arg_spans(parts),
        precedence: ladder(parts),
        warnings: warnings(&parts.plan),
        lift_required: argv_diff(parts),
        identity_change: identity(parts),
        untyped_args: untyped::untyped_args(parts.plan.spec(), &parts.lifted.row.args),
        fit: super::preview_fit::staged_fit(
            parts.after,
            parts.row,
            &parts.plan,
            parts.facts.as_ref(),
            (&machine, parts.projector),
        ),
    }
}

/// The estimate of the edited launch, in its parts: the weights as the candidate catalog's model
/// directory holds them, the cache of the context the launch serves at the precision it caches
/// at, the projector its card holds, and the fixed allowance. The arithmetic is the daemon's
/// (`launch::estimate` over the launch's plan), not a second opinion of it, and it is the one
/// figure the OOM preflight judges the same launch with.
fn estimate(parts: &Built<'_>) -> Estimate {
    let (after, row, plan) = (parts.after, parts.row, &parts.plan);
    estimate_counting(after, row, plan, (parts.facts.as_ref(), parts.projector))
}

/// The estimate of one launch in the parts a rail draws, from the catalog that row lives in, the
/// row as that catalog states it, the resolved plan of that launch and the metadata of the model
/// file it names (read by the caller, `None` when there is none).
///
/// This is the **one** arithmetic the desktop answers with: [`estimate`] fills a profile preview,
/// and [`super::preview_costs`] fills one option of a list of candidates with it, so a preset that
/// moves the cache type moves the rail, the card of the preset and the daemon's published figure
/// by the same number. Nothing here restates `launch::estimate`'s arithmetic, and no caller of
/// this repeats it.
pub(crate) fn estimate_of(
    after: &Config,
    row: &ModelConfig,
    plan: &LaunchPlan,
    facts: Option<&GgufFacts>,
) -> Estimate {
    estimate_counting(after, row, plan, (facts, projector_bytes(plan)))
}

/// [`estimate_of`] counting the `projector` it is given, the model file's metadata beside it: the
/// one the plan's command loads for a saved row, the staged reader's for a preview that has one.
fn estimate_counting(
    after: &Config,
    row: &ModelConfig,
    plan: &LaunchPlan,
    counted: (Option<&GgufFacts>, ProjectorBytes),
) -> Estimate {
    let (facts, projector) = counted;
    let weights = weights_on_disk(after, row);
    let shape = facts.and_then(KvShape::of);
    let mut launch = plan.estimate_facts(projector).with_shape(shape);
    if launch.flags.host_ple
        && let Some(path) = row.local_artifact(&after.settings.model_dir)
    {
        let qwen4 = facts.is_some_and(|facts| facts.architecture.as_deref() == Some("qwen4exp"));
        if qwen4 {
            launch = launch.with_weights(super::preview_fit::weights_of(&path, facts));
        }
        launch.native_table_bytes = crate::model_file::ninfer::ple_bytes(&path);
    }
    let figures = launch.parts(plan.built().backend, weights, plan.facts().offloads_weights);
    let named = figures
        .weights_mib
        .unwrap_or(0)
        .saturating_add(figures.kv_mib.unwrap_or(0))
        .saturating_add(figures.projector_mib.unwrap_or(0))
        .saturating_add(figures.engine_mib);
    Estimate {
        weights_mib: figures.weights_mib,
        kv_mib: figures.kv_mib,
        projector_mib: figures.projector_mib,
        engine_mib: figures.engine_mib,
        other_mib: figures
            .total_mib
            .map_or(0, |total| total.saturating_sub(named)),
        total_mib: figures.total_mib,
    }
}

impl From<ModelCeiling> for MaxContext {
    /// The row's ceiling as the window reads it: the same two figures, in the shell's words.
    fn from(ceiling: ModelCeiling) -> Self {
        Self {
            tokens: ceiling.tokens,
            widened_by_rope_scaling: ceiling.widened_by_rope_scaling,
        }
    }
}

/// Whether the launch leaves the layer count to llama.cpp's own fit: the engine then fills the
/// card first and moves layers to system memory when the estimate does not fit it.
pub(crate) fn auto_fit(plan: &LaunchPlan) -> bool {
    weight_placement(plan.built().backend, &plan.built().args) == WeightPlacement::AutoFit
}

/// The verdict on the estimate against the card: the whole card, not what is free, decides
/// `NoFit`, because a restart of the model frees what it holds. An estimate that says nothing, or
/// a card the host did not report, says nothing here either.
///
/// A launch that leaves the layer count to the engine (`auto_fit`) does not fail past the card:
/// the engine puts the layers that fit there and the rest, with their cache, in system memory,
/// slower. So the estimate past the card is `Tight` for it, and `NoFit` only where the engine
/// cannot load it at all (`engine_cannot_load`): the row's `does_not_fit` of the same launch.
pub(crate) fn verdict(estimate: &Estimate, machine: &MachineMemory, auto_fit: bool) -> Verdict {
    let (Some(total), Some(available)) = (estimate.total_mib, machine.available_mib()) else {
        return Verdict::Unknown;
    };
    let spills = auto_fit && !engine_cannot_load(estimate, machine, available);
    match machine.gpu_total_mib {
        Some(card) if total > card && !spills => Verdict::NoFit {
            shortfall_mib: total - card,
        },
        _ if total > available => Verdict::Tight {
            free_mib: available,
        },
        _ => Verdict::Fits {
            free_mib: available,
        },
    }
}

/// Whether llama.cpp's fit has nothing to move that would make the launch load: the weights and
/// the cache together are more than the card and the host memory hold (unknown when either total
/// is, which is not "past it"), or the allowance and the projector, which stay on the card, are
/// more than it will have.
fn engine_cannot_load(estimate: &Estimate, machine: &MachineMemory, available: u64) -> bool {
    let movable = estimate
        .weights_mib
        .unwrap_or(0)
        .saturating_add(estimate.kv_mib.unwrap_or(0));
    let past_the_machine = match (machine.gpu_total_mib, machine.ram_total_mib) {
        (Some(card), Some(ram)) => movable > card.saturating_add(ram),
        _ => false,
    };
    let fixed = estimate
        .engine_mib
        .saturating_add(estimate.projector_mib.unwrap_or(0));
    past_the_machine || fixed > available
}

/// The one-time argv diff a first lift makes: what the row's `args` become when the edit moves raw
/// arguments into the typed profile. `None` for a preview that stages no edit at all.
fn argv_diff(parts: &Built<'_>) -> Option<ArgvDiff> {
    let lifted = &parts.lifted.result;
    if lifted.writes.is_empty() && lifted.lifted.is_empty() {
        return None;
    }
    Some(ArgvDiff {
        from: parts.catalog.file.args.clone(),
        to: parts.lifted.row.args.clone(),
        lifted: lifted.lifted.clone(),
    })
}

/// The two ids the edit moves, when it moves either: the speed history's profile and the prompt
/// cache's identity. A sampling edit moves neither, and the preview then says nothing about ids.
fn identity(parts: &Built<'_>) -> Option<IdentityChange> {
    let diff = identity_diff(
        (&parts.catalog.config, parts.before.as_ref()?),
        (parts.after, &parts.plan),
    )?;
    let pair = |(from, to): &(String, String)| IdPair {
        from: from.clone(),
        to: to.clone(),
        changed: from != to,
    };
    let profile_id = pair(&diff.profile);
    let cache_id = pair(&diff.cache);
    (profile_id.changed || cache_id.changed).then_some(IdentityChange {
        profile_id,
        cache_id,
    })
}

/// The rules the edited launch breaks, in the order the launch states them. A launch is never
/// refused for one of them: these are the warnings the window lists under the field.
fn warnings(plan: &LaunchPlan) -> Vec<PlanWarning> {
    plan.knobs()
        .findings
        .iter()
        .map(|finding| PlanWarning {
            rule: finding.rule.to_owned(),
            detail: finding.detail.clone(),
            why: finding.why.to_owned(),
        })
        .collect()
}

/// The place of the profile a declaration writes, as the catalog names it. A field the profile has
/// no place for keeps the engine's own name, and shows locked.
fn profile_field(decl: &KnobDecl) -> String {
    profile_name(decl.knob, decl.field)
        .unwrap_or(decl.field)
        .to_owned()
}

/// The first spelling of `decl` the row states in its own `args`, as the row wrote it.
fn raw_spelling(args: &[String], decl: &KnobDecl) -> Option<String> {
    decl.flags
        .iter()
        .chain(decl.off)
        .find(|flag| states(args, decl.wrapper, flag, None))
        .map(|flag| (*flag).to_owned())
}

/// Why a typed edit of `decl` is refused on this row: the probe is the same lift the edit would
/// run, with the value the row states (else a word the value rule admits), so a field whose group
/// cannot move out of `args` in its order, or that a carrier sets too, comes back locked. The
/// refusal is the lift's own data (PL1): the code a window words, and the sentence the CLI prints.
/// A refusal about the probe's word is no lock.
fn lift_refusal(parts: &Built<'_>, decl: &KnobDecl) -> Option<Refusal> {
    let edit = LiftEdit {
        knob: decl.knob,
        field: decl.field,
        value: probe_value(parts, decl),
    };
    let mut profile = parts.catalog.file.profile.clone().unwrap_or_default();
    let keys = RowKeys {
        context: Some(parts.catalog.file.context),
        ..RowKeys::default()
    };
    let row = &parts.catalog.file;
    match lift(parts.plan.spec(), &row.args, &mut profile, &edit, &keys) {
        Ok(_) => None,
        Err(LiftError::ValueRefused { .. }) => None,
        Err(error) => Some(error.refusal()),
    }
}

/// The value a probe edit carries: what the launch reads for the field, the engine's default, or a
/// word the field's value rule admits.
fn probe_value(parts: &Built<'_>, decl: &KnobDecl) -> String {
    stated(parts, decl)
        .map(|(value, _)| value)
        .or(decl.default.map(str::to_owned))
        .unwrap_or_else(|| sample(decl.value))
}

/// What the launch reads for a field, as the plan attributes it, and who stated that value.
fn stated(parts: &Built<'_>, decl: &KnobDecl) -> Option<(String, Source)> {
    parts
        .plan
        .knobs()
        .readings
        .iter()
        .find(|reading| (reading.knob, reading.field) == (decl.knob, decl.field))
        .map(|reading| (reading.value.clone(), reading.source.into()))
}

/// A word a value rule admits, for a probe of a field nothing states.
fn sample(rule: ValueRule) -> String {
    match rule {
        ValueRule::Flag => "on".to_owned(),
        ValueRule::OneOf(words) => words.first().copied().unwrap_or("on").to_owned(),
        ValueRule::UInt { min, .. } => min.to_string(),
        ValueRule::UIntBelowContext | ValueRule::UIntAtMostContext => "1".to_owned(),
        ValueRule::Float { min, .. } => min.to_string(),
        ValueRule::FloatAbove { min, .. } => format!("{min}1").replace(".01", ".5"),
        ValueRule::AnyOf(rules) => rules.first().copied().map(sample).unwrap_or_default(),
        ValueRule::NonEmpty | ValueRule::Text => "x".to_owned(),
        ValueRule::JsonObject => "{}".to_owned(),
    }
}

/// The state of every field the engine declares, gathered by the place of the profile it writes.
fn knob_states(parts: &Built<'_>) -> Vec<KnobState> {
    let mut drafts: Vec<Draft> = Vec::new();
    for decl in parts.plan.spec().knobs {
        let declared = declared(parts, decl);
        let name = profile_field(decl);
        match drafts.iter_mut().find(|draft| draft.name == name) {
            Some(draft) => draft.add(&declared),
            None => drafts.push(Draft::new(&declared)),
        }
    }
    drafts.into_iter().map(Draft::finish).collect()
}

/// What `decl` says about its field on the row of this preview: is it stated raw, does a typed edit
/// of it lift at all, and what does the launch read for it.
fn declared(parts: &Built<'_>, decl: &'static KnobDecl) -> Declared {
    let (value, source) = match stated(parts, decl) {
        Some((value, source)) => (Some(value), Some(source)),
        None => (None, None),
    };
    let value = if decl.row_key == Some(crate::backend_kind::knobs::RowKey::Context)
        && matches!(
            parts.plan.spec().caps.slot_context,
            crate::backend_kind::capabilities::SlotContext::SplitOrReplicated { .. }
        ) {
        parts
            .plan
            .facts()
            .window
            .request_ceiling
            .map(|tokens| tokens.to_string())
            .or(value)
    } else {
        value
    };
    Declared {
        decl,
        raw: raw_spelling(&parts.catalog.file.args, decl),
        refused: lift_refusal(parts, decl),
        follows: parts.stated.follows(decl.knob, decl.field),
        value,
        source,
    }
}

/// What one declaration says about its field on this row: the raw argument that states it, the
/// refusal of a typed edit of it, and the value the launch reads with the source that stated it.
struct Declared {
    decl: &'static KnobDecl,
    raw: Option<String>,
    refused: Option<Refusal>,
    /// The typed figure was lowered to the memory of the row.
    follows: bool,
    value: Option<String>,
    source: Option<Source>,
}

/// What the declarations that write one place of the profile say together.
struct Draft {
    name: String,
    knob: String,
    fields: Vec<String>,
    takes: String,
    value: Option<String>,
    source: Option<Source>,
    /// A spelling of the group the row states in its own `args`.
    raw: Option<String>,
    /// One refusal per field of the group whose typed edit is refused.
    refused: Vec<Refusal>,
    /// A field of the group carries a figure lowered to the memory.
    follows: bool,
}

impl Draft {
    fn new(declared: &Declared) -> Self {
        Self {
            name: profile_field(declared.decl),
            knob: declared.decl.knob.name().to_owned(),
            fields: vec![declared.decl.field.to_owned()],
            takes: declared.decl.value.describe(),
            source: declared.source,
            value: declared.value.clone(),
            raw: declared.raw.clone(),
            refused: declared.refused.clone().into_iter().collect(),
            follows: declared.follows,
        }
    }

    fn add(&mut self, declared: &Declared) {
        self.fields.push(declared.decl.field.to_owned());
        if self.value.is_none() {
            self.value = declared.value.clone();
            self.source = declared.source;
        }
        if self.raw.is_none() {
            self.raw = declared.raw.clone();
        }
        if let Some(reason) = &declared.refused {
            self.refused.push(reason.clone());
        }
        self.follows |= declared.follows;
    }

    /// Locked when no field of the group can be lifted at all; the raw argument's badge when the
    /// row states the group itself; editable otherwise. A locked gate carries the refusal's code and
    /// the names its words fill, beside the sentence, so that a window answers in its own language.
    fn gate(&self) -> KnobGate {
        if let Some(first) = self
            .refused
            .first()
            .filter(|_| self.refused.len() == self.fields.len())
        {
            return KnobGate::Locked {
                reason: first.text.clone(),
                code: first.code.to_owned(),
                field: first.field.clone(),
                option: first.option.clone(),
                link: RAW_LINK.to_owned(),
            };
        }
        match &self.raw {
            Some(arg) => KnobGate::SetByRaw { arg: arg.clone() },
            None => KnobGate::Editable,
        }
    }

    fn finish(self) -> KnobState {
        let gate = self.gate();
        KnobState {
            name: self.name,
            knob: self.knob,
            fields: self.fields,
            value: self.value,
            source: self.source,
            takes: self.takes,
            gate,
            follows_memory: self.follows,
        }
    }
}

/// Every occurrence of a declaration's spellings in `args`, in order, each with the tokens it takes
/// and the value it reads (`on` and `off` for a flag that stands alone).
pub(super) fn occurrences(args: &[String], decl: &KnobDecl) -> Vec<(usize, usize, Option<String>)> {
    let standing = |names: &[&str], reads: &str| -> Vec<(usize, usize, Option<String>)> {
        args.iter()
            .enumerate()
            .filter(|(_, arg)| names.contains(&arg.as_str()))
            .map(|(index, _)| (index, 1, Some(reads.to_owned())))
            .collect()
    };
    let mut found = if let Some(wrapper) = decl.wrapper {
        wrapped_occurrences(args, wrapper, decl.flags)
            .into_iter()
            .map(|one| (one.start, one.len, one.value.map(str::to_owned)))
            .collect()
    } else if decl.value == ValueRule::Flag {
        standing(decl.flags, "on")
    } else {
        option_occurrences(args, decl.flags)
            .into_iter()
            .map(|(index, value)| {
                let inline = args[index].contains('=');
                let len = if inline || value.is_none() { 1 } else { 2 };
                (index, len, value.map(str::to_owned))
            })
            .collect()
    };
    found.extend(standing(decl.off, "off"));
    found.sort_by_key(|(index, _, _)| *index);
    found
}

/// The occurrences of `decl` in `args` that the engine acts on: the first, the last, or every one,
/// by the field's declared precedence.
fn counting(decl: &KnobDecl, found: &[(usize, usize, Option<String>)]) -> Vec<usize> {
    match decl.precedence {
        Precedence::FirstWins => found.first().map(|found| vec![found.0]).unwrap_or_default(),
        Precedence::LastWins => found.last().map(|found| vec![found.0]).unwrap_or_default(),
        Precedence::Accumulate => found.iter().map(|found| found.0).collect(),
    }
}

/// The command the edited launch runs, in the pieces the window draws: every option with its value
/// is one span, struck when the command states it again later and that one counts, marked new when
/// the row's own `args` do not state it. The command is the one a start runs
/// (`LaunchPlan::started`: the decorations and the private port behind the gateway), not the
/// catalog's rendering, so the page states what the start line states.
fn arg_spans(parts: &Built<'_>) -> Vec<ArgSpan> {
    let started = crate::inference_gateway::private_port(parts.plan.built().port)
        .map(|backend_port| parts.plan.started(backend_port));
    let args = match &started {
        Ok(plan) => plan.command().args.as_slice(),
        // A row on port 0 has no private port: its rendering is all there is to show.
        Err(_) => parts.plan.built().args.as_slice(),
    };
    let mut taken = vec![false; args.len()];
    let mut spans: Vec<(usize, ArgSpan)> = Vec::new();
    for decl in parts.plan.spec().knobs {
        let found = occurrences(args, decl);
        let counted = counting(decl, &found);
        for (index, len, value) in found {
            for slot in taken.iter_mut().skip(index).take(len) {
                *slot = true;
            }
            let flag = flag_of(&args[index + usize::from(decl.wrapper.is_some())]);
            spans.push((
                index,
                ArgSpan {
                    text: args[index..index + len].join(" "),
                    source: parts.stated.source(decl.wrapper, &flag, value.as_deref()),
                    struck: !counted.contains(&index),
                    added: !parts.stated.is_raw(decl.wrapper, &flag, value.as_deref()),
                },
            ));
        }
    }
    spans.extend(
        args.iter()
            .enumerate()
            .filter(|(index, _)| !taken[*index])
            .map(|(index, token)| (index, plain_span(parts, token))),
    );
    spans.sort_by_key(|(index, _)| *index);
    spans.into_iter().map(|(_, span)| span).collect()
}

/// The span of a token no declaration lists: a positional artifact, a raw option the engine has no
/// knob for, or the value of one of them.
fn plain_span(parts: &Built<'_>, token: &str) -> ArgSpan {
    let flag = flag_of(token);
    ArgSpan {
        text: token.to_owned(),
        source: parts.stated.source(None, &flag, None),
        struck: false,
        added: !parts.stated.is_raw(None, &flag, None),
    }
}

/// The option name a token spells, without its inline value.
fn flag_of(token: &str) -> String {
    token.split('=').next().unwrap_or(token).to_owned()
}

/// The ladder: what each source stated, which of it the command carries and counts, and the notes
/// about a source that lost. `ib profile set` prints only some of the notes; the window shows them
/// all, which is what the rule-9 register of `docs/development/style.md` records for this module.
fn ladder(parts: &Built<'_>) -> Vec<PrecedenceRow> {
    let settled = parts.plan.knobs();
    let mut rows: Vec<PrecedenceRow> = settled
        .readings
        .iter()
        .map(|reading| PrecedenceRow {
            knob: reading.knob.name().to_owned(),
            field: reading.field.to_owned(),
            value: reading.value.clone(),
            source: Source::from(reading.source),
            counts: true,
            note: None,
        })
        .collect();
    rows.extend(settled.dropped.iter().map(|reading| PrecedenceRow {
        knob: reading.knob.name().to_owned(),
        field: reading.field.to_owned(),
        value: reading.value.clone(),
        source: Source::from(reading.source),
        counts: false,
        note: Some(
            "a source stated it, and the command the engine is given does not carry it".to_owned(),
        ),
    }));
    let mut notes: Vec<PrecedenceNote> = settled.precedence.clone();
    for note in &parts.stated.notes {
        if !notes.contains(note) {
            notes.push(note.clone());
        }
    }
    rows.extend(notes.iter().map(note_row));
    rows
}

/// One note of the ladder, with the knob, option and source it speaks of.
fn note_row(note: &PrecedenceNote) -> PrecedenceRow {
    let (knob, field, source) = match note {
        PrecedenceNote::RawOverridesTyped { knob } => {
            (knob.name().to_owned(), String::new(), Source::Raw)
        }
        PrecedenceNote::PresetArgumentIgnored { option, .. } => {
            (String::new(), option.clone(), Source::Preset)
        }
        PrecedenceNote::ContextOptionDropped { source, option } => {
            (String::new(), option.clone(), Source::from(*source))
        }
        PrecedenceNote::PresetShadowsRowOption { option, .. } => {
            (String::new(), option.clone(), Source::Row)
        }
        PrecedenceNote::ModeShadowsOption { option } => {
            (String::new(), option.clone(), Source::Request)
        }
        PrecedenceNote::AmbiguousAbbreviation { option } => {
            (String::new(), option.clone(), Source::Raw)
        }
        PrecedenceNote::RemovedOptionDropped { source, option } => {
            (String::new(), option.clone(), Source::from(*source))
        }
    };
    PrecedenceRow {
        knob,
        field,
        value: String::new(),
        source,
        counts: false,
        note: Some(note.to_string()),
    }
}
