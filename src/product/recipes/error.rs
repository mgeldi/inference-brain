//! Why no install recipe could be selected. The `Display` text of every variant is the message
//! the recipe lookup produced before its errors were typed; `recipes::error::tests` pins each
//! one.
use super::{BasaltHardwareError, VariantRefusal};
use crate::backend_kind::UnknownBackend;
use crate::product::ProductPlatform;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RecipeError {
    #[error("the current install recipes are x86-64 only; found {architecture}")]
    Architecture { architecture: String },
    #[error(transparent)]
    UnknownBackend(#[from] UnknownBackend),
    /// The PC has no NVIDIA card in its inventory: Strata's engine is built for NVIDIA cards only.
    #[error(
        "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation."
    )]
    StrataNeedsNvidia,
    /// A card or its driver rules out both of Strata's engine builds (or states no figure to judge
    /// by); the words are those of [`VariantRefusal`], which name the floor or the missing figure.
    #[error("{0}; existing installations can still be adopted")]
    StrataEngine(#[from] VariantRefusal),
    #[error(transparent)]
    BasaltHardware(#[from] BasaltHardwareError),
    /// No card of the PC suits the pinned CUDA build of `backend` (Windows packages and Linux
    /// source builds alike); `requirement` is the sentence that says which cards and driver do.
    #[error("the pinned {backend} build needs the following hardware and driver: {requirement}")]
    CudaEngine {
        backend: &'static str,
        requirement: &'static str,
    },
    #[error(
        "{backend} has no verified automatic installer for {platform:?} yet; existing installations can still be adopted"
    )]
    NoInstaller {
        backend: &'static str,
        platform: ProductPlatform,
    },
    #[error("unsupported llama.cpp variant `{variant}` for {platform:?}")]
    UnsupportedVariant {
        variant: String,
        platform: ProductPlatform,
    },
    #[error("no Python {wanted} was found on this PC; install one and try again")]
    PythonNotFound { wanted: String },
    #[error("Python interpreter {} does not exist", path.display())]
    PythonMissing { path: PathBuf },
    #[error("Python {found} cannot run this engine; it needs Python {wanted}")]
    PythonOutOfRange { found: String, wanted: String },
    #[error("{engine} has no hash-locked package set for this system")]
    NoLock { engine: &'static str },
}

impl RecipeError {
    /// The stable code of a refusal the window words in its own language (`engines.fault.*`), for
    /// the refusals that have one; the job that carries it puts it in its `result` as `error_code`,
    /// with the figures its words name (`ProductError::job_result`).
    pub(crate) fn fault_code(&self) -> Option<&'static str> {
        match self {
            Self::PythonNotFound { .. } => Some("python_not_found"),
            Self::PythonMissing { .. } => Some("python_missing"),
            Self::PythonOutOfRange { .. } => Some("python_unsupported"),
            Self::StrataNeedsNvidia => Some("strata_no_card"),
            Self::BasaltHardware(reason) => Some(reason.fault_code()),
            Self::StrataEngine(VariantRefusal::DriverTooOld { .. }) => Some("strata_driver_old"),
            Self::StrataEngine(VariantRefusal::CardUnsupported { .. }) => Some("strata_card_old"),
            Self::StrataEngine(
                VariantRefusal::DriverUnknown | VariantRefusal::CapabilityUnknown,
            ) => Some("strata_figures_unknown"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::DriverVersion;

    #[test]
    fn error_text_is_unchanged() {
        let cases = [
            (
                RecipeError::Architecture {
                    architecture: "aarch64".into(),
                },
                "the current install recipes are x86-64 only; found aarch64".to_owned(),
            ),
            (
                RecipeError::UnknownBackend(UnknownBackend("nope".into())),
                "unknown backend `nope`".to_owned(),
            ),
            (
                RecipeError::CudaEngine {
                    backend: "NInfer",
                    requirement: "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.",
                },
                "the pinned NInfer build needs the following hardware and driver: Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.".to_owned(),
            ),
            (
                RecipeError::StrataNeedsNvidia,
                "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation.".to_owned(),
            ),
            (
                RecipeError::StrataEngine(VariantRefusal::DriverTooOld {
                    found: DriverVersion::new(570, 86),
                    floor: DriverVersion::new(575, 51),
                }),
                "NVIDIA driver 570.86 is older than 575.51, the oldest driver a Strata engine runs on; update the driver to 575.51 or newer; existing installations can still be adopted".to_owned(),
            ),
            (
                RecipeError::NoInstaller {
                    backend: "polystrata",
                    platform: ProductPlatform::Linux,
                },
                "polystrata has no verified automatic installer for Linux yet; existing installations can still be adopted".to_owned(),
            ),
            (
                RecipeError::UnsupportedVariant {
                    variant: "rocm".into(),
                    platform: ProductPlatform::Windows,
                },
                "unsupported llama.cpp variant `rocm` for Windows".to_owned(),
            ),
            (
                RecipeError::PythonNotFound {
                    wanted: "3.10 to 3.13".into(),
                },
                "no Python 3.10 to 3.13 was found on this PC; install one and try again"
                    .to_owned(),
            ),
            (
                RecipeError::PythonOutOfRange {
                    found: "3.14".into(),
                    wanted: "3.10 to 3.13".into(),
                },
                "Python 3.14 cannot run this engine; it needs Python 3.10 to 3.13".to_owned(),
            ),
            (
                RecipeError::NoLock { engine: "vllm" },
                "vllm has no hash-locked package set for this system".to_owned(),
            ),
            (
                RecipeError::PythonMissing {
                    path: "/opt/python".into(),
                },
                "Python interpreter /opt/python does not exist".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
