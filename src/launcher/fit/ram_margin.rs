//! The safety reserve of system memory: the one figure every judgement of a launch against the
//! host's RAM keeps free, so that the model list, the model page, the setup assistant and the
//! Hugging Face choice say one thing about a machine.
//!
//! The reserve is [`RESERVE_MIN_MIB`] (the 4 GiB headroom Strata's own resident copy keeps, and the
//! least the recommendation keeps for the programs the host runs) or one [`RESERVE_DIVISOR`]th of
//! the host's memory (5 %), whichever is more. It is what the system keeps for everything that is
//! not the model: the desktop, the browser and the rest of the machine, and the out-of-memory guard
//! of a distribution that closes programs once less than a few percent of the memory is
//! available (earlyoom: 6 %). A launch whose estimate leaves less than that is not judged as
//! fitting.
//!
//! Three readers apply it to what they know:
//!
//! - the Pack rule ([`pack`](super::pack)) against the host's **total** memory, the one thing the
//!   daemon reads of RAM: a launch whose system-memory part and locked memory exceed the total less
//!   the reserve does not fit;
//! - the model page against **what the programs running now leave**: the figure the page's own RAM
//!   bar draws. The reserve is served beside the memory facts of the preview
//!   (`desktop::preview::RamFacts::reserve_mib`) so the window only compares and holds no number;
//! - the recommendation (`pairs::judge`) and the Hugging Face fit (`product::service::hf`) against
//!   the total, each keeping at least this reserve (the recommendation a quarter of the memory).
//!
//! Start at [`reserve_mib`]. Pure and platform-neutral: no read of the host.

/// The least system memory keeps for everything else, MiB: the 4 GiB headroom of Strata's
/// `--resident-experts` (`STRATA_RESIDENT_HEADROOM_GIB`), also the floor of the recommendation.
pub(crate) const RESERVE_MIN_MIB: u64 = 4_096;
/// System memory keeps this fraction of itself (1 in `RESERVE_DIVISOR`: 5 %) when that is more than
/// [`RESERVE_MIN_MIB`].
pub(crate) const RESERVE_DIVISOR: u64 = 20;

const BYTES_PER_MIB: u64 = 1_048_576;

/// What a host of `ram_total_mib` of system memory keeps free of any model, MiB.
pub(crate) fn reserve_mib(ram_total_mib: u64) -> u64 {
    RESERVE_MIN_MIB.max(ram_total_mib / RESERVE_DIVISOR)
}

/// [`reserve_mib`] for a host of `ram_total_bytes`, in bytes.
pub(crate) fn reserve_bytes(ram_total_bytes: u64) -> u64 {
    reserve_mib(ram_total_bytes / BYTES_PER_MIB).saturating_mul(BYTES_PER_MIB)
}
