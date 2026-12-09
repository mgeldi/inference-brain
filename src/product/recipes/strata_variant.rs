//! Which of Strata's two engine builds a PC takes: the choice is the product's own pure function of
//! the NVIDIA driver and the card's compute capability (D3 of the install-route analysis), made
//! without a network round trip, so a table of cards tests it.
//!
//! Strata ships its engine twice, and each package lists the code it holds (the release feed's
//! `archs`): `cuda13` needs a driver of 580.65 or newer and holds machine code (`sm_XY`) for
//! 7.5, 8.6, 8.9 and 12.0 plus PTX (`compute_120`); `cuda12` needs 575.51 or newer and holds
//! machine code for 6.0, 6.1, 7.0, 7.5, 8.0, 8.6, 8.9 and 12.0 plus PTX (`compute_89`). A package runs
//! on a card by the two rules of CUDA that Strata's own `arch_covers` applies
//! (`strata_control/engine_component.py:799-817`): machine code runs on a card of the same major
//! version and an equal or newer minor version (`sm_86` runs on 8.7 and 8.9, not on 8.0), and PTX
//! runs on any card of its own capability or newer. Among the packages that fit, Strata's
//! `select_engine` takes the one that needs the newer driver (`strata_control/feed.py:434-452`),
//! which is `cuda13`; this function does the same. So a card takes `cuda13` when it is one that
//! package covers and the driver is 580.65 or newer, else `cuda12` when the driver is 575.51 or
//! newer, which covers every capability from 6.0 (through its PTX from 8.9 up), else it is refused
//! with the reason: a driver below 575.51 (checked before the capability is needed, so an old
//! driver that cannot report a capability is told to update) or a card below 6.0. A figure that
//! could not be read is a refusal as well; it is never guessed.
//!
//! The archs and floors are the pins of the engine release the recipe installs (v0.2.29, Qwen engine
//! 0.1.73 on Linux and 0.1.73 on Windows), so a new release changes the two lists below and the table of the tests, nothing
//! else. `strata update` is the fallback for a card this function refuses.

use crate::product::{ComputeCap, DriverVersion};
use std::fmt;

/// One entry of a package's `archs`.
#[derive(Clone, Copy)]
enum Arch {
    /// `sm_XY`: machine code, which runs on the same major version and an equal or newer minor.
    Machine(ComputeCap),
    /// `compute_XY`: PTX, which any card of that capability or newer can compile.
    Ptx(ComputeCap),
}

impl Arch {
    /// Whether this code runs on a card of capability `cap` (`arch_covers` of Strata, for one card).
    fn covers(self, cap: ComputeCap) -> bool {
        match self {
            Self::Machine(code) => code.major == cap.major && cap.minor >= code.minor,
            Self::Ptx(code) => cap >= code,
        }
    }
}

/// The `archs` of the `cuda13` package: `sm_75, sm_86, sm_89, sm_120, compute_120`.
const CUDA13_ARCHS: [Arch; 5] = [
    Arch::Machine(ComputeCap::new(7, 5)),
    Arch::Machine(ComputeCap::new(8, 6)),
    Arch::Machine(ComputeCap::new(8, 9)),
    Arch::Machine(ComputeCap::new(12, 0)),
    Arch::Ptx(ComputeCap::new(12, 0)),
];

/// The `archs` of the `cuda12` package: `sm_60, sm_61, sm_70, sm_75, sm_80, sm_86, sm_89,
/// sm_120, compute_89`.
const CUDA12_ARCHS: [Arch; 9] = [
    Arch::Machine(ComputeCap::new(6, 0)),
    Arch::Machine(ComputeCap::new(6, 1)),
    Arch::Machine(ComputeCap::new(7, 0)),
    Arch::Machine(ComputeCap::new(7, 5)),
    Arch::Machine(ComputeCap::new(8, 0)),
    Arch::Machine(ComputeCap::new(8, 6)),
    Arch::Machine(ComputeCap::new(8, 9)),
    Arch::Machine(ComputeCap::new(12, 0)),
    Arch::Ptx(ComputeCap::new(8, 9)),
];

/// The build of Strata's engine a PC runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StrataVariant {
    /// The CUDA 13 package: driver 580.65 or newer, cards from 7.5 up that it holds code for.
    Cuda13,
    /// The CUDA 12 package: driver 575.51 or newer, every card from 6.0 up.
    Cuda12,
}

impl StrataVariant {
    /// The variants in the order a PC is offered them: the one that needs the newer driver first,
    /// as `select_engine` takes it among the packages that fit.
    const PREFERRED: [Self; 2] = [Self::Cuda13, Self::Cuda12];

    /// The word the release's package names carry (`strata-engine-…-cuda-cuda13`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cuda13 => "cuda13",
            Self::Cuda12 => "cuda12",
        }
    }

    /// The oldest driver this build runs on.
    pub const fn driver_floor(self) -> DriverVersion {
        match self {
            Self::Cuda13 => DriverVersion::new(580, 65),
            Self::Cuda12 => DriverVersion::new(575, 51),
        }
    }

    /// The build a name states: `cuda12` or `cuda13`, the words the packages of a release
    /// carry. `None` for any other name.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "cuda12" => Some(Self::Cuda12),
            "cuda13" => Some(Self::Cuda13),
            _ => None,
        }
    }

    /// The oldest driver any build runs on: the floor of the build with the lower one.
    pub const fn oldest_driver() -> DriverVersion {
        Self::Cuda12.driver_floor()
    }

    /// Whether the build holds code a card of capability `cap` runs.
    pub fn supports(self, cap: ComputeCap) -> bool {
        let archs: &[Arch] = match self {
            Self::Cuda13 => &CUDA13_ARCHS,
            Self::Cuda12 => &CUDA12_ARCHS,
        };
        archs.iter().any(|arch| arch.covers(cap))
    }
}

impl fmt::Display for StrataVariant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why no build of Strata's engine can be chosen for a card.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VariantRefusal {
    /// There is no driver version to compare with the floors.
    #[error(
        "the NVIDIA driver version could not be read, so no Strata engine can be chosen for this card"
    )]
    DriverUnknown,
    /// The driver is new enough, but the card's capability is not stated.
    #[error(
        "the card's compute capability could not be read, so no Strata engine can be chosen for this card"
    )]
    CapabilityUnknown,
    /// The driver is below the oldest floor of any engine (an old driver does not report the
    /// capability either, so this is what such a PC is told).
    #[error(
        "NVIDIA driver {found} is older than {floor}, the oldest driver a Strata engine runs on; update the driver to {floor} or newer"
    )]
    DriverTooOld {
        found: DriverVersion,
        floor: DriverVersion,
    },
    /// No engine is built for the card, whatever the driver.
    #[error(
        "a card with compute capability {cap} is older than any Strata engine is built for (compute capability 6.0 or newer)"
    )]
    CardUnsupported { cap: ComputeCap },
}

/// The build of Strata's engine for a card of capability `compute_cap` on `driver`, or why there is
/// none. `None` for either figure means it could not be read and is refused, not guessed.
///
/// A driver below the oldest floor is refused before the capability is looked at, so a driver too
/// old to report one is told to update; a card no package covers is refused as such even then,
/// because a newer driver would not help it.
pub fn strata_variant(
    driver: Option<DriverVersion>,
    compute_cap: Option<ComputeCap>,
) -> Result<StrataVariant, VariantRefusal> {
    variant_with_floor(driver, compute_cap, StrataVariant::oldest_driver())
}

pub(super) fn variant_with_floor(
    driver: Option<DriverVersion>,
    compute_cap: Option<ComputeCap>,
    cuda12_floor: DriverVersion,
) -> Result<StrataVariant, VariantRefusal> {
    let driver = driver.ok_or(VariantRefusal::DriverUnknown)?;
    if let Some(cap) = compute_cap
        && !StrataVariant::PREFERRED
            .iter()
            .any(|variant| variant.supports(cap))
    {
        return Err(VariantRefusal::CardUnsupported { cap });
    }
    let oldest = cuda12_floor;
    if driver < oldest {
        return Err(VariantRefusal::DriverTooOld {
            found: driver,
            floor: oldest,
        });
    }
    let cap = compute_cap.ok_or(VariantRefusal::CapabilityUnknown)?;
    // With the lists above a driver at the oldest floor and a card from 6.0 up always meet
    // `Cuda12`, so the refusal below is not reached; it stands so that a release that changes the
    // lists cannot make this function guess.
    StrataVariant::PREFERRED
        .into_iter()
        .find(|variant| {
            let floor = match variant {
                StrataVariant::Cuda12 => cuda12_floor,
                StrataVariant::Cuda13 => variant.driver_floor(),
            };
            variant.supports(cap) && driver >= floor
        })
        .ok_or(VariantRefusal::DriverTooOld {
            found: driver,
            floor: oldest,
        })
}

#[cfg(test)]
mod tests;
