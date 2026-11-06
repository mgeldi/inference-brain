//! Which of the processes on the card belong to an app that borrowed it. A GPU lease names one
//! process, the coordinator of the borrower, but what holds device memory is usually its children:
//! an engine behind a launcher, a speech process beside it. The board attributes each listed
//! process to the lease holder when it **is** the holder's process or one of its descendants, so a
//! client can book the whole bundle as the loan instead of as "other apps".
//!
//! The attribution is the parent chain and nothing else: a process is walked up through the
//! parents the system names ([`ParentOf`]) for at most [`MAX_HOPS`] hops, and the first lease
//! holder's PID on the way is its owner. A chain that cannot be read, that ends at `init`, that is
//! longer than the bound or that loops attributes the process to nobody; a name, however alike, is
//! never a reason. The model's own processes (`is_model`) are left out: they are the daemon's.
//!
//! The seam is [`ParentOf`], so that a test writes a process tree and no test reads the process
//! table of the machine. Holders whose process is gone or is not the one that took the lease
//! (`gpu_lease::holder_alive`) own nothing: the PID may be someone else's by now.

use crate::protocol::gpu::GpuDto;
use crate::units::Pid;

#[cfg(test)]
mod tests;

/// The most parents the walk looks up: a borrower's bundle is a handful of levels deep, and a chain
/// longer than this is no launcher.
const MAX_HOPS: usize = 32;

/// An app that borrowed the card: the name it gave and the process the lease was taken under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeaseOwner {
    pub(crate) holder: String,
    pub(crate) pid: Pid,
    /// The start time of `pid` when the lease was taken, to tell a reused PID from the holder.
    pub(crate) start_time: Option<u64>,
}

/// Where a process's parent comes from.
pub(crate) trait ParentOf {
    /// The process that started `pid`, `None` when it cannot be said.
    fn parent_of(&self, pid: Pid) -> Option<Pid>;
}

/// The machine's own process table (`platform::process::parent`).
pub(crate) struct HostProcesses;

impl ParentOf for HostProcesses {
    fn parent_of(&self, pid: Pid) -> Option<Pid> {
        crate::platform::process::parent(pid)
    }
}

/// The name of the lease holder `pid` belongs to: its own process, or the nearest ancestor that is
/// a holder's. `None` for a process that belongs to no holder, and for one whose chain of parents
/// cannot be followed to the end.
pub(crate) fn holder_of<'a>(
    pid: Pid,
    owners: &'a [LeaseOwner],
    table: &impl ParentOf,
) -> Option<&'a str> {
    let mut current = pid;
    for _ in 0..=MAX_HOPS {
        if let Some(owner) = owners.iter().find(|owner| owner.pid == current) {
            return Some(&owner.holder);
        }
        let parent = table.parent_of(current)?;
        // PID 1 (and the kernel's 0) parents everything that lost its parent: it says nothing of
        // who started the process.
        if parent.get() <= 1 || parent == current {
            return None;
        }
        current = parent;
    }
    None
}

/// Marks every process of the board's list with the holder it belongs to (`lease_holder`). A board
/// without a process list (a sample that is not NVML's) is left as it is.
pub(crate) fn attribute(gpu: &mut GpuDto, owners: &[LeaseOwner], table: &impl ParentOf) {
    if owners.is_empty() {
        return;
    }
    let Some(processes) = gpu.processes_mut() else {
        return;
    };
    for process in processes.iter_mut().filter(|process| !process.is_model) {
        process.lease_holder = holder_of(process.pid, owners, table).map(str::to_owned);
    }
}

/// [`attribute`] over the machine's own process table, for the holders that are still the
/// processes that took their lease.
pub(crate) fn mark_borrowers(gpu: &mut GpuDto, owners: &[LeaseOwner]) {
    let live: Vec<LeaseOwner> = owners
        .iter()
        .filter(|owner| crate::gpu_lease::holder_alive(owner.pid, owner.start_time))
        .cloned()
        .collect();
    attribute(gpu, &live, &HostProcesses);
}
