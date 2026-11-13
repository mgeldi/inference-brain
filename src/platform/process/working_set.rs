//! The system memory a backend's processes hold on Windows: the sum of the **working sets** of the
//! processes in the Job the backend was started in (every process it started is in it), else of the
//! backend's own process (WIN-295).
//!
//! The working set counts the pages of the model file an engine maps (llama.cpp's mmap) while they
//! are in RAM, as Task Manager and Resource Monitor count them for the process: the figure is what
//! the person sees there. Linux leaves the page cache out (`platform::machine::resident`); on
//! Windows the mapped pages a process touches are its own working set, and leaving them out would
//! show a llama.cpp model as holding a few GiB less than the system lost to it.
//!
//! Start at [`family_working_set_mib`]. Windows only; the arithmetic ([`total_mib`]) is pure.

use super::windows::{open_process, with_job};
use crate::platform::windows::OwnedHandle;
use crate::units::{Mib, Pid};
use windows_sys::Win32::System::JobObjects::{
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;

/// The most process ids one reading of a Job lists. A backend starts a handful of workers; a Job
/// with more than this is not read as a list, and the backend's own process stands in.
const JOB_LIST_LIMIT: usize = 1024;
/// The bytes of one MiB.
const BYTES_PER_MIB: u64 = 1024 * 1024;

/// The working sets of `root`'s Job, summed, in MiB; `root` alone when this process holds no Job
/// for it or its list cannot be read; `None` when not one process could be read (it is gone).
pub(crate) fn family_working_set_mib(root: Pid) -> Option<Mib> {
    let members = with_job(root, job_members)
        .flatten()
        .unwrap_or_else(|| vec![root]);
    total_mib(members.into_iter().map(working_set_bytes))
}

/// The sum of the readable figures in MiB (rounded down); `None` when none was readable.
pub(crate) fn total_mib(figures: impl IntoIterator<Item = Option<u64>>) -> Option<Mib> {
    let mut total = 0u64;
    let mut seen = false;
    for bytes in figures.into_iter().flatten() {
        total = total.saturating_add(bytes);
        seen = true;
    }
    seen.then(|| Mib::from(total / BYTES_PER_MIB))
}

/// The working set of `pid` in bytes; `None` when it cannot be opened or read.
pub(crate) fn working_set_bytes(pid: Pid) -> Option<u64> {
    let process = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    // SAFETY: `PROCESS_MEMORY_COUNTERS` is a C struct of integers, valid when all zero.
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    let size = crate::units::size_of_u32::<PROCESS_MEMORY_COUNTERS>();
    counters.cb = size;
    // SAFETY: `process` is an open handle with the limited query right the call needs, and
    // `counters` is a live struct of the `size` bytes the call is told it may write.
    let read = unsafe { K32GetProcessMemoryInfo(process.as_raw(), &mut counters, size) };
    (read != 0).then(|| u64::try_from(counters.WorkingSetSize).unwrap_or(u64::MAX))
}

/// The ids of the processes in `job` now; `None` when the list cannot be read.
fn job_members(job: &OwnedHandle) -> Option<Vec<Pid>> {
    let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
    let words = header
        .div_ceil(size_of::<usize>())
        .saturating_add(JOB_LIST_LIMIT);
    let mut buffer = vec![0usize; words];
    let bytes = crate::units::saturating_u32_from_usize(words.saturating_mul(size_of::<usize>()));
    // SAFETY: `job` is an open Job handle, and `buffer` is a live allocation of `bytes` bytes,
    // aligned for the list (a header of two `u32` and `usize` ids), which the call may write.
    let read = unsafe {
        QueryInformationJobObject(
            job.as_raw(),
            JobObjectBasicProcessIdList,
            buffer.as_mut_ptr().cast(),
            bytes,
            std::ptr::null_mut(),
        )
    };
    if read == 0 {
        return None;
    }
    // SAFETY: the call succeeded, so the buffer starts with a written list header.
    let listed = unsafe {
        (*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()).NumberOfProcessIdsInList
    };
    let first = header / size_of::<usize>();
    let count = usize::try_from(listed).unwrap_or(0).min(JOB_LIST_LIMIT);
    Some(
        buffer[first..first.saturating_add(count)]
            .iter()
            .filter_map(|&id| u32::try_from(id).ok().map(Pid::from))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readable_figures_are_summed_and_none_readable_is_unknown() {
        let mib = 1024 * 1024;
        assert_eq!(
            total_mib([Some(3 * mib), None, Some(mib + 5)]),
            Some(Mib::from(4))
        );
        assert_eq!(total_mib([None, None]), None);
        assert_eq!(total_mib([Some(0)]), Some(Mib::from(0)));
        assert_eq!(total_mib(std::iter::empty()), None);
        assert_eq!(
            total_mib([Some(u64::MAX), Some(1)]),
            Some(Mib::from(u64::MAX / mib))
        );
    }

    #[test]
    fn this_process_has_a_working_set() {
        let own = Pid::from(std::process::id());
        assert!(working_set_bytes(own).is_some_and(|bytes| bytes > 0));
        // No Job of this process's table holds the test: the process itself stands in.
        assert!(family_working_set_mib(own).is_some());
    }

    #[test]
    fn a_spawned_family_is_read_from_its_job() {
        let mut command = std::process::Command::new("cmd.exe");
        command
            .args(["/d", "/c", "ping -n 30 127.0.0.1 >nul"])
            .stdout(std::process::Stdio::null());
        let mut child = crate::platform::process::spawn_owned(&mut command).unwrap();
        let root = child.id();
        let members = with_job(root, job_members).flatten().unwrap();
        assert!(members.contains(&root), "{members:?}");
        let alone = working_set_bytes(root).unwrap();
        let family = family_working_set_mib(root).unwrap();
        assert!(family.get() >= alone / BYTES_PER_MIB, "{family} vs {alone}");
        child.kill_and_reap();
    }
}
