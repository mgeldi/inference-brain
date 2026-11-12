//! The machine's memory in the `host` component of the published snapshot: the installed size and
//! what stands in use, read from the system once per publish.
//!
//! The daemon knows what one model's process holds (`gpu.model_rss_mib`) and what the machine has
//! installed (`product.hardware.memory_bytes`), and nothing between the two: a bar of the system's
//! memory that says how much of it the whole machine holds has no figure to draw. This module adds
//! that one figure. Start at [`reading`] and [`fill`].
//!
//! The reading is the kernel's own and happens in `platform::machine` (rule 6): one bounded read
//! of meminfo answers both lines. A system that says nothing — a kernel with no
//! such file — answers `None`, and the two keys stay out of the document; a kernel older than the
//! `MemAvailable` line says the installed size and nothing of the use. Nothing is estimated and
//! the use is never a negative: an available figure past the total is zero use.

use crate::platform::machine::{HostMemory, host_memory};
use crate::protocol::host::HostDto;
use crate::units::Mib;

/// The bytes of one meminfo line as the whole MiB the document counts.
const BYTES_PER_MIB: u64 = 1024 * 1024;

/// The figures of one reading, in MiB: the installed size and what stands in use (the two numbers
/// of the `host` component), and the commit still free where the commit limit is fixed
/// (`HostMemory::limiting_commit_bytes`), which only a row's `fit` uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Figures {
    pub(super) total_mib: Option<u64>,
    pub(super) used_mib: Option<u64>,
    pub(super) commit_free_mib: Option<u64>,
}

/// The figures of the `host` component, in MiB. A host the system does not report says none, and
/// a kernel that names no available figure says the installed size alone.
pub(super) fn figures(memory: Option<HostMemory>) -> Figures {
    let Some(memory) = memory else {
        return Figures::default();
    };
    let total = mib(memory.total_bytes);
    let used = memory
        .available_bytes
        .map(|available| mib(memory.total_bytes.saturating_sub(available)));
    Figures {
        total_mib: Some(total.get()),
        used_mib: used.map(Mib::get),
        commit_free_mib: memory.limiting_commit_bytes().map(|bytes| mib(bytes).get()),
    }
}

/// The plane's source of the machine's memory: a function of the moment, in the figures of the
/// document. A run asks the system; a test that pins the bytes a route serves states its own, as it
/// states the system memory a row's `fit` judges against.
pub(super) type Reader = Box<dyn Fn() -> Figures + Send + Sync>;

/// The reading of a run: the system's own, once per publish.
pub(super) fn reader() -> Reader {
    Box::new(reading)
}

/// The system's own figures, read now: what one publish of the snapshot carries.
pub(super) fn reading() -> Figures {
    figures(host_memory())
}

/// Puts the two numbers into the `host` part the CPU's power went into, leaving the power and the
/// source of the meter alone.
pub(super) fn fill(host: &mut HostDto, memory: Figures) {
    host.memory_total_mib = memory.total_mib;
    host.memory_used_mib = memory.used_mib;
}

/// A byte count as whole MiB, rounded down: the same rounding the board's figures use.
fn mib(bytes: u64) -> Mib {
    Mib::from(bytes / BYTES_PER_MIB)
}
