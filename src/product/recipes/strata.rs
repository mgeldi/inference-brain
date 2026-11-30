//! Strata's install recipe for Linux x86-64 with an NVIDIA card: the runtime without a model.
//!
//! The stable feed for Strata `v0.2.23` lists the Qwen
//! runtime as two separate archives, and this recipe installs exactly those, each pinned by its
//! SHA-256 (the release API's digests and sizes agree with feed sequence 139):
//!
//! - the **Control** bundle (`strata-control-0.1.70-linux-x86_64.tar.gz`): its own CPython 3.12
//!   with the hash-locked wheels, the HTTP server (`serve/`), the command line (`bin/strata`),
//!   the preparation tools and the data files. No top folder, so it unpacks at the runtime root;
//! - the **engine** package of the PC's CUDA build (`strata-engine-0.1.69-linux-x86_64-cuda-cuda13`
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
//! `engine/strata --version`. The folder of the install carries the build (`0.1.69-cuda13`), so
//! a second build of the same release would sit beside it.
//!
//! The version is the engine's, `0.1.69`, which is what the runtime's own build record
//! (`engine/BUILD.json`) states, so an adopted and a managed Strata compare as the same line. The
//! release as a whole is `0.2.23`. A bump is a review of the tag, the version, the digests
//! and sizes of the platform archives and the sentences of `notes` that name a driver or a size;
//! `tested_version` follows from [`VERSION`].
//!
//! Start at [`plan`]. Pure: reads the inventory it is given, nothing else.

use super::{PcFacts, RecipeError, StrataVariant, notes, strata_variant::variant_with_floor};
use crate::backend_kind::GpuVendor;
use crate::product::DriverVersion;
use crate::product::engine_recommendation::Machine;
use crate::product::types::{
    ArchiveFormat, ArchivePart, GpuDevice, InstallPlan, InstallSource, ProductPlatform,
    SystemRequirement, ValidationCheck,
};
use std::path::PathBuf;

mod windows;

/// The version recorded in the Linux Qwen engine’s `BUILD.json`.
pub(super) const VERSION: &str = "0.1.69";
/// The release the archives are published in: a tag folder, which never moves.
const RELEASE_TAG: &str = "v0.2.23";
/// The stable feed reuses the Linux Qwen engine packages from this release.
const LINUX_ENGINE_TAG: &str = "v0.2.22";
/// Windows Qwen engine version.
pub(super) const WINDOWS_VERSION: &str = "0.1.70";
const RELEASE_URL: &str = "https://github.com/Niko1221/Strata/releases/download";
/// The C++ runtime the engine is linked against (GCC 12), judged before anything is downloaded.
const GLIBCXX_MINIMUM: &str = "3.4.30";

/// The import line of the third-party layer of the bundle, run with its own interpreter.
const IMPORT_LINE: &str = "import numpy, jinja2, regex, yaml, psutil, requests, PIL";

/// One archive of the release.
struct Archive {
    /// The release that actually carries this archive.
    tag: &'static str,
    /// The file name in the release.
    name: &'static str,
    /// The SHA-256 of the file, from the release.
    sha256: &'static str,
    /// The size of the file.
    bytes: u64,
}

/// `strata-control-0.1.70-linux-x86_64.tar.gz`: the Linux Control the release's feed names.
const CONTROL: Archive = Archive {
    tag: RELEASE_TAG,
    name: "strata-control-0.1.70-linux-x86_64.tar.gz",
    sha256: "f38d85bd5bd19393808e2bd0c7867e34c4fed968065371d77f37c11c451eeb6a",
    bytes: 94_828_716,
};

/// The engine package for the CUDA 13 build.
const ENGINE_CUDA13: Archive = Archive {
    tag: LINUX_ENGINE_TAG,
    name: "strata-engine-0.1.69-linux-x86_64-cuda-cuda13.tar.gz",
    sha256: "85e2cb1f1624269eeb42c21b2693400ee898625bccb5be994ff101d3474f083f",
    bytes: 593_430_761,
};

/// The engine package for the CUDA 12 build.
const ENGINE_CUDA12: Archive = Archive {
    tag: LINUX_ENGINE_TAG,
    name: "strata-engine-0.1.69-linux-x86_64-cuda-cuda12.tar.gz",
    sha256: "80aecfc14d93bc1678b8e1a14c0e2e92f0bbf99998b9929825cb2a7bf0670e1b",
    bytes: 782_729_076,
};

/// The engine package of `variant`.
const fn engine_of(variant: StrataVariant) -> &'static Archive {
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
    Ok(InstallPlan {
        id: "strata".into(),
        backend: "strata".into(),
        label: format!("Strata {VERSION} ({variant})"),
        version: VERSION.into(),
        platform: ProductPlatform::Linux,
        architecture: "x86_64".into(),
        source: InstallSource::Archives {
            parts: vec![part(&CONTROL, ""), part(engine, "engine")],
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
        known_download_bytes: Some(CONTROL.bytes + engine.bytes),
        requirements: requirements(variant),
        build: None,
        variant: Some(variant.as_str().into()),
    })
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

/// One part of the plan: the archive, unpacked below `dest` of the runtime root, with no folder of
/// its own to strip.
fn part(archive: &Archive, dest: &str) -> ArchivePart {
    ArchivePart {
        url: format!("{RELEASE_URL}/{}/{}", archive.tag, archive.name),
        sha256: archive.sha256.into(),
        bytes: Some(archive.bytes),
        format: ArchiveFormat::TarGz,
        dest: PathBuf::from(dest),
        strip_components: 0,
        include: Vec::new(),
    }
}

/// The Python of the Control bundle (`python/`: its own CPython 3.12 with the hash-locked wheels)
/// unpacked below `dest`, and nothing else of the bundle: what the engines built from source on
/// Linux run their server with (`linux_source`), the twin of `windows::python_part`.
pub(super) fn linux_python_part(dest: &str) -> ArchivePart {
    ArchivePart {
        include: vec![PathBuf::from("python")],
        ..part(&CONTROL, dest)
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
