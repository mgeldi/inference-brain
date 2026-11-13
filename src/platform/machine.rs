//! Facts about the machine and its kernel: the boot id, the
//! host's memory, what a backend's processes hold in RAM and how much of the model's files they
//! have mapped (`resident`), the sysfs root, the DRM root with the database of PCI names beside
//! it, and what the host-performance hold reads from `sysfs`. No module outside `platform` names a
//! `/proc`, `/sys` or `/dev` path (`docs/development/style.md`, rule 6); it calls the function here
//! that knows where the fact lives on each system.
//!
//! A fact the system does not report is `None` or a constant that stands for it (the boot id on
//! Windows).

use crate::units::{Mib, Pid};
#[cfg(unix)]
// The bounded read of a meminfo file: `Read::take`, which the trait names.
use std::io::Read;
use std::{io, path::Path, path::PathBuf};

/// `want` cryptographically strong random bytes, from the operating system's own source:
/// `getrandom(2)` on Linux (the kernel's pool, no file, no blocking), `BCryptGenRandom` with the
/// system-preferred generator on Windows. The gateway's bearer token is the one product secret generated here; no other
/// module asks. An OS that has no such source answers an error and the token is not made.
#[cfg(unix)]
pub(crate) fn random_bytes(want: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0u8; want];
    let mut filled = 0;
    while filled < want {
        let rest = &mut bytes[filled..];
        // SAFETY: `rest` is one initialised allocation of `rest.len()` bytes, alive for the
        // call; the kernel writes only within it.
        let read = unsafe { libc::getrandom(rest.as_mut_ptr().cast(), rest.len(), 0) };
        if read < 0 {
            return Err(io::Error::last_os_error());
        }
        let read = usize::try_from(read).unwrap_or(0);
        if read == 0 {
            return Err(io::Error::other("getrandom answered no bytes"));
        }
        filled += read;
    }
    Ok(bytes)
}

/// The Windows half of [`random_bytes`]: one call to the system-preferred generator.
#[cfg(windows)]
pub(crate) fn random_bytes(want: usize) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut bytes = vec![0u8; want];
    let length = u32::try_from(want).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many random bytes asked for",
        )
    })?;
    // SAFETY: `bytes` is one initialised allocation of `length` bytes, alive for the call; with
    // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` the algorithm handle is null by contract.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            length,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!(
            "BCryptGenRandom failed: {status:#x}"
        )));
    }
    Ok(bytes)
}

/// The boot the machine is in. A process birth time counts from boot, so a record of one is only
/// comparable within the same boot id.
#[cfg(unix)]
pub(crate) fn boot_id() -> io::Result<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
}

/// Windows birth times are absolute FILETIMEs, valid across boots: one constant boot.
#[cfg(windows)]
pub(crate) fn boot_id() -> io::Result<String> {
    Ok("windows-absolute-filetime-v1".into())
}

/// The host's memory in bytes; `None` where the system does not say.
#[cfg(unix)]
pub(crate) fn memory_total() -> Option<u64> {
    meminfo_bytes(&std::fs::read_to_string("/proc/meminfo").ok()?, "MemTotal")
}

#[cfg(windows)]
pub(crate) fn memory_total() -> Option<u64> {
    host_memory().map(|memory| memory.total_bytes)
}

/// One display adapter as the system lists it: the name of its driver, the hardware id that names
/// its PCI vendor (`PCI\VEN_1002&DEV_744C...`) and its dedicated memory where the system states it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplayAdapter {
    pub(crate) name: String,
    pub(crate) hardware_id: String,
    pub(crate) memory_bytes: Option<u64>,
}

/// The display adapters this system lists, in its order; none where this build reads none
/// (everywhere but Windows).
#[cfg(windows)]
pub(crate) fn display_adapters() -> Vec<DisplayAdapter> {
    super::windows::display::adapters()
}

#[cfg(not(windows))]
pub(crate) fn display_adapters() -> Vec<DisplayAdapter> {
    Vec::new()
}

/// The processor's own name as the system states it (`AMD Ryzen 7 9800X3D 8-Core Processor`);
/// `None` where the system names none this build reads (Windows, a CPU whose `cpuinfo` has no
/// `model name`). Never a guess: the window shows the thread count alone then.
#[cfg(unix)]
pub(crate) fn cpu_name() -> Option<String> {
    cpuinfo_model_name(&std::fs::read_to_string("/proc/cpuinfo").ok()?)
}

#[cfg(windows)]
pub(crate) fn cpu_name() -> Option<String> {
    None
}

/// This machine's host name, the name other devices of the home network reach it by:
/// `gethostname(2)` on Unix, the DNS host name (`GetComputerNameExW`) on Windows. `None` when the
/// system reports none.
#[cfg(unix)]
pub(crate) fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: `buffer` is a live local of the length passed; the call writes at most that many
    // bytes into it.
    let code = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if code != 0 {
        return None;
    }
    let end = buffer.iter().position(|byte| *byte == 0)?;
    let name = String::from_utf8_lossy(&buffer[..end]).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

#[cfg(windows)]
pub(crate) fn host_name() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNameDnsHostname, GetComputerNameExW,
    };
    let mut buffer = [0u16; 256];
    let mut size = crate::units::saturating_u32_from_usize(buffer.len());
    // SAFETY: `buffer` is a live local whose length in UTF-16 units `size` states; on success the
    // call writes the name and sets `size` to its length without the terminating NUL.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &mut size) };
    if ok == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(buffer.get(..usize::try_from(size).ok()?)?)
        .trim()
        .to_owned();
    (!name.is_empty()).then_some(name)
}

/// The first `model name` of a `cpuinfo` text, its spaces collapsed; `None` for none or an empty one.
/// Windows has no `cpuinfo`: there the parser exists for its tests only.
#[cfg(any(unix, test))]
fn cpuinfo_model_name(cpuinfo: &str) -> Option<String> {
    let value = cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "model name").then_some(value)
    })?;
    let name = value.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(name)
}

/// The memory this process can still use in bytes: what the host has available, held to a
/// cgroup v2 hard limit when one applies; `None` where the system does not say.
#[cfg(unix)]
pub(crate) fn memory_available() -> Option<u64> {
    let physical = meminfo_bytes(
        &std::fs::read_to_string("/proc/meminfo").ok()?,
        "MemAvailable",
    )?;
    let membership = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let directory = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?;
    let root = Path::new("/sys/fs/cgroup").join(directory.trim_start_matches('/'));
    match (
        std::fs::read_to_string(root.join("memory.max")),
        std::fs::read_to_string(root.join("memory.current")),
    ) {
        (Ok(limit), Ok(current)) if limit.trim() != "max" => Some(
            physical.min(
                limit
                    .trim()
                    .parse::<u64>()
                    .ok()?
                    .saturating_sub(current.trim().parse::<u64>().ok()?),
            ),
        ),
        _ => Some(physical),
    }
}

#[cfg(windows)]
pub(crate) fn memory_available() -> Option<u64> {
    host_memory()?.available_bytes
}

/// The most of one meminfo file a read takes. The file is a few dozen lines of the kernel's own
/// counters — well under this on a host of any size — and the bound is what stops a reader of a
/// file that never ends (a special file standing in for it, a filesystem that answers endlessly).
#[cfg(unix)]
const MEMINFO_BOUND: u64 = 64 * 1024;

/// The physical memory visible to the operating system and what it counts as available, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HostMemory {
    /// Physical memory visible to the OS.
    pub(crate) total_bytes: u64,
    /// Physical memory available now. Older Linux kernels may report only the total.
    pub(crate) available_bytes: Option<u64>,
    /// Commit charge still available (Windows `ullAvailPageFile`); `None` elsewhere.
    pub(crate) commit_available_bytes: Option<u64>,
    /// What the page files make of the commit limit (`platform::pagefile`); `Unknown` where the
    /// setting cannot be read and on other systems.
    pub(crate) commit_limit: crate::platform::pagefile::CommitLimit,
}

impl HostMemory {
    /// The commit a launch can have where that is a limit it can run into: the free commit with a
    /// fixed limit, plus what custom page files may still grow by. A page file Windows manages
    /// grows when the charge reaches it (measured: 6 to 20 GiB while the largest Strata model
    /// started, the system stayed usable), and a setting that cannot be read says nothing, so
    /// neither answers a figure a caution could be drawn from.
    pub(crate) fn limiting_commit_bytes(&self) -> Option<u64> {
        self.commit_limit.limiting(self.commit_available_bytes?)
    }
}

/// The host's memory, from the file the kernel keeps it in; `None` where the system names none.
#[cfg(unix)]
pub(crate) fn host_memory() -> Option<HostMemory> {
    host_memory_at(Path::new("/proc/meminfo"))
}

/// The physical memory Windows reports for this machine.
#[cfg(windows)]
pub(crate) fn host_memory() -> Option<HostMemory> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: crate::units::size_of_u32::<MEMORYSTATUSEX>(),
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is writable for the call and dwLength is the size of its allocation.
    let read = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    (read != 0 && status.ullTotalPhys > 0).then_some(HostMemory {
        total_bytes: status.ullTotalPhys,
        available_bytes: Some(status.ullAvailPhys),
        // The commit still available to this process: a page file that could grow is not counted,
        // and a running model's charge is already taken out of it.
        commit_available_bytes: Some(status.ullAvailPageFile),
        // The commit limit is the physical memory plus what the page files take now.
        commit_limit: crate::platform::pagefile::commit_limit(Some(
            status.ullTotalPageFile.saturating_sub(status.ullTotalPhys),
        )),
    })
}

/// The two lines of one meminfo file. No `MemTotal` is no memory at all: a total is what every
/// reading of the host's memory is a fraction of.
#[cfg(unix)]
fn host_memory_at(path: &Path) -> Option<HostMemory> {
    let text = meminfo_at(path)?;
    Some(HostMemory {
        total_bytes: meminfo_bytes(&text, "MemTotal")?,
        available_bytes: meminfo_bytes(&text, "MemAvailable"),
        commit_available_bytes: None,
        commit_limit: crate::platform::pagefile::CommitLimit::Unknown,
    })
}

/// The text of one meminfo file, at most [`MEMINFO_BOUND`] bytes; `None` when it cannot be read.
#[cfg(unix)]
fn meminfo_at(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut file.take(MEMINFO_BOUND), &mut text).ok()?;
    Some(text)
}

/// The resident system memory of a backend's processes, in MiB: what the model server and
/// everything it started hold in RAM, not counting the page cache of the file it maps. The scope
/// the backend was placed in answers first, the sum of the family's `VmRSS` second
/// ([`resident`]).
#[cfg(target_os = "linux")]
pub(crate) fn backend_resident_mib(pid: Pid) -> Option<Mib> {
    resident::of_backend(pid)
}

/// The system memory a backend's processes hold on Windows: the working sets of its Job, mapped
/// model pages in RAM included, as Task Manager counts them
/// ([`crate::platform::process::family_working_set_mib`]).
#[cfg(windows)]
pub(crate) fn backend_resident_mib(pid: Pid) -> Option<Mib> {
    crate::platform::process::family_working_set_mib(pid)
}

/// The resident system memory of a backend: no reader on this system.
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn backend_resident_mib(_pid: Pid) -> Option<Mib> {
    None
}

/// The files of one model whose mappings the reading counts: a row's artifact, and the directory
/// it stands in — where a sharded model's parts, its projector and its draft lie beside it, and
/// what the engine maps by name.
///
/// Built from a path, never from the filesystem: the reading opens nothing but `procfs`, so the
/// scope is the row's own words about where its weights are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelFiles {
    roots: Vec<PathBuf>,
}

impl ModelFiles {
    /// The scope of one row's artifact: the artifact itself, and its parent directory. A path with
    /// no name of its own (`/`, `..`) names no file and is no scope, and a file at the root of the
    /// filesystem is scoped to itself: a scope of `/` would be every file of the machine.
    pub(crate) fn of_artifact(artifact: &Path) -> Option<Self> {
        artifact.file_name()?;
        let mut roots = vec![artifact.to_path_buf()];
        // A parent whose own parent is `None` is the filesystem's root: no model directory.
        if let Some(parent) = artifact.parent()
            && !parent.as_os_str().is_empty()
            && parent.parent().is_some()
        {
            roots.push(parent.to_path_buf());
        }
        Some(Self { roots })
    }

    /// Whether `path` is one of the model's files: the artifact, or below one of the scope's roots.
    /// A `Path` comparison is component-wise, so `/models/aster2` is not below `/models/aster`.
    #[cfg(target_os = "linux")]
    pub(crate) fn holds(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }
}

/// What a backend has mapped of its model's files, in MiB: the two figures the memory card's disk
/// row is drawn from, read of the kernel and never computed from a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModelMapping {
    /// The mapped size of the model's files: what the engine has open as a mapping.
    pub(crate) mapped: Mib,
    /// What of that is not in RAM right now: mapped less resident. What stands on the disk and is
    /// read when the engine touches it.
    pub(crate) disk_only: Mib,
}

/// How much of the model's files the backend's processes have mapped, and how much of that is not
/// in RAM: the kernel's `smaps` of the backend's process family ([`resident`]).
#[cfg(target_os = "linux")]
pub(crate) fn backend_model_mapping(pid: Pid, files: &ModelFiles) -> Option<ModelMapping> {
    resident::mapped_of_backend(pid, files)
}

/// The mappings of a backend's model files: only Linux keeps them in a file the daemon may read.
#[cfg(not(target_os = "linux"))]
pub(crate) fn backend_model_mapping(_pid: Pid, _files: &ModelFiles) -> Option<ModelMapping> {
    None
}

/// The value of `field` in the text of `/proc/meminfo`, which is in KiB, as bytes.
#[cfg(unix)]
fn meminfo_bytes(meminfo: &str, field: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| {
            line.strip_prefix(field)?
                .strip_prefix(':')?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .map(|kib| kib.saturating_mul(1024))
}

/// How many physical CPU cores the host has: cores, not hardware threads (a core with two SMT
/// siblings counts once). `llama-server` runs best with a thread per physical core. `None` where
/// the system does not say: only Linux is read (from `sysfs`), and a host without the topology
/// files answers `None` too. Neither the CPUs a container is limited to nor an affinity mask is
/// taken into account. Tests give the answer with [`with_physical_cores`].
pub(crate) fn physical_cores() -> Option<u32> {
    #[cfg(test)]
    if let Some(injected) = INJECTED_CORES.get() {
        return injected;
    }
    host_physical_cores()
}

/// The answer of the host itself.
#[cfg(target_os = "linux")]
fn host_physical_cores() -> Option<u32> {
    physical_cores_in(sysfs_root())
}

/// Windows and macOS keep the topology behind system calls, not files; no answer.
#[cfg(not(target_os = "linux"))]
fn host_physical_cores() -> Option<u32> {
    None
}

/// The physical cores below a `sysfs` root: the distinct groups of hardware threads that share a
/// core (`topology/thread_siblings_list`, `core_cpus_list` on a kernel that renamed it) among the
/// CPUs that are online. An offline CPU has no `topology` directory and is not counted.
#[cfg(target_os = "linux")]
fn physical_cores_in(sysfs: &Path) -> Option<u32> {
    let cpus = std::fs::read_dir(sysfs.join("devices/system/cpu")).ok()?;
    let cores: std::collections::BTreeSet<String> = cpus
        .flatten()
        .filter(|entry| is_cpu_directory(&entry.file_name()))
        .filter_map(|entry| core_of(&entry.path().join("topology")))
        .collect();
    u32::try_from(cores.len()).ok().filter(|count| *count > 0)
}

/// Whether `name` is `cpu` and a number: a CPU, and not `cpufreq`, `cpuidle` or `cpu0`'s kin.
#[cfg(target_os = "linux")]
fn is_cpu_directory(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix("cpu"))
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The hardware threads of the core a CPU belongs to, as the kernel lists them (`0-1`), which is
/// the same text for every thread of one core. `None` for a CPU with no topology (offline).
#[cfg(target_os = "linux")]
fn core_of(topology: &Path) -> Option<String> {
    ["thread_siblings_list", "core_cpus_list"]
        .iter()
        .find_map(|file| {
            let text = std::fs::read_to_string(topology.join(file)).ok()?;
            Some(text.trim().to_owned()).filter(|list| !list.is_empty())
        })
}

#[cfg(test)]
thread_local! {
    /// What [`physical_cores`] answers on this thread instead of the host's own, when set.
    static INJECTED_CORES: std::cell::Cell<Option<Option<u32>>> = const { std::cell::Cell::new(None) };
}

/// Runs `run` with [`physical_cores`] answering `answer` on this thread, as a test of a host with
/// that many cores (or none to tell).
#[cfg(test)]
pub(crate) fn with_physical_cores<R>(answer: Option<u32>, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Option<u32>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            INJECTED_CORES.set(self.0);
        }
    }
    let _restore = Restore(INJECTED_CORES.replace(Some(answer)));
    run()
}

/// Where the kernel's `sysfs` is mounted. On Windows nothing is, and whoever reads below it
/// finds nothing.
pub(crate) fn sysfs_root() -> &'static Path {
    Path::new("/sys")
}

/// Where the kernel lists the graphics devices: `class/drm` below the `sysfs` root, an entry per
/// card, an entry per connector, and a `device` link from each card to its PCI device. Linux's own:
/// the cards of another system are not files, and a reader of them finds nothing.
#[cfg(target_os = "linux")]
pub(crate) fn sysfs_drm_root() -> &'static Path {
    Path::new("/sys/class/drm")
}

/// Where the operating system keeps its database of PCI vendor and device names, the newest place
/// first: the hardware package's own file and the older name of the same file. Linux's own, like
/// the cards it names.
#[cfg(target_os = "linux")]
pub(crate) fn pci_ids_paths() -> [&'static Path; 2] {
    [
        Path::new("/usr/share/hwdata/pci.ids"),
        Path::new("/usr/share/misc/pci.ids"),
    ]
}

/// The scheduler `sched_ext` runs, as the kernel names it (`lavd_1.0.2`), or `None` when none is
/// loaded or the kernel has no `sched_ext`.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
pub(crate) fn sched_ext_scheduler() -> Option<String> {
    sched_ext_scheduler_in(sysfs_root())
}

#[cfg(all(target_os = "linux", feature = "host-performance"))]
fn sched_ext_scheduler_in(sysfs: &Path) -> Option<String> {
    let ops = std::fs::read_to_string(sysfs.join("kernel/sched_ext/root/ops")).ok()?;
    Some(ops.trim().to_owned())
}

/// One CPU frequency policy: a `policy<N>` directory of `cpufreq`, whose files are the driver's
/// settings.
#[cfg(all(target_os = "linux", feature = "host-performance"))]
#[derive(Debug)]
pub(crate) struct CpuPolicy {
    directory: PathBuf,
}

#[cfg(all(target_os = "linux", feature = "host-performance"))]
impl CpuPolicy {
    /// The file `name` of this policy, where an error message can point at it.
    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// The text of the file `name`, trimmed.
    pub(crate) fn read(&self, name: &str) -> io::Result<String> {
        Ok(std::fs::read_to_string(self.file(name))?.trim().to_owned())
    }
}

/// Every CPU frequency policy of the host; none when the host has no `cpufreq`.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
pub(crate) fn cpu_policies() -> Vec<CpuPolicy> {
    cpu_policies_in(sysfs_root())
}

#[cfg(all(target_os = "linux", feature = "host-performance"))]
fn cpu_policies_in(sysfs: &Path) -> Vec<CpuPolicy> {
    let Ok(entries) = std::fs::read_dir(sysfs.join("devices/system/cpu/cpufreq")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"policy"))
        .map(|entry| CpuPolicy {
            directory: entry.path(),
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(test)]
mod cpu_name_tests;

#[cfg(all(test, target_os = "linux"))]
mod physical_cores_tests;

/// The backend's resident system memory, from the kernel's own files ([`backend_resident_mib`]).
#[cfg(target_os = "linux")]
mod resident;
