//! The data types of the product services, shared by the desktop GUI and the command line and
//! serialised as JSON where they cross a boundary.
//!
//! `ProductSnapshot` is what a front end renders: the paths, the catalog document and its models
//! (`CatalogDocument`, `ModelSummary`), the registered runtimes (`RuntimeRegistration`), the
//! hardware inventory, what each backend supports on this platform (`BackendSupport`), the order
//! in which the engines are recommended for this PC (`EngineRanking`, filled by `ProductService::ranked_snapshot`), the
//! jobs, the daemon's status and the last preflight report. `ModelDraft` is a model to add to the
//! catalog. `RoleAssignment` is one `[roles]` entry as a front end sees it, and `RoleAssigned` and
//! `RoleCleared` are what a role write reports. `InstallPlan`, with its `InstallSource` (a verified
//! archive, several verified archives that end in one tree, a pinned source tree built on this PC,
//! or a pinned Python environment) and,
//! for an engine that comes in builds, the `BuildChoice` that says which one and why, describes a
//! runtime to install. `ProductAction` and
//! `ControlAction` are the
//! requests a front end sends to `ProductService`: setup, catalog and runtime changes, the
//! diagnostic package, and typed
//! requests to the supervisor. `ProfileKnobEdit` is one typed knob edit of a model row's profile:
//! the pair the profile preview stages and `ProductAction::ApplyProfileEdits` applies, with its
//! `ProfileEditRequest`. `JobStage`
//! and `JobStatus` describe a job's progress.
//!
//! The types carry no behaviour beyond serialisation and small constructors; the services that
//! fill and consume them are in `service`, `catalog` and `archive`.

use super::engine_recommendation::EngineRanking;
use super::gpu_facts::{ComputeCap, DriverVersion};
use super::pairs::{PairRecommendation, SetupProgress};
use super::telemetry_support::RequestTelemetrySupport;
use super::{HibernationEdit, TariffEdit};
use crate::backend_kind::vision::VisionSwitch;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub type JobId = String;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductPlatform {
    Linux,
    Windows,
    Other,
}
impl ProductPlatform {
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// Why "Start at login" is not on although its setting is, as the window words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutostartIssue {
    /// A file the product did not make is at the name of the entry; it was left as it is.
    ForeignEntry,
    /// This copy runs from a build folder and writes no entry.
    BuildFolder,
    /// The desktop switched the product's entry off.
    Disabled,
    /// The entry is not there, or starts a program that is gone.
    Missing,
}

impl AutostartIssue {
    /// The word the shell sends beside a refused toggle for this issue (`kind` of its error), which
    /// the window words in its own language; `daemon` for an issue a toggle cannot meet.
    pub const fn refusal_word(self) -> &'static str {
        match self {
            Self::ForeignEntry => "autostart_foreign_entry",
            Self::BuildFolder => "autostart_build_folder",
            Self::Disabled | Self::Missing => "daemon",
        }
    }
}

/// Whose startup list a [`ManualStart`] line belongs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupList {
    /// The Hyprland configuration file (`hyprland.conf`: `exec-once`).
    Hyprland,
    /// The Hyprland Lua configuration (`hyprland.lua`: `hl.exec_cmd`).
    HyprlandLua,
    /// The Sway configuration (`exec`).
    Sway,
    /// The niri configuration (`spawn-at-startup`).
    Niri,
    /// A session whose compositor is not known: the command alone.
    Other,
}

/// What a person has to add to the session's own startup list, because the session starts no XDG
/// autostart entries: the entry the product writes is harmless there and starts nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualStart {
    /// The configuration the line is written for.
    pub list: StartupList,
    /// The exact line, with the installed program's absolute path. The program checks the
    /// "Start at login" setting itself when it is started with `--autostart`, so the line can stay
    /// when the setting is turned off.
    pub line: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProductSnapshot {
    pub paths: super::ProductPaths,
    pub catalog: CatalogDocument,
    pub runtimes: Vec<RuntimeRegistration>,
    pub hardware: HardwareInventory,
    pub support: Vec<BackendSupport>,
    pub jobs: Vec<JobSnapshot>,
    pub status: Option<Value>,
    pub doctor: Option<PreflightReport>,
    pub last_error: Option<String>,
    pub owns_supervisor: bool,
    pub attached_lifecycle_allowed: bool,
    /// "Start at login" is on: the setting is on and the product's own entry is in place, switched
    /// on and starting a program that is there (the shell re-reads both at every poll).
    #[serde(default)]
    pub autostart_enabled: bool,
    /// Why it is not on although the setting is; `None` while it is on and while it is off.
    #[serde(default)]
    pub autostart_issue: Option<AutostartIssue>,
    /// Set while the session is known to start no XDG autostart entries (a compositor without a
    /// session manager): the line to add to its own startup list. `None` where the entry works,
    /// where that is not known, and for a copy that runs from a build folder.
    #[serde(default)]
    pub autostart_manual: Option<ManualStart>,
    /// Whether the file the service edits is there: `paths.catalog` at the open, and the file
    /// `ProductService::catalog_path` names afterwards, which its owner may point at another
    /// catalog (`set_catalog_path`). `catalog` is an empty document either way when it is not.
    #[serde(default)]
    pub catalog_state: CatalogState,
    /// Every engine the product has an adapter for, in order of recommendation, with the reasons
    /// and the way it gets onto the PC (R2-1). `ProductService::ranked_snapshot`, which the window
    /// reads, fills it from the hardware, the support rows, the registered runtimes and the measured
    /// recipes; `snapshot` leaves it empty, as does a producer that does not say.
    #[serde(default)]
    pub engine_ranking: EngineRanking,
    /// The model + engine pair to offer first on this PC, per purpose, with alternatives.
    /// `ProductService::ranked_snapshot`, which the window reads, fills it after `engine_ranking`
    /// from the hardware, the catalog, the free disk space and the measured recipes; `snapshot`
    /// leaves it empty, as does a producer that does not say.
    #[serde(default)]
    pub pairs: PairRecommendation,
}
/// Whether the catalog file the service reads and edits exists. A service opened with
/// `ProductService::open_existing` makes no catalog, so a first run, a mistyped path and a
/// catalog that was deleted afterwards are this state, which the setup resolves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CatalogState {
    /// The file is there; `catalog` is what it says.
    #[default]
    Present,
    /// There is no file at `path`: the catalog the service edits, `paths.catalog` as it stands.
    Missing { path: PathBuf },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogDocument {
    pub toml: String,
    pub settings: Value,
    pub models: Vec<ModelSummary>,
    pub configured: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelSummary {
    pub key: String,
    pub display_name: String,
    pub backend: String,
    pub runtime_id: String,
    pub artifact: String,
    pub model_ref: Option<String>,
    pub context: u32,
    pub available: bool,
    /// The **modified time** of the row's file on this PC, in Unix milliseconds: the date its
    /// weights arrived. `None` for a remote row, a file that is not there, and a file whose time
    /// cannot be read; a front end that sorts by it puts those last.
    #[serde(default)]
    pub artifact_modified_ms: Option<u64>,
    /// What is wrong with the row's model file when it is named like a GGUF and is none, or not a
    /// whole one (`model_file::soundness`: `empty`, `not_gguf`, `unreadable`, `truncated`). Absent
    /// for a file that holds, one that is not there, a folder and a remote row. A window does not
    /// count such a card as ready, and a start of it is refused before anything is stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_fault: Option<String>,
    /// The rest of what keeps the row from starting as it is set up (`product::setup_fault`), as
    /// the add's refusal states it: Strata's `reason` and `architecture` for `strata_cannot_run`,
    /// the missing `member` for `member_missing`. Absent beside every other `file_fault`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault_detail: Option<Value>,
    /// What the row's page needs to offer the images switch (`ProductAction::SetVision`): how the
    /// engine turns images on, whether the model can read them and the reader "on" loads. Absent
    /// where the service has not worked it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<VisionOffer>,
    /// The files on this PC an archive of the row deletes or keeps (`catalog::archive_files`):
    /// every shard of a split GGUF, and the work folders its arguments name in the model folder
    /// (`<key>.prepared`), each with its bytes. Empty for a folder artifact and a remote row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SummaryFile>,
    pub fields: Value,
}

/// How a model's engine turns images on, in the word a window reads (`VisionSwitch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisionSwitchWord {
    /// A picture-reader file of the row (`mmproj`), with a flag of the arguments beside it or
    /// not: llama.cpp and Strata, and Edge0, whose reader program the engine's launch template
    /// names.
    Projector,
    /// One flag in the row's arguments, and the reader in the weights: NInfer.
    Flag,
    /// The engine decides by the model whether it reads images: no switch.
    Own,
    /// The engine reads no images: no switch.
    None,
}

impl From<VisionSwitch> for VisionSwitchWord {
    fn from(switch: VisionSwitch) -> Self {
        match switch {
            VisionSwitch::ProjectorKey { .. }
            | VisionSwitch::ProjectorAndFlag { .. }
            | VisionSwitch::ProjectorInTemplate(_) => Self::Projector,
            // One flag states the images, and the weights carry the reader: NInfer's bare flag and
            // Basalt's flag with the engine's word for the mode.
            VisionSwitch::Flag { .. } | VisionSwitch::FlagWithValue { .. } => Self::Flag,
            VisionSwitch::Own => Self::Own,
            VisionSwitch::None => Self::None,
        }
    }
}

/// What the images switch of one model row stands on: the engine's way, what the model can do and
/// the reader "on" loads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisionOffer {
    pub switch: VisionSwitchWord,
    /// Whether the model reads images: `true` when its row, its folder, a pair or its own chat
    /// template says so, and `None` when that is not known. Never `false` for an engine with a
    /// switch: a model that is said to read none may still have a reader beside it.
    pub can: Option<bool>,
    /// The picture reader "on" loads, when the row has one or one is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader: Option<VisionReader>,
}

/// The picture-reader file of a row: its size when known, and whether it is on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisionReader {
    pub bytes: Option<u64>,
    pub here: bool,
    /// The engine starts the reader with the first picture and stops it after a while without one,
    /// so it holds no GPU memory between pictures (Strata, one request at a time); `false` where
    /// the reader stands on the card for as long as the model runs (llama.cpp, a Strata row with
    /// `--batch`/`--slots` of two or more), and for a service that does not say.
    #[serde(default)]
    pub on_demand: bool,
    /// The reader is a program that runs on the processor for as long as the model runs and holds
    /// no GPU memory at all (Edge0, whose reader the engine's launch template names); `false`
    /// for every other engine, and for a service that does not say.
    #[serde(default)]
    pub on_processor: bool,
}

/// One file of a row's model on this PC, as the catalog summary lists it for the archive dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryFile {
    pub path: String,
    pub bytes: u64,
    /// A work folder the row's preparation made (`<key>.prepared`), not a file of the model.
    pub prepared: bool,
}
/// One knob of a model row's typed profile: the field as the catalog names it
/// (`speculative.mode`, `vision.projector`, `reasoning.mode`) and the word for its value, as the
/// catalog writes it. The pair the profile preview stages and `ProductAction::ApplyProfileEdits`
/// applies: the same type as `desktop::preview::KnobEdit`, so the window's edits are the action's
/// edits without a conversion.
pub use crate::profile_edit::KnobEdit as ProfileKnobEdit;
pub use crate::protocol::requests::RestartIfCurrent;

/// What `ProductAction::ApplyProfileEdits` asks: the knob edits of one model row, and the preview
/// they were confirmed in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileEditRequest {
    /// The row's catalog key, never an alias.
    pub key: String,
    /// The edits, in the order they apply.
    pub edits: Vec<ProfileKnobEdit>,
    /// The `catalog_revision` of the preview the person confirmed. The apply is refused
    /// (`ProductError::CatalogChangedSincePreview`) when the catalog is not that text any more; a
    /// caller that sends none is not held to a preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_revision: Option<String>,
}

/// One more file of the model a `DownloadModel` fetches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadPart {
    pub file: String,
    pub expected_sha256: String,
}

/// One `[roles]` entry as a front end sees it: the name a client sends in a request's `model`, the
/// catalog key it dispatches to, and the mode it asks of that model (`None` for a role that names
/// its model alone).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleAssignment {
    pub name: String,
    pub model: String,
    pub mode: Option<String>,
}
/// What a role write reports. The role lands in the **user catalog** (`path`), never in the shared
/// one, and the daemon takes it up on its next catalog reload. `other_roles` lists every other role
/// of the same model: two roles that ask that model in **different** modes are allowed, and a
/// request that moves between them restarts the model, which is what `mode_conflict` says.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleAssigned {
    pub role: String,
    pub model: String,
    pub mode: Option<String>,
    pub path: PathBuf,
    pub other_roles: Vec<RoleAssignment>,
    pub mode_conflict: bool,
}
/// What removing a role reports: the name that is gone from the user catalog at `path`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleCleared {
    pub role: String,
    pub path: PathBuf,
}
/// How a downloaded file joins the catalog when the download was asked to add it: the row of a
/// [`ModelDraft`] without the file, which does not exist until the download has placed it, and
/// without `model_ref`, which is the repository the download came from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadAdd {
    /// The key the row asks for. The catalog may have gained a row of that key while the file
    /// came down, and a row is never replaced by a download: the key is then numbered (`key-2`).
    pub key: String,
    pub display_name: String,
    pub backend: String,
    pub runtime_id: String,
    pub context: u32,
    /// Every supported model field is preserved; canonical identity fields win. Absent reads as an
    /// empty object: the catalog edit takes an object, and a null is not one.
    #[serde(default = "no_fields")]
    pub fields: Value,
}
/// The fields of a row that states none.
fn no_fields() -> Value {
    Value::Object(serde_json::Map::new())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelDraft {
    pub key: String,
    pub display_name: String,
    pub backend: String,
    pub runtime_id: String,
    /// An existing file/directory path; the importer never moves or deletes it.
    pub artifact: PathBuf,
    pub model_ref: Option<String>,
    pub context: u32,
    /// Every supported model field is preserved; canonical identity fields win.
    #[serde(default)]
    pub fields: Value,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeOwnership {
    /// The product installed it and keeps it in its own folder.
    Managed,
    /// The person pointed the product at an installation that was there; the files stay theirs.
    Adopted,
    /// The catalog (or the machine overlay beside it) defines it as a `[backends.*]` block and
    /// the product did not: nothing was installed or adopted through it, so there is no entry in
    /// the product's state file. The product counts it as an installed engine, never changes or
    /// deletes it, and drops the entry when a managed or adopted one describes the same program
    /// (`product::configured_runtimes`).
    Configured,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeRegistration {
    pub id: String,
    pub backend: String,
    pub label: String,
    pub version: String,
    pub program: PathBuf,
    pub runtime_dir: Option<PathBuf>,
    pub ownership: RuntimeOwnership,
    pub source: Option<String>,
    pub integrity: Option<String>,
    #[serde(default)]
    pub previous: Vec<RuntimeRevision>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeRevision {
    pub version: String,
    pub program: PathBuf,
    pub runtime_dir: Option<PathBuf>,
    pub source: Option<String>,
    pub integrity: Option<String>,
    /// The name the build was registered under, so a roll back shows the build it returns to; `None`
    /// in a state file written before the name was kept (the roll back then keeps the name it has).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HardwareInventory {
    pub os: String,
    pub architecture: String,
    pub cpu_threads: usize,
    /// The processor's name as the system states it; `None` where it names none. A snapshot from
    /// a build before this field reads as `None`.
    #[serde(default)]
    pub cpu_name: Option<String>,
    pub memory_bytes: Option<u64>,
    pub gpu: Vec<GpuDevice>,
    /// The cards in `gpu` are the graphics built into the processor, listed because the PC has no
    /// other card and the system states at least 4 GiB of its own memory for them
    /// (`product::processor_graphics`). Their memory bandwidth is the table row of the name, else
    /// that of system memory. Absent on the wire for every other PC.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub processor_graphics: bool,
    pub tools: Vec<ToolAvailability>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GpuDevice {
    pub name: String,
    pub memory_mib: Option<u64>,
    pub driver: Option<String>,
    /// The compute capability `nvidia-smi` reports (`12.0`); `None` when the driver has no such
    /// column or prints something else, and never a guess. A snapshot from a build before this
    /// field reads as `None`.
    #[serde(default)]
    pub compute_cap: Option<ComputeCap>,
}

impl GpuDevice {
    /// The driver version when it is stated and reads as one; `None` otherwise.
    pub fn driver_version(&self) -> Option<DriverVersion> {
        self.driver.as_deref()?.parse().ok()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolAvailability {
    pub name: String,
    pub path: Option<PathBuf>,
}
/// A kind of model an engine reads, by a stable word: the window has the words for each in its
/// languages, so the protocol carries no sentence (`desktop/ui/src/i18n`, `engines.format.<code>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFormat {
    /// A GGUF file as it is (llama.cpp).
    Gguf,
    /// A Hugging Face model directory, or a model reference to fetch one (vLLM).
    HfDirectory,
    /// NInfer's own `.ninfer` artifact.
    NinferArtifact,
    /// FreeToken's directory artifact (`FTW`).
    FtwDirectory,
    /// A GGUF file with the compatible pack, the MTP files, the tokenizer and the expert profile (Strata).
    GgufPack,
    /// An Inkling 2 Mini native Strata weight pack.
    StrataPack,
    /// A single GGUF file (split shards allowed) with its tokenizer (PolyStrata).
    GgufSingle,
    /// A released Edge0 model folder, used as provided (Edge0).
    Edge0Folder,
    /// Basalt's own single pack file: weights, tokenizer, chat template, drafter and vision
    /// projector in one `.basalt` file, read where it lies (Basalt).
    BasaltPack,
}

impl ModelFormat {
    /// The stable word of the format, the serde name the window words (`engines.format.<code>`).
    pub const fn code(self) -> &'static str {
        match self {
            Self::Gguf => "gguf",
            Self::HfDirectory => "hf_directory",
            Self::NinferArtifact => "ninfer_artifact",
            Self::FtwDirectory => "ftw_directory",
            Self::StrataPack => "strata_pack",
            Self::GgufPack => "gguf_pack",
            Self::GgufSingle => "gguf_single",
            Self::Edge0Folder => "edge0_folder",
            Self::BasaltPack => "basalt_pack",
        }
    }
}

/// Whether the pinned engine can run on any card in the hardware inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareCompatibility {
    Compatible,
    IncompatibleGpu,
    DriverTooOld,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackendSupport {
    pub backend: String,
    pub platform: ProductPlatform,
    pub adapter_present: bool,
    pub native_supported: bool,
    pub install_available: bool,
    /// The recipe's hardware check. Absent for older snapshots and engines without this assessment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_compatibility: Option<HardwareCompatibility>,
    pub locally_qualified: bool,
    /// What the engine reads, as codes the window words in its own language (`gguf`, `hf_directory`).
    pub model_formats: Vec<ModelFormat>,
    pub requirements: Vec<String>,
    pub limitations: Vec<String>,
    /// What the kind declares about its request telemetry: a source, or the reason the
    /// engine gives none. `None` from a producer that does not say (an older shell).
    #[serde(default)]
    pub request_telemetry: Option<RequestTelemetrySupport>,
    /// The engine's official project page (https); `None` where none is confirmed.
    #[serde(default)]
    pub project_url: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreflightReport {
    pub valid: bool,
    pub checks: Vec<PreflightCheck>,
    pub output: String,
    /// The strict check's findings as rows (PL1): one per model the verdict names, each with the
    /// reason as a stable code the window words in its own language, the file the reason names, and
    /// the daemon's own sentence beside it. Empty for every other report, whose text a window shows
    /// as it always did.
    #[serde(default)]
    pub issues: Vec<PreflightIssue>,
}
/// One model the strict check found a fault in, as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightIssue {
    /// The key the doctor names the model by.
    pub model: String,
    /// The reason as a stable word: `executable_missing`, `model_file_missing`, `artifact_missing`,
    /// `artifact_not_executable`, `no_model_artifact`, `kernels_not_cached`, `kernels_jit_off`, `member_missing`,
    /// `worker_pool`, `config`, `other` (`doctor::codes`).
    pub code: String,
    /// The file the reason names, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The daemon's own sentence, for a code this build has no words of its own for.
    pub text: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreflightCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStage {
    Queued,
    Preflight,
    Downloading,
    Verifying,
    Extracting,
    Installing,
    /// A tool compiles the engine from its source: no bytes, no rate, no time left.
    Building,
    Validating,
    Publishing,
    /// A tool of the engine's runtime turns a downloaded model into what the engine reads (a prepare
    /// step that fetches nothing): no bytes, no rate, no time left.
    Preparing,
    Complete,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobSnapshot {
    pub id: JobId,
    pub label: String,
    pub stage: JobStage,
    pub status: JobStatus,
    pub progress: Option<f32>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub message: String,
    pub log_path: PathBuf,
    pub error: Option<String>,
    pub result: Option<Value>,
    /// How far the one-button setup has got: only the driver job of that setup carries it
    /// (`pairs::setup`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<SetupProgress>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Zip,
    TarGz,
    Tar,
    RawExecutable,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstallSource {
    Archive {
        url: String,
        sha256: String,
        format: ArchiveFormat,
        executable: PathBuf,
        #[serde(default)]
        required_files: Vec<PathBuf>,
        #[serde(default)]
        strip_components: usize,
    },
    /// Several release archives that end in one tree: each part is downloaded, checked against its
    /// own digest and unpacked below `dest` of one payload, one after the other, and nothing is
    /// published unless every part verified and every check passed. A plan of one archive is
    /// `Archive`; the two kinds do not mix, and a plan written before this one existed still reads
    /// as `Archive`.
    Archives {
        parts: Vec<ArchivePart>,
        /// The program the runtime is registered with, relative to the payload root.
        executable: PathBuf,
        #[serde(default)]
        required_files: Vec<PathBuf>,
        /// What is run against the staged tree before it is published, in this order. At least
        /// one: a tree nothing was run from is not a checked install.
        checks: Vec<ValidationCheck>,
        /// What the host must provide, judged before a single byte is downloaded.
        #[serde(default)]
        system_requirements: Vec<SystemRequirement>,
    },
    /// A pinned source tree compiled on this PC with the PC's own tools, for an engine whose makers
    /// publish no binary for this system. The parts are fetched and verified like those of
    /// `Archives` but unpacked into a build folder of the job's staging, which is never published.
    SourceBuild {
        parts: Vec<ArchivePart>,
        /// What the PC must have, judged before a byte is downloaded. Boxed so that the plan, which
        /// every `InstallRuntime` action holds, does not outgrow the other actions by much.
        needs: Box<BuildNeeds>,
        /// Runs of the PC's `cmake`, in this order.
        steps: Vec<BuildStep>,
        /// What of the build folder becomes the runtime.
        outputs: Vec<BuildOutput>,
        /// The program the runtime is registered with, relative to the published tree.
        executable: PathBuf,
        #[serde(default)]
        required_files: Vec<PathBuf>,
        /// What is run against the staged runtime before it is published, in this order. At least
        /// one: a build nothing was run from is not a checked install.
        checks: Vec<ValidationCheck>,
    },
    PythonEnvironment {
        python: PathBuf,
        /// Pinned distribution specifiers, never shell source or unbounded latest. They name what
        /// the plan installs for the person; what is installed is the lock.
        packages: Vec<String>,
        /// Executable relative to the isolated environment root.
        executable: PathBuf,
        /// The hash-locked set of every package the environment holds. The installer installs
        /// that set and nothing else, and refuses a plan whose lock it does not have.
        lock: PythonLockRef,
    },
}
/// What a PC must have to build a [`InstallSource::SourceBuild`] plan. CMake, Ninja and a C++
/// compiler are always needed and so are not fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildNeeds {
    /// The oldest CMake, such as `3.24`.
    pub cmake: String,
    /// The oldest CUDA Toolkit (its `nvcc`), such as `13.0`.
    pub cuda: String,
    /// A span of toolkits that miscompile for the PC's card: refused when the PC's `nvcc` is in it.
    #[serde(default)]
    pub cuda_refused: Option<CudaSpan>,
    /// `pkg-config` modules the build links, empty for an engine that needs none.
    #[serde(default)]
    pub libraries: Vec<BuildLibrary>,
}
/// A span of CUDA Toolkit versions, `from` included and `below` excluded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CudaSpan {
    pub from: String,
    pub below: String,
}
/// A development library a build needs, by its `pkg-config` module name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildLibrary {
    pub module: String,
    /// The oldest version of the module; any version when absent.
    #[serde(default)]
    pub minimum: Option<String>,
}
/// One run of the PC's `cmake`. `{work}` in an argument is the build folder and `{nvcc}` the CUDA
/// compiler that was found; nothing else is expanded, and nothing goes through a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildStep {
    /// What the step does, in words the job can show ("Compiling the engine").
    pub label: String,
    pub args: Vec<String>,
    /// How long the step may run before it is stopped.
    pub seconds: u64,
}
/// One path of the build folder that becomes part of the runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildOutput {
    /// Below the build folder.
    pub from: PathBuf,
    /// Below the runtime root.
    pub to: PathBuf,
}
/// Which lock a Python plan installs from: the id the lock goes by and the SHA-256 of its text, so
/// that a plan made for one lock is not run against another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonLockRef {
    /// Engine, version and platform (`vllm-0.29.0-linux-x86_64`).
    pub id: String,
    /// The SHA-256 of the lock's text, lowercase hex.
    pub sha256: String,
}
/// One archive of an [`InstallSource::Archives`] plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivePart {
    pub url: String,
    pub sha256: String,
    /// The size the release states. The download is refused above it, so a server cannot keep
    /// sending; the digest still decides whether the bytes are the release.
    #[serde(default)]
    pub bytes: Option<u64>,
    pub format: ArchiveFormat,
    /// The directory of the payload this part is unpacked into, relative to the payload root;
    /// empty is the root itself.
    #[serde(default)]
    pub dest: PathBuf,
    /// How many leading components of every entry's name are dropped.
    #[serde(default)]
    pub strip_components: usize,
    /// Which entries are unpacked: those at or below one of these paths (as named after the
    /// strip). Empty means all of them.
    #[serde(default)]
    pub include: Vec<PathBuf>,
    /// Which entries are skipped: those at or below one of these paths (as named after the strip).
    /// Empty means none, and an excluded path wins over an included one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<PathBuf>,
}
/// One file of an upstream release that a plan installs: the name it is carried under, the
/// release that carries it, the digest that pins it, and the size the release states.
///
/// The address the file is served from is **not** part of it: the recipe that installs the file
/// builds the address from the release and the name, so that no document — one a check wrote, one
/// somebody wrote — can point an install at a host of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReleaseFile {
    /// The name the release carries the file under.
    pub(crate) name: String,
    /// The release that carries it, as its tag names it (`v0.7.2`).
    pub(crate) tag: String,
    /// The SHA-256 of its bytes, lowercase hex.
    pub(crate) sha256: String,
    /// The size the release states; the download is refused above it.
    #[serde(default)]
    pub(crate) bytes: Option<u64>,
}
/// One program run against the staged tree: a version or help check, or an import line run with a
/// bundled interpreter. Never inference, never a model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationCheck {
    /// What the check proves, in words the install error can use ("the bundled Python packages").
    pub label: String,
    /// The program, relative to the payload root.
    pub program: PathBuf,
    pub args: Vec<String>,
}
/// A fact about the host that an install needs and that is read without running anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SystemRequirement {
    /// The system's `libstdc++.so.6` defines `GLIBCXX_<minimum>` (such as `3.4.30`, GCC 12).
    Glibcxx { minimum: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallPlan {
    pub id: String,
    pub backend: String,
    pub label: String,
    pub version: String,
    pub platform: ProductPlatform,
    pub architecture: String,
    pub source: InstallSource,
    /// An argv-only, non-inference version/help check of the staged executable.
    pub validation_args: Vec<String>,
    pub known_download_bytes: Option<u64>,
    pub requirements: Vec<String>,
    /// Which build of the engine this plan installs and why that one, for an engine that comes in
    /// builds (llama.cpp); absent for the others. It is what the plan states to the window and
    /// nothing the installer acts on, so a plan that comes back from the window never carries it.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildChoice>,
    /// The build of the engine's release this plan installs (`cuda-13.4`, `vulkan`, `cpu`), for an
    /// engine that comes in builds. It names the folder of the install (see [`InstallPlan::folder`]),
    /// so that two builds of one release sit beside each other, and it is what the plan keeps when
    /// it comes back from the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

impl InstallPlan {
    /// The folder below the engine's runtimes directory that this plan installs into: the version
    /// alone for the processor build and for an engine with one build (the folder every install
    /// before builds had, so an installed one keeps working), the version and the build for any
    /// other (`b11960-cuda-13.4`).
    pub fn folder(&self) -> String {
        match self.variant.as_deref() {
            None | Some("cpu") => self.version.clone(),
            Some(variant) => format!("{}-{variant}", self.version),
        }
    }
}
/// Which build of an engine a plan installs, and the fact about this PC that decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildChoice {
    /// The build.
    pub kind: BuildKind,
    /// Why it is this one.
    pub why: BuildWhy,
}
/// The kinds of build an engine's release comes in, by the word the window reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildKind {
    /// Runs on the processor only.
    Cpu,
    /// Drives a graphics card through the system's Vulkan library.
    Vulkan,
    /// Drives an NVIDIA card through the CUDA libraries.
    Cuda,
    /// Drives an AMD card through ROCm.
    Rocm,
}
/// Why a build was chosen, as a code: the window words it (`wizard.engine.build.*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildWhy {
    /// An NVIDIA card whose driver and the CUDA libraries on this PC fit the CUDA build.
    NvidiaCuda,
    /// An NVIDIA card, and the CUDA libraries are not on this PC: Vulkan drives the card.
    NvidiaNoCuda,
    /// An NVIDIA card whose CUDA runtime is there but older than the build links against (or
    /// states no version): Vulkan drives the card.
    NvidiaOldCuda,
    /// An NVIDIA card whose driver is too old for the CUDA builds: Vulkan drives the card.
    NvidiaOldDriver,
    /// An NVIDIA card whose driver version could not be read: no CUDA build is chosen on a guess,
    /// and Vulkan drives the card.
    NvidiaDriverUnknown,
    /// An NVIDIA card older than the CUDA build supports (before Turing, for CUDA 13): Vulkan
    /// drives the card.
    NvidiaOldCard,
    /// A graphics card that Vulkan drives (any maker on Windows, a maker other than NVIDIA on Linux).
    CardVulkan,
    /// An AMD card on Windows, which Vulkan drives: offered, untested (no AMD hardware).
    AmdVulkan,
    /// No graphics card was found.
    NoCard,
    /// A graphics card, and the Vulkan library (`libvulkan.so.1`) is not installed: the processor build.
    NoVulkanLibrary,
    /// A graphics card, and Vulkan has no driver for its maker: the processor build.
    NoVulkanDriver,
    /// The caller named the build.
    Requested,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ControlAction {
    StartSupervisor,
    AttachSupervisor {
        allow_lifecycle: bool,
    },
    /// Switches to `model` (`POST /switch`). `override_preflight` is the `"override": true` of
    /// that route, the window's "Start anyway": it starts a model the daemon's **memory**
    /// preflight refused, and bypasses nothing else (a lease, a busy port or a missing program
    /// still refuse it). On the wire it is the key `override`, absent when false.
    StartModel {
        model: String,
        preset: String,
        port: Option<u16>,
        #[serde(
            default,
            rename = "override",
            skip_serializing_if = "std::ops::Not::not"
        )]
        override_preflight: bool,
    },
    Unload,
    /// Pauses model loading and unloads the model that runs, or allows loads again
    /// (`POST /model-loading`).
    SetModelLoading {
        paused: bool,
    },
    Restart,
    RestartIfCurrent(RestartIfCurrent),
    Fallback,
    Shutdown,
    /// Stops the daemon and starts it again, for the daemon the shell owns (AD-4): the
    /// window offers it after a new gateway key, which a running daemon does not read. The shell
    /// asks the daemon to shut down, waits for its exit, and starts the idle daemon again the way
    /// it starts one at launch; the model the daemon served is not loaded again unless
    /// `[settings].load_last_model` says so. `ProductService` has no daemon of the shell's to
    /// restart and refuses it (`ProductError::RestartNeedsShell`); `DesktopCore::dispatch` carries
    /// it out before it gets there, as it does `SetAutostart`.
    RestartDaemon,
    /// Writes the hibernation policy through the daemon's own route (`POST /hibernation`), which
    /// validates it, writes the file `ib hibernation settings` writes (atomically, privately) and
    /// takes it up at once. Only the fields the edit names change; the rest is what the daemon
    /// reports now. On the wire the edit's fields sit beside the `action` tag.
    SetHibernation(HibernationEdit),
    /// Sets the electricity price through the daemon's own route (`POST /energy/tariff`): the
    /// background service keeps the price timeline, so the terminal dashboard and the window show
    /// the same costs. The edit says whether the price holds from now on or for the whole history.
    /// On the wire the edit's fields sit beside the `action` tag.
    SetTariff(TariffEdit),
    /// Removes every electricity price (`POST /energy/tariff` with `clear`): no cost is shown
    /// until a new price is set; the energy figures stay.
    ClearTariff,
    Mode {
        mode: String,
        preserve_thinking: bool,
    },
    ManualMode {
        params: Value,
    },
    /// A typed HTTP control request for advanced supported settings/actions.
    Request {
        method: String,
        path: String,
        body: Value,
    },
    /// One of the three requests of the context probe, typed (see [`ProbeCommand`]): the body the
    /// daemon reads is written by the product service from a model, a preset and a depth, under the
    /// operations lock, and the window sends no route. On the wire the command's fields sit beside
    /// the `action` tag, with its own `op`.
    ContextProbe(ProbeCommand),
}
/// A request of the context probe of the Expert view. The preset is the one the probe loads the
/// model with, named by the caller and never defaulted by the service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ProbeCommand {
    /// `POST /context-probe/estimate` for `model` under `preset`: what the free memory and the
    /// file's metadata say it can hold. It runs no inference.
    Estimate { model: String, preset: String },
    /// `POST /context-probe/start`: loads `model` under `preset` with growing context sizes and
    /// occupies it until the probe ends. The caller asks only after the person said yes.
    Start {
        model: String,
        preset: String,
        depth: ProbeDepth,
    },
    /// `POST /context-probe/cancel`: asks the running probe to stop. It takes no body.
    Cancel,
}
/// How thoroughly a context probe searches (`ProbeProfile` of the daemon's request): a few
/// candidate contexts around the estimate, or a search for the largest context that loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeDepth {
    Quick,
    Deep,
}
/// The origin of a card, as the window confirms it and as the catalog writes it
/// (`[models.source]`): the Hugging Face repository, the revision it was taken at, the paths of the
/// files inside it, and the SHA-256 of each in the order of `files`. `repo` and `files` name the
/// download; a card with no recorded origin sends `None` for the whole table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSource {
    /// The repository as `owner/name`.
    pub repo: String,
    /// The commit or tag it was taken at, when one is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The paths inside the repository.
    pub files: Vec<String>,
    /// The SHA-256 of each file, in the order of `files`; empty when none was recorded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sha256: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProductAction {
    Refresh,
    FindInstallPlan {
        backend: String,
        variant: Option<String>,
    },
    /// Ask the Hugging Face hub for the GGUF repositories that answer to `query`. The
    /// answer lists each repository's files with their quant, size, licence and the SHA-256 the hub
    /// publishes, and the quant this machine's memory fits, with the reason. Nothing is downloaded
    /// and nothing is written; the hub is contacted over HTTPS only.
    SearchModels {
        query: String,
    },
    /// Download one GGUF file of a Hugging Face repository into the product's models folder.
    /// The bytes are verified against `expected_sha256`, which must be the digest the hub
    /// itself publishes for the file: a card that records no licence, a file with no published
    /// digest, a digest that is not the hub's, and a gated repository with no token stored are all
    /// refused before a byte is asked for. A partial file is deleted on a cancellation and on every
    /// failure; nothing is overwritten in the models folder.
    ///
    /// The catalog is written only when `add` is set — a flow that told the person the file would
    /// be added: once the file is verified and in place, the same step as `RegisterModel`
    /// adds a row for it, on the binding the job is pinned to. Without `add`, no model is
    /// registered and the file waits in the models folder for the person's own action.
    DownloadModel {
        repo: String,
        file: String,
        expected_sha256: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        add: Option<DownloadAdd>,
        /// The other files of a split model: fetched before `file`, by the same job and by the same
        /// rules, so the row is added when every part is in place, whether a window is open or not.
        /// A part that is in place already, with its digest, is passed over.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        parts: Vec<DownloadPart>,
    },
    /// Delete the staged partial a `DownloadModel` of `file` of `repo` at `expected_sha256` left when
    /// its app ended: the window's "Discard" of an interrupted download. A partial a
    /// running download holds is refused; one that is not there is nothing to do. Writes no
    /// catalog.
    DiscardDownload {
        repo: String,
        file: String,
        expected_sha256: String,
    },
    /// Make the downloaded model of candidate `pair` ready for the engine of the installed runtime
    /// `runtime`. The steps come from the candidate, never from the caller. Writes no
    /// catalog row.
    PrepareModel {
        pair: String,
        runtime: String,
    },
    /// Fetch what the prepare steps of candidate `pair` need beyond the engine's runtime
    /// (llama.cpp's gguf-py, pinned), before its model is downloaded, so that a missing need ends
    /// the setup before the download does. Nothing when the steps need nothing.
    FetchPrepareNeeds {
        pair: String,
    },
    /// Download the newer version of the app the last look found, and check it against the digest
    /// its release lists. Nothing is installed.
    DownloadAppUpdate,
    SampleInference {
        model: String,
        prompt: String,
    },
    Preflight {
        model: Option<String>,
        strict: bool,
    },
    SaveCatalog {
        toml: String,
    },
    SaveSettings {
        settings: Value,
    },
    SavePreset {
        name: String,
        args: Vec<String>,
    },
    RegisterModel {
        draft: ModelDraft,
    },
    /// Add a new backend-specific card, reusing weights held by a different engine.
    RegisterBackendModel {
        draft: ModelDraft,
        /// Optional expected SHA-256 values in shard order for a reviewed catalog choice.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reviewed_shards: Vec<String>,
    },
    EditModel {
        key: String,
        fields: Value,
    },
    /// Apply typed knob edits to one model row's profile through the catalog's own lift:
    /// the same path the profile preview computes (`profile_edit`), written through the binding
    /// every catalog write uses. A schema-1 catalog is answered by the typed refusal naming
    /// `ib migrate`, never by a half-applied edit; a row the user catalog redefines, or a
    /// candidate the loader refuses, is refused too; edits that change nothing write nothing. The
    /// write keeps the file's comments and formatting outside the edited row. On the wire the
    /// request's fields sit beside the `action` tag.
    ApplyProfileEdits(ProfileEditRequest),
    /// Move one model row onto a registered runtime (UI8). `runtime` names an id of the snapshot's
    /// `runtimes` — managed, adopted or configured. The service refuses an unknown row, an unknown
    /// runtime, a runtime whose program is no executable file, a runtime whose kind cannot read the
    /// row's model file (the same `model_formats` facts the support matrix publishes), and a row
    /// the user catalog redefines. The write touches only `backend_kind` and `backend_runtime` of
    /// that one row — the keys `edit_model` is pinned never to write — keeps every other byte of
    /// the file, loads the candidate as the daemon loads it, and refuses with the file untouched.
    /// The speed history's profile id and the prompt-cache identity digest the backend and the
    /// runtime program, so the old engine's history and saved state stay under the old profile and
    /// the new engine starts fresh; the result says so.
    SetModelEngine {
        key: String,
        runtime: String,
    },
    /// Move **every** model row that runs on the runtime `from` onto the registered runtime `to`
    /// (EN5): the owner who installs a build beside their own, or takes an engine out, moves the
    /// models once and not row by row. A row runs on `from` when it names it as `backend_runtime`
    /// or names none and the default id of its adapter is `from`, in the catalog as the daemon loads
    /// it. The rows are written as `SetModelEngine` writes one — `backend_kind` and
    /// `backend_runtime`, nothing else — in **one** edit of the catalog, loaded as the daemon loads
    /// it and published atomically through the binding the job is pinned to.
    ///
    /// The refusals of `SetModelEngine` apply to each row on its own: a row stays where it is,
    /// named with a stable code, when `to` cannot read its file (`cannot_read`) or the user catalog
    /// redefines it (`shadowed`), and the others move. A `to` that is unknown or whose program is
    /// gone, a `to` equal to `from` and a `from` nothing runs on refuse the action whole, and so
    /// does a move where no row could go (`models_kept`, with the list). The result names `moved`,
    /// `kept` (model and code) and `running`: a model that runs right now is moved in the catalog
    /// too and takes the engine at its next start. No model is stopped or started.
    MoveModels {
        from: String,
        to: String,
    },
    SetDefaultModel {
        key: String,
    },
    /// Switch images on or off for one model row, as its engine turns them on (`VisionSwitch`):
    /// "on" fetches the picture reader the row lacks, writes the row and nothing else is needed.
    /// `file` is the reader the person chose. Until the service can do it, the action is refused
    /// with `ProductError::VisionNotAvailable` and writes nothing.
    SetVision {
        key: String,
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
    },
    RemoveModel {
        key: String,
        delete_artifact: bool,
    },
    /// Archive a card (the model card archive, D1–D3): the model's data is deleted and the row
    /// goes into the archived state, keeping every knob of the card. The service refuses an unknown
    /// key, the catalog's default and fallback, the model that runs, and a row that is archived
    /// already. A file another live row uses **stays**, and the result names the cards that use it;
    /// nothing outside the model directory is ever deleted, and a symlink is deleted as the link.
    /// `source` is the origin the owner confirmed in the dialog, written as `[models.source]` so a
    /// later "download again" has the repository, the revision, the files and the digests to ask.
    ArchiveModel {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<ArchiveSource>,
    },
    /// The bulk form of the archive, for rows whose artifact is **already missing**: nothing to
    /// delete, one write, one result. A row with its artifact present is refused — its files and
    /// sizes belong in the dialog of one card.
    ArchiveModels {
        keys: Vec<String>,
    },
    /// Take the archived state off a row: allowed only when its artifact is there again (a download
    /// finished, or the person chose a file). The recorded origin stays on the card.
    UnarchiveModel {
        key: String,
    },
    /// Set one role of the **user catalog**: the name a client sends in a request's
    /// `model`, the catalog key it dispatches to and the mode it asks of it. `mode: None` names the
    /// model alone. The shared catalog is never written.
    SetRole {
        name: String,
        model: String,
        mode: Option<String>,
    },
    /// Remove one role from the user catalog. A role the shared catalog states is not the user's
    /// to remove, and is refused.
    ClearRole {
        name: String,
    },
    AdoptRuntime {
        registration: RuntimeRegistration,
    },
    InstallRuntime {
        plan: InstallPlan,
        /// The runtime this install updates, when the client names one: the registration of the
        /// build the person asked from, so that an engine with several registrations is updated in
        /// the one they chose and not in the plan's own id. It must be a managed registration of
        /// the plan's engine. Without it the plan's own id is installed (beside a block of the
        /// catalog's own).
        #[serde(default)]
        runtime: Option<String>,
    },
    RollbackRuntime {
        id: String,
    },
    RemoveRuntime {
        id: String,
        delete_files: bool,
    },
    StoreCredential {
        name: String,
        value: String,
    },
    RemoveCredential {
        name: String,
    },
    SetAutostart {
        enabled: bool,
    },
    ExportCatalog {
        destination: PathBuf,
    },
    /// The diagnostic package: one archive of the state a person hands a maintainer —
    /// versions, platform, status, the public model rows, the doctor report, the gateway as it
    /// stands, the configuration through an allow-list of keys and the hardware inventory, all
    /// typed data. `include_request_history` adds the control call history and `include_logs` adds
    /// the tail of the log files; both are free text or near it, off unless asked for, and neither
    /// is ever safe to hand on unread. Every part is redacted on a best-effort basis whatever these
    /// say: the package names the secrets it looks for, and the person reads it before sharing.
    /// `destination` is a `.zip` path in a folder that exists.
    ExportDiagnostics {
        destination: PathBuf,
        include_request_history: bool,
        include_logs: bool,
    },
    Control {
        command: ControlAction,
    },
}
