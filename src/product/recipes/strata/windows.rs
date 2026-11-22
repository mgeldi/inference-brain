//! Native Strata on Windows: the pinned Control ZIP and CUDA engine archive, with the DLLs
//! beside the engine. Validation checks only the runtime. Model preparation belongs to setup.

use super::{Archive, IMPORT_LINE, VERSION, part, variant_for};
use crate::product::DriverVersion;
use crate::product::recipes::{PcFacts, RecipeError, StrataVariant, notes};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, ValidationCheck,
};
use std::path::PathBuf;

const CONTROL: Archive = Archive {
    name: "strata-control-0.1.65-windows-x86_64.zip",
    sha256: "e9848e0edf0d6ee6f0f3f98d520e7b2cc3a6267c82ab441d2b53f6de7f6ffce9",
    bytes: 67_721_651,
};
const CUDA13: Archive = Archive {
    name: "strata-engine-0.1.65-windows-x86_64-cuda-cuda13.tar.gz",
    sha256: "2d1891971799a3327d37a2ccbc01561baae18042d2bf6abd7c5715950e7bf0e9",
    bytes: 490_092_153,
};
const CUDA12: Archive = Archive {
    name: "strata-engine-0.1.65-windows-x86_64-cuda-cuda12.tar.gz",
    sha256: "610bb4178bbfe35171c536ae3e2a7ae05b361cc0b03c37875cc672e737139749",
    bytes: 743_821_368,
};
const CUDA12_DRIVER: DriverVersion = DriverVersion::new(576, 2);
const PYTHON: &str = "python/python.exe";
const ENGINE: &str = "engine/strata.exe";

pub(in crate::product::recipes) fn python_part() -> ArchivePart {
    let mut part = part(&CONTROL, "");
    part.format = ArchiveFormat::Zip;
    part.include.push("python".into());
    part
}

pub(in crate::product::recipes) fn plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let variant = variant_for(facts, CUDA12_DRIVER)?;
    let (engine, driver, cublas, cublas_lt) = match variant {
        StrataVariant::Cuda13 => (
            &CUDA13,
            notes::STRATA_DRIVER_NEWER,
            "engine/cublas64_13.dll",
            "engine/cublasLt64_13.dll",
        ),
        StrataVariant::Cuda12 => (
            &CUDA12,
            notes::STRATA_WINDOWS_DRIVER_OLDER,
            "engine/cublas64_12.dll",
            "engine/cublasLt64_12.dll",
        ),
    };
    let mut control = part(&CONTROL, "");
    control.format = ArchiveFormat::Zip;
    let mut required = vec![
        "serve/server.py",
        "data/expert-profile.bin",
        ENGINE,
        "engine/strata-vision.exe",
        "engine/BUILD.json",
        cublas,
        cublas_lt,
    ];
    if variant == StrataVariant::Cuda12 {
        required.push("engine/cudart64_12.dll");
    }
    Ok(InstallPlan {
        id: "strata".into(),
        backend: "strata".into(),
        label: format!("Strata {VERSION} ({variant})"),
        version: VERSION.into(),
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        source: InstallSource::Archives {
            parts: vec![control, part(engine, "engine")],
            executable: PathBuf::from(PYTHON),
            required_files: required.into_iter().map(PathBuf::from).collect(),
            checks: vec![
                check(
                    "the bundled Python packages",
                    PYTHON,
                    &["-I", "-c", IMPORT_LINE],
                ),
                check("the engine", ENGINE, &["--version"]),
            ],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        known_download_bytes: Some(CONTROL.bytes + engine.bytes),
        requirements: vec![driver.into(), notes::STRATA_SELF_CONTAINED.into()],
        build: None,
        variant: Some(variant.as_str().into()),
    })
}

fn check(label: &str, program: &str, args: &[&str]) -> ValidationCheck {
    ValidationCheck {
        label: label.into(),
        program: PathBuf::from(program),
        args: args.iter().map(|arg| (*arg).into()).collect(),
    }
}
