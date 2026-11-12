//! The AMD cards among the display adapters a host lists, by name, hardware id and memory.
//!
//! `nvidia-smi` names NVIDIA's cards and `gpu_sysfs` reads a Linux tree of files; a host that lists
//! its adapters as text (`platform::machine::display_adapters`) is read here, as a pure function
//! over that list: nothing is read or started, so a test hands the adapters of its own. A maker's
//! rule is one function over the same input.
//!
//! **The graphics built into a processor are not cards here**, as in `gpu_sysfs`, and are known by
//! two signs, either of which is enough: the name ends in "Graphics" (a processor's graphics are
//! named so, a card is not), or the dedicated memory is stated and below [`MIN_DISCRETE_BYTES`].
//! An adapter whose memory is not stated and whose name is not so ended is kept. [`amd_cards`]
//! leaves them out; [`amd_processor_graphics`] hands them over separately, for
//! `product::processor_graphics` to decide whether they are the PC's only card.

use super::gpu_sysfs::AMD;
use super::types::GpuDevice;
use crate::platform::machine::DisplayAdapter;

/// The dedicated memory below which an adapter is the graphics of a processor, whatever its name:
/// a discrete card of today holds more, and driver versions rename the integrated ones.
const MIN_DISCRETE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// MiB, for the memory the inventory states.
const MIB: u64 = 1_048_576;
/// [`MIN_DISCRETE_BYTES`] in MiB: the one threshold, also of the graphics of a processor that
/// count as a card (`product::processor_graphics`).
pub(super) const MIN_DISCRETE_MIB: u64 = MIN_DISCRETE_BYTES / MIB;
/// The word the name of the graphics built into a processor ends in, in lower case.
const INTEGRATED_SUFFIX: &str = "graphics";
/// The maker's word every AMD name begins with.
const MAKER: &str = "AMD";

/// The discrete AMD cards among `adapters`, in their order: one card per adapter whose hardware id
/// names AMD's vendor (`VEN_1002`, any case) and that is not the graphics of a processor.
pub(crate) fn amd_cards(adapters: &[DisplayAdapter]) -> Vec<GpuDevice> {
    adapters
        .iter()
        .filter(|adapter| is_amd(adapter) && !is_integrated(adapter))
        .map(card)
        .collect()
}

/// The AMD adapters that are the graphics of a processor, in their order, as the inventory would
/// list them: not cards yet (see the module header), and no judgement of their memory.
pub(crate) fn amd_processor_graphics(adapters: &[DisplayAdapter]) -> Vec<GpuDevice> {
    adapters
        .iter()
        .filter(|adapter| is_amd(adapter) && is_integrated(adapter))
        .map(card)
        .collect()
}

/// Whether the hardware id names AMD's PCI vendor.
fn is_amd(adapter: &DisplayAdapter) -> bool {
    adapter
        .hardware_id
        .to_ascii_lowercase()
        .contains(&format!("ven_{AMD:04x}"))
}

/// Whether the adapter is the graphics built into a processor, by either sign.
fn is_integrated(adapter: &DisplayAdapter) -> bool {
    let name = adapter.name.trim().to_ascii_lowercase();
    name.ends_with(INTEGRATED_SUFFIX)
        || adapter
            .memory_bytes
            .is_some_and(|bytes| bytes < MIN_DISCRETE_BYTES)
}

/// The inventory's card for `adapter`: the maker's word before a name that lacks it, no driver
/// text and no compute capability, which the system's list does not state.
fn card(adapter: &DisplayAdapter) -> GpuDevice {
    let name = adapter.name.trim();
    let has_maker = name
        .get(..MAKER.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(MAKER));
    GpuDevice {
        name: if has_maker {
            name.to_owned()
        } else {
            format!("{MAKER} {name}")
        },
        memory_mib: adapter.memory_bytes.map(|bytes| bytes / MIB),
        driver: None,
        compute_cap: None,
    }
}

#[cfg(test)]
mod gpu_adapters_tests;
