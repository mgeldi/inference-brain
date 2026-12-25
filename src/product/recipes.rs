//! Pinned, platform-scoped installation recipes. Availability means a recipe exists;
//! it does not imply that a backend/model combination has been runtime-qualified.
//! The tuning recipes — a public model, a build, the measured knob values and their provenance —
//! are the `tuning` sub-module, next to the install recipes below and sharing nothing with them.
//!
//! llama.cpp comes in builds (processor, Vulkan, CUDA); which one `find` installs when the caller
//! names none is decided from the facts of the PC by `llama_build::choose`, over the hardware
//! inventory and what `gpu_stack` finds of the PC's libraries. The release's Linux and Windows
//! files, with their digests, are `llama_asset` below.
//!
//! Edge0 and NInfer are installed on Linux
//! by building a pinned source on the PC with the PC's own tools (`linux_source`).
use super::types::{
    ArchiveFormat, ArchivePart, BuildChoice, BuildWhy, HardwareCompatibility, HardwareInventory,
    InstallPlan, InstallSource, ModelFormat, ProductPlatform, ValidationCheck,
};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use std::path::PathBuf;

mod basalt;
mod basalt_hardware;
mod edge0;
mod error;
mod gpu_stack;
mod ld_cache;
mod linux_source;
mod llama_build;
mod notes;
mod polystrata_linux;
mod python_choice;
pub(crate) mod python_lock;
mod python_lock_data;
mod strata;
mod strata_variant;
pub mod tuning;
mod windows_optional;
pub(crate) mod windows_python;

pub(crate) use basalt::release_plan as basalt_release_plan;
pub use basalt_hardware::BasaltHardwareError;
pub(crate) use edge0::release_plan as edge0_release_plan;
pub use error::RecipeError;
pub(crate) use gpu_stack::{CudaRuntime, GpuStack};
#[cfg(test)]
pub(crate) use llama_build::TestPc;
pub(crate) use llama_build::{Choice, PcFacts, Variant, choose, opt_in};
pub(crate) use strata::release_plan as strata_release_plan;
pub use strata_variant::{StrataVariant, VariantRefusal, strata_variant};
pub use tuning::TuningError;
pub(crate) use windows_optional::ninfer_card;
pub(crate) use windows_optional::{
    POLY_VERSION, ninfer_release_plan, polystrata_release_plan, polystrata_source_url,
};
pub(crate) use windows_python::{FREETOKEN_WHEEL, VLLM_WHEEL};

const LLAMA_RELEASE: &str = "b13677";
/// The newest release with a ROCm build for Linux: upstream stopped publishing that file after it.
const LLAMA_LINUX_ROCM_RELEASE: &str = "b13468";
/// The one architecture every install recipe writes its files for: `find_on` refuses any other, and
/// a feed that offers a build judges the host by the same rule.
const RECIPE_ARCH: &str = "x86_64";
// The releases of FreeToken and vLLM are not constants of this file: they are pinned in
// `python-locks/spec.toml`, locked with their hashes by `scripts/generate-python-locks.py`, and read
// back through `python_lock::pinned_version`.

/// The install plan for `backend` on this system. `variant` is the build of llama.cpp or the
/// interpreter of a Python backend the caller names; for llama.cpp with none named, the build
/// follows the PC `facts` describe (`llama_build::choose`) and the plan says which and why.
pub(crate) fn find(
    backend: &str,
    variant: Option<&str>,
    facts: &PcFacts<'_>,
) -> Result<InstallPlan, RecipeError> {
    find_on(
        ProductPlatform::current(),
        std::env::consts::ARCH,
        backend,
        variant,
        facts,
    )
}

/// [`find`] for a system that is named: the host a test runs on is not the one it describes.
pub(crate) fn find_on(
    platform: ProductPlatform,
    architecture: &str,
    backend: &str,
    variant: Option<&str>,
    facts: &PcFacts<'_>,
) -> Result<InstallPlan, RecipeError> {
    let architecture = architecture.to_owned();
    if architecture != RECIPE_ARCH {
        return Err(RecipeError::Architecture { architecture });
    }
    match backend.parse::<BackendKind>()? {
        BackendKind::LlamaCpp => {
            let choice = llama_build::choose(&platform, facts);
            let key = variant.unwrap_or(choice.variant.key());
            let plan = llama(platform, architecture, key)?;
            // A build that is the choice says why it is, named or not: the person who switches to the
            // build the PC offers is told the reason, not that it was asked for.
            Ok(if key == choice.variant.key() {
                InstallPlan {
                    build: Some(BuildChoice {
                        kind: choice.variant.kind(),
                        why: choice.why,
                    }),
                    ..plan
                }
            } else {
                plan
            })
        }
        BackendKind::FreeToken if platform == ProductPlatform::Linux => {
            python_backend(BackendKind::FreeToken, "FreeToken", variant, architecture)
        }
        BackendKind::Vllm if platform == ProductPlatform::Linux => {
            python_backend(BackendKind::Vllm, "vLLM", variant, architecture)
        }
        kind @ (BackendKind::FreeToken | BackendKind::Vllm)
            if platform == ProductPlatform::Windows =>
        {
            windows_python::plan(kind, facts)
        }
        BackendKind::NInfer if platform == ProductPlatform::Windows => {
            windows_optional::ninfer(facts)
        }
        BackendKind::NInfer if platform == ProductPlatform::Linux => linux_source::ninfer(facts),
        BackendKind::PolyStrata if platform == ProductPlatform::Windows => {
            windows_optional::polystrata(facts)
        }
        BackendKind::PolyStrata if platform == ProductPlatform::Linux => {
            polystrata_linux::plan(facts)
        }
        BackendKind::Strata if platform == ProductPlatform::Linux => strata::plan(facts),
        BackendKind::Strata if platform == ProductPlatform::Windows => strata::windows_plan(facts),
        BackendKind::Edge0 if platform == ProductPlatform::Windows => edge0::windows_plan(facts),
        BackendKind::Edge0 if platform == ProductPlatform::Linux => linux_source::edge0(facts),
        BackendKind::Basalt if platform == ProductPlatform::Linux => basalt::linux_plan(facts),
        BackendKind::Basalt if platform == ProductPlatform::Windows => basalt::windows_plan(facts),
        kind => Err(RecipeError::NoInstaller {
            backend: kind.as_str(),
            platform,
        }),
    }
}

/// The version `find` pins for `kind` on `platform`, or the version of a guided route. `None` for
/// an engine with neither. The pin describes the recipe. `find` checks the architecture and the
/// Engines screen reports build qualification separately.
pub fn tested_version(kind: BackendKind, platform: &ProductPlatform) -> Option<&'static str> {
    match (kind, platform) {
        (BackendKind::LlamaCpp, ProductPlatform::Linux | ProductPlatform::Windows) => {
            Some(LLAMA_RELEASE)
        }
        (BackendKind::FreeToken, ProductPlatform::Linux) => {
            python_lock::pinned_version("freetoken")
        }
        (BackendKind::Strata, ProductPlatform::Linux) => Some(strata::VERSION),
        (BackendKind::Strata, ProductPlatform::Windows) => Some(strata::WINDOWS_VERSION),
        (BackendKind::PolyStrata, ProductPlatform::Linux | ProductPlatform::Windows) => {
            Some(windows_optional::POLY_VERSION)
        }
        (BackendKind::NInfer, ProductPlatform::Windows) => Some(windows_optional::NINFER_VERSION),
        (BackendKind::NInfer, ProductPlatform::Linux) => Some(linux_source::NINFER_VERSION),
        (BackendKind::Edge0, ProductPlatform::Linux) => Some(linux_source::EDGE0_VERSION),
        (BackendKind::Edge0, ProductPlatform::Windows) => Some(edge0::VERSION),
        (BackendKind::Basalt, ProductPlatform::Linux | ProductPlatform::Windows) => {
            Some(basalt::VERSION)
        }
        (BackendKind::Vllm, ProductPlatform::Linux) => python_lock::pinned_version("vllm"),
        (BackendKind::Vllm | BackendKind::FreeToken, ProductPlatform::Windows) => {
            windows_python::lock_for(kind.as_str()).map(|lock| lock.version)
        }
        _ => None,
    }
}

/// The version of the Control bundle this release installs beside Strata's engine, for an engine
/// that has one; `None` for every other engine and platform. A feed that reads a newer Control out
/// of the engine's own feed offers it against this pin (`engine_facts::feed::releases`).
pub(crate) fn tested_control_version(
    kind: BackendKind,
    platform: &ProductPlatform,
) -> Option<&'static str> {
    match (kind, platform) {
        (BackendKind::Strata, ProductPlatform::Linux | ProductPlatform::Windows) => {
            Some(strata::CONTROL_VERSION)
        }
        _ => None,
    }
}

/// How a person sets an engine up by hand where `find` has no installer: the layer it runs in and the
/// command of the step that installs it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuidedRoute {
    /// Where the engine runs once set up (`WSL2`).
    pub layer: &'static str,
    /// The command of the install step, with the tested version pinned.
    pub command: String,
    /// The version the command installs: the Linux pin, since the route installs vLLM's Linux
    /// build in WSL2. It is not the native Windows pin, which may be another version.
    pub version: &'static str,
}

/// The manual WSL2 route for the upstream Linux vLLM build on Windows.
pub fn guided_route(kind: BackendKind, platform: &ProductPlatform) -> Option<GuidedRoute> {
    match (kind, platform) {
        (BackendKind::Vllm, ProductPlatform::Windows) => {
            let version = python_lock::pinned_version("vllm")?;
            Some(GuidedRoute {
                layer: "WSL2",
                command: format!("pip install vllm=={version}"),
                version,
            })
        }
        _ => None,
    }
}

pub fn support_matrix() -> Vec<super::types::BackendSupport> {
    support_matrix_for(&ProductPlatform::current())
}

/// What each backend supports on `platform`: `support_matrix` for the system the product runs on,
/// and a synthetic system for a test or a fixture.
pub(crate) fn support_matrix_for(platform: &ProductPlatform) -> Vec<super::types::BackendSupport> {
    support_for_hardware(platform, None)
}

/// What each backend supports on this PC, including the pinned recipe's hardware assessment where one exists.
pub(crate) fn support_for_hardware(
    platform: &ProductPlatform,
    hardware: Option<&HardwareInventory>,
) -> Vec<super::types::BackendSupport> {
    let platform = platform.clone();
    BackendKind::ALL
        .into_iter()
        .map(|kind| {
            let adapter_present = true;
            let native_supported =
                matches!(platform, ProductPlatform::Linux | ProductPlatform::Windows);
            // Every engine has a recipe on both systems: a pinned download, or (the three that no
            // maker publishes a Linux binary for) a pinned source built on the PC (`linux_source`).
            let install_available = native_supported;
            let mut requirements = Vec::new();
            let mut limitations = vec![notes::UNTESTED.into()];
            runtime_notes(kind, &platform, &mut requirements, &mut limitations);
            super::types::BackendSupport {
                backend: kind.as_str().into(),
                platform: platform.clone(),
                adapter_present,
                native_supported,
                install_available,
                hardware_compatibility: hardware
                    .and_then(|inventory| hardware_compatibility(kind, &platform, inventory)),
                locally_qualified: false,
                model_formats: formats(kind),
                requirements,
                limitations,
                request_telemetry: Some(kind.capabilities().telemetry.into()),
                project_url: kind.spec().project_url.map(Into::into),
            }
        })
        .collect()
}

fn hardware_compatibility(
    kind: BackendKind,
    platform: &ProductPlatform,
    hardware: &HardwareInventory,
) -> Option<HardwareCompatibility> {
    let floor = match (kind, platform) {
        (BackendKind::Basalt, ProductPlatform::Linux) => basalt_hardware::LINUX_FLOOR,
        (BackendKind::Basalt, ProductPlatform::Windows) => basalt_hardware::WINDOWS_FLOOR,
        _ => return None,
    };
    Some(
        basalt_hardware::check(hardware, floor)
            .map_or_else(BasaltHardwareError::compatibility, |()| {
                HardwareCompatibility::Compatible
            }),
    )
}

fn runtime_notes(
    kind: BackendKind,
    platform: &ProductPlatform,
    requirements: &mut Vec<String>,
    limitations: &mut Vec<String>,
) {
    match (kind, platform) {
        (BackendKind::Vllm, ProductPlatform::Windows) => {
            requirements.push(windows_python::requirement(kind).into());
            limitations.push(notes::VLLM_NOT_RUN_ON_RTX50.into());
        }
        (BackendKind::FreeToken, ProductPlatform::Windows) => {
            requirements.push(windows_python::requirement(kind).into());
        }
        (BackendKind::Vllm | BackendKind::FreeToken, _) => {
            requirements.push(notes::NVIDIA_CUDA13.into());
        }
        (BackendKind::Strata, _) => strata_notes(platform, requirements, limitations),
        (BackendKind::NInfer, ProductPlatform::Windows) => {
            requirements.push(windows_optional::NINFER_REQUIREMENT.into());
            limitations.push(windows_optional::NINFER_MODEL.into());
        }
        (BackendKind::NInfer | BackendKind::Edge0, ProductPlatform::Linux) => {
            if let Some(words) = linux_source::sentences(kind) {
                requirements.extend(words.requirements.iter().map(|line| (*line).into()));
                limitations.extend(words.limitations.iter().map(|line| (*line).into()));
            }
        }
        (BackendKind::NInfer, _) => requirements.push(
            "Official upstream build currently targets selected Linux/NVIDIA combinations.".into(),
        ),
        (BackendKind::PolyStrata, ProductPlatform::Linux) => {
            requirements.push(notes::POLY_LINUX.into())
        }
        (BackendKind::PolyStrata, ProductPlatform::Windows) => {
            requirements.push(windows_optional::POLY_REQUIREMENT.into());
        }
        (BackendKind::PolyStrata, _) => {
            requirements.push("A prepared PolyStrata checkout with its server and `strata-poly` engine, and a Python interpreter for the server.".into());
            limitations.push(notes::POLYSTRATA_INSTALLER.into());
        }
        (BackendKind::Edge0, ProductPlatform::Windows) => {
            requirements.push(notes::EDGE0_REQUIREMENT.into());
            limitations.push(notes::EDGE0_RUNTIME_ONLY.into());
        }
        (BackendKind::Edge0, _) => {
            requirements.push(notes::LINUX_RTX_CUDA13.into());
            limitations.push(notes::EDGE0_INSTALLER.into());
        }
        (BackendKind::Basalt, ProductPlatform::Linux) => {
            requirements.push(notes::BASELINE_LINUX.into());
            limitations.push(notes::BASELINE_BLACKWELL_ONLY.into());
            limitations.push(notes::BASELINE_PYTHON.into());
        }
        (BackendKind::Basalt, ProductPlatform::Windows) => {
            requirements.push(notes::BASELINE_WINDOWS.into());
            limitations.push(notes::BASELINE_BLACKWELL_ONLY.into());
            limitations.push(notes::BASELINE_PYTHON.into());
        }
        _ => {}
    }
}

/// What the support row of Strata says besides the general caveat. On Linux and Windows the product installs
/// Strata's runtime and its engine (`strata` recipe) and nothing else: the model a Strata launch
/// needs is a pack and an MTP folder, which the install does not make. Elsewhere only an existing
/// installation is adopted.
fn strata_notes(
    platform: &ProductPlatform,
    requirements: &mut Vec<String>,
    limitations: &mut Vec<String>,
) {
    let requirement = match platform {
        ProductPlatform::Linux => notes::NVIDIA_STRATA,
        ProductPlatform::Windows => notes::NVIDIA_STRATA_WINDOWS,
        ProductPlatform::Other => {
            limitations.push(notes::STRATA_INSTALLER.into());
            return;
        }
    };
    requirements.push(requirement.into());
    limitations.push(notes::STRATA_RUNTIME_ONLY.into());
}

/// A llama.cpp release file, pinned by its digest.
struct LlamaAsset {
    name: &'static str,
    sha256: &'static str,
    format: ArchiveFormat,
    bytes: u64,
    /// Files besides the server library the unpacked build must hold for it to count as installed.
    required: &'static [&'static str],
}

const WINDOWS_CUDA_DLLS: LlamaAsset = LlamaAsset {
    name: "cudart-llama-bin-win-cuda-13.5-x64.zip",
    sha256: "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba",
    format: ArchiveFormat::Zip,
    bytes: 426_314_199,
    required: &[],
};

const WINDOWS_ROCM: LlamaAsset = LlamaAsset {
    name: "llama-b13677-bin-win-rocm-10.0-x64.zip",
    sha256: "9586c01e08c7e30e14e167f83cd420e1c2c4782d57e73828200183eabbfc1240",
    format: ArchiveFormat::Zip,
    bytes: 456_941_449,
    required: &["ggml-hip.dll"],
};

/// The release the recipe of `variant` on `platform` is pinned to.
pub(crate) fn llama_pin(platform: &ProductPlatform, variant: Variant) -> &'static str {
    match (platform, variant) {
        (ProductPlatform::Linux, Variant::Rocm) => LLAMA_LINUX_ROCM_RELEASE,
        _ => LLAMA_RELEASE,
    }
}

/// The release file for `variant` on `platform`, `None` for a pair that has none.
fn llama_asset(platform: &ProductPlatform, variant: Variant) -> Option<LlamaAsset> {
    let (name, sha256, format, bytes) = match (platform, variant) {
        (ProductPlatform::Linux, Variant::Cpu) => (
            "llama-b13677-bin-ubuntu-x64.tar.gz",
            "8ac481491e31777385bb5d6491593d56b8eec446c9ce6c48bd0b94575fddc9da",
            ArchiveFormat::TarGz,
            24_821_000,
        ),
        (ProductPlatform::Linux, Variant::Vulkan) => (
            "llama-b13677-bin-ubuntu-vulkan-x64.tar.gz",
            "e1342d8a00dd53dd407d21760bde7d89dbb9d855766367c9074578a89f206d0b",
            ArchiveFormat::TarGz,
            29_504_949,
        ),
        (ProductPlatform::Linux, Variant::Cuda12) => (
            "llama-b13677-bin-ubuntu-cuda-12.8-x64.tar.gz",
            "2eaa6ef9f7bd38fd55f2fd7555386cb692a4c94428d1e06c9c3bf51888967092",
            ArchiveFormat::TarGz,
            255_020_670,
        ),
        (ProductPlatform::Linux, Variant::Cuda13) => (
            "llama-b13677-bin-ubuntu-cuda-13.5-x64.tar.gz",
            "d16e7d531a9710940d2921775f73a0d02af94d87e510920b786304fac683b289",
            ArchiveFormat::TarGz,
            239_080_719,
        ),
        (ProductPlatform::Linux, Variant::Rocm) => (
            "llama-b13468-bin-ubuntu-rocm-10.0-x64.tar.gz",
            "edc8af6129f54553980025ff7c65c05a00298c6328b9cc5c8d794b13c5f66dda",
            ArchiveFormat::TarGz,
            135_976_676,
        ),
        (ProductPlatform::Windows, Variant::Cpu) => (
            "llama-b13677-bin-win-cpu-x64.zip",
            "48b3f5df8b5c3e69e063340dc39cb83c2221e5d4af49626605092202c5d663f0",
            ArchiveFormat::Zip,
            27_768_732,
        ),
        (ProductPlatform::Windows, Variant::Vulkan) => (
            "llama-b13677-bin-win-vulkan-x64.zip",
            "ad0749765e5532ad96b1eb20e8d35be9fcfeee3ff289a937b3d949df92ffc0da",
            ArchiveFormat::Zip,
            31_161_336,
        ),
        (ProductPlatform::Windows, Variant::Cuda13) => (
            "llama-b13677-bin-win-cuda-13.5-x64.zip",
            "d058c05af51fd06ec9470d4c29f5067f0b2170093ca62d0ad71981e7e7b2b85e",
            ArchiveFormat::Zip,
            241_025_686,
        ),
        (ProductPlatform::Windows, Variant::Rocm) => return Some(WINDOWS_ROCM),
        _ => return None,
    };
    Some(LlamaAsset {
        name,
        sha256,
        format,
        bytes,
        required: &[],
    })
}

/// The system a llama.cpp plan is made for: the platform, and the architecture of the files.
pub(crate) struct LlamaVenue {
    pub(crate) platform: ProductPlatform,
    pub(crate) architecture: String,
}

/// The release file a llama.cpp plan installs: its name, the digest that pins it, and the size the
/// release states (`None` when it states none). Where the file is served from is not part of it:
/// [`llama_url`] is the one home of that address, so a plan can only ever download from the release
/// it names. The pinned recipe states its own file; the release feed
/// (`engine_facts::feed::llama`) states the build's file from the document one check wrote, which it
/// found under the name [`llama_asset_name`] builds.
pub(crate) struct LlamaFile {
    pub(crate) name: String,
    pub(crate) sha256: String,
    pub(crate) bytes: Option<u64>,
}

impl From<LlamaAsset> for LlamaFile {
    fn from(asset: LlamaAsset) -> Self {
        Self {
            name: asset.name.into(),
            sha256: asset.sha256.into(),
            bytes: Some(asset.bytes),
        }
    }
}

/// The runtime archive the Windows CUDA build in the file `build` of `release` needs from that
/// release: it is named as the build is, without the release.
pub(crate) fn llama_companion_name(
    platform: &ProductPlatform,
    variant: Variant,
    release: &str,
    build: &str,
) -> Option<String> {
    needs_cuda_dlls(platform, variant)
        .then(|| format!("cudart-{}", build.replacen(&format!("{release}-"), "", 1)))
}

fn needs_cuda_dlls(platform: &ProductPlatform, variant: Variant) -> bool {
    *platform == ProductPlatform::Windows && variant == Variant::Cuda13
}

/// Whether this product can install llama.cpp here at all: the platform the recipes write a llama.cpp
/// release for, on the architecture those recipes build for. The release feed's
/// `ReleaseFeed::available` is this question — it is about the product, not about a check that has
/// already answered.
pub(crate) fn llama_installable(platform: &ProductPlatform, architecture: &str) -> bool {
    tested_version(BackendKind::LlamaCpp, platform).is_some() && architecture == RECIPE_ARCH
}

/// The name the release of `variant` on `platform` carries at `release`: the pattern of the pinned
/// recipe with its release in `release`'s place, so that one table holds the naming of every
/// build. `None` for a pair the recipes have no file for.
pub(crate) fn llama_asset_name(
    platform: &ProductPlatform,
    variant: Variant,
    release: &str,
) -> Option<String> {
    let pin = llama_pin(platform, variant);
    llama_asset(platform, variant).map(|asset| asset.name.replace(pin, release))
}

/// Where a release file of llama.cpp is served from: the one home of that address, asked for by the
/// release and the file's name. Nothing builds a llama.cpp download address any other way, so a
/// plan never points at a host the recipes did not choose.
pub(crate) fn llama_url(release: &str, name: &str) -> String {
    format!("https://github.com/ggml-org/llama.cpp/releases/download/{release}/{name}")
}

/// The pinned build of llama.cpp: `variant` at the release this release has tried, by the recipe's
/// own table of files and digests.
fn llama(
    platform: ProductPlatform,
    architecture: String,
    variant: &str,
) -> Result<InstallPlan, RecipeError> {
    let venue = LlamaVenue {
        platform,
        architecture,
    };
    let refused = || RecipeError::UnsupportedVariant {
        variant: variant.to_owned(),
        platform: venue.platform.clone(),
    };
    let Some(chosen) = Variant::from_key(variant) else {
        return Err(refused());
    };
    let Some(pinned) = llama_asset(&venue.platform, chosen) else {
        return Err(refused());
    };
    let companion = needs_cuda_dlls(&venue.platform, chosen).then(|| WINDOWS_CUDA_DLLS.into());
    llama_plan(
        &venue,
        chosen,
        llama_pin(&venue.platform, chosen),
        &pinned.into(),
        companion.as_ref(),
    )
}

/// The install plan for one build of llama.cpp: `variant` of `release`, whose file on this system is
/// `file` — its name, digest and stated size. The pinned recipe calls this with its pin and the
/// digest in the table above; the release feed calls it with the build, the file and the digest one
/// check read from the release, so the download address, the layout, the requirements and the label
/// of a llama.cpp plan have one home. The URL is `llama_url(release, name)`: whatever answer named
/// the file, a plan can only download from the release it names.
///
/// The label is the same shape for every release — `llama.cpp cuda-13.5 (b12400)` — because it is
/// what the registration and the catalog keep, in one language, for as long as the build is
/// installed. That a build this release has not tried is said by the Engines facts
/// (`engine_facts::verification`, which compares the version to the pin) and worded by the window,
/// not baked into a name.
///
/// # Errors
///
/// [`RecipeError::UnsupportedVariant`] for a pair of platform and build with no release file.
pub(crate) fn llama_plan(
    venue: &LlamaVenue,
    variant: Variant,
    release: &str,
    file: &LlamaFile,
    companion: Option<&LlamaFile>,
) -> Result<InstallPlan, RecipeError> {
    let (source, bytes) = llama_source(&venue.platform, variant, release, file, companion)?;
    let key = variant.key();
    let requirements = llama_requirements(&venue.platform, variant);
    Ok(InstallPlan {
        id: "llama-cpp".into(),
        backend: "llama-cpp".into(),
        label: format!("llama.cpp {key} ({release})"),
        version: release.into(),
        platform: venue.platform.clone(),
        architecture: venue.architecture.clone(),
        source,
        validation_args: vec!["--version".into()],
        known_download_bytes: bytes,
        requirements,
        build: Some(BuildChoice {
            kind: variant.kind(),
            why: BuildWhy::Requested,
        }),
        variant: Some(key.to_owned()),
    })
}

fn llama_source(
    platform: &ProductPlatform,
    variant: Variant,
    release: &str,
    file: &LlamaFile,
    companion: Option<&LlamaFile>,
) -> Result<(InstallSource, Option<u64>), RecipeError> {
    let unsupported = || RecipeError::UnsupportedVariant {
        variant: variant.key().to_owned(),
        platform: platform.clone(),
    };
    let asset = llama_asset(platform, variant).ok_or_else(unsupported)?;
    let (executable, server_impl) = if *platform == ProductPlatform::Windows {
        ("llama-server.exe", "llama-server-impl.dll")
    } else {
        ("llama-server", "libllama-server-impl.so")
    };
    let executable = PathBuf::from(executable);
    if let Some(name) = llama_companion_name(platform, variant, release, &file.name) {
        let companion = companion
            .filter(|file| file.name == name)
            .ok_or_else(unsupported)?;
        let bytes = file
            .bytes
            .zip(companion.bytes)
            .and_then(|(a, b)| a.checked_add(b));
        return Ok((
            windows_cuda_source(release, file, companion, executable),
            bytes,
        ));
    }
    Ok((
        InstallSource::Archive {
            url: llama_url(release, &file.name),
            sha256: file.sha256.clone(),
            format: asset.format,
            executable,
            required_files: [server_impl]
                .into_iter()
                .chain(asset.required.iter().copied())
                .map(PathBuf::from)
                .collect(),
            strip_components: usize::from(*platform == ProductPlatform::Linux),
        },
        file.bytes,
    ))
}

/// Both flat ZIPs go into one payload so the DLL loader can resolve the app-local runtime.
fn windows_cuda_source(
    release: &str,
    build: &LlamaFile,
    dlls: &LlamaFile,
    executable: PathBuf,
) -> InstallSource {
    InstallSource::Archives {
        parts: [build, dlls]
            .into_iter()
            .map(|file| ArchivePart {
                url: llama_url(release, &file.name),
                sha256: file.sha256.clone(),
                bytes: file.bytes,
                format: ArchiveFormat::Zip,
                dest: PathBuf::new(),
                strip_components: 0,
                include: Vec::new(),
                exclude: Vec::new(),
            })
            .collect(),
        checks: vec![ValidationCheck {
            label: "llama.cpp".into(),
            program: executable.clone(),
            args: vec!["--version".into()],
        }],
        executable,
        required_files: [
            "llama-server-impl.dll",
            "ggml-cuda.dll",
            "cudart64_13.dll",
            "cublas64_13.dll",
            "cublasLt64_13.dll",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect(),
        system_requirements: Vec::new(),
    }
}

/// What a CUDA build of `major` needs: the driver, and the runtime libraries by the version the build
/// links against (the floor of [`gpu_stack::CUDA_BUILDS`], the one the scan of the PC judges them by).
fn cuda_requirement(driver: u32, major: u32) -> String {
    let version = gpu_stack::CUDA_BUILDS
        .iter()
        .find(|(found, _)| *found == major)
        .map_or_else(
            || major.to_string(),
            |(found, minor)| format!("{found}.{minor}"),
        );
    format!(
        "NVIDIA driver {driver} or newer and the CUDA {version} runtime libraries or newer (libcudart.so.{major}, libcublas.so.{major}) on the PC."
    )
}

/// What a build of llama.cpp needs on the PC besides its own files, as sentences for the plan.
fn llama_requirements(platform: &ProductPlatform, variant: Variant) -> Vec<String> {
    let need = |text: &str| vec![text.to_owned()];
    if needs_cuda_dlls(platform, variant) {
        return need(notes::LLAMA_WINDOWS_CUDA);
    }
    match variant {
        Variant::Rocm if *platform == ProductPlatform::Windows => need(notes::LLAMA_WINDOWS_ROCM),
        Variant::Cpu => need("CPU inference is available; a GPU runtime may improve performance."),
        Variant::Vulkan => {
            need("Vulkan-capable GPU and installed Vulkan loader; check drivers separately.")
        }
        Variant::Cuda12 => vec![cuda_requirement(525, 12)],
        Variant::Cuda13 => vec![cuda_requirement(580, 13)],
        Variant::Rocm => need(
            "AMD GPU supported by ROCm and the ROCm 7 runtime libraries (libamdhip64.so.7, libhipblas.so.3, librocblas.so.5) on the PC.",
        ),
    }
}

/// The plan of a Python engine: its lock, an interpreter, and the program its adapter launches. That
/// program is the first name the adapter declares (`ProgramSpec::names`), below the environment's
/// `bin/`: `vllm` for vLLM, whose adapter runs `vllm serve`, and `python` for FreeToken, whose adapter
/// starts the server with `python -c`.
///
/// The plan is for Linux whatever system asks: its environment has the layout of Linux (`bin/`), its
/// platform and architecture are the ones `find_on` was asked for, and nothing here reads the host.
fn python_backend(
    kind: BackendKind,
    label: &str,
    variant: Option<&str>,
    architecture: String,
) -> Result<InstallPlan, RecipeError> {
    let id = kind.as_str();
    let lock = python_lock::for_engine(id).ok_or(RecipeError::NoLock { engine: id })?;
    let program = adapter(kind).program().names.first().copied().unwrap_or(id);
    let python = python_choice::choose(variant, lock.python)?;
    let version = lock.version;
    Ok(InstallPlan {
        id: id.into(),
        backend: id.into(),
        // The registered label is a name and a version like the other engines' ("llama.cpp cuda
        // (b11960)"): the window takes the version out and shows what is left as the build's name,
        // so a note in brackets would become that name. That the environment is isolated is the
        // plan's requirements, not part of its name.
        label: format!("{label} {version}"),
        version: version.into(),
        platform: ProductPlatform::Linux,
        architecture,
        source: InstallSource::PythonEnvironment {
            python,
            packages: vec![lock.requirement.into()],
            executable: PathBuf::from("bin").join(program),
            lock: lock.reference(),
        },
        validation_args: vec![
            "-c".into(),
            format!(
                "import {name}; print(getattr({name}, '__version__', '{version}'))",
                name = lock.distribution
            ),
        ],
        known_download_bytes: None,
        requirements: python_requirements(lock.python),
        build: None,
        variant: None,
    })
}

/// What a managed Python engine needs besides its own files, as sentences for the plan.
fn python_requirements(python: python_lock::PythonRange) -> Vec<String> {
    vec![
        format!("Python {} must be installed on this PC.", python.words()),
        notes::PYPI_DOWNLOAD.into(),
        notes::OWN_ENVIRONMENT.into(),
    ]
}

/// The file `name` in the folders of `path`, a list as `PATH` writes it, links resolved.
fn find_program_in(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    for root in std::env::split_paths(path) {
        let candidate = root.join(name);
        if candidate.is_file() {
            return candidate.canonicalize().ok().or(Some(candidate));
        }
        #[cfg(windows)]
        {
            let candidate = root.join(format!("{name}.exe"));
            if candidate.is_file() {
                return candidate.canonicalize().ok().or(Some(candidate));
            }
        }
    }
    None
}

/// What each engine reads, by code (`ModelFormat`); the window words them.
/// The formats kind reads, as the support matrix publishes them.
pub(crate) fn support_formats(kind: BackendKind) -> Vec<ModelFormat> {
    formats(kind)
}

fn formats(kind: BackendKind) -> Vec<ModelFormat> {
    match kind {
        BackendKind::FreeToken => vec![
            ModelFormat::FtwDirectory,
            ModelFormat::HfDirectory,
            ModelFormat::Gguf,
        ],
        BackendKind::LlamaCpp => vec![ModelFormat::Gguf],
        BackendKind::Vllm => vec![ModelFormat::HfDirectory],
        BackendKind::NInfer => vec![ModelFormat::NinferArtifact],
        BackendKind::Strata => vec![ModelFormat::GgufPack, ModelFormat::StrataPack],
        BackendKind::PolyStrata => vec![ModelFormat::GgufSingle],
        BackendKind::Edge0 => vec![ModelFormat::Edge0Folder],
        BackendKind::Basalt => vec![ModelFormat::BasaltPack],
    }
}

#[cfg(test)]
mod model_format_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_backend_kind_is_in_the_support_matrix_and_resolves_by_name() {
        let matrix = support_matrix();
        assert_eq!(matrix.len(), BackendKind::ALL.len());
        for kind in BackendKind::ALL {
            assert_eq!(kind.as_str().parse::<BackendKind>().unwrap(), kind);
            let row = matrix
                .iter()
                .find(|row| row.backend == kind.as_str())
                .unwrap_or_else(|| panic!("{} has no support row", kind.as_str()));
            assert!(row.adapter_present, "{}", kind.as_str());
            assert!(!row.model_formats.is_empty(), "{}", kind.as_str());
        }
        assert!("unknown-backend".parse::<BackendKind>().is_err());
    }

    #[test]
    fn every_engine_installs_on_linux_and_the_three_without_a_binary_build_from_source() {
        let matrix = support_matrix_for(&ProductPlatform::Linux);
        assert_eq!(matrix.len(), BackendKind::ALL.len());
        for row in &matrix {
            assert!(
                row.native_supported && row.install_available,
                "{}",
                row.backend
            );
            assert!(!row.locally_qualified, "{}", row.backend);
        }
        let pc = llama_build::TestPc::default();
        let error = find_on(
            ProductPlatform::Linux,
            "x86_64",
            "polystrata",
            None,
            &pc.facts(),
        )
        .unwrap_err();
        assert!(matches!(error, RecipeError::CudaEngine { .. }));
        assert!(!support_matrix_for(&ProductPlatform::Other)[0].install_available);
    }
}

#[cfg(test)]
mod basalt_tests;

#[cfg(test)]
mod build_plan_tests;

#[cfg(test)]
mod recipes_tests;

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod python_plan_tests;

#[cfg(test)]
mod tested_tests;

#[cfg(test)]
mod windows_cuda_policy_tests;

#[cfg(test)]
mod linux_build_policy_tests;

#[cfg(test)]
mod edge0_reader_tests;
