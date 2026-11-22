//! The sentences the support matrix and the install plans say about an engine, in plain English.
//!
//! The window words each of them in its own language (`desktop/ui/src/screens/engines/words.ts`,
//! `noteWords`): it matches the sentence exactly, and a sentence it does not know is shown as it is
//! here. A sentence that changes here changes there too; `recipes_tests::the_notes_are_plain`
//! pins the text.

/// Said of every engine: being installable is not a promise that every model runs on it.
pub(super) const UNTESTED: &str = "Not every model has been tried with this engine on every PC.";

/// What vLLM and FreeToken need of the PC: both wheels are built for CUDA 13.
pub(super) const NVIDIA_CUDA13: &str =
    "Linux on a 64-bit PC and an NVIDIA graphics card with driver 580 or newer.";

pub(super) const LLAMA_WINDOWS_CUDA: &str = "NVIDIA Turing or newer and an R620 or newer driver. Inference Brain installs the CUDA 13.5 runtime DLLs alongside llama.cpp.";

/// What the Windows ROCm build of llama.cpp needs besides its download. The archive holds the HIP
/// runtime DLLs and not rocBLAS or hipBLASLt (listings of the b11960 and b12359 files); which AMD
/// package gives those, and the driver it needs, is not checked.
pub(super) const LLAMA_WINDOWS_ROCM: &str = "Offered, untested (no AMD hardware). The download holds the HIP runtime DLLs of llama.cpp but not the rocBLAS and hipBLASLt libraries, which are looked up on the PATH and come from an AMD install. Which AMD package that is, and which driver version it needs, has not been checked.";

pub(super) const VLLM_WINDOWS_CUDA: &str = "The native Windows vLLM port needs an NVIDIA RTX 20, 30, 40 or 50 series card with driver 595.58 or newer.";
/// What the Windows vLLM port's own notes say of the version the product pins (0.33.0): run on an
/// RTX 3090 only, "Blackwell hardware was not tested" (0.29.0 had an RTX 5090 run by a tester). A
/// pin whose notes name an RTX 50 series run drops the sentence.
pub(super) const VLLM_NOT_RUN_ON_RTX50: &str = "The makers of the Windows vLLM port tested this version on an RTX 3090 only, not on an RTX 50 series card.";
pub(super) const FREETOKEN_WINDOWS_CUDA: &str = "FreeToken on Windows needs an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.88 or newer.";
pub(super) const WINDOWS_PYTHON_BUNDLED: &str =
    "This install includes its own Python and CUDA libraries. The download is several gigabytes.";
pub(super) const POLY_REQUIREMENT: &str =
    "Windows x64 and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.88 or newer.";
/// What PolyStrata's own release notes say of the Windows engine the product pins (0.1.45-poly.8
/// and poly.9 alike): built from the release's source, not run on Windows; the same source was
/// checked on Linux. A pin whose notes say it ran on Windows drops the sentence.
pub(super) const POLY_NOT_RUN_ON_WINDOWS: &str = "PolyStrata’s makers built this version’s Windows engine but did not run it on Windows; they checked the same source on Linux.";
pub(super) const NINFER_REQUIREMENT: &str =
    "Windows 11 x64 and an NVIDIA GeForce RTX 5090 with driver 591.44 or newer.";
pub(super) const NINFER_MODEL: &str =
    "This Windows build requires a version 3 .ninfer model artifact.";
/// The same limit as [`NINFER_MODEL`] for the build made on a Linux PC: the pinned source reads
/// version 3 artifacts too, and no Windows is named.
pub(super) const NINFER_LINUX_MODEL: &str =
    "This build requires a version 3 .ninfer model artifact.";

/// Why Strata is adopted and not installed, on a PC the install does not cover.
pub(super) const STRATA_INSTALLER: &str = "Inference Brain installs Strata on 64-bit Linux and Windows PCs with an NVIDIA graphics card. If Strata is already on this PC, adopt it.";

/// What Strata needs of the PC, in the support matrix.
pub(super) const NVIDIA_STRATA: &str =
    "Linux on a 64-bit PC and an NVIDIA graphics card with driver 575.51 or newer.";
pub(super) const NVIDIA_STRATA_WINDOWS: &str =
    "Windows on a 64-bit PC and an NVIDIA graphics card with driver 576.02 or newer.";

/// What the install of Strata leaves to be done: the model.
pub(super) const STRATA_RUNTIME_ONLY: &str = "Inference Brain installs Strata and its engine, but no model. A model still has to be prepared for Strata before it can run.";

/// What the plan of Strata says about the driver, for the engine that suits a PC with a newer
/// one (CUDA 13) and for the one that suits an older driver or card (CUDA 12).
pub(super) const STRATA_DRIVER_NEWER: &str = "An NVIDIA graphics card with driver 580.65 or newer.";
pub(super) const STRATA_DRIVER_OLDER: &str = "An NVIDIA graphics card with driver 575.51 or newer.";
pub(super) const STRATA_WINDOWS_DRIVER_OLDER: &str =
    "An NVIDIA graphics card with driver 576.02 or newer.";

/// What the plan of Strata says about the system: the engine needs a C++ library of GCC 12, which
/// the install checks before it downloads anything.
pub(super) const STRATA_SYSTEM: &str = "A reasonably recent Linux, such as Ubuntu 22.04 or newer. This is checked before anything is downloaded.";

/// What the plan of Strata says about the disk, by engine (the sizes of the pinned release).
pub(super) const STRATA_DISK_NEWER: &str =
    "About 1.1 GiB of disk space once installed, 1.7 GiB while it installs.";
pub(super) const STRATA_DISK_OLDER: &str =
    "About 1.5 GiB of disk space once installed, 2.2 GiB while it installs.";

/// What the plan of Strata says about what it brings and what it leaves alone.
pub(super) const STRATA_SELF_CONTAINED: &str = "Strata brings its own Python. No compiler, CUDA toolkit or administrator rights are needed, and no model is downloaded or started.";

/// What Edge0 needs of a Windows PC: the release's engine is built for these cards (CUDA 13.5,
/// architectures 7.5, 8.6, 8.9 and 12.0), and its cuBLAS needs a CUDA 13 driver.
pub(super) const EDGE0_REQUIREMENT: &str =
    "Windows x64 and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.88 or newer.";

/// What the install of Edge0 leaves to be done: the model.
pub(super) const EDGE0_RUNTIME_ONLY: &str = "Inference Brain installs edge0-infer and its edge0-strata engine with the cuBLAS libraries, but no model. The Edge0 model folder is a separate download of about 98 GB.";

/// What Edge0 and PolyStrata need of a Linux PC: their makers publish no Linux binary, so the engine
/// is built here (`LINUX_BUILD_TOOLS`) for the PC's own card, with the CUDA 13 toolkit.
pub(super) const LINUX_RTX_CUDA13: &str = "Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer.";
/// What NInfer needs of a Linux PC: its source is compiled for the RTX 5090 (`sm_120a`) only.
pub(super) const NINFER_LINUX_REQUIREMENT: &str =
    "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.";
/// What a PC must have installed for Edge0 and PolyStrata to be built on it; the install judges these
/// before it downloads anything and installs none of them.
pub(super) const LINUX_BUILD_TOOLS: &str = "The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++ compiler must be installed on this PC. Inference Brain installs none of them.";
/// What a PC must have installed for NInfer to be built on it.
pub(super) const NINFER_LINUX_TOOLS: &str = "The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config and the development packages of FFmpeg, hwloc, liburing and libcurl must be installed on this PC. Inference Brain installs none of them.";
/// What building an engine on this PC costs and leaves behind.
pub(super) const LINUX_BUILT_HERE: &str = "Inference Brain downloads the engine’s source and builds it on this PC. That takes several minutes and keeps every processor core busy. The engine then uses the CUDA libraries of that toolkit, so the toolkit has to stay installed.";
/// What the install of Edge0 on Linux leaves to be done: the model.
pub(super) const EDGE0_LINUX_RUNTIME_ONLY: &str = "Inference Brain builds edge0-infer and its edge0-strata engine, but installs no model. The Edge0 model folder is a separate download of about 98 GB.";

/// Why Edge0 is adopted and not installed on a system that is neither Linux nor Windows.
pub(super) const EDGE0_INSTALLER: &str = "Edge0 publishes no Linux binaries. Build edge0-infer and edge0-strata from the source as its documentation describes, then adopt the edge0-infer program.";

/// Why PolyStrata is adopted and not installed.
pub(super) const POLYSTRATA_INSTALLER: &str = "PolyStrata’s own installer also downloads and starts a model, so Inference Brain does not run it. If PolyStrata is already on this PC, adopt it.";

/// What a Python engine’s plan says about the package index: where the bytes come from.
pub(super) const PYPI_DOWNLOAD: &str = "The install downloads the engine and the NVIDIA libraries it needs from the Python package index (PyPI). That is several gigabytes.";

/// What a Python engine’s plan says about where the engine lives.
pub(super) const OWN_ENVIRONMENT: &str = "The engine gets its own Python environment in Inference Brain’s data folder; your own Python stays as it is.";

/// The one card Basalt runs on, said as a limit: the release archives hold one architecture.
pub(super) const BASELINE_BLACKWELL_ONLY: &str = "Basalt runs on an NVIDIA Blackwell card (compute capability 12.0) only, and says so when it is started on anything else.";

/// What Basalt needs of a Linux PC: the one card architecture its release archives are built for
/// (`docs/platforms.md`: "Linux x64 and Windows x64, NVIDIA Blackwell (sm_120)") and the driver
/// floor of the CUDA 13.0.2 build ("whose Linux minimum is 580.95.05"). The CUDA 13 runtime
/// libraries the archive does not hold come with the install, out of NVIDIA's own wheels, as the
/// DLLs do on Windows.
pub(super) const BASELINE_LINUX: &str = "Linux on a 64-bit PC and an NVIDIA Blackwell card (compute capability 12.0) with driver 580.95.05 or newer. Inference Brain installs the CUDA 13.5 runtime libraries alongside Basalt.";

/// What Basalt needs of a Windows PC: the same card, and a driver of the R580 branch ("NVIDIA
/// publishes no Windows minimum since 13.0, so use a current driver there"). The DLLs come with the
/// install, app-local, as they do for llama.cpp's CUDA build.
pub(super) const BASELINE_WINDOWS: &str = "Windows on a 64-bit PC and an NVIDIA Blackwell card (compute capability 12.0) with an R580 or newer driver. Inference Brain installs the CUDA 13.5 runtime DLLs alongside Basalt.";

/// What Basalt's plan brings, and what it leaves alone: the Python its server runs under comes from
/// a pinned archive, and no model is touched.
pub(super) const BASELINE_PYTHON: &str = "The install brings the Python that Basalt’s server runs under. No CUDA toolkit, compiler or administrator rights are needed, and no model is downloaded or started.";
