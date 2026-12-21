//! Strata's install recipe for Linux x86-64 with an NVIDIA card: the runtime without a model.
//!
//! The stable feed for Strata `v0.2.35` lists the Control bundle `0.1.85` and the Qwen
//! engine `0.1.84` from `v0.2.34`, as separate archives, and this recipe installs exactly those,
//! each pinned by its SHA-256 (the release API's digests and sizes agree with feed sequence 160):
//!
//! - the **Control** bundle (`strata-control-0.1.85-linux-x86_64.tar.gz`): its own CPython 3.12
//!   with the hash-locked wheels, the HTTP server (`serve/`), the command line (`bin/strata`),
//!   the preparation tools and the data files. No top folder, so it unpacks at the runtime root;
//! - the **engine** package of the PC's CUDA build (`strata-engine-0.1.84-linux-x86_64-cuda-cuda13`
//!   or `...-cuda12`): the binary, the vision encoder and the CUDA libraries beside it. No top
//!   folder either; it unpacks into `engine/`, where the adapter looks (`engine/strata`).
//!
//! The build is the product's own pure choice, [`strata_variant`]: from the driver and the compute
//! capability of the PC's NVIDIA cards, with no network round trip. With several cards the build
//! is one that runs on every one of them (the older one when they differ, which holds code for
//! every card of 6.0 and newer), and the first card that none can serve ends the choice with the
//! words of its refusal. A PC with no NVIDIA card, or one whose figures `nvidia-smi` did not state,
//! is refused, never guessed. Upstream's own `strata update` stays the way for a card this refuses.
//!
//! Nothing here downloads or starts a model, runs upstream's installer, or needs a compiler, a CUDA
//! toolkit, a system Python or a package index: the install is the two verified archives, the
//! C++ runtime check that precedes the first byte (`GLIBCXX_3.4.30`, GCC 12 or newer, because the
//! engine links the system's `libstdc++`) and three checks that never load a model:
//! the third-party import line with the bundled interpreter, `bin/strata --version` (the Strata
//! layer; `import strata_cli` fails under `-I` because the package sits beside `strata.py`) and
//! `engine/strata --version`. The folder of the install carries the build (`0.1.84-cuda13`), so
//! a second build of the same release would sit beside it.
//!
//! The version is the engine's, `0.1.84`, which is what the runtime's own build record
//! (`engine/BUILD.json`) states, so an adopted and a managed Strata compare as the same line. The
//! release that carries the Control bundle is `0.2.35`; the Qwen engine packages remain from
//! `0.2.34`. A bump is a review of the tag, the version, the digests
//! and sizes of the platform archives and the sentences of `notes` that name a driver or a size;
//! `tested_version` follows from [`VERSION`].
//!
//! Start at [`plan`]. Pure: reads the inventory it is given, nothing else.

use super::windows_optional::Release;
use super::{PcFacts, RecipeError, StrataVariant, notes, strata_variant::variant_with_floor};
use crate::backend_kind::GpuVendor;
use crate::product::DriverVersion;
use crate::product::engine_recommendation::Machine;
use crate::product::types::{
    ArchiveFormat, ArchivePart, GpuDevice, InstallPlan, InstallSource, ProductPlatform,
    ReleaseFile, SystemRequirement, ValidationCheck,
};
use std::path::PathBuf;

mod windows;

/// The version recorded in the Linux Qwen engine’s `BUILD.json`.
pub(super) const VERSION: &str = "0.1.84";
/// The version of the Control bundle this recipe installs beside the engine, the one the names of
/// its files carry (Linux and Windows alike).
pub(super) const CONTROL_VERSION: &str = "0.1.85";
/// The release the archives are published in: a tag folder, which never moves.
const RELEASE_TAG: &str = "v0.2.35";
/// The release that publishes the Qwen engine packages.
const ENGINE_TAG: &str = "v0.2.34";
/// Windows Qwen engine version.
pub(super) const WINDOWS_VERSION: &str = "0.1.84";
const RELEASE_URL: &str = "https://github.com/Niko1221/Strata/releases/download";
/// The C++ runtime the engine is linked against (GCC 12), judged before anything is downloaded.
const GLIBCXX_MINIMUM: &str = "3.4.30";

/// The import line of the third-party layer of the bundle, run with its own interpreter.
const IMPORT_LINE: &str = "import numpy, jinja2, regex, yaml, psutil, requests, PIL";

/// `strata-control-0.1.85-linux-x86_64.tar.gz`: the Linux Control the release's feed names.
const CONTROL: Release = Release {
    name: "strata-control-0.1.85-linux-x86_64.tar.gz",
    tag: RELEASE_TAG,
    sha256: "bd4875799f35bba0c9a32992ad6aa3f14248453a839629cdfed51ab17c23b51b",
    bytes: 96_941_706,
};

/// The engine package for the CUDA 13 build.
const ENGINE_CUDA13: Release = Release {
    name: "strata-engine-0.1.84-linux-x86_64-cuda-cuda13.tar.gz",
    tag: ENGINE_TAG,
    sha256: "795996ff0d4f898b98787f64796f189d7ca868287444a2b5678756da54c1ee28",
    bytes: 648_208_822,
};

/// The engine package for the CUDA 12 build.
const ENGINE_CUDA12: Release = Release {
    name: "strata-engine-0.1.84-linux-x86_64-cuda-cuda12.tar.gz",
    tag: ENGINE_TAG,
    sha256: "222fa2d30899b44011e771a5b18c25b0f146fb2fe61e1be1a4e1830a04ff8620",
    bytes: 865_142_529,
};

/// The engine package of `variant`.
const fn engine_of(variant: StrataVariant) -> &'static Release {
    match variant {
        StrataVariant::Cuda13 => &ENGINE_CUDA13,
        StrataVariant::Cuda12 => &ENGINE_CUDA12,
    }
}

/// The install plan for the PC `facts` describe: the Control bundle and the engine of the build
/// that PC runs. Refused with words when the PC has no NVIDIA card or no build suits one.
pub(super) fn plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let variant = variant_for(facts, StrataVariant::oldest_driver())?;
    let engine = engine_of(variant);
    Ok(linux_plan_of(
        VERSION,
        &CONTROL.file(),
        &engine.file(),
        variant,
    ))
}

/// The install plan of a Strata release the release feed found: the Control bundle and the engine
/// package of that release, for the build the installed runtime runs.
///
/// What the card of the PC must be is not asked here: an offer exists only for an engine that is
/// installed on this PC, and the install it replaces met the rule.
pub(crate) fn release_plan(
    platform: &ProductPlatform,
    version: &str,
    control: &ReleaseFile,
    engine: &ReleaseFile,
    variant: StrataVariant,
) -> Result<InstallPlan, RecipeError> {
    match platform {
        ProductPlatform::Linux => Ok(linux_plan_of(version, control, engine, variant)),
        ProductPlatform::Windows => Ok(windows::windows_plan_of(version, control, engine, variant)),
        ProductPlatform::Other => Err(RecipeError::NoInstaller {
            backend: "strata",
            platform: platform.clone(),
        }),
    }
}

/// The plan of a Strata build on Linux, with the Control bundle and the engine package it installs.
fn linux_plan_of(
    version: &str,
    control: &ReleaseFile,
    engine: &ReleaseFile,
    variant: StrataVariant,
) -> InstallPlan {
    InstallPlan {
        id: "strata".into(),
        backend: "strata".into(),
        label: format!("Strata {version} ({variant})"),
        version: version.into(),
        platform: ProductPlatform::Linux,
        architecture: "x86_64".into(),
        source: InstallSource::Archives {
            parts: vec![part(control, ""), part(engine, "engine")],
            executable: PathBuf::from("python/bin/python3"),
            required_files: [
                "bin/strata",
                "serve/server.py",
                "data/expert-profile.bin",
                "engine/strata",
                "engine/strata-vision",
                "engine/BUILD.json",
            ]
            .map(PathBuf::from)
            .to_vec(),
            checks: checks(),
            system_requirements: vec![SystemRequirement::Glibcxx {
                minimum: GLIBCXX_MINIMUM.into(),
            }],
        },
        validation_args: Vec::new(),
        known_download_bytes: total_bytes(&[control, engine]),
        requirements: requirements(variant),
        build: None,
        variant: Some(variant.as_str().into()),
    }
}

/// The build every NVIDIA card of the PC runs, or why there is none.
fn variant_for(
    facts: &PcFacts<'_>,
    cuda12_floor: DriverVersion,
) -> Result<StrataVariant, RecipeError> {
    let cards = Machine::of(facts.hardware).cards;
    let nvidia: Vec<&GpuDevice> = facts
        .hardware
        .gpu
        .iter()
        .zip(cards)
        .filter(|(_, card)| card.vendor == GpuVendor::Nvidia)
        .map(|(device, _)| device)
        .collect();
    if nvidia.is_empty() {
        return Err(RecipeError::StrataNeedsNvidia);
    }
    let mut builds = Vec::with_capacity(nvidia.len());
    for device in nvidia {
        builds.push(variant_with_floor(
            device.driver_version(),
            device.compute_cap,
            cuda12_floor,
        )?);
    }
    // The CUDA 12 build holds code for every card of 6.0 and newer (PTX from 8.9 up), and every
    // card that got here has a driver it runs on, so it is the build all of a mixed set can use.
    Ok(if builds.contains(&StrataVariant::Cuda12) {
        StrataVariant::Cuda12
    } else {
        StrataVariant::Cuda13
    })
}

/// Where a file of a Strata release is served from: the one home of that address, asked for
/// by the release and the file's name. Nothing builds a Strata download address any other way, so
/// a plan never points at a host the recipe did not choose.
fn release_url(tag: &str, name: &str) -> String {
    format!("{RELEASE_URL}/{tag}/{name}")
}

/// One part of the plan: the archive, unpacked below `dest` of the runtime root, with no folder of
/// its own to strip.
fn part(file: &ReleaseFile, dest: &str) -> ArchivePart {
    ArchivePart {
        url: release_url(&file.tag, &file.name),
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        format: ArchiveFormat::TarGz,
        dest: PathBuf::from(dest),
        strip_components: 0,
        include: Vec::new(),
        exclude: Vec::new(),
    }
}

/// The bytes of the files of a plan, when every one of them states its size.
pub(super) fn total_bytes(files: &[&ReleaseFile]) -> Option<u64> {
    files
        .iter()
        .try_fold(0u64, |sum, file| sum.checked_add(file.bytes?))
}

/// The Python of the Control bundle (`python/`: its own CPython 3.12 with the hash-locked wheels)
/// unpacked below `dest`, and nothing else of the bundle: what the engines built from source on
/// Linux run their server with (`linux_source`), the twin of `windows::python_part`.
pub(super) fn linux_python_part(dest: &str) -> ArchivePart {
    ArchivePart {
        include: vec![PathBuf::from("python")],
        ..part(&CONTROL.file(), dest)
    }
}

pub(super) use windows::plan as windows_plan;
pub(super) use windows::python_part as windows_python_part;

/// What is run against the staged tree, in this order: the bundled interpreter with the packages
/// the server imports, the Control's own program, the engine. None loads a model.
fn checks() -> Vec<ValidationCheck> {
    let check = |label: &str, program: &str, args: &[&str]| ValidationCheck {
        label: label.into(),
        program: PathBuf::from(program),
        args: args.iter().map(ToString::to_string).collect(),
    };
    vec![
        check(
            "the bundled Python packages",
            "python/bin/python3",
            &["-I", "-c", IMPORT_LINE],
        ),
        check("the Strata control program", "bin/strata", &["--version"]),
        check("the engine", "engine/strata", &["--version"]),
    ]
}

/// What the PC needs besides the archives, and what the install takes, as the plain sentences of
/// `notes` (the window words each of them in its language). The figures in them are those of the
/// pinned archives; a test holds the sentences to the constants above.
fn requirements(variant: StrataVariant) -> Vec<String> {
    let (driver, disk) = match variant {
        StrataVariant::Cuda13 => (notes::STRATA_DRIVER_NEWER, notes::STRATA_DISK_NEWER),
        StrataVariant::Cuda12 => (notes::STRATA_DRIVER_OLDER, notes::STRATA_DISK_OLDER),
    };
    [
        driver,
        notes::STRATA_SYSTEM,
        disk,
        notes::STRATA_SELF_CONTAINED,
    ]
    .map(String::from)
    .to_vec()
}

#[cfg(test)]
mod tests;
