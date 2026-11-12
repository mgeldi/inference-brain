//! When the graphics built into a processor are the PC's card: the rule of WIN-66.
//!
//! A PC with only an AMD processor (Strix Halo, a Ryzen with a 780M) lists no card: the adapter
//! classification leaves its graphics out (`gpu_adapters`), so the llama.cpp build was the
//! processor's and the recommendation judged on the system memory the graphics share. Both were
//! untrue for a PC that gives its graphics tens of GiB.
//!
//! **The rule:** the graphics of a processor count as the PC's card when no other card is listed
//! and the system states at least [`MIN_DISCRETE_MIB`] of their own memory (the same threshold
//! that tells them from a card). Only their *own* memory counts, the share the BIOS assigns; the
//! shared GPU memory of Windows is not modelled, so the PC is credited with less rather than with
//! a start it may not make. Beside any other card they stay left out, as before. The inventory
//! says so (`HardwareInventory::processor_graphics`), because their bandwidth is not the class of
//! their size (`pairs::gpus`). Start at [`settle`], a pure function.
//!
//! Offered, untested (no AMD hardware): that the system reports the BIOS share as the adapter's
//! memory, and that an engine sees it as device memory.

use super::gpu_adapters::MIN_DISCRETE_MIB;
use super::types::GpuDevice;

/// The cards of an inventory, and whether they are the graphics of a processor.
pub(crate) struct Listed {
    pub(crate) gpu: Vec<GpuDevice>,
    pub(crate) processor_graphics: bool,
}

/// `cards` when there are any; else the graphics of a processor in `processor` that state their
/// own memory at [`MIN_DISCRETE_MIB`] or more, flagged as such. Never a mixed list.
pub(crate) fn settle(cards: Vec<GpuDevice>, processor: Vec<GpuDevice>) -> Listed {
    if !cards.is_empty() {
        return Listed {
            gpu: cards,
            processor_graphics: false,
        };
    }
    let gpu: Vec<GpuDevice> = processor
        .into_iter()
        .filter(|device| device.memory_mib.is_some_and(|mib| mib >= MIN_DISCRETE_MIB))
        .collect();
    Listed {
        processor_graphics: !gpu.is_empty(),
        gpu,
    }
}

#[cfg(test)]
mod processor_graphics_tests;
