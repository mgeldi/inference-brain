//! Which build of llama.cpp suits this PC. A release of llama.cpp comes in builds for the
//! processor, for Vulkan and for CUDA; installing the processor build on a PC with a graphics
//! card leaves the card unused, and a GPU build whose libraries are missing **starts all the same
//! and runs on the processor only**: the backend library (`libggml-cuda.so`, `libggml-vulkan.so`)
//! is loaded at start-up, and a failure to load it is silent in a release build, so `--version`
//! passes and the card stays idle. So the default is chosen from the facts of the PC, not fixed,
//! and what the install finds afterwards (`product::device_check`) is recorded.
//!
//! Start at [`choose`], a pure function of the platform, the hardware inventory (the cards, their
//! driver and compute capability, as `nvidia-smi` reports them) and the [`GpuStack`] (the libraries
//! that decide whether a GPU build would load). It answers the [`Variant`] to install and the
//! [`BuildWhy`] code the window words. The table, per card on Linux:
//!
//! | The PC | The build | Why |
//! |---|---|---|
//! | no card | CPU | `no_card` |
//! | NVIDIA, driver 580+, a card from Turing (compute capability 7.5) on, the CUDA 13 libraries of 13.5 or newer | CUDA 13.5 | `nvidia_cuda` |
//! | NVIDIA, driver 525+ and the CUDA 12 libraries of 12.8 or newer | CUDA 12.8 | `nvidia_cuda` |
//! | NVIDIA, the CUDA libraries missing; Vulkan loader and driver there | Vulkan | `nvidia_no_cuda` |
//! | NVIDIA, the CUDA runtimes there but older than 12.8 (CUDA 12) or 13.5 (CUDA 13), or stating no version; Vulkan there | Vulkan | `nvidia_old_cuda` |
//! | NVIDIA, a CUDA runtime there but the driver too old; Vulkan there | Vulkan | `nvidia_old_driver` |
//! | NVIDIA, a CUDA runtime there but a card states no driver version; Vulkan there | Vulkan | `nvidia_driver_unknown` |
//! | NVIDIA, only the CUDA 13 libraries and a card before Turing; Vulkan there | Vulkan | `nvidia_old_card` |
//! | AMD or Intel; Vulkan loader and driver there | Vulkan | `card_vulkan` (`amd_vulkan` for AMD on Windows) |
//! | only AMD processor graphics with 4 GiB or more of their own memory (listed as the card, `product::processor_graphics`; offered, untested: no AMD hardware) | Vulkan | `amd_vulkan` |
//! | a card, no Vulkan loader | CPU | `no_vulkan_library` |
//! | a card, the loader but no driver for its maker | CPU | `no_vulkan_driver` |
//!
//! On Windows NVIDIA Turing or newer with an R620 or newer driver takes the CUDA 13.5 build and
//! its companion DLL archive; an older driver gets Vulkan (`nvidia_old_driver`), and a CUDA 13.4
//! build installed before keeps its folder and its reading (`Variant::from_key`). Other cards use
//! Vulkan where its loader ships with the graphics driver; with an AMD card and no NVIDIA one the
//! reason is `amd_vulkan` (offered, untested: no AMD hardware has run it). ROCm is not chosen: its
//! build needs the ROCm runtime and a supported AMD card, neither of which the inventory can state, while Vulkan runs on every
//! AMD card; it stays a variant a caller can name.
//!
//! A card the product cannot use and a missing library both end in the CPU build, with the code
//! that says what is missing, rather than in a refusal: the person gets an engine that works and
//! is told how to get the card used, instead of a setup that stops.

use super::gpu_stack::{CudaRuntime, GpuStack};
use crate::backend_kind::GpuVendor;
use crate::product::engine_recommendation::Machine;
use crate::product::gpu_facts::{ComputeCap, DriverVersion};
use crate::product::types::{BuildKind, BuildWhy, GpuDevice, HardwareInventory, ProductPlatform};

/// The oldest NVIDIA driver each CUDA build runs on: the baseline of the toolkit's minor-version
/// compatibility.
const MIN_DRIVER_CUDA_13: DriverVersion = DriverVersion::new(580, 0);
const MIN_DRIVER_CUDA_12: DriverVersion = DriverVersion::new(525, 0);
/// The driver branch of the toolkit the Windows CUDA 13 build is made with (CUDA 13.5: R620,
/// NVIDIA's "CUDA Toolkit and Corresponding Driver Branch"), where the managed build supplies the
/// runtime. Not the 580 of minor-version compatibility: the build carries machine code for 8.6,
/// 8.9 and 12.0 only and PTX for 7.5, 8.0 and 9.0 (upstream's default architecture list), and PTX
/// of 13.5 is compiled by a driver of its own branch or newer.
const MIN_WINDOWS_DRIVER_CUDA_13: DriverVersion = DriverVersion::new(620, 0);

/// The oldest card the CUDA 13 build has kernels for: Turing. The build carries nothing for a card
/// before 7.5 (machine code or PTX), so an older card loads the library and finds nothing to run.
const MIN_CARD_CUDA_13: ComputeCap = ComputeCap::new(7, 5);

/// A build of the pinned llama.cpp release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    Cpu,
    Vulkan,
    Cuda12,
    Cuda13,
    Rocm,
}

impl Variant {
    /// The name a caller gives (`FindInstallPlan::variant`) and the label shows.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Vulkan => "vulkan",
            Self::Cuda12 => "cuda-12.8",
            Self::Cuda13 => "cuda-13.5",
            Self::Rocm => "rocm-10.0",
        }
    }

    /// The variant a caller named, `None` for a name that is none. A key an earlier pin wrote
    /// ([`FORMER_KEYS`]) names the build it was: the folder of every install made then carries it
    /// (`b11960-cuda-13.4`), and a caller that read it from there asks for the same build.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        [
            Self::Cpu,
            Self::Vulkan,
            Self::Cuda12,
            Self::Cuda13,
            Self::Rocm,
        ]
        .into_iter()
        .find(|variant| variant.key() == key)
        .or_else(|| {
            FORMER_KEYS
                .iter()
                .find(|(former, _)| *former == key)
                .map(|(_, variant)| *variant)
        })
    }

    /// The kind of build, by the word the window reads.
    pub(crate) const fn kind(self) -> BuildKind {
        match self {
            Self::Cpu => BuildKind::Cpu,
            Self::Vulkan => BuildKind::Vulkan,
            Self::Cuda12 | Self::Cuda13 => BuildKind::Cuda,
            Self::Rocm => BuildKind::Rocm,
        }
    }
}

/// The keys earlier pins gave a build whose key has moved since: the CUDA 13 build was `cuda-13.4`
/// up to `b11960` and is `cuda-13.5` from `b12359` on. Only read, never written.
const FORMER_KEYS: [(&str, Variant); 1] = [("cuda-13.4", Variant::Cuda13)];

/// The build to install and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) variant: Variant,
    pub(crate) why: BuildWhy,
}

impl Choice {
    const fn new(variant: Variant, why: BuildWhy) -> Self {
        Self { variant, why }
    }
}

/// What the choice reads about the PC: its hardware inventory and its library stack.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PcFacts<'a> {
    pub(crate) hardware: &'a HardwareInventory,
    pub(crate) stack: &'a GpuStack,
}

/// The build for the PC `facts` describe, on `platform`.
pub(crate) fn choose(platform: &ProductPlatform, facts: &PcFacts<'_>) -> Choice {
    let cards = facts
        .hardware
        .gpu
        .iter()
        .zip(Machine::of(facts.hardware).cards);
    let makers: Vec<GpuVendor> = cards
        .clone()
        .map(|(_, card)| card.vendor)
        .filter(|vendor| *vendor != GpuVendor::Apple)
        .collect();
    if makers.is_empty() {
        return Choice::new(Variant::Cpu, BuildWhy::NoCard);
    }
    let mut nvidia_gap = None;
    if makers.contains(&GpuVendor::Nvidia) {
        let nvidia: Vec<&GpuDevice> = cards
            .filter(|(_, card)| card.vendor == GpuVendor::Nvidia)
            .map(|(device, _)| device)
            .collect();
        let choice = match platform {
            ProductPlatform::Windows => {
                fits(&nvidia, MIN_WINDOWS_DRIVER_CUDA_13, Some(MIN_CARD_CUDA_13))
                    .map(|()| Variant::Cuda13)
            }
            ProductPlatform::Linux => cuda_for(&nvidia, &facts.stack.cuda_runtimes),
            _ => Err(CudaGap::NoRuntime),
        };
        match choice {
            Ok(variant) => return Choice::new(variant, BuildWhy::NvidiaCuda),
            Err(gap) => nvidia_gap = Some(gap),
        }
    }
    vulkan_or_cpu(platform, facts.stack, &makers, nvidia_gap)
}

/// The build the PC may be offered but [`choose`] never picks: ROCm on Windows, when an AMD card
/// is among the cards and the release file is pinned. It is the person's explicit choice and
/// Vulkan stays the default; the answer is one build however many AMD cards there are. It exists
/// only when the build chosen for the PC is the Vulkan one for AMD cards (`AmdVulkan`, which is
/// Windows only), so a PC with an NVIDIA card gets none.
pub(crate) fn opt_in(platform: &ProductPlatform, facts: &PcFacts<'_>) -> Option<Variant> {
    let pinned = super::llama_asset(platform, Variant::Rocm).is_some();
    (choose(platform, facts).why == BuildWhy::AmdVulkan && pinned).then_some(Variant::Rocm)
}

/// Why no CUDA build fits an NVIDIA card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CudaGap {
    /// No CUDA runtime of a build we have is installed whole.
    NoRuntime,
    /// A runtime is there, but older than the build links against, or states no version.
    OldCuda,
    /// A runtime is there, and the driver is older than its build needs.
    OldDriver,
    /// A runtime is there, and a card states no driver version that reads as one: nothing is chosen
    /// on a guess.
    UnknownDriver,
    /// A runtime and a driver that fit are there, and a card is older than the build supports.
    OldCard,
}

/// Whether every NVIDIA card of `cards` meets the floors of one CUDA build.
fn fits(
    cards: &[&GpuDevice],
    driver: DriverVersion,
    card: Option<ComputeCap>,
) -> Result<(), CudaGap> {
    if cards.iter().any(|device| device.driver_version().is_none()) {
        return Err(CudaGap::UnknownDriver);
    }
    let drivers_fit = cards
        .iter()
        .all(|device| device.driver_version().is_some_and(|found| found >= driver));
    if !drivers_fit {
        return Err(CudaGap::OldDriver);
    }
    // A card that states no capability is not judged by one: the driver's floor already stands.
    let cards_fit = card.is_none_or(|floor| {
        cards
            .iter()
            .all(|device| device.compute_cap.is_none_or(|found| found >= floor))
    });
    if cards_fit {
        Ok(())
    } else {
        Err(CudaGap::OldCard)
    }
}

/// The CUDA build whose runtime is installed whole, new enough for the build and with floors every
/// NVIDIA card meets, the newest first.
fn cuda_for(cards: &[&GpuDevice], runtimes: &[(u32, CudaRuntime)]) -> Result<Variant, CudaGap> {
    let mut fits_gap = None;
    let mut any_runtime = false;
    for (variant, (major, driver, card)) in [
        (
            Variant::Cuda13,
            (13, MIN_DRIVER_CUDA_13, Some(MIN_CARD_CUDA_13)),
        ),
        (Variant::Cuda12, (12, MIN_DRIVER_CUDA_12, None)),
    ] {
        let Some(state) = runtimes
            .iter()
            .find(|(found, _)| *found == major)
            .map(|(_, state)| *state)
        else {
            continue;
        };
        any_runtime = true;
        if state != CudaRuntime::Fits {
            continue;
        }
        match fits(cards, driver, card) {
            Ok(()) => return Ok(variant),
            // The first reason stands: the newest runtime the build could load is the one the
            // person would use.
            Err(why) if fits_gap.is_none() => fits_gap = Some(why),
            Err(_) => {}
        }
    }
    Err(match (fits_gap, any_runtime) {
        (Some(gap), _) => gap,
        (None, true) => CudaGap::OldCuda,
        (None, false) => CudaGap::NoRuntime,
    })
}

/// Vulkan when its loader and a driver for one of the `makers` are there, else the CPU build with
/// the code of what is missing. `nvidia_gap` is why CUDA did not fit, when an NVIDIA card is there.
fn vulkan_or_cpu(
    platform: &ProductPlatform,
    stack: &GpuStack,
    makers: &[GpuVendor],
    nvidia_gap: Option<CudaGap>,
) -> Choice {
    if !stack.vulkan_loader {
        return Choice::new(Variant::Cpu, BuildWhy::NoVulkanLibrary);
    }
    if !makers.iter().any(|maker| stack.drives(*maker)) {
        return Choice::new(Variant::Cpu, BuildWhy::NoVulkanDriver);
    }
    let why = match nvidia_gap {
        Some(CudaGap::NoRuntime) => BuildWhy::NvidiaNoCuda,
        Some(CudaGap::OldCuda) => BuildWhy::NvidiaOldCuda,
        Some(CudaGap::OldDriver) => BuildWhy::NvidiaOldDriver,
        Some(CudaGap::UnknownDriver) => BuildWhy::NvidiaDriverUnknown,
        Some(CudaGap::OldCard) => BuildWhy::NvidiaOldCard,
        None if *platform == ProductPlatform::Windows && makers.contains(&GpuVendor::Amd) => {
            BuildWhy::AmdVulkan
        }
        None => BuildWhy::CardVulkan,
    };
    Choice::new(Variant::Vulkan, why)
}

/// A PC of a test: an inventory and a stack it owns, to lend as [`PcFacts`]. The default has no
/// card and no library.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestPc {
    pub(crate) hardware: HardwareInventory,
    pub(crate) stack: GpuStack,
}

#[cfg(test)]
impl TestPc {
    pub(crate) fn facts(&self) -> PcFacts<'_> {
        PcFacts {
            hardware: &self.hardware,
            stack: &self.stack,
        }
    }
}

#[cfg(test)]
mod tests;
