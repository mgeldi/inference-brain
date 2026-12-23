//! Native Strata on Windows: the pinned Control ZIP and CUDA engine archive, with the DLLs
//! beside the engine. Validation checks only the runtime. Model preparation belongs to setup.

use super::{IMPORT_LINE, WINDOWS_VERSION, part, total_bytes, variant_for};
use crate::product::DriverVersion;
use crate::product::recipes::{PcFacts, RecipeError, StrataVariant, notes};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, ReleaseFile,
    ValidationCheck,
};
use std::path::PathBuf;

/// The name of the pinned Windows Control archive, which the test of the pinned Control version
/// reads beside the Linux one.
pub(super) const CONTROL_NAME: &str = "strata-control-0.1.93-windows-x86_64.zip";

const CONTROL: super::Release = super::Release {
    name: CONTROL_NAME,
    tag: super::RELEASE_TAG,
    sha256: "837af644822d3b7ce0fd92d50ce27867bf37b4dcb275dc14329c38dbe2f618e2",
    bytes: 65_514_340,
};
const CUDA13: super::Release = super::Release {
    name: "strata-engine-0.1.93-windows-x86_64-cuda-cuda13.tar.gz",
    tag: super::RELEASE_TAG,
    sha256: "70609adf8dbb81448cfdeb48ff57824f46d87023a262f27f010dd0a6c7e16318",
    bytes: 548_309_151,
};
const CUDA12: super::Release = super::Release {
    name: "strata-engine-0.1.93-windows-x86_64-cuda-cuda12.tar.gz",
    tag: super::RELEASE_TAG,
    sha256: "fff3eff649cf42811f7c9626e870c5057330fe5208f4a78d86238f1a802eef63",
    bytes: 870_941_367,
};
const CUDA12_DRIVER: DriverVersion = DriverVersion::new(576, 2);
const PYTHON: &str = "python/python.exe";
const ENGINE: &str = "engine/strata.exe";

pub(in crate::product::recipes) fn python_part() -> ArchivePart {
    let mut part = part(&CONTROL.file(), "");
    part.format = ArchiveFormat::Zip;
    part.include.push("python".into());
    part
}

pub(in crate::product::recipes) fn plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let variant = variant_for(facts, CUDA12_DRIVER)?;
    let engine = engine_of(variant);
    Ok(windows_plan_of(
        WINDOWS_VERSION,
        &CONTROL.file(),
        &engine.file(),
        variant,
    ))
}

/// The plan of a Strata build on Windows, with the Control bundle and the engine package it
/// installs.
pub(in crate::product::recipes) fn windows_plan_of(
    version: &str,
    control: &ReleaseFile,
    engine: &ReleaseFile,
    variant: StrataVariant,
) -> InstallPlan {
    let (driver, cublas, cublas_lt) = match variant {
        StrataVariant::Cuda13 => (
            notes::STRATA_DRIVER_NEWER,
            "engine/cublas64_13.dll",
            "engine/cublasLt64_13.dll",
        ),
        StrataVariant::Cuda12 => (
            notes::STRATA_WINDOWS_DRIVER_OLDER,
            "engine/cublas64_12.dll",
            "engine/cublasLt64_12.dll",
        ),
    };
    let mut control_part = part(control, "");
    control_part.format = ArchiveFormat::Zip;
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
    InstallPlan {
        id: "strata".into(),
        backend: "strata".into(),
        label: format!("Strata {version} ({variant})"),
        version: version.into(),
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        source: InstallSource::Archives {
            parts: vec![control_part, part(engine, "engine")],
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
        known_download_bytes: total_bytes(&[control, engine]),
        requirements: vec![driver.into(), notes::STRATA_SELF_CONTAINED.into()],
        build: None,
        variant: Some(variant.as_str().into()),
    }
}

/// The engine package of the Windows build.
fn engine_of(variant: StrataVariant) -> &'static super::Release {
    match variant {
        StrataVariant::Cuda13 => &CUDA13,
        StrataVariant::Cuda12 => &CUDA12,
    }
}

fn check(label: &str, program: &str, args: &[&str]) -> ValidationCheck {
    ValidationCheck {
        label: label.into(),
        program: PathBuf::from(program),
        args: args.iter().map(|arg| (*arg).into()).collect(),
    }
}
