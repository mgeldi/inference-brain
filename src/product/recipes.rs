//! Pinned, platform-scoped installation recipes. Availability means a recipe exists;
//! it does not imply that a backend/model combination has been runtime-qualified.
//! The tuning recipes — a public model, a build, the measured knob values and their provenance —
//! are the `tuning` sub-module, next to the install recipes below and sharing nothing with them.
//!
//! llama.cpp comes in builds (processor, Vulkan, CUDA); which one `find` installs when the caller
//! names none is decided from the facts of the PC by `llama_build::choose`, over the hardware
//! inventory and what `gpu_stack` finds of the PC's libraries. The release's Linux and Windows
//! files, with their digests, are `llama_asset` below.
use super::types::{
    ArchiveFormat, ArchivePart, BuildChoice, BuildWhy, InstallPlan, InstallSource, ModelFormat,
    ProductPlatform, ValidationCheck,
};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use std::path::PathBuf;

mod edge0;
mod error;
mod gpu_stack;
mod ld_cache;
mod llama_build;
mod notes;
mod python_choice;
pub(crate) mod python_lock;
mod python_lock_data;
mod strata;
mod strata_variant;
pub mod tuning;
mod windows_optional;
pub(crate) mod windows_python;

pub use error::RecipeError;
pub(crate) use gpu_stack::{CudaRuntime, GpuStack};
#[cfg(test)]
pub(crate) use llama_build::TestPc;
pub(crate) use llama_build::{Choice, PcFacts, Variant, choose, opt_in};
pub use strata_variant::{StrataVariant, VariantRefusal, strata_variant};
pub use tuning::TuningError;
pub(crate) use windows_optional::windows_ninfer_card;

const LLAMA_RELEASE: &str = "b11960";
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
        BackendKind::NInfer => Err(RecipeError::NInferHasNoRelease),
        BackendKind::PolyStrata if platform == ProductPlatform::Windows => {
            windows_optional::polystrata(facts)
        }
        BackendKind::Strata if platform == ProductPlatform::Linux => strata::plan(facts),
        BackendKind::Strata if platform == ProductPlatform::Windows => strata::windows_plan(facts),
        BackendKind::Edge0 if platform == ProductPlatform::Windows => edge0::windows_plan(facts),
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
        (BackendKind::Strata, ProductPlatform::Linux | ProductPlatform::Windows) => {
            Some(strata::VERSION)
        }
        (BackendKind::PolyStrata, ProductPlatform::Windows) => Some(windows_optional::POLY_VERSION),
        (BackendKind::NInfer, ProductPlatform::Windows) => Some(windows_optional::NINFER_VERSION),
        (BackendKind::Edge0, ProductPlatform::Windows) => Some(edge0::VERSION),
        (BackendKind::Vllm, ProductPlatform::Linux) => python_lock::pinned_version("vllm"),
        (BackendKind::Vllm | BackendKind::FreeToken, ProductPlatform::Windows) => {
            windows_python::lock_for(kind.as_str()).map(|lock| lock.version)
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
    let platform = platform.clone();
    BackendKind::ALL
        .into_iter()
        .map(|kind| {
            let adapter_present = true;
            let native_supported =
                matches!(platform, ProductPlatform::Linux | ProductPlatform::Windows);
            let install_available = platform == ProductPlatform::Windows
                || (platform == ProductPlatform::Linux
                    && !matches!(
                        kind,
                        BackendKind::PolyStrata | BackendKind::NInfer | BackendKind::Edge0
                    ));
            let mut requirements = Vec::new();
            let mut limitations = vec![notes::UNTESTED.into()];
            runtime_notes(kind, &platform, &mut requirements, &mut limitations);
            super::types::BackendSupport {
                backend: kind.as_str().into(),
                platform: platform.clone(),
                adapter_present,
                native_supported,
                install_available,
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
        (BackendKind::NInfer, _) => requirements.push(
            "Official upstream build currently targets selected Linux/NVIDIA combinations.".into(),
        ),
        (BackendKind::PolyStrata, ProductPlatform::Windows) => {
            requirements.push(windows_optional::POLY_REQUIREMENT.into());
            limitations.push(notes::POLY_NOT_RUN_ON_WINDOWS.into());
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
            requirements.push(notes::EDGE0_LINUX_REQUIREMENT.into());
            limitations.push(notes::EDGE0_INSTALLER.into());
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
    name: "cudart-llama-bin-win-cuda-13.4-x64.zip",
    sha256: "738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668",
    format: ArchiveFormat::Zip,
    bytes: 423_535_356,
    required: &[],
};

const WINDOWS_ROCM: LlamaAsset = LlamaAsset {
    name: "llama-b11960-bin-win-rocm-10.0-x64.zip",
    sha256: "7036a6008ea4b83229f5db5b0624f5c880a0c49c57aa38d904d0419ce74783b4",
    format: ArchiveFormat::Zip,
    bytes: 264_908_778,
    required: &["ggml-hip.dll"],
};

/// The release file for `variant` on `platform`, `None` for a pair that has none.
fn llama_asset(platform: &ProductPlatform, variant: Variant) -> Option<LlamaAsset> {
    let (name, sha256, format, bytes) = match (platform, variant) {
        (ProductPlatform::Linux, Variant::Cpu) => (
            "llama-b11960-bin-ubuntu-x64.tar.gz",
            "31cc3a6bc638ac6c48dc4b1b74888f1eaadf3d14227c1e5f67daf9a49541d97a",
            ArchiveFormat::TarGz,
            22_686_210,
        ),
        (ProductPlatform::Linux, Variant::Vulkan) => (
            "llama-b11960-bin-ubuntu-vulkan-x64.tar.gz",
            "164199e978304bb32a8a6c24b8efa015528ddf286821596eab676c90b375feac",
            ArchiveFormat::TarGz,
            35_474_467,
        ),
        (ProductPlatform::Linux, Variant::Cuda12) => (
            "llama-b11960-bin-ubuntu-cuda-12.8-x64.tar.gz",
            "64d57beb9abb637c177c6afb313760a0c0782224cac71e74869eed5b8f9a1ea4",
            ArchiveFormat::TarGz,
            182_524_002,
        ),
        (ProductPlatform::Linux, Variant::Cuda13) => (
            "llama-b11960-bin-ubuntu-cuda-13.4-x64.tar.gz",
            "0cf758b28483593a5a15e0d2c9b686c40840d1f8be9b5bb2417f04a053113907",
            ArchiveFormat::TarGz,
            163_957_335,
        ),
        (ProductPlatform::Linux, Variant::Rocm) => (
            "llama-b11960-bin-ubuntu-rocm-10.0-x64.tar.gz",
            "63546b0175840c75b261bcb55e75cce49852c6d632eee352edbfa62c3bf120e3",
            ArchiveFormat::TarGz,
            251_572_351,
        ),
        (ProductPlatform::Windows, Variant::Cpu) => (
            "llama-b11960-bin-win-cpu-x64.zip",
            "73f962f82850d244db47eaacb9d913637027b82399124324298576d58c5f4287",
            ArchiveFormat::Zip,
            24_407_745,
        ),
        (ProductPlatform::Windows, Variant::Vulkan) => (
            "llama-b11960-bin-win-vulkan-x64.zip",
            "bac6914b5e83523eb008c6789eaa12669f93fbc196c3b9e8237b6672323b33e9",
            ArchiveFormat::Zip,
            37_345_851,
        ),
        (ProductPlatform::Windows, Variant::Cuda13) => (
            "llama-b11960-bin-win-cuda-13.4-x64.zip",
            "31c75ea62b80f0816c855ea783ef68757bc2d48028edaa57d904e4982bddea4a",
            ArchiveFormat::Zip,
            164_986_387,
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

/// The runtime archive a Windows CUDA build needs from the same release.
pub(crate) fn llama_companion_name(
    platform: &ProductPlatform,
    variant: Variant,
) -> Option<&'static str> {
    (*platform == ProductPlatform::Windows && variant == Variant::Cuda13)
        .then_some(WINDOWS_CUDA_DLLS.name)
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
    llama_asset(platform, variant).map(|asset| asset.name.replace(LLAMA_RELEASE, release))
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
    let companion = llama_companion_name(&venue.platform, chosen).map(|_| WINDOWS_CUDA_DLLS.into());
    llama_plan(
        &venue,
        chosen,
        LLAMA_RELEASE,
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
/// The label is the same shape for every release — `llama.cpp cuda-13.4 (b12100)` — because it is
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
    if let Some(name) = llama_companion_name(platform, variant) {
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
    if llama_companion_name(platform, variant).is_some() {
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
    vec![match kind {
        BackendKind::LlamaCpp => ModelFormat::Gguf,
        BackendKind::Vllm => ModelFormat::HfDirectory,
        BackendKind::NInfer => ModelFormat::NinferArtifact,
        BackendKind::FreeToken => ModelFormat::FtwDirectory,
        BackendKind::Strata => ModelFormat::GgufPack,
        BackendKind::PolyStrata => ModelFormat::GgufSingle,
        BackendKind::Edge0 => ModelFormat::Edge0Folder,
    }]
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
    fn polystrata_is_adopt_only_on_linux() {
        let row = support_matrix_for(&ProductPlatform::Linux)
            .into_iter()
            .find(|row| row.backend == "polystrata")
            .unwrap();
        assert!(row.adapter_present);
        assert!(!row.install_available);
        assert!(!row.locally_qualified);
        assert!(row.limitations.iter().any(|text| text.contains("adopt it")));
        let error = find_on(
            ProductPlatform::Linux,
            "x86_64",
            "polystrata",
            None,
            &llama_build::TestPc::default().facts(),
        )
        .unwrap_err();
        assert!(matches!(error, RecipeError::NoInstaller { .. }));
    }
}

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
