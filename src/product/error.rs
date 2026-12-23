//! Why a product action, or opening the service, failed. The `Display` text of every variant is
//! the message the service produced before its errors were typed: it is what the desktop shows in
//! a job row, so `product::error::tests::error_text_is_unchanged` pins each one, and the
//! refusals of every action are pinned end to end in `service::job_text_tests`.
//!
//! The errors of the lower modules of `product` ([`StorageError`], [`CatalogError`],
//! [`ArchiveError`], [`RecipeError`], [`HfError`]) are wrapped whole. An error from another layer
//! of the crate is kept whole in a [`Cause`], so the public API names no type that is private to
//! the crate.
use super::archive::{ArchiveError, BuildError};
use super::catalog_error::CatalogError;
use super::pairs::SetupError;
use super::recipes::{BasaltHardwareError, RecipeError, VariantRefusal};
use super::service::hf::HfError;
use super::service::move_models::KeptModel;
use super::service::refusal::PreflightRefusal;
use super::storage_error::StorageError;
use crate::control_error::Cause;
use crate::ident::IdentError;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

/// What follows "supervisor exited during startup": ` with <status>` when it said nothing (the
/// text that was always there), else `: <what it said> (<status>)`.
fn startup_exit_tail(status: &ExitStatus, reason: Option<&str>) -> String {
    match reason {
        Some(reason) => format!(": {reason} ({status})"),
        None => format!(" with {status}"),
    }
}

/// The operation was cancelled by the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("operation cancelled")]
pub struct Cancelled;

/// How many of the rows a refusal names: `RuntimeInUse` lists this many of them and counts the rest,
/// and a failed job carries the same number, so the window and the log say the same.
pub(crate) const NAMED_MODELS: usize = 5;

/// The model rows of [`ProductError::RuntimeInUse`], as the sentence says them: "the model `m`" for
/// one, their names separated by commas for a few, and the same with "and N more" when there are
/// more than [`NAMED_MODELS`].
struct InUseModels<'a>(&'a [String]);

impl std::fmt::Display for InUseModels<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = self
            .0
            .iter()
            .take(NAMED_MODELS)
            .map(String::as_str)
            .collect::<Vec<&str>>()
            .join(", ");
        let more = self.0.len().saturating_sub(NAMED_MODELS);
        if self.0.len() == 1 {
            write!(formatter, "the model {list}")
        } else if more == 0 {
            write!(formatter, "the models {list}")
        } else {
            write!(formatter, "the models {list} and {more} more")
        }
    }
}

/// `non_exhaustive`: the service gains refusals as it gains actions.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProductError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error(transparent)]
    Archive(#[from] ArchiveError),
    /// The Hugging Face client refused: its words are the refusal.
    #[error(transparent)]
    HuggingFace(#[from] HfError),
    #[error(transparent)]
    Recipe(#[from] RecipeError),
    /// A runtime ID or version that cannot be a folder name.
    #[error(transparent)]
    Identifier(#[from] IdentError),
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// The one-button setup of a model and engine pair stopped, or was refused: its words are the
    /// part's own (`pairs::setup`).
    #[error(transparent)]
    PairSetup(#[from] SetupError),
    /// A model could not be made ready for its engine (`service::prepare_model::PrepareError`),
    /// kept whole; it names the step and the tool.
    #[error(transparent)]
    Prepare(Cause),
    /// The catalog validator refused the catalog, in its own words.
    #[error(transparent)]
    Validator(Cause),
    /// The operating-system credential store refused.
    #[error(transparent)]
    Credential(Cause),
    /// The control socket path could not be worked out, or is longer than a socket address holds
    /// (no supervisor is started for it; the words name the limit).
    #[error(transparent)]
    SocketPath(Cause),
    /// A file operation whose text has always been the operating system's alone.
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(serde_json::Error),

    // ---- where the data lives
    #[cfg_attr(
        windows,
        error("cannot locate the current user's local application data directory")
    )]
    #[cfg_attr(
        unix,
        error("cannot locate the current user's application data directory")
    )]
    NoDataDirectory,
    #[error("application data root must be absolute: {}", path.display())]
    RelativeDataRoot { path: PathBuf },

    // ---- jobs
    #[error("start background operation: {0}")]
    StartOperation(#[source] io::Error),
    #[error("job `{id}` was not found")]
    JobNotFound { id: String },
    #[error("job `{id}` is already finished")]
    JobFinished { id: String },
    /// An action that failed after it had cleaned up what it had made, and the cleanup failed too.
    /// The cleanup failure is the error behind `cleanup`, kept whole: its operating-system cause
    /// stays reachable down the source chain.
    #[error("{error}; {cleanup}")]
    WithCleanup {
        error: Box<ProductError>,
        #[source]
        cleanup: Cause,
    },

    // ---- the owned supervisor
    #[error("another stop of the owned supervisor did not finish")]
    StopUnfinished,
    #[error("wait for supervisor: {0}")]
    WaitForSupervisor(#[source] io::Error),
    #[error("stop owned supervisor after timeout: {0}")]
    StopAfterTimeout(#[source] io::Error),
    #[error(
        "the supervisor did not stop within {seconds} seconds and was killed with its process group"
    )]
    SupervisorKilled { seconds: u64 },
    #[error("control binary {} is missing", path.display())]
    ControlBinaryMissing { path: PathBuf },
    #[error("start supervisor: {0}")]
    StartSupervisor(#[source] io::Error),
    /// The supervisor exited before it answered. `reason` is the last meaningful line of its
    /// standard error, `None` when it said nothing.
    #[error("supervisor exited during startup{}", startup_exit_tail(.status, .reason.as_deref()))]
    SupervisorExited {
        status: ExitStatus,
        reason: Option<String>,
    },
    #[error("supervisor did not answer on its control socket within 10 seconds")]
    SupervisorSilent,
    #[error("no supervisor is answering on the configured local socket")]
    NoSupervisor,
    /// The hibernation policy an edit would give is not one the daemon accepts, or the policy the
    /// daemon runs under could not be read: the words are the policy's own.
    #[error(transparent)]
    HibernationPolicy(Cause),
    /// The electricity price an edit would set is not one the daemon accepts: the words are the
    /// validator's own.
    #[error(transparent)]
    Tariff(Cause),
    /// A restart of the daemon was asked of the product service, which does not own the shell's
    /// daemon. The desktop shell restarts it itself.
    /// The dispatch handed an action to the part that answers `ExportDiagnostics`, and the action
    /// asks for no package. It is the dispatch's own shape rule — the words name what was asked —
    /// and a window cannot send it: the route names the part.
    #[error("{} asks for no diagnostic package: the package is ExportDiagnostics", .label)]
    PackageNeedsAction { label: String },
    #[error(
        "the shell that owns the daemon restarts it; this service has no daemon of the shell's"
    )]
    RestartNeedsShell,
    #[error(
        "this supervisor is externally owned. Explicitly enable lifecycle control in the connection step first"
    )]
    ExternallyOwned,

    // ---- requests to the supervisor
    /// The supervisor refused a request. `message` is the text the product shows: the daemon's
    /// own `error`, else its reply as JSON. The refusal ends the story, so it has no source.
    #[error("{message}")]
    Control { message: String },
    /// The supervisor's memory preflight refused a switch (the `409` with
    /// `error_code: "preflight_blocked"` and the figures of the check). Its words are the
    /// daemon's `error`, byte for byte like the plain [`ProductError::Control`] of any other
    /// refusal; the cause also keeps the figures, which a failed job hands the window as its
    /// `result` ([`ProductError::job_result`]). The variant holds the typed refusal itself (boxed,
    /// because the figures would make every `ProductError` large), so it cannot be built without
    /// the figures of the check.
    #[error(transparent)]
    MemoryPreflightBlocked(Box<PreflightRefusal>),
    /// A request to the supervisor did not complete: no connection, a deadline, a malformed or
    /// oversized reply.
    #[error(transparent)]
    ControlCall(Cause),
    #[error("control request needs GET or POST and a safe absolute route")]
    RouteNotAllowed,
    #[error("control request needs GET or POST")]
    MethodNotAllowed,
    #[error("start the selected model and wait until it is ready before sending a sample prompt")]
    ModelNotReady,
    #[error(
        "the selected model is not the model currently serving; switch it and wait until it is ready first"
    )]
    OtherModelServing,
    #[error("local inference request: {0}")]
    LocalRequest(#[source] Cause),
    #[error("parse local model response: {0}")]
    LocalResponse(#[source] serde_json::Error),
    #[error(
        "The model reached the test's 128-token limit without a visible answer. Reduce the reasoning budget or disable thinking and try again."
    )]
    SampleTokenLimit,
    #[error("The model returned no visible answer. Try another prompt; details are in the logs.")]
    SampleNoContent,
    /// The model server answered a sample prompt with an error; this is what it said: its
    /// sentence when it said one (a string, or the `message` of an object), else its body.
    #[error("{}", super::service::sample::backend_words(.0))]
    BackendRefused(serde_json::Value),
    /// The key the public inference port asks for is not in the system key store: the test is not
    /// sent, because it could only be turned away. The words say what to do.
    #[error(
        "The key for apps was not found in the system key store, so the test was not sent. Restarting the background service creates a new one."
    )]
    GatewayKeyMissing,
    /// The system key store did not answer (locked, not running). What it said is in the log.
    #[error(
        "The system key store did not answer, so the key could not be read. Unlock it and try again."
    )]
    GatewayKeyUnreadable,
    /// The public inference port itself turned the sample prompt away. `code` is its word
    /// (`protocol::gateway::GatewayCode`), `message` its own sentence; the words are plain, and a
    /// failed job hands the window the code ([`ProductError::job_result`]).
    #[error("{}", super::service::sample::gateway_words(.code, .message))]
    GatewayRefused { code: String, message: String },

    // ---- catalog and model actions
    #[error("{output}")]
    PreflightFailed { output: String },
    /// The daemon refused a start because a file of the model's folder that its engine needs is
    /// missing (`member_missing`); the words are the daemon's. `member` is the file's name when the
    /// product's own check found it (`setup_fault`), so the window can name it; `None` for the
    /// daemon's refusal, whose sentence names it.
    #[error("{message}")]
    ModelMemberMissing {
        message: String,
        member: Option<String>,
    },
    /// The daemon refused a start because another program holds its public port
    /// (`port_in_use`); the words are the daemon's, the window words it from the code.
    #[error("{message}")]
    PortInUse { message: String, port: Option<u16> },
    #[error("model artifact {} does not exist", path.display())]
    ArtifactMissing { path: PathBuf },
    #[error("the model artifact path is missing")]
    ArtifactPathUnknown,
    /// The file is already the model of another card: a second card would run the same file twice.
    #[error("{} is already the model `{key}`; open that card instead of adding the file again", path.display())]
    ModelFileTaken { path: PathBuf, key: String },
    /// The engine starts only from files prepared from the model (Strata's pack), and the row names
    /// none: refused at registration, where every way of adding a model passes, so no card is made
    /// that every start refuses.
    #[error(
        "{engine} starts only models prepared for it (`{flag}`), and this model is not: set {engine} up with a model of the recommendation, or add this file to an engine that reads GGUF files as they are (llama.cpp)"
    )]
    ModelNeedsPreparing { engine: String, flag: &'static str },
    /// Strata cannot run the file a person chose for it (`backends::strata_own`): Qwen3.6-35B-A3B
    /// runs on upstream's own path, which this adapter does not build, and an architecture the engine
    /// does not run is no Strata model. `reason` is the window's word for it.
    #[error(
        "Strata cannot run this model ({}): {}; add the file to llama.cpp, which reads GGUF files as they are",
        if architecture.is_empty() { "its architecture is not stated" } else { architecture.as_str() },
        if *reason == "own_path" { "Strata runs Qwen3.6-35B-A3B only through its own setup, which Inference Brain does not offer yet" } else if *reason == "qwen4_gguf" { "choose a native Qwen4 Compact, Balanced or Ultra .strata pack in the model library" } else { "this Strata integration supports Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini and Qwen3.8 Flash Next models" }
    )]
    StrataCannotRun {
        reason: &'static str,
        architecture: String,
    },
    /// Strata's pack tool refused the file a person chose (a quantisation whose layers it cannot
    /// pack, such as Unsloth's UD-IQ1_S: "layer 18: gate and up differ in type"): the tool's own
    /// last words, which the job's log holds, and the way on. A second try changes nothing.
    #[error(
        "Strata's pack tool (`tools/iq_pack.py`) cannot prepare this file: {words}; this quantisation does not run on Strata, add the file to llama.cpp or choose another quantisation"
    )]
    StrataCannotPack { words: String },
    /// The pinned FreeToken GGUF reader has no loader for this architecture.
    #[error("FreeToken cannot read GGUF architecture `{architecture}`")]
    FreeTokenGgufArchitecture { architecture: String },
    /// The file is named like a GGUF model and is none, or not a whole one: refused when
    /// it is added, and before a start would stop the model that runs.
    #[error("{} is not a usable model file: {reason}", path.display())]
    ModelFileUnsound {
        path: PathBuf,
        /// The fault as a stable word (`model_file::soundness::FileFault::code`).
        fault: &'static str,
        /// The fault in words.
        reason: String,
    },
    /// The folder holds a GGUF model file and the engine chosen for it reads model folders, not
    /// GGUF files: the window offers the file with a GGUF engine instead.
    #[error(
        "{} holds the GGUF model file {}; an engine that reads model folders cannot run it, choose an engine for GGUF files",
        path.display(),
        file.display()
    )]
    ModelFolderHoldsGguf { path: PathBuf, file: PathBuf },
    /// The folder chosen for an engine that reads Hugging Face model folders (vLLM) holds no such
    /// model: no `config.json` beside `*.safetensors`. Refused at the add, never a card that is
    /// "not judged yet" and fails at its start.
    #[error(
        "{} is no Hugging Face model folder (config.json beside *.safetensors files): {engine} cannot run it; choose the folder of a model as Hugging Face publishes it",
        path.display()
    )]
    ModelFolderNotWeights { path: PathBuf, engine: String },
    /// The model file of the card is not on this PC: refused before a start would stop
    /// the model that runs. The window says it without the path.
    #[error("the model file of `{key}` is not on this PC: {}", path.display())]
    ModelFileGone { key: String, path: PathBuf },
    #[error("inspect selected artifact {}: {source}", path.display())]
    InspectArtifact {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("delete selected model artifact {}: {source}", path.display())]
    DeleteArtifact {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    // ---- the model card archive (AR1)
    /// The refusal of an archive action (`service::archiving::ArchiveError`), kept whole so a caller
    /// matches the exact one: the key the catalog does not have, the row that is the catalog's
    /// default, its fallback, or the model that runs now, a row archived already or never archived,
    /// a card of the bulk form whose artifact is present, and a row whose artifact is not there to
    /// unarchive. Every refusal happens before a byte of the catalog is written and before a file is
    /// deleted.
    #[error(transparent)]
    CardArchive(Cause),
    // ---- a typed profile edit
    /// The shared lift path's refusal of a `ProductAction::ApplyProfileEdits`: the unknown field,
    /// the refusal of the lift, the text edit's refusal of the file, the key no row carries, a
    /// candidate the loader refuses as the daemon loads it, and a row the user catalog redefines
    /// (`ConfigEditError::RowShadowed`, the words `ib profile set` answers with). The cause is
    /// kept whole (`profile_edit::ProfileEditError` or `config_edit::ConfigEditError`), so a
    /// caller can match the exact refusal.
    #[error(transparent)]
    ProfileEdit(Cause),
    // ---- choosing the engine of a row (UI8)
    /// The runtime cannot read the row's model file: the kind declares formats (`model_formats` of
    /// the support matrix) and the row's artifact is not one of them.
    #[error("runtime `{runtime}` runs {backend}, which cannot read this model's {format} file")]
    EngineCannotReadModel {
        runtime: String,
        backend: String,
        format: &'static str,
    },
    // ---- moving the models of a runtime (EN5)
    /// `MoveModels` from a runtime onto itself: the models run there already.
    #[error("runtime `{id}` is where those models run already; nothing was changed")]
    MoveOntoItself { id: String },
    /// `MoveModels` from a runtime nothing in the effective catalog runs on.
    #[error("no model runs on runtime `{id}`; nothing was changed")]
    NoModelsOnRuntime { id: String },
    /// `MoveModels` where **no** row could move: every row of the runtime stays, each for the
    /// reason `kept` states. A failed job carries the same list beside its words
    /// ([`ProductError::job_result`]). Nothing was written.
    #[error(
        "no model of runtime `{from}` could move to `{to}`: {}; nothing was changed",
        KeptModel::sentence(.kept)
    )]
    ModelsNotMoved {
        from: String,
        to: String,
        kept: Vec<KeptModel>,
    },
    /// The text edit's refusal of a `ProductAction::SetModelEngine`: the file the edit cannot
    /// reproduce (`config_edit::ConfigEditError`), kept whole so a caller can match the exact
    /// refusal.
    #[error(transparent)]
    EngineEdit(Cause),
    /// The catalog file is the schema-1 form, and a typed profile edit of it would leave a file
    /// the loader refuses. The migration converts it; this never does, and nothing is written.
    #[error(
        "the catalog {} is schema v1; run `ib migrate`; nothing was changed",
        path.display()
    )]
    CatalogSchemaV1 { path: PathBuf },
    /// The preview the person confirmed was made from another text than the catalog holds now:
    /// somebody edited the file (`ib profile set --write`, `ib migrate`, an editor) between the
    /// preview and the click, so the lift would move other arguments than the ones shown. Nothing
    /// was written.
    #[error(
        "{} changed since the preview was made; nothing was written, preview the change again",
        path.display()
    )]
    CatalogChangedSincePreview { path: PathBuf },

    // ---- the images switch
    /// `ProductAction::SetVision` for an engine that has no switch for images: it decides by the
    /// model whether it reads them (vLLM, FreeToken), or reads none (PolyStrata).
    #[error(
        "{engine} has no switch for images: it decides by the model whether it reads them, or reads none; nothing was changed"
    )]
    VisionNoSwitch { engine: String },
    /// "On" found no picture reader to fetch: none is pinned for the model, none lies beside its
    /// file, and its repository lists none. The window offers to choose the file (`file` of the
    /// action).
    #[error(
        "no picture reader was found for the model `{key}`: none lies beside its file and its repository lists none; choose its projector file (mmproj-....gguf); nothing was changed"
    )]
    NoProjectorFound { key: String },
    /// "On" for an engine whose install has no program for the picture reader (`engine` names it,
    /// Strata or Edge0): the product does not change a runtime it did not install, and an install
    /// made by this version always has the program. An install that predates the reader (Edge0's
    /// was added later) is made whole by the reinstall of the engine under Engines.
    #[error(
        "this {engine} install has no picture reader program ({}); reinstall {engine} under Engines, then switch images on; nothing was changed",
        path.display()
    )]
    VisionEncoderMissing { engine: String, path: PathBuf },
    /// "On" for a model whose picture reader the installed llama.cpp build does not know: the server
    /// would end at the start.
    #[error(
        "llama.cpp b{installed} cannot read this model's images; that needs b{needed} or newer; nothing was changed"
    )]
    VisionBuildTooOld { installed: u64, needed: u64 },

    // ---- a job holds to one catalog
    /// The catalog this change was made for is not the catalog the service edits now: its owner
    /// pointed the service at another file (the daemon was reloaded or replaced) after the change
    /// was queued or while it ran. Nothing was written, to either file.
    #[error(
        "the catalog moved from {} to {} while this change was under way; nothing was written, reload and make the change again",
        from.display(),
        to.display()
    )]
    CatalogMoved { from: PathBuf, to: PathBuf },
    /// The file this change was made from is not what is on disk any more: somebody replaced or
    /// edited it while the change was under way. Nothing was written.
    #[error(
        "{} changed while this change was under way; nothing was written, reload and make the change again",
        path.display()
    )]
    CatalogChanged { path: PathBuf },

    // ---- roles, in the user catalog
    /// The user catalog refused the write: the candidate does not load as a catalog (the loader's
    /// own words, role rules included), does not parse, or could not be published. The cause is
    /// kept whole, so a caller can match the exact refusal.
    #[error(transparent)]
    UserCatalog(Cause),
    /// The catalog would not load with the role written into it, so nothing was published. `path`
    /// is the user's own catalog, and the words are the loader's (`source`): the role's model, its
    /// mode, or its name is what the catalog refuses.
    #[error("{} would not load with this role: {source}", .path.display())]
    RoleCandidate {
        path: PathBuf,
        #[source]
        source: Cause,
    },
    #[error("this user has no configuration directory, so a role has nowhere to live")]
    NoUserCatalogDirectory,
    #[error(
        "your catalog is the catalog itself, so a role would be written to the shared file; nothing was changed"
    )]
    UserCatalogIsShared,
    #[error(
        "the daemon does not say which user catalog it layers over its catalog, so a role has no file to be written to; nothing was changed"
    )]
    UserCatalogUnknown,
    #[error("role `{name}` is not a role of your catalog")]
    RoleNotSet { name: String },
    #[error(
        "role `{name}` comes from the shared catalog, which this app never writes; set your own role of that name in its place"
    )]
    RoleOfSharedCatalog { name: String },
    #[error(
        "the roles of your catalog are written in a form this app does not edit ({shape}); edit that file by hand"
    )]
    RoleTableShape { shape: &'static str },

    // ---- runtimes
    #[error("runtime executable {} does not exist", path.display())]
    RuntimeProgramMissing { path: PathBuf },
    #[error("runtime directory {} does not exist", path.display())]
    RuntimeDirectoryMissing { path: PathBuf },
    #[error("runtime `{id}` is not registered")]
    RuntimeNotRegistered { id: String },
    #[error("runtime `{id}` is not installed or adopted")]
    RuntimeNotInstalled { id: String },
    #[error("only an Inference Brain managed runtime can be updated, repaired or rolled back")]
    RuntimeNotManaged,
    /// `InstallRuntime` named a runtime of another engine than the plan installs: an update of a
    /// build never writes into the registration of another engine.
    #[error(
        "runtime `{id}` runs {actual}, and the plan installs {requested}: it cannot update that runtime"
    )]
    InstallTargetEngine {
        id: String,
        actual: String,
        requested: String,
    },
    #[error("runtime `{id}` has no previous revision")]
    NoPreviousRevision { id: String },
    #[error("previous executable {} is missing", path.display())]
    PreviousProgramMissing { path: PathBuf },
    /// A removal is refused while a model row of the **effective** catalog runs on the runtime:
    /// `models` are those rows, in the order the catalog lists them. The words name up to
    /// [`NAMED_MODELS`] of them and count the rest; a failed job carries the same list beside its
    /// words ([`ProductError::job_result`]), which is what the window words in its own language.
    #[error("runtime `{id}` is still used by {}", InUseModels(.models))]
    RuntimeInUse { id: String, models: Vec<String> },
    #[error(
        "`{id}` is an engine the catalog defines itself, not one this app installed or adopted, so it is left as it is; use another name for this runtime"
    )]
    ConfiguredRuntimeBlock { id: String },
    /// The window asked to delete the files of an engine the catalog configures: they are the
    /// owner's, in a place the product does not own, so nothing is deleted here.
    #[error(
        "`{id}` is an engine of your configuration: its files are yours, so they are not deleted here; remove the entry and leave the files"
    )]
    ConfiguredFilesProtected { id: String },
    /// The machine overlay (`inference-brain.local.toml`) sets the program of this engine, so taking
    /// the catalog's block out would leave the overlay naming a runtime the loader has none for
    /// (`ConfigError::UnknownLocalRuntime`) and the catalog stops loading. The overlay is the
    /// machine's own file, which this service never writes, so the refusal names it and the step.
    #[error(
        "the machine file {path} sets the program of `{id}`, so its entry cannot be taken out of the catalog alone: remove the `[backends.{id}]` entry in that file first"
    )]
    ConfiguredRuntimeInOverlay { id: String, path: PathBuf },
    /// The user catalog defines the engine too, so the catalog's block is not the entry that counts:
    /// removing it changes nothing the daemon runs, and the winning file is one this app never edits.
    #[error(
        "`{id}` is also defined in your own catalog, which wins over the catalog being edited and which this app never writes; remove its `[backends.{id}]` entry there"
    )]
    ConfiguredRuntimeShadowed { id: String },
    /// Taking the block out would leave a configuration the daemon cannot load, for a reason the
    /// loader states. Nothing is written.
    #[error(
        "removing the entry of `{id}` would leave a configuration the daemon cannot read: {reason}; nothing was changed"
    )]
    ConfiguredRuntimeUnreadable { id: String, reason: String },
    #[error("runtime `{id}` is already registered for another program; use another name")]
    RuntimeIdTaken { id: String },
    #[error("adopted runtime files are externally managed and cannot be deleted here")]
    AdoptedFilesProtected,

    // ---- installing a runtime
    #[error("install recipe does not match the current platform and architecture")]
    PlatformMismatch,
    /// A plan that builds an engine from source is not the plan the recipe makes for this PC now:
    /// a build runs the source it names with the PC's own tools, so only the pinned recipe's own
    /// parts, steps and outputs are run.
    #[error(
        "the install plan for {backend} is not the one this PC gets for it now; ask for the plan again and install that one"
    )]
    PlanNotCurrent { backend: String },
    #[error("create runtime directory: {0}")]
    CreateRuntimeDirectory(#[source] io::Error),
    #[error("staging path already exists; refresh the setup screen and retry")]
    StagingExists,
    #[error("create runtime staging directory: {0}")]
    CreateStagingDirectory(#[source] io::Error),
    #[error("validated runtime executable {} is missing", path.display())]
    StagedExecutableMissing { path: PathBuf },
    #[error("publish managed runtime: {0}")]
    Publish(#[source] io::Error),
    #[error("runtime version directory already exists: {}. It is not a plain directory (it may be a link), so it was left alone; remove it by hand and retry.", path.display())]
    VersionDirectoryNotPlain { path: PathBuf },
    #[error("runtime version directory already exists: {}. A registered runtime or the catalog uses it, so it was left alone.", path.display())]
    VersionDirectoryInUse { path: PathBuf },
    #[error("runtime version directory already exists: {}. It is not directly inside the runtime's own directory, so it was left alone; remove it by hand and retry.", path.display())]
    VersionDirectoryMisplaced { path: PathBuf },
    #[error("runtime version directory already exists: {}. It was not left by an unfinished install of this program (no install marker), so it was left alone; remove it by hand if it is unused, then retry.", path.display())]
    VersionDirectoryUnmarked { path: PathBuf },
    #[error("runtime version directory already exists: {}. A process that is still running (pid {pid}) started an install here, so it was left alone; if that install is finished or abandoned, remove the directory by hand and retry.", path.display())]
    VersionDirectoryBusy { path: PathBuf, pid: u32 },
    /// A reinstall of the version a runtime runs while a model runs on it.
    #[error(
        "{id} cannot be reinstalled while the model `{model}` runs on it; stop the model first"
    )]
    ReinstallWhileRunning { id: String, model: String },
    /// A reinstall of the version a runtime runs while the background service did not say in time
    /// whether a model runs on it: the program may be in use, so nothing is touched.
    #[error(
        "{id} cannot be reinstalled now: the background service did not say whether a model runs on it; try again"
    )]
    ReinstallStateUnknown { id: String },
    #[error("runtime version directory {} was left by an unfinished install and could not be removed: {source}", path.display())]
    VersionDirectoryStuck {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    // ---- autostart
    #[error("locate the GUI executable: {0}")]
    LocateExecutable(#[source] io::Error),
    #[cfg(unix)]
    #[error("cannot locate the current user's autostart directory")]
    NoAutostartDirectory,
    /// The shared writer of the login entry refused (`app::autostart`).
    #[cfg(unix)]
    #[error(transparent)]
    Autostart(Cause),
    #[cfg(windows)]
    #[error("open current-user autostart registry key: {code}")]
    RegistryOpen { code: u32 },
    #[cfg(windows)]
    #[error("update current-user autostart registry value: {code}")]
    RegistryUpdate { code: u32 },

    // ---- exporting the catalog
    #[error("export destination {} already exists", path.display())]
    ExportExists { path: PathBuf },
    #[error("export path has no parent")]
    ExportNoParent,
    #[error("export folder {} does not exist", path.display())]
    ExportFolderMissing { path: PathBuf },
    #[error("write export {}: {source}", path.display())]
    WriteExport {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    // ---- the diagnostic package
    #[error("write the diagnostic package {}: {source}", path.display())]
    WriteDiagnostics {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("a diagnostic package is a .zip file, not {}", path.display())]
    DiagnosticsNeedZip { path: PathBuf },
}

/// A directory an action had made and could not remove again.
#[derive(Debug, thiserror::Error)]
#[error("could not remove {}: {source}", .directory.display())]
pub(crate) struct RemoveFailed {
    pub(crate) directory: PathBuf,
    #[source]
    pub(crate) source: io::Error,
}

impl ProductError {
    /// Whether the operation ended because the user cancelled it, which a job reports as
    /// cancelled rather than failed. An error that only mentions a cancellation (a cancelled
    /// install whose cleanup failed too) is a failure.
    pub(crate) fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Cancelled(_)
                | Self::Archive(ArchiveError::Cancelled(_))
                | Self::HuggingFace(HfError::Cancelled(_))
        )
    }

    /// The codes of a row its engine cannot start as it is set up, or cannot be prepared for:
    /// what the window words in its own language beside the job's words.
    fn preparing_result(&self) -> Option<serde_json::Value> {
        match self {
            Self::ModelNeedsPreparing { engine, .. } => Some(serde_json::json!({
                "error_code": "model_needs_preparing",
                "engine": engine,
            })),
            Self::StrataCannotRun {
                reason,
                architecture,
            } => Some(serde_json::json!({
                "error_code": "strata_cannot_run",
                "reason": reason,
                "architecture": architecture,
            })),
            Self::StrataCannotPack { words } => Some(serde_json::json!({
                "error_code": "strata_cannot_pack",
                "words": words,
            })),
            _ => None,
        }
    }
    /// The structured body a failed job carries beside its words: the memory preflight's `409` as
    /// the daemon wrote it (`error`, `error_code`, `preflight_facts`), the sample prompt's refusals
    /// (an `error_code` only), or just the `error_code` of a cause the window words itself
    /// ([`ProductError::fault_code`]). Every other error has none, and its job fails with words
    /// alone.
    pub(crate) fn job_result(&self) -> Option<serde_json::Value> {
        match self {
            Self::FreeTokenGgufArchitecture { architecture } => Some(serde_json::json!({
                "error_code": "freetoken_gguf_architecture",
                "architecture": architecture,
            })),
            Self::MemoryPreflightBlocked(refusal) => Some(refusal.result()),
            // The sample prompt's refusals carry their code, so the window words them itself.
            Self::GatewayRefused { code, .. } => Some(serde_json::json!({"error_code": code})),
            Self::GatewayKeyMissing => Some(serde_json::json!({"error_code": "key_missing"})),
            Self::GatewayKeyUnreadable => Some(serde_json::json!({"error_code": "key_unreadable"})),
            Self::SampleTokenLimit => Some(serde_json::json!({"error_code": "sample_token_limit"})),
            Self::SampleNoContent => Some(serde_json::json!({"error_code": "sample_no_content"})),
            // The refusals of a removal, with what the window needs to say them: the rows a runtime
            // is used by (as many as the words name, and the whole count), and the reason of the
            // ones that state no list.
            Self::RuntimeInUse { models, .. } => Some(serde_json::json!({
                "error_code": "runtime_in_use",
                "models": models.iter().take(NAMED_MODELS).cloned().collect::<Vec<String>>(),
                "total": models.len(),
            })),
            // The refusals of moving the models of a runtime: the rows that stayed, with the reason
            // of each, so that the window words the list in its own language.
            Self::ModelsNotMoved { from, to, kept } => Some(serde_json::json!({
                "error_code": "models_kept",
                "from": from,
                "to": to,
                "kept": KeptModel::list(kept),
            })),
            Self::NoModelsOnRuntime { .. } => Some(serde_json::json!({"error_code": "no_models"})),
            Self::VisionNoSwitch { .. }
            | Self::NoProjectorFound { .. }
            | Self::VisionEncoderMissing { .. }
            | Self::VisionBuildTooOld { .. } => self.vision_result(),
            Self::ModelNeedsPreparing { .. }
            | Self::StrataCannotRun { .. }
            | Self::StrataCannotPack { .. } => self.preparing_result(),
            Self::ModelMemberMissing { member, .. } => Some(serde_json::json!({
                "error_code": crate::protocol::error::MEMBER_MISSING,
                "member": member,
            })),
            Self::PortInUse { port, .. } => Some(serde_json::json!({
                "error_code": crate::protocol::error::PORT_IN_USE,
                "port": port,
            })),
            Self::ModelFileTaken { .. }
            | Self::ModelFileUnsound { .. }
            | Self::ModelFolderHoldsGguf { .. }
            | Self::ModelFileGone { .. }
            | Self::HuggingFace(HfError::TargetExists { .. }) => self.model_file_result(),
            // The refusals of a model folder download (`hf::folder_plan`): the code and the facts the
            // window words them with.
            Self::HuggingFace(error) => error.folder_result().or_else(|| self.fault_result()),
            Self::MoveOntoItself { .. } => Some(serde_json::json!({"error_code": "same_runtime"})),
            Self::ConfiguredFilesProtected { .. } => {
                Some(serde_json::json!({"error_code": "configured_files"}))
            }
            Self::ConfiguredRuntimeInOverlay { .. } => {
                Some(serde_json::json!({"error_code": "configured_in_overlay"}))
            }
            Self::ConfiguredRuntimeShadowed { .. } => {
                Some(serde_json::json!({"error_code": "configured_shadowed"}))
            }
            Self::ConfiguredRuntimeUnreadable { .. } => {
                Some(serde_json::json!({"error_code": "configured_unreadable"}))
            }
            _ => self.fault_result(),
        }
    }

    /// The body of a refusal of the images switch: its code, and the model it names when it does.
    fn vision_result(&self) -> Option<serde_json::Value> {
        let code = match self {
            Self::VisionNoSwitch { .. } => "vision_no_switch",
            Self::NoProjectorFound { key } => {
                return Some(serde_json::json!({"error_code": "no_projector_found", "model": key}));
            }
            Self::VisionEncoderMissing { .. } => "vision_encoder_missing",
            Self::VisionBuildTooOld { .. } => "vision_engine_too_old",
            _ => return None,
        };
        Some(serde_json::json!({ "error_code": code }))
    }

    /// The body of a refusal about a model's file, with what the window needs to word it itself.
    fn model_file_result(&self) -> Option<serde_json::Value> {
        match self {
            // The card that holds the file, so that the window names it by its own name.
            Self::ModelFileTaken { key, .. } => Some(serde_json::json!({
                "error_code": "model_file_taken",
                "model": key,
            })),
            // What is wrong with the file, as a word the window says in its own language; the
            // sentence names the path, the window does not.
            Self::ModelFileUnsound { fault, .. } => Some(serde_json::json!({
                "error_code": "model_file_unsound",
                "fault": fault,
            })),
            // The file the window offers in place of the folder, with a GGUF engine.
            Self::ModelFolderHoldsGguf { file, .. } => Some(serde_json::json!({
                "error_code": "model_folder_holds_gguf",
                "file": file,
            })),
            Self::ModelFileGone { key, .. } => Some(serde_json::json!({
                "error_code": "model_file_gone",
                "model": key,
            })),
            // The file a download asked for is already in the models folder: the window offers to add
            // it as it is, in its own words, and names the file and not the folder it is in.
            Self::HuggingFace(HfError::TargetExists { path }) => Some(serde_json::json!({
                "error_code": "model_file_here",
                "path": path,
            })),
            _ => None,
        }
    }

    /// `{"error_code": ...}` of [`ProductError::fault_code`], with the range of Python the engine
    /// needs (`wanted`) for a PC that has none, and also the Python the PC has (`found`) for one the
    /// engine has no wheels for; for a build, the tools or libraries it lacks (`wanted`), or the tool
    /// that is too old (`found`) and the version it needs (`wanted`).
    fn fault_result(&self) -> Option<serde_json::Value> {
        let code = self.fault_code()?;
        let mut body = serde_json::json!({ "error_code": code });
        match self {
            Self::Archive(ArchiveError::PythonVersion { found, wanted })
            | Self::Recipe(RecipeError::PythonOutOfRange { found, wanted }) => {
                body["found"] = found.as_str().into();
                body["wanted"] = wanted.as_str().into();
            }
            Self::Recipe(RecipeError::PythonNotFound { wanted }) => {
                body["wanted"] = wanted.as_str().into();
            }
            // The programs or modules a build lacks (they need no translation), or the tool that is
            // too old with the version it needs.
            Self::Archive(ArchiveError::Build(
                BuildError::ToolsMissing { missing } | BuildError::LibrariesMissing { missing },
            )) => {
                body["wanted"] = missing.join(", ").into();
            }
            Self::Archive(ArchiveError::Build(
                BuildError::ToolTooOld { found, wanted }
                | BuildError::CompilerRefused { found, wanted },
            )) => {
                body["found"] = found.as_str().into();
                body["wanted"] = wanted.as_str().into();
            }
            // The driver the PC has and the floor of the oldest engine; or the card's capability.
            Self::Recipe(RecipeError::StrataEngine(VariantRefusal::DriverTooOld {
                found,
                floor,
            }))
            | Self::Recipe(RecipeError::BasaltHardware(BasaltHardwareError::DriverTooOld {
                found,
                floor,
            })) => {
                body["found"] = found.to_string().into();
                body["wanted"] = floor.to_string().into();
            }
            Self::Recipe(RecipeError::StrataEngine(VariantRefusal::CardUnsupported { cap })) => {
                body["found"] = cap.to_string().into();
            }
            Self::WithCleanup { error, .. } => return error.fault_result(),
            _ => {}
        }
        Some(body)
    }

    /// The stable code of a cause the window words in its own language (`engines.fault.*`): a Python
    /// install that stopped for a reason a person can act on (the package is not on the index, the
    /// disk is full, the Python is too new). `None` for every other error.
    pub(crate) fn fault_code(&self) -> Option<&'static str> {
        match self {
            Self::Archive(error) => error.fault_code(),
            Self::Recipe(error) => error.fault_code(),
            Self::WithCleanup { error, .. } => error.fault_code(),
            // The window says these in its own words, without the path the sentence names.
            Self::ReinstallWhileRunning { .. } => Some("runtime_running"),
            Self::ReinstallStateUnknown { .. } => Some("runtime_state_unknown"),
            Self::PlanNotCurrent { .. } => Some("plan_not_current"),
            Self::VersionDirectoryNotPlain { .. }
            | Self::VersionDirectoryInUse { .. }
            | Self::VersionDirectoryMisplaced { .. }
            | Self::VersionDirectoryUnmarked { .. }
            | Self::VersionDirectoryBusy { .. }
            | Self::VersionDirectoryStuck { .. } => Some("version_folder_kept"),
            _ => None,
        }
    }

    /// `self` with the cleanup failure appended when there is one.
    pub(crate) fn with_cleanup(self, failure: Option<RemoveFailed>) -> Self {
        match failure {
            Some(failure) => Self::WithCleanup {
                error: Box::new(self),
                cleanup: Cause::new(failure),
            },
            None => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_edit::ConfigEditError;
    use crate::profile_edit::ProfileEditError;

    fn io() -> io::Error {
        io::Error::other("denied")
    }

    fn path() -> PathBuf {
        PathBuf::from("/data/thing")
    }

    /// The only way to get a refusal: read the daemon's `409` body, figures and all.
    fn blocked() -> PreflightRefusal {
        PreflightRefusal::read(
            r#"{"ok":false,"error":"model KEY cannot fit: its weights alone are 5 MiB","error_code":"preflight_blocked","preflight_facts":{"model":"KEY","weights_mib":5}}"#,
        )
        .expect("a 409 with figures")
    }

    fn id() -> String {
        "demo".to_owned()
    }

    fn exit_status(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw(code.cast_unsigned())
        }
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
    )]
    fn error_text_is_unchanged() {
        let json = || serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let json_text = json().to_string();
        let status = exit_status(3);
        let prefix = "runtime version directory already exists: /data/thing. ";
        let mut cases = vec![
            (
                ProductError::Cancelled(Cancelled),
                "operation cancelled".to_owned(),
            ),
            (
                ProductError::Validator(Cause::message("error: bad catalog")),
                "error: bad catalog".to_owned(),
            ),
            (
                ProductError::HuggingFace(HfError::QueryEmpty),
                "a search needs a word to search for".to_owned(),
            ),
            (
                ProductError::HuggingFace(HfError::TargetTaken {
                    path: path(),
                    staged: path(),
                }),
                "the model file /data/thing already exists; nothing was overwritten, and the \
                 verified download of the same bytes is kept at /data/thing".to_owned(),
            ),
            (
                ProductError::HuggingFace(HfError::TargetExists { path: path() }),
                "the model file /data/thing already exists; nothing was downloaded and nothing \
                 was overwritten".to_owned(),
            ),
            (
                ProductError::Credential(Cause::message("no keyring")),
                "no keyring".to_owned(),
            ),
            (
                ProductError::SocketPath(Cause::message("no socket")),
                "no socket".to_owned(),
            ),
            (ProductError::Io(io()), "denied".to_owned()),
            (
                ProductError::PairSetup(SetupError::Failed {
                    words: "huggingface.co answered 503".to_owned(),
                }),
                "huggingface.co answered 503".to_owned(),
            ),
            (ProductError::Json(json()), json_text),
            (
                ProductError::RelativeDataRoot { path: path() },
                "application data root must be absolute: /data/thing".to_owned(),
            ),
            (
                ProductError::StartOperation(io()),
                "start background operation: denied".to_owned(),
            ),
            (
                ProductError::JobNotFound { id: id() },
                "job `demo` was not found".to_owned(),
            ),
            (
                ProductError::JobFinished { id: id() },
                "job `demo` is already finished".to_owned(),
            ),
            (
                ProductError::WithCleanup {
                    error: Box::new(ProductError::StagingExists),
                    cleanup: Cause::new(RemoveFailed {
                        directory: path(),
                        source: io(),
                    }),
                },
                "staging path already exists; refresh the setup screen and retry; could not remove /data/thing: denied".to_owned(),
            ),
            (
                ProductError::StopUnfinished,
                "another stop of the owned supervisor did not finish".to_owned(),
            ),
            (
                ProductError::WaitForSupervisor(io()),
                "wait for supervisor: denied".to_owned(),
            ),
            (
                ProductError::StopAfterTimeout(io()),
                "stop owned supervisor after timeout: denied".to_owned(),
            ),
            (
                ProductError::SupervisorKilled { seconds: 150 },
                "the supervisor did not stop within 150 seconds and was killed with its process group".to_owned(),
            ),
            (
                ProductError::ControlBinaryMissing { path: path() },
                "control binary /data/thing is missing".to_owned(),
            ),
            (
                ProductError::StartSupervisor(io()),
                "start supervisor: denied".to_owned(),
            ),
            (
                ProductError::SupervisorExited {
                    status,
                    reason: None,
                },
                format!("supervisor exited during startup with {status}"),
            ),
            (
                ProductError::SupervisorExited {
                    status,
                    reason: Some("no such catalog".into()),
                },
                format!("supervisor exited during startup: no such catalog ({status})"),
            ),
            (
                ProductError::SupervisorSilent,
                "supervisor did not answer on its control socket within 10 seconds".to_owned(),
            ),
            (
                ProductError::NoSupervisor,
                "no supervisor is answering on the configured local socket".to_owned(),
            ),
            (
                ProductError::HibernationPolicy(Cause::message(
                    "Idle minutes must be a positive number that fits a duration",
                )),
                "Idle minutes must be a positive number that fits a duration".to_owned(),
            ),
            (
                ProductError::Tariff(Cause::message(
                    "the price of a kilowatt hour cannot be negative",
                )),
                "the price of a kilowatt hour cannot be negative".to_owned(),
            ),
            (
                ProductError::RestartNeedsShell,
                "the shell that owns the daemon restarts it; this service has no daemon of the shell's".to_owned(),
            ),
            (
                ProductError::ExternallyOwned,
                "this supervisor is externally owned. Explicitly enable lifecycle control in the connection step first".to_owned(),
            ),
            (
                ProductError::Control {
                    message: "another model is loaded".into(),
                },
                "another model is loaded".to_owned(),
            ),
            (
                ProductError::MemoryPreflightBlocked(Box::new(blocked())),
                "model KEY cannot fit: its weights alone are 5 MiB".to_owned(),
            ),
            (
                ProductError::ControlCall(Cause::message("request deadline exceeded")),
                "request deadline exceeded".to_owned(),
            ),
            (
                ProductError::RouteNotAllowed,
                "control request needs GET or POST and a safe absolute route".to_owned(),
            ),
            (
                ProductError::MethodNotAllowed,
                "control request needs GET or POST".to_owned(),
            ),
            (
                ProductError::ModelNotReady,
                "start the selected model and wait until it is ready before sending a sample prompt".to_owned(),
            ),
            (
                ProductError::OtherModelServing,
                "the selected model is not the model currently serving; switch it and wait until it is ready first".to_owned(),
            ),
            (
                ProductError::LocalRequest(Cause::message("request deadline exceeded")),
                "local inference request: request deadline exceeded".to_owned(),
            ),
            (
                ProductError::LocalResponse(json()),
                format!("parse local model response: {}", json()),
            ),
            (
                // The sentence the model server said, not its JSON string with the quotes.
                ProductError::BackendRefused(serde_json::json!("model busy")),
                "model busy".to_owned(),
            ),
            (
                ProductError::BackendRefused(serde_json::json!({"message": "out of memory"})),
                "out of memory".to_owned(),
            ),
            (
                ProductError::GatewayKeyMissing,
                "The key for apps was not found in the system key store, so the test was not sent. Restarting the background service creates a new one.".to_owned(),
            ),
            (
                ProductError::GatewayKeyUnreadable,
                "The system key store did not answer, so the key could not be read. Unlock it and try again.".to_owned(),
            ),
            (
                ProductError::GatewayRefused {
                    code: "not_authorised".into(),
                    message: "this port demands a bearer token".into(),
                },
                "The background service did not accept the key of this test. Restarting the background service fixes it.".to_owned(),
            ),
            (
                ProductError::PreflightFailed {
                    output: "No model is configured yet.".into(),
                },
                "No model is configured yet.".to_owned(),
            ),
            (
                ProductError::ArtifactMissing { path: path() },
                "model artifact /data/thing does not exist".to_owned(),
            ),
            (
                ProductError::ArtifactPathUnknown,
                "the model artifact path is missing".to_owned(),
            ),
            (
                ProductError::InspectArtifact {
                    path: path(),
                    source: io(),
                },
                "inspect selected artifact /data/thing: denied".to_owned(),
            ),
            (
                ProductError::DeleteArtifact {
                    path: path(),
                    source: io(),
                },
                "delete selected model artifact /data/thing: denied".to_owned(),
            ),
            (
                ProductError::UserCatalog(Cause::message("read /data/thing: denied")),
                "read /data/thing: denied".to_owned(),
            ),
            (
                ProductError::RoleCandidate {
                    path: path(),
                    source: Cause::message(
                        "role `coder` names model `ghost`, which the catalog does not have",
                    ),
                },
                "/data/thing would not load with this role: role `coder` names model `ghost`, which the catalog does not have".to_owned(),
            ),
            (
                ProductError::NoUserCatalogDirectory,
                "this user has no configuration directory, so a role has nowhere to live".to_owned(),
            ),
            (
                ProductError::UserCatalogIsShared,
                "your catalog is the catalog itself, so a role would be written to the shared file; nothing was changed".to_owned(),
            ),
            (
                ProductError::UserCatalogUnknown,
                "the daemon does not say which user catalog it layers over its catalog, so a role has no file to be written to; nothing was changed".to_owned(),
            ),
            (
                ProductError::CatalogMoved {
                    from: PathBuf::from("/data/a.toml"),
                    to: PathBuf::from("/data/b.toml"),
                },
                "the catalog moved from /data/a.toml to /data/b.toml while this change was under way; nothing was written, reload and make the change again".to_owned(),
            ),
            (
                ProductError::CatalogChanged { path: path() },
                "/data/thing changed while this change was under way; nothing was written, reload and make the change again".to_owned(),
            ),
            (
                ProductError::CatalogChangedSincePreview { path: path() },
                "/data/thing changed since the preview was made; nothing was written, preview the change again".to_owned(),
            ),
            (
                ProductError::CatalogSchemaV1 { path: path() },
                "the catalog /data/thing is schema v1; run `ib migrate`; nothing was changed".to_owned(),
            ),
            (
                ProductError::VisionNoSwitch {
                    engine: "vllm".into(),
                },
                "vllm has no switch for images: it decides by the model whether it reads them, or reads none; nothing was changed".to_owned(),
            ),
            (
                ProductError::NoProjectorFound { key: "beta".into() },
                "no picture reader was found for the model `beta`: none lies beside its file and its repository lists none; choose its projector file (mmproj-....gguf); nothing was changed".to_owned(),
            ),
            (
                ProductError::VisionEncoderMissing {
                    engine: "Strata".to_owned(),
                    path: path().join("engine/strata-vision"),
                },
                "this Strata install has no picture reader program (/data/thing/engine/strata-vision); reinstall Strata under Engines, then switch images on; nothing was changed".to_owned(),
            ),
            (
                ProductError::VisionEncoderMissing {
                    engine: "Edge0".to_owned(),
                    path: path().join("edge0-strata/build/strata-vision"),
                },
                "this Edge0 install has no picture reader program (/data/thing/edge0-strata/build/strata-vision); reinstall Edge0 under Engines, then switch images on; nothing was changed".to_owned(),
            ),
            (
                ProductError::VisionBuildTooOld {
                    installed: 13_465,
                    needed: 13_489,
                },
                "llama.cpp b13465 cannot read this model's images; that needs b13489 or newer; nothing was changed".to_owned(),
            ),
            (
                ProductError::ProfileEdit(Cause::new(ProfileEditError::ModelNotRegistered {
                    model: "beta".into(),
                })),
                "model beta is not in the catalog".to_owned(),
            ),
            (
                ProductError::ProfileEdit(Cause::new(ConfigEditError::RowShadowed {
                    model: "beta".into(),
                })),
                "model beta is also defined in the user catalog, which wins over the catalog being edited; nothing was changed".to_owned(),
            ),
            (
                ProductError::EngineCannotReadModel {
                    runtime: "vllm-0.29.0".into(),
                    backend: "vllm".into(),
                    format: "gguf",
                },
                "runtime `vllm-0.29.0` runs vllm, which cannot read this model's gguf file".to_owned(),
            ),
            (
                ProductError::EngineEdit(Cause::new(ConfigEditError::RowShadowed {
                    model: "beta".into(),
                })),
                "model beta is also defined in the user catalog, which wins over the catalog being edited; nothing was changed".to_owned(),
            ),
            (
                ProductError::RoleNotSet {
                    name: "coder".into(),
                },
                "role `coder` is not a role of your catalog".to_owned(),
            ),
            (
                ProductError::RoleOfSharedCatalog {
                    name: "coder".into(),
                },
                "role `coder` comes from the shared catalog, which this app never writes; set your own role of that name in its place".to_owned(),
            ),
            (
                ProductError::RoleTableShape {
                    shape: "an inline `roles = { .. }` table",
                },
                "the roles of your catalog are written in a form this app does not edit (an inline `roles = { .. }` table); edit that file by hand".to_owned(),
            ),
            (
                ProductError::RuntimeProgramMissing { path: path() },
                "runtime executable /data/thing does not exist".to_owned(),
            ),
            (
                ProductError::RuntimeDirectoryMissing { path: path() },
                "runtime directory /data/thing does not exist".to_owned(),
            ),
            (
                ProductError::RuntimeNotRegistered { id: id() },
                "runtime `demo` is not registered".to_owned(),
            ),
            (
                ProductError::RuntimeNotInstalled { id: id() },
                "runtime `demo` is not installed or adopted".to_owned(),
            ),
            (
                ProductError::RuntimeNotManaged,
                "only an Inference Brain managed runtime can be updated, repaired or rolled back"
                    .to_owned(),
            ),
            (
                ProductError::InstallTargetEngine {
                    id: id(),
                    actual: "strata".to_owned(),
                    requested: "basalt".to_owned(),
                },
                "runtime `demo` runs strata, and the plan installs basalt: it cannot update that runtime".to_owned(),
            ),
            (
                ProductError::NoPreviousRevision { id: id() },
                "runtime `demo` has no previous revision".to_owned(),
            ),
            (
                ProductError::PreviousProgramMissing { path: path() },
                "previous executable /data/thing is missing".to_owned(),
            ),
            (
                ProductError::RuntimeInUse {
                    id: id(),
                    models: vec!["alpha".to_owned(), "beta".to_owned()],
                },
                "runtime `demo` is still used by the models alpha, beta".to_owned(),
            ),
            (
                ProductError::ConfiguredRuntimeBlock { id: id() },
                "`demo` is an engine the catalog defines itself, not one this app installed or adopted, so it is left as it is; use another name for this runtime".to_owned(),
            ),
            (
                ProductError::RuntimeIdTaken { id: id() },
                "runtime `demo` is already registered for another program; use another name".to_owned(),
            ),
            (
                ProductError::AdoptedFilesProtected,
                "adopted runtime files are externally managed and cannot be deleted here"
                    .to_owned(),
            ),
            (
                ProductError::PlatformMismatch,
                "install recipe does not match the current platform and architecture".to_owned(),
            ),
            (
                ProductError::PlanNotCurrent {
                    backend: "edge0".into(),
                },
                "the install plan for edge0 is not the one this PC gets for it now; ask for the plan again and install that one".to_owned(),
            ),
            (
                ProductError::CreateRuntimeDirectory(io()),
                "create runtime directory: denied".to_owned(),
            ),
            (
                ProductError::StagingExists,
                "staging path already exists; refresh the setup screen and retry".to_owned(),
            ),
            (
                ProductError::CreateStagingDirectory(io()),
                "create runtime staging directory: denied".to_owned(),
            ),
            (
                ProductError::StagedExecutableMissing { path: path() },
                "validated runtime executable /data/thing is missing".to_owned(),
            ),
            (
                ProductError::Publish(io()),
                "publish managed runtime: denied".to_owned(),
            ),
            (
                ProductError::VersionDirectoryNotPlain { path: path() },
                format!("{prefix}It is not a plain directory (it may be a link), so it was left alone; remove it by hand and retry."),
            ),
            (
                ProductError::VersionDirectoryInUse { path: path() },
                format!("{prefix}A registered runtime or the catalog uses it, so it was left alone."),
            ),
            (
                ProductError::VersionDirectoryMisplaced { path: path() },
                format!("{prefix}It is not directly inside the runtime's own directory, so it was left alone; remove it by hand and retry."),
            ),
            (
                ProductError::VersionDirectoryUnmarked { path: path() },
                format!("{prefix}It was not left by an unfinished install of this program (no install marker), so it was left alone; remove it by hand if it is unused, then retry."),
            ),
            (
                ProductError::VersionDirectoryBusy { path: path(), pid: 4242 },
                format!("{prefix}A process that is still running (pid 4242) started an install here, so it was left alone; if that install is finished or abandoned, remove the directory by hand and retry."),
            ),
            (
                ProductError::VersionDirectoryStuck {
                    path: path(),
                    source: io(),
                },
                "runtime version directory /data/thing was left by an unfinished install and could not be removed: denied".to_owned(),
            ),
            (
                ProductError::LocateExecutable(io()),
                "locate the GUI executable: denied".to_owned(),
            ),
            (
                ProductError::ExportExists { path: path() },
                "export destination /data/thing already exists".to_owned(),
            ),
            (
                ProductError::ExportNoParent,
                "export path has no parent".to_owned(),
            ),
            (
                ProductError::ExportFolderMissing { path: path() },
                "export folder /data/thing does not exist".to_owned(),
            ),
            (
                ProductError::WriteExport {
                    path: path(),
                    source: io(),
                },
                "write export /data/thing: denied".to_owned(),
            ),
            (
                ProductError::WriteDiagnostics {
                    path: path(),
                    source: io(),
                },
                "write the diagnostic package /data/thing: denied".to_owned(),
            ),
            (
                ProductError::DiagnosticsNeedZip { path: path() },
                "a diagnostic package is a .zip file, not /data/thing".to_owned(),
            ),
        ];
        #[cfg(unix)]
        cases.extend([
            (
                ProductError::NoDataDirectory,
                "cannot locate the current user's application data directory".to_owned(),
            ),
            (
                ProductError::NoAutostartDirectory,
                "cannot locate the current user's autostart directory".to_owned(),
            ),
            (
                ProductError::Autostart(Cause::new(
                    crate::app::error::AppError::AutostartBuildFolder,
                )),
                "this copy runs from a build folder, so it writes no autostart entry".to_owned(),
            ),
        ]);
        #[cfg(windows)]
        cases.extend([
            (
                ProductError::NoDataDirectory,
                "cannot locate the current user's local application data directory".to_owned(),
            ),
            (
                ProductError::RegistryOpen { code: 5 },
                "open current-user autostart registry key: 5".to_owned(),
            ),
            (
                ProductError::RegistryUpdate { code: 5 },
                "update current-user autostart registry value: 5".to_owned(),
            ),
        ]);
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn wrapped_errors_keep_their_text_and_their_cause_chain() {
        let wrapped = ProductError::from(StorageError::Read {
            path: path(),
            source: io(),
        });
        assert_eq!(wrapped.to_string(), "read /data/thing: denied");
        let cause = Cause::new(io::Error::other("deep"));
        assert_eq!(cause.to_string(), "deep");
        assert_eq!(Cause::message("words").to_string(), "words");
    }

    /// The cleanup that failed is an error with a cause, not a sentence: the operating-system
    /// error behind it is reachable down the source chain, and the text is the old one.
    #[test]
    fn a_failed_cleanup_keeps_the_error_that_stopped_it_reachable() {
        let error = ProductError::StagingExists.with_cleanup(Some(RemoveFailed {
            directory: path(),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        }));

        assert_eq!(
            error.to_string(),
            "staging path already exists; refresh the setup screen and retry; could not remove /data/thing: permission denied"
        );
        let mut kinds = Vec::new();
        let mut link = std::error::Error::source(&error);
        while let Some(source) = link {
            kinds.extend(source.downcast_ref::<io::Error>().map(io::Error::kind));
            link = source.source();
        }
        assert_eq!(kinds, [io::ErrorKind::PermissionDenied]);
    }

    #[test]
    fn only_a_bare_cancellation_makes_a_job_cancelled() {
        assert!(ProductError::Cancelled(Cancelled).is_cancelled());
        assert!(ProductError::from(ArchiveError::Cancelled(Cancelled)).is_cancelled());
        assert!(ProductError::from(HfError::from(Cancelled)).is_cancelled());
        assert!(!ProductError::StagingExists.is_cancelled());
        let cleaned = ProductError::Cancelled(Cancelled).with_cleanup(Some(RemoveFailed {
            directory: path(),
            source: io(),
        }));
        assert_eq!(
            cleaned.to_string(),
            "operation cancelled; could not remove /data/thing: denied"
        );
        assert!(!cleaned.is_cancelled());
        let untouched = ProductError::Cancelled(Cancelled).with_cleanup(None);
        assert!(untouched.is_cancelled());
    }

    #[test]
    fn a_download_of_a_file_that_is_already_there_hands_the_window_its_file_to_add() {
        // The window words this in its own language and offers to add the file.
        let error = ProductError::from(HfError::TargetExists { path: path() });
        assert_eq!(
            error.job_result(),
            Some(serde_json::json!({"error_code": "model_file_here", "path": "/data/thing"}))
        );
    }
}
