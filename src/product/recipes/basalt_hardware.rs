//! The Basalt release's GPU and driver check, shared by the install plan and the Engines screen.

use super::windows_optional::nvidia_cards;
use crate::backend_kind::BackendKind;
use crate::product::{DriverVersion, GpuDevice, HardwareCompatibility, HardwareInventory};

pub(super) const LINUX_FLOOR: DriverVersion = DriverVersion::new(580, 95);
pub(super) const WINDOWS_FLOOR: DriverVersion = DriverVersion::new(580, 0);

/// If several cards refuse, a matching GPU with an old driver gives a more specific answer
/// than an incompatible GPU. An unreadable card leaves open the possibility of a working one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum BasaltHardwareError {
    #[error("Basalt requires an NVIDIA GPU with compute capability 12.0 (Blackwell).")]
    IncompatibleGpu,
    #[error("Basalt needs NVIDIA driver {floor} or newer. The detected driver is {found}.")]
    DriverTooOld {
        found: DriverVersion,
        floor: DriverVersion,
    },
    #[error(
        "The GPU inventory could not confirm the NVIDIA compute capability and driver Basalt requires."
    )]
    Unknown,
}

impl BasaltHardwareError {
    pub(super) fn compatibility(self) -> HardwareCompatibility {
        match self {
            Self::IncompatibleGpu => HardwareCompatibility::IncompatibleGpu,
            Self::DriverTooOld { .. } => HardwareCompatibility::DriverTooOld,
            Self::Unknown => HardwareCompatibility::Unknown,
        }
    }

    pub(super) fn fault_code(self) -> &'static str {
        match self {
            Self::IncompatibleGpu => "basalt_gpu_incompatible",
            Self::DriverTooOld { .. } => "basalt_driver_old",
            Self::Unknown => "basalt_gpu_unknown",
        }
    }
}

/// A card must satisfy both requirements itself. An empty inventory gives no evidence about
/// the architecture. A second, compatible card wins regardless of discovery order.
pub(super) fn check(
    hardware: &HardwareInventory,
    floor: DriverVersion,
) -> Result<(), BasaltHardwareError> {
    let cards = nvidia_cards(hardware);
    if cards.is_empty() {
        return Err(BasaltHardwareError::Unknown);
    }
    let mut reason = BasaltHardwareError::IncompatibleGpu;
    for gpu in cards {
        match check_card(gpu, floor) {
            Ok(()) => return Ok(()),
            Err(error) => reason = reason.max(error),
        }
    }
    Err(reason)
}

fn check_card(gpu: &GpuDevice, floor: DriverVersion) -> Result<(), BasaltHardwareError> {
    let cap = gpu.compute_cap.ok_or(BasaltHardwareError::Unknown)?;
    if Some((cap.major, cap.minor)) != BackendKind::Basalt.card_architecture() {
        return Err(BasaltHardwareError::IncompatibleGpu);
    }
    let found = gpu.driver_version().ok_or(BasaltHardwareError::Unknown)?;
    if found < floor {
        return Err(BasaltHardwareError::DriverTooOld { found, floor });
    }
    Ok(())
}
