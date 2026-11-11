//! Where a llama.cpp build the product installed runs on this PC: on the card, or on the processor
//! although a card is there, and then why and what would put it on the card. The Engines screen
//! and the wizard word it ("Runs on the processor here", "Switch to the CUDA build").
//!
//! A GPU build of llama.cpp starts whether or not it can use the card (see `product::device_check`),
//! so there are two readings, and the stronger wins:
//!
//! - **what the install found**: the check kept beside the build (`--list-devices`, asked once after
//!   the install, never while a model served). It says the build lists a device or none;
//! - **what the files are**: a folder with no GPU backend library in it (`libggml-cuda.so`,
//!   `libggml-vulkan.so`, `libggml-hip.so`, the `ggml-*.dll` of Windows) is the processor build, and
//!   needs no check to say so. An unchecked Windows Vulkan build can still offer CUDA when the PC
//!   qualifies, with no claim about where the Vulkan build ran.
//!
//! When the build runs on the processor and the PC has a card, [`decide`] says why and asks
//! `recipes::choose` what the PC would get now: a GPU build that is not the installed one is the
//! **switch** on offer (an installed CPU build and a card that Vulkan or CUDA can drive now; a CUDA
//! build that did not load and a PC where Vulkan works). A switch that is the installed build again
//! is no offer. When the build the PC offers is a revision the registration kept (the person rolled
//! back from it), the offer is to **go back** to it (`BuildSwitch::kept`, the ordinary roll back):
//! installing it again is refused while its folder is registered. A kept revision that a roll back
//! does not reach (an older one) is no offer at all. [`decide`] is a pure function; [`of`] reads the
//! folder.
//!
//! Only a build the product installed is read: an adopted one is the owner's, and nothing here
//! installs over it.

use crate::backend_kind::GpuVendor;
use crate::product::device_check::{self, DeviceCheck};
use crate::product::engine_recommendation::Machine;
use crate::product::recipes::{Choice, CudaRuntime, GpuStack, PcFacts, Variant, choose, opt_in};
use crate::product::types::{
    BuildKind, BuildWhy, HardwareInventory, ProductPlatform, RuntimeRevision,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Where the build runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputeOn {
    /// It lists a device that is a card.
    Gpu,
    /// It lists none, or it has no GPU backend at all.
    Processor,
    /// The installed build has no saved device check.
    Unknown,
}

/// Why a build that could use the card does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessorWhy {
    /// It is the processor build.
    CpuBuild,
    /// The CUDA libraries it loads are not on this PC.
    MissingCudaLibraries,
    /// CUDA libraries are on this PC, but none of a version the build loads: older than the build
    /// links against, or a file that states no version.
    OldCudaLibraries,
    /// The CUDA libraries of the build's own major are on this PC but older than it loads, and the
    /// CUDA build of the other major fits the libraries that are there: the switch to it is the
    /// build that uses the card.
    OldCudaLibrariesOtherMajorFits,
    /// The Vulkan library (`libvulkan.so.1`) is not on this PC.
    MissingVulkanLoader,
    /// Vulkan is there and has no driver for the card.
    MissingVulkanDriver,
    /// Its GPU backend did not load, and nothing found says why.
    BackendNotLoaded,
    /// The Windows ROCm build found no device: its pinned ROCm 10.0 libraries may not match the AMD
    /// driver, or ROCm on Windows may not support the card.
    RocmNotLoaded,
}

/// The build to switch to: what the PC gets now, which is not the installed one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSwitch {
    /// The kind of build, by the word the window reads.
    pub kind: BuildKind,
    /// The name `FindInstallPlan` takes for it (`cuda-13.4`).
    pub variant: String,
    /// The build is the revision the registration kept: going back to it is the roll back, not an
    /// install.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

/// Where a build runs, and when that is not on the card although there is one, why and the way to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildCompute {
    pub on: ComputeOn,
    /// Why the card is not used; absent when it is used, and for a PC with no card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<ProcessorWhy>,
    /// The build that would use the card, when this PC can run one now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<BuildSwitch>,
    /// A build the person may choose besides the one on offer, never installed unasked (ROCm for
    /// an AMD card on Windows, which stays on Vulkan unless chosen); absent when there is none,
    /// and when that build is the installed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<BuildSwitch>,
}

/// What a build is, from its folder: the kind from the backend libraries in it, and the exact build
/// when the folder's name carries it (`b11960-cuda-13.4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Installed {
    pub(super) kind: BuildKind,
    pub(super) variant: Option<Variant>,
}

/// The backend libraries a release carries, and the kind each makes the build.
const BACKEND_LIBRARIES: [(&str, BuildKind); 6] = [
    ("libggml-cuda.so", BuildKind::Cuda),
    ("ggml-cuda.dll", BuildKind::Cuda),
    ("libggml-vulkan.so", BuildKind::Vulkan),
    ("ggml-vulkan.dll", BuildKind::Vulkan),
    ("libggml-hip.so", BuildKind::Rocm),
    ("ggml-hip.dll", BuildKind::Rocm),
];

/// What the folder of a build holds.
pub(super) fn installed(folder: &Path) -> Installed {
    let kind = BACKEND_LIBRARIES
        .iter()
        .find(|(name, _)| folder.join(name).is_file())
        .map_or(BuildKind::Cpu, |(_, kind)| *kind);
    let variant = folder
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once('-'))
        .and_then(|(_, key)| Variant::from_key(key))
        .filter(|variant| variant.kind() == kind);
    Installed { kind, variant }
}

/// Where the build in `folder` runs on the PC described by `hardware` and `stack`; `None` when
/// nothing is known (a GPU build that was never checked).
pub(super) fn of(
    folder: &Path,
    platform: &ProductPlatform,
    hardware: &HardwareInventory,
    stack: &GpuStack,
    previous: &[RuntimeRevision],
) -> Option<BuildCompute> {
    decide(
        installed(folder),
        device_check::read(folder).as_ref(),
        platform,
        &PcFacts { hardware, stack },
        &kept(previous),
    )
}

/// The build of each revision the registration kept, oldest first, as a roll back meets them: the
/// newest is the one it restores. A revision whose program is gone cannot be restored and reads as
/// no build; so does one whose folder says none.
fn kept(previous: &[RuntimeRevision]) -> Vec<Option<Variant>> {
    previous
        .iter()
        .map(|revision| {
            let folder = revision.runtime_dir.as_deref()?;
            revision
                .program
                .is_file()
                .then(|| installed(folder).variant)
                .flatten()
        })
        .collect()
}

/// The reading, from what the folder holds, what the install found and the PC.
pub(super) fn decide(
    installed: Installed,
    check: Option<&DeviceCheck>,
    platform: &ProductPlatform,
    facts: &PcFacts<'_>,
    kept: &[Option<Variant>],
) -> Option<BuildCompute> {
    let chosen = choose(platform, facts);
    let optional = opt_in(platform, facts)
        .filter(|_| installed.kind != BuildKind::Rocm)
        .and_then(|offer| switch_to(offer, kept));
    let windows_cuda = *platform == ProductPlatform::Windows
        && installed.kind == BuildKind::Vulkan
        && chosen.variant == Variant::Cuda13;
    let on = match (check, installed.kind) {
        (Some(check), _) if check.gpu => ComputeOn::Gpu,
        (Some(_), _) | (None, BuildKind::Cpu) => ComputeOn::Processor,
        (None, _) if windows_cuda => ComputeOn::Unknown,
        (None, _) => return None,
    };
    if on != ComputeOn::Processor || chosen.why == BuildWhy::NoCard {
        return Some(BuildCompute {
            on,
            why: None,
            switch: windows_cuda
                .then(|| switch_to(chosen.variant, kept))
                .flatten(),
            optional,
        });
    }
    let better = chosen.variant.kind() != BuildKind::Cpu
        && installed
            .variant
            .map_or(installed.kind != chosen.variant.kind(), |own| {
                own != chosen.variant
            });
    Some(BuildCompute {
        on,
        why: Some(why(installed, chosen, facts, platform)),
        switch: better.then(|| switch_to(chosen.variant, kept)).flatten(),
        optional,
    })
}

/// The offer of `wanted`: an install, or the roll back when the newest kept revision is that build;
/// none when an older kept revision is, because a roll back does not reach it and an install of its
/// folder is refused.
fn switch_to(wanted: Variant, kept: &[Option<Variant>]) -> Option<BuildSwitch> {
    let offer = |kept: bool| BuildSwitch {
        kind: wanted.kind(),
        variant: wanted.key().to_owned(),
        kept,
    };
    match kept.iter().rposition(|revision| *revision == Some(wanted)) {
        None => Some(offer(false)),
        Some(at) if at + 1 == kept.len() => Some(offer(true)),
        Some(_) => None,
    }
}

/// Why a build leaves the card idle on this PC. `installed` is the build that is read, and
/// `chosen` is what the PC would get now.
fn why(
    installed: Installed,
    chosen: Choice,
    facts: &PcFacts<'_>,
    platform: &ProductPlatform,
) -> ProcessorWhy {
    let stack = facts.stack;
    match installed.kind {
        BuildKind::Cpu => match chosen.why {
            BuildWhy::NoVulkanLibrary => ProcessorWhy::MissingVulkanLoader,
            BuildWhy::NoVulkanDriver => ProcessorWhy::MissingVulkanDriver,
            _ => ProcessorWhy::CpuBuild,
        },
        BuildKind::Cuda if *platform == ProductPlatform::Windows => ProcessorWhy::BackendNotLoaded,
        BuildKind::Cuda if stack.cuda_runtimes.is_empty() => ProcessorWhy::MissingCudaLibraries,
        BuildKind::Cuda => cuda_why(installed.variant, chosen.variant, stack),
        BuildKind::Vulkan if !stack.vulkan_loader => ProcessorWhy::MissingVulkanLoader,
        BuildKind::Vulkan if !has_driver(facts) => ProcessorWhy::MissingVulkanDriver,
        BuildKind::Rocm if *platform == ProductPlatform::Windows => ProcessorWhy::RocmNotLoaded,
        BuildKind::Vulkan | BuildKind::Rocm => ProcessorWhy::BackendNotLoaded,
    }
}

/// The reading of an installed CUDA build that does not run on the card. A named build is judged
/// by the runtime of its own major, not by any major: the libraries it loads are the ones of that
/// major, so "the other major's libraries fit" is its own reason, with the other build as the way.
fn cuda_why(variant: Option<Variant>, chosen: Variant, stack: &GpuStack) -> ProcessorWhy {
    let own = own_cuda_major(variant);
    let own_fits = own.map_or(
        stack
            .cuda_runtimes
            .iter()
            .any(|(_, state)| *state == CudaRuntime::Fits),
        |major| {
            stack
                .cuda_runtimes
                .iter()
                .any(|(found, state)| *found == major && *state == CudaRuntime::Fits)
        },
    );
    if own_fits {
        // The libraries it loads are there and new enough: nothing else says why it does not run.
        return ProcessorWhy::BackendNotLoaded;
    }
    let own_is_there =
        own.is_some_and(|major| stack.cuda_runtimes.iter().any(|(found, _)| *found == major));
    if own_is_there && other_cuda_variant(own).is_some_and(|other| other == chosen) {
        // Its own major's libraries are the old ones, and the PC's own CUDA build is the other
        // major's: the switch to it is the build that uses the card.
        return ProcessorWhy::OldCudaLibrariesOtherMajorFits;
    }
    // The libraries are there, of its major or another's; none is the one it loads:
    // not "not installed".
    ProcessorWhy::OldCudaLibraries
}

/// The CUDA major a named build links against, if it names one.
fn own_cuda_major(variant: Option<Variant>) -> Option<u32> {
    match variant {
        Some(Variant::Cuda12) => Some(12),
        Some(Variant::Cuda13) => Some(13),
        _ => None,
    }
}

/// The build of the other CUDA major, so the reading can stand beside the switch to it.
fn other_cuda_variant(own: Option<u32>) -> Option<Variant> {
    match own {
        Some(12) => Some(Variant::Cuda13),
        Some(13) => Some(Variant::Cuda12),
        _ => None,
    }
}

/// Whether Vulkan has a driver for some maker of a card of this PC.
fn has_driver(facts: &PcFacts<'_>) -> bool {
    Machine::of(facts.hardware)
        .cards
        .iter()
        .any(|card| card.vendor != GpuVendor::Apple && facts.stack.drives(card.vendor))
}

#[cfg(test)]
mod tests;
