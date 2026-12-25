//! Shared desktop/CLI product services. Opening the service never starts a model.
mod app_update;
mod archive;
mod catalog;
mod catalog_error;
mod catalog_files;
mod catalog_merge;
mod configured_runtimes;
pub(crate) mod data_removal;
mod device_check;
mod engine_facts;
mod engine_recommendation;
mod engine_version;
mod error;
mod fetch;
mod file_fault;
mod folder_model;
mod gguf_py;
mod glibcxx;
mod gpu_adapters;
mod gpu_facts;
mod gpu_sysfs;
mod hibernation_edit;
mod jobs;
mod locate_runtime;
mod model_references;
mod pairs;
mod paths;
mod processor_graphics;
mod rankings;
pub mod recipes;
mod registered_name;
mod registered_quant;
mod registered_reasoning;
mod service;
pub(crate) mod setup_fault;
#[cfg(test)]
mod setup_fault_tests;
mod storage;
mod storage_error;
mod tariff_edit;
mod telemetry_support;
mod types;
mod vision;
mod vision_edit;
mod vision_wrapped;

pub use crate::backends::builds::ProbeHold;
pub use crate::control_error::Cause;
pub use crate::ident::IdentError;
pub use app_update::{AppUpdate, UpdateWay};
pub use archive::{ArchiveError, BuildError, InstallFault, PythonStep};
pub use catalog_error::CatalogError;
pub use engine_facts::{
    BuildCompute, BuildHealth, BuildSwitch, ComputeOn, EngineBackendFact, EngineBuildFact,
    EngineFacts, FeedFacts, GuidedSetup, GuidedStep, NewerVersion, ProcessorWhy, RepairCode,
    StepId, Verification,
};
pub use engine_recommendation::{
    EngineRank, EngineRanking, InstallRoute, RankingBasis, Reason, Unavailable,
};
pub use error::{Cancelled, ProductError};
pub use glibcxx::GlibcxxError;
pub use gpu_facts::{ComputeCap, DriverVersion, GpuFactError};
pub use hibernation_edit::HibernationEdit;
pub use locate_runtime::{
    Expects, LocateError, LocatedRuntime, Picked, RuntimeCandidate, RuntimeDirError,
    VersionHeldReason, locate_runtime,
};
pub(crate) use pairs::SetupDoor;
pub(crate) use pairs::context_table;
pub use pairs::{
    FailBecause, FolderSetupRequest, JudgedOn, LeftOut, ManualBecause, NothingFits, Pair,
    PairBasis, PairLead, PairMachine, PairRecommendation, PairRole, PairSetupRequest, PairSpeed,
    PairVision, PartState, PickBasis, Placement, PlacementKind, Pool, ProcessorBecause, Purpose,
    PurposeList, QualityTier, SetupError, SetupPart, SetupProgress, SetupRoute, SkipBecause,
    SpeedClass, VisionCost,
};
pub use paths::{ProductPaths, models_dir_of};
pub use recipes::RecipeError;
pub use recipes::TuningError;
pub use registered_name::proposed_name;
pub use service::hf::HfError;
pub(crate) use service::hf::TOKEN_CREDENTIAL as HUGGING_FACE_CREDENTIAL;
#[cfg(test)]
pub(crate) use service::idle_supervisor_command;
pub use service::move_models::{KeptModel, KeptReason};
pub use service::refusal::PreflightRefusal;
#[cfg(all(test, unix))]
pub(crate) use service::sample::over_port as sample_over_port;
pub(crate) use service::scrub::scrub_line;
pub(crate) use service::{CatalogBinding, UserCatalog};
pub use service::{CatalogValidator, InProcessValidator, ProductService};
pub use storage_error::StorageError;
pub use tariff_edit::{TariffApplies, TariffEdit};
pub use telemetry_support::{RequestTelemetryGap, RequestTelemetrySupport};
pub use types::*;

/// Whether the text of a catalog holds a model row (what a window calls a configured catalog), or
/// `None` when it does not parse: the desktop's gate for starting a daemon, which cannot load a
/// catalog without a model.
pub(crate) fn catalog_holds_a_model(text: &str) -> Option<bool> {
    catalog::document(text)
        .ok()
        .map(|document| document.configured)
}

#[cfg(test)]
mod catalog_load_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod folder_model_tests;
#[cfg(test)]
mod gguf_py_tests;
#[cfg(test)]
mod jobs_tests;
#[cfg(all(test, unix))]
mod locate_runtime_python_tests;
#[cfg(test)]
mod locate_runtime_tests;
#[cfg(test)]
mod locate_runtime_wire_tests;
#[cfg(test)]
mod registered_name_tests;
#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod telemetry_support_tests;
#[cfg(test)]
mod vision_edge0_tests;
#[cfg(test)]
mod vision_edit_tests;
#[cfg(test)]
mod vision_launch_tests;
#[cfg(test)]
mod vision_tests;
#[cfg(test)]
mod vision_types_tests;
#[cfg(test)]
mod vision_wrapped_tests;
