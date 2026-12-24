//! GPU metrics through NVML, loaded at runtime with dlopen: no nvidia-smi process per sample and no
//! build-time dependency. `handle()` is None when the library or a required symbol is missing, or
//! when `INFERENCE_BRAIN_GPU_BACKEND=nvidia-smi` forces the fallback path. Windows loads `nvml.dll`
//! from the system directory alone. A driver that is replaced under a running daemon answers with an
//! error, and the caller asks nvidia-smi from then on.

use crate::platform::host::GpuError;
use crate::units::{Mib, Pid, saturating_u32_from_usize, size_of_u32};
use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::sync::OnceLock;

type Ret = c_int;
const SUCCESS: Ret = 0;
const INSUFFICIENT_SIZE: Ret = 7;
const TEMPERATURE_GPU: c_int = 0;
const CLOCK_GRAPHICS: c_int = 0;
const CLOCK_MEM: c_int = 2;
/// NVML reports a process's device memory as this value when the driver cannot attribute it.
const NOT_AVAILABLE: u64 = u64::MAX;
/// Room for processes that appear between the size query and the read.
const PROCESS_SLACK: usize = 16;
type Device = *mut c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Memory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// `nvmlMemory_v2_t`. Its `used` leaves out the driver-reserved part (`reserved`), like
/// nvidia-smi's `memory.used`; the v1 struct counts it in `used`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct MemoryV2 {
    version: c_uint,
    total: c_ulonglong,
    reserved: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// `NVML_STRUCT_VERSION(Memory, 2)`: the struct size with the version number in the top byte.
const MEMORY_V2_VERSION: c_uint = size_of_u32::<MemoryV2>() | (2 << 24);

/// Device memory as one of the two NVML calls reports it.
enum MemoryInfo {
    V1(Memory),
    V2(MemoryV2),
}

/// `nvmlProcessInfo_t` as the `*_v3` process calls fill it.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ProcessInfo {
    pub pid: c_uint,
    pub used_gpu_memory: c_ulonglong,
    /// `gpuInstanceId` and `computeInstanceId`: MIG ids, only here to keep the layout.
    _instance_ids: [c_uint; 2],
}

type ProcFn = unsafe extern "C" fn(Device, *mut c_uint, *mut ProcessInfo) -> Ret;
type ClockFn = unsafe extern "C" fn(Device, c_int, *mut c_uint) -> Ret;
type CounterFn = unsafe extern "C" fn(Device, *mut c_ulonglong) -> Ret;

struct Fns {
    name: unsafe extern "C" fn(Device, *mut c_char, c_uint) -> Ret,
    utilization: unsafe extern "C" fn(Device, *mut Utilization) -> Ret,
    memory: unsafe extern "C" fn(Device, *mut Memory) -> Ret,
    /// Preferred over `memory` when the driver has it: same figures as nvidia-smi.
    memory_v2: Option<unsafe extern "C" fn(Device, *mut MemoryV2) -> Ret>,
    temperature: unsafe extern "C" fn(Device, c_int, *mut c_uint) -> Ret,
    power_usage: unsafe extern "C" fn(Device, *mut c_uint) -> Ret,
    power_limit: unsafe extern "C" fn(Device, *mut c_uint) -> Ret,
    clock: Option<ClockFn>,
    throttle: Option<CounterFn>,
    energy: Option<CounterFn>,
    compute: Option<ProcFn>,
    graphics: Option<ProcFn>,
}

pub(crate) struct Nvml {
    device: Device,
    index: u32,
    fns: Fns,
}

// SAFETY: NVML is documented as thread-safe. The device handle is an opaque, process-wide token
// that is never freed while the library stays loaded (it is never closed), and `Fns` only holds
// plain function pointers.
unsafe impl Send for Nvml {}
// SAFETY: see `Send`; every method takes `&self` and only passes the handle to NVML.
unsafe impl Sync for Nvml {}

/// One reading of the device, in the units NVML reports, before conversion.
pub(crate) struct Readings {
    name: String,
    utilization: Utilization,
    memory: MemoryInfo,
    temperature_c: u32,
    power_draw_mw: u32,
    power_limit_mw: u32,
    graphics_clock_mhz: Option<u32>,
    memory_clock_mhz: Option<u32>,
    throttle_mask: Option<u64>,
    energy_mj: Option<u64>,
    compute: Vec<ProcessInfo>,
    graphics: Vec<ProcessInfo>,
}

#[derive(Debug)]
pub(crate) struct NvmlSample {
    pub index: u32,
    pub name: String,
    pub gpu_util: u32,
    pub mem_util: u32,
    pub mem_total_mib: Mib,
    pub mem_used_mib: Mib,
    pub mem_free_mib: Mib,
    pub temperature_c: u32,
    pub power_draw_w: f64,
    pub power_limit_w: f64,
    pub graphics_clock_mhz: Option<u32>,
    pub memory_clock_mhz: Option<u32>,
    pub throttle_mask: Option<u64>,
    pub energy_mj: Option<u64>,
    /// `(pid, used MiB)`, compute and graphics clients together, the larger figure per pid.
    pub processes: Vec<(Pid, Mib)>,
}

impl NvmlSample {
    pub(crate) fn from_parts(index: u32, readings: Readings) -> Self {
        let (total, used, free) = match readings.memory {
            MemoryInfo::V1(memory) => (memory.total, memory.used, memory.free),
            MemoryInfo::V2(memory) => (memory.total, memory.used, memory.free),
        };
        Self {
            index,
            name: readings.name,
            gpu_util: readings.utilization.gpu,
            mem_util: readings.utilization.memory,
            mem_total_mib: Mib::from(total >> 20),
            mem_used_mib: Mib::from(used >> 20),
            mem_free_mib: Mib::from(free >> 20),
            temperature_c: readings.temperature_c,
            power_draw_w: f64::from(readings.power_draw_mw) / 1000.0,
            power_limit_w: f64::from(readings.power_limit_mw) / 1000.0,
            graphics_clock_mhz: readings.graphics_clock_mhz,
            memory_clock_mhz: readings.memory_clock_mhz,
            throttle_mask: readings.throttle_mask,
            energy_mj: readings.energy_mj,
            processes: merge_processes(&readings.compute, &readings.graphics),
        }
    }
}

pub(crate) fn handle() -> Option<&'static Nvml> {
    static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
    NVML.get_or_init(|| {
        let forced =
            std::env::var("INFERENCE_BRAIN_GPU_BACKEND").is_ok_and(|value| value == "nvidia-smi");
        if forced { None } else { load(0).ok() }
    })
    .as_ref()
}

/// Looks `name` up in the library opened as `lib`.
///
/// # Safety
/// `lib` must be a live `dlopen` handle and `T` must be the function-pointer type of the
/// symbol's documented C signature.
unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
    const {
        assert!(
            size_of::<T>() == size_of::<*mut c_void>(),
            "a symbol type must be pointer-sized"
        );
    }
    #[cfg(unix)]
    // SAFETY: `lib` is a live `dlopen` handle (the caller's contract) and `name` is NUL-terminated.
    let address = unsafe { libc::dlsym(lib, name.as_ptr()) };
    #[cfg(windows)]
    // SAFETY: `lib` is a live module handle (the caller's contract) and `name` is NUL-terminated.
    let address = unsafe {
        windows_sys::Win32::System::LibraryLoader::GetProcAddress(lib, name.as_ptr().cast())
    }
    .map(|symbol| symbol as *const () as *mut c_void)
    .unwrap_or(std::ptr::null_mut());
    if address.is_null() {
        return None;
    }
    // SAFETY: `T` is pointer-sized (asserted above) and, per the caller, the function-pointer
    // type of the symbol's C signature; `address` is non-null and names that function.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&address) })
}

/// The first of `names` the library exports; NVML renamed some symbols between releases.
///
/// # Safety
/// As for [`symbol`], for every name in `names`.
unsafe fn first_symbol<T: Copy>(lib: *mut c_void, names: &[&CStr]) -> Option<T> {
    // SAFETY: the caller promises `lib` is live and `T` fits every name in `names`.
    names.iter().find_map(|name| unsafe { symbol(lib, name) })
}

/// [`symbol`] for a function the sampler cannot work without.
///
/// # Safety
/// As for [`symbol`].
unsafe fn required<T: Copy>(lib: *mut c_void, name: &CStr) -> Result<T, GpuError> {
    // SAFETY: the caller promises `lib` is live and `T` fits `name`.
    unsafe { symbol(lib, name) }.ok_or_else(|| GpuError::NvmlSymbolMissing(name.to_owned()))
}

fn load(index: u32) -> Result<Nvml, GpuError> {
    let lib = open_library()?;
    // SAFETY: `lib` is the live handle `open_library` returned, and it is never closed.
    let (init, by_index, fns) = unsafe { resolve(lib) }?;
    // SAFETY: `init` is `nvmlInit_v2`, which takes no arguments.
    if unsafe { init() } != SUCCESS {
        return Err(GpuError::NvmlInit);
    }
    let mut device: Device = std::ptr::null_mut();
    // SAFETY: `by_index` is `nvmlDeviceGetHandleByIndex_v2`, NVML was initialised just above, and
    // `device` is a live local that the call writes.
    if unsafe { by_index(index, &mut device) } != SUCCESS {
        return Err(GpuError::NvmlNoDevice { index });
    }
    Ok(Nvml { device, index, fns })
}

/// Opens the NVML library. The handle is intentionally never closed: the function pointers
/// resolved from it live for the whole process.
fn open_library() -> Result<*mut c_void, GpuError> {
    #[cfg(unix)]
    // SAFETY: the name is a NUL-terminated C string literal and the flags are valid `dlopen`
    // flags; the call takes no other pointer.
    let lib = unsafe {
        libc::dlopen(
            c"libnvidia-ml.so.1".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_LOCAL,
        )
    };
    #[cfg(windows)]
    let lib = {
        let name: Vec<u16> = "nvml.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call, the file handle
        // is null as the call requires, and the flag restricts the search to the system directory.
        unsafe {
            windows_sys::Win32::System::LibraryLoader::LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
    };
    if lib.is_null() {
        Err(GpuError::NvmlLibraryMissing)
    } else {
        Ok(lib)
    }
}

type InitFn = unsafe extern "C" fn() -> Ret;
type ByIndexFn = unsafe extern "C" fn(c_uint, *mut Device) -> Ret;

/// Looks up everything [`Nvml`] calls: `nvmlInit_v2`, `nvmlDeviceGetHandleByIndex_v2` and the
/// metric functions. A missing required symbol is an error, a missing optional one is `None`.
///
/// # Safety
/// `lib` must be a live handle to the NVML library, which stays loaded as long as the returned
/// function pointers are called.
unsafe fn resolve(lib: *mut c_void) -> Result<(InitFn, ByIndexFn, Fns), GpuError> {
    // SAFETY: `nvmlReturn_t nvmlInit_v2(void)`.
    let init: InitFn = unsafe { required(lib, c"nvmlInit_v2") }?;
    // SAFETY: `nvmlReturn_t nvmlDeviceGetHandleByIndex_v2(unsigned int, nvmlDevice_t *)`.
    let by_index: ByIndexFn = unsafe { required(lib, c"nvmlDeviceGetHandleByIndex_v2") }?;
    let fns = Fns {
        // SAFETY: from here on each type is the C signature NVML documents for the name beside it:
        // `nvmlDeviceGetName(nvmlDevice_t, char *name, unsigned int length)`.
        name: unsafe { required(lib, c"nvmlDeviceGetName") }?,
        // SAFETY: `nvmlDeviceGetUtilizationRates(nvmlDevice_t, nvmlUtilization_t *)`.
        utilization: unsafe { required(lib, c"nvmlDeviceGetUtilizationRates") }?,
        // SAFETY: `nvmlDeviceGetMemoryInfo(nvmlDevice_t, nvmlMemory_t *)`.
        memory: unsafe { required(lib, c"nvmlDeviceGetMemoryInfo") }?,
        // SAFETY: `nvmlDeviceGetMemoryInfo_v2(nvmlDevice_t, nvmlMemory_v2_t *)`.
        memory_v2: unsafe { symbol(lib, c"nvmlDeviceGetMemoryInfo_v2") },
        // SAFETY: `nvmlDeviceGetTemperature(nvmlDevice_t, nvmlTemperatureSensors_t, unsigned int *)`.
        temperature: unsafe { required(lib, c"nvmlDeviceGetTemperature") }?,
        // SAFETY: `nvmlDeviceGetPowerUsage(nvmlDevice_t, unsigned int *)`.
        power_usage: unsafe { required(lib, c"nvmlDeviceGetPowerUsage") }?,
        // SAFETY: `nvmlDeviceGetEnforcedPowerLimit(nvmlDevice_t, unsigned int *)`.
        power_limit: unsafe { required(lib, c"nvmlDeviceGetEnforcedPowerLimit") }?,
        // SAFETY: `nvmlDeviceGetClockInfo(nvmlDevice_t, nvmlClockType_t, unsigned int *)`.
        clock: unsafe { symbol(lib, c"nvmlDeviceGetClockInfo") },
        // SAFETY: both names are `(nvmlDevice_t, unsigned long long *)`, the `CounterFn` shape.
        throttle: unsafe {
            first_symbol(
                lib,
                &[
                    c"nvmlDeviceGetCurrentClocksEventReasons",
                    c"nvmlDeviceGetCurrentClocksThrottleReasons",
                ],
            )
        },
        // SAFETY: `nvmlDeviceGetTotalEnergyConsumption(nvmlDevice_t, unsigned long long *)`.
        energy: unsafe { symbol(lib, c"nvmlDeviceGetTotalEnergyConsumption") },
        // SAFETY: `nvmlDeviceGetComputeRunningProcesses_v3(nvmlDevice_t, unsigned int *,
        // nvmlProcessInfo_t *)`, the `ProcFn` shape.
        compute: unsafe { symbol(lib, c"nvmlDeviceGetComputeRunningProcesses_v3") },
        // SAFETY: as `ProcFn` for `nvmlDeviceGetGraphicsRunningProcesses_v3`, the same signature
        // as the compute call.
        graphics: unsafe { symbol(lib, c"nvmlDeviceGetGraphicsRunningProcesses_v3") },
    };
    Ok((init, by_index, fns))
}

fn check(call: &'static str, ret: Ret) -> Result<(), GpuError> {
    if ret == SUCCESS {
        Ok(())
    } else {
        Err(GpuError::NvmlCall { call, code: ret })
    }
}

/// Decodes a device name buffer: up to the first NUL, or the whole buffer when there is none.
fn name_from_buffer(buffer: &[c_char]) -> String {
    let bytes: Vec<u8> = buffer
        .iter()
        .map(|byte| u8::from_ne_bytes(byte.to_ne_bytes()))
        .take_while(|&byte| byte != 0)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Nvml {
    /// Device memory from `nvmlDeviceGetMemoryInfo_v2` when the driver has it and answers, else
    /// from the v1 call, which counts the reserved part as used.
    fn memory(&self) -> Result<MemoryInfo, GpuError> {
        if let Some(read) = self.fns.memory_v2 {
            let mut info = MemoryV2 {
                version: MEMORY_V2_VERSION,
                ..Default::default()
            };
            // SAFETY: `info` is a live `nvmlMemory_v2_t` with its version field set, as the
            // call requires; `device` is the handle NVML returned in `load`, valid while the
            // library stays loaded.
            let status = unsafe { read(self.device, &mut info) };
            if status == SUCCESS {
                return Ok(MemoryInfo::V2(info));
            }
        }
        let mut memory = Memory::default();
        // SAFETY: `memory` is a live `nvmlMemory_t`, as the call documents; `device` is the handle
        // NVML returned in `load`, valid while the library stays loaded.
        let status = unsafe { (self.fns.memory)(self.device, &mut memory) };
        check("nvmlDeviceGetMemoryInfo", status)?;
        Ok(MemoryInfo::V1(memory))
    }

    /// The board's running energy counter alone, in millijoules: one NVML call where `sample`
    /// makes a dozen, so it can be read at every observer tick. `None` when the driver lacks
    /// the counter or the read fails.
    pub(crate) fn energy_mj(&self) -> Option<u64> {
        read_counter(self.fns.energy, self.device)
    }

    /// One reading of every metric. A failing required call is an error; an optional metric that
    /// is missing or fails is `None` (or an empty process list).
    pub(crate) fn sample(&self) -> Result<NvmlSample, GpuError> {
        let fns = &self.fns;
        let device = self.device;
        let mut name = [0 as c_char; 96];
        let mut utilization = Utilization::default();
        let (mut temperature, mut power, mut limit) = (0, 0, 0);
        // SAFETY: `device` is the handle NVML returned in `load`, valid while the library stays
        // loaded; `name` is 96 bytes and that length is passed, as the call requires.
        let named = unsafe {
            (fns.name)(
                device,
                name.as_mut_ptr(),
                saturating_u32_from_usize(name.len()),
            )
        };
        check("nvmlDeviceGetName", named)?;
        // SAFETY: `device` as above; `utilization` is a live `nvmlUtilization_t`.
        let rates = unsafe { (fns.utilization)(device, &mut utilization) };
        check("nvmlDeviceGetUtilizationRates", rates)?;
        // SAFETY: `device` as above; `temperature` is a live `unsigned int` and the sensor is
        // the GPU die.
        let heat = unsafe { (fns.temperature)(device, TEMPERATURE_GPU, &mut temperature) };
        check("nvmlDeviceGetTemperature", heat)?;
        // SAFETY: `device` as above; `power` is a live `unsigned int`.
        let usage = unsafe { (fns.power_usage)(device, &mut power) };
        check("nvmlDeviceGetPowerUsage", usage)?;
        // SAFETY: `device` as above; `limit` is a live `unsigned int`.
        let cap = unsafe { (fns.power_limit)(device, &mut limit) };
        check("nvmlDeviceGetEnforcedPowerLimit", cap)?;
        let clock = |kind: c_int| -> Option<u32> {
            let read = fns.clock?;
            let mut mhz: c_uint = 0;
            // SAFETY: `device` is the handle NVML returned in `load`, valid while the library
            // stays loaded; `mhz` is a live `unsigned int`, as `nvmlDeviceGetClockInfo` documents.
            let status = unsafe { read(device, kind, &mut mhz) };
            (status == SUCCESS).then_some(mhz)
        };
        let counter = |read: Option<CounterFn>| read_counter(read, device);
        Ok(NvmlSample::from_parts(
            self.index,
            Readings {
                name: name_from_buffer(&name),
                utilization,
                memory: self.memory()?,
                temperature_c: temperature,
                power_draw_mw: power,
                power_limit_mw: limit,
                graphics_clock_mhz: clock(CLOCK_GRAPHICS),
                memory_clock_mhz: clock(CLOCK_MEM),
                throttle_mask: counter(fns.throttle),
                energy_mj: counter(fns.energy),
                compute: running_processes(fns.compute, device),
                graphics: running_processes(fns.graphics, device),
            },
        ))
    }
}

/// What one of the counter calls reads from `device`; `None` when the call is missing or fails.
fn read_counter(read: Option<CounterFn>, device: Device) -> Option<u64> {
    let read = read?;
    let mut value: c_ulonglong = 0;
    // SAFETY: `device` is the handle NVML returned in `load`, valid while the library stays
    // loaded; `value` is a live `unsigned long long`, as both counter calls document.
    let status = unsafe { read(device, &mut value) };
    (status == SUCCESS).then_some(value)
}

/// The processes one of the `*RunningProcesses_v3` calls reports; empty when the call is
/// missing or fails.
fn running_processes(read: Option<ProcFn>, device: Device) -> Vec<ProcessInfo> {
    let Some(read) = read else {
        return Vec::new();
    };
    let mut count: c_uint = 0;
    // SAFETY: `device` is the handle NVML returned in `load`, valid while the library stays
    // loaded; a null buffer with a zero count is NVML's size query, and `count` is a live
    // `unsigned int`.
    let sized = unsafe { read(device, &mut count, std::ptr::null_mut()) };
    match sized {
        INSUFFICIENT_SIZE => {}
        // SUCCESS means nothing is running; any other code means we cannot know.
        _ => return Vec::new(),
    }
    let mut processes = vec![ProcessInfo::default(); count as usize + PROCESS_SLACK];
    let mut capacity = saturating_u32_from_usize(processes.len());
    // SAFETY: `device` as above; `processes` holds `capacity` initialised entries of the layout
    // the call fills, and `capacity` is a live `unsigned int` that is its length.
    let filled = unsafe { read(device, &mut capacity, processes.as_mut_ptr()) };
    if filled != SUCCESS {
        return Vec::new();
    }
    processes.truncate(capacity as usize);
    processes
}

/// Compute and graphics clients as `(pid, used MiB)`: the larger figure per pid, unavailable
/// memory counted as 0, sorted by memory descending and then by pid. On Windows a client without a
/// figure is left out, as every client is under WDDM: its memory is unknown there, never zero.
fn merge_processes(compute: &[ProcessInfo], graphics: &[ProcessInfo]) -> Vec<(Pid, Mib)> {
    let mut by_pid = BTreeMap::new();
    let unknown = |process: &&ProcessInfo| process.used_gpu_memory == NOT_AVAILABLE;
    let listed = compute.iter().chain(graphics);
    for process in listed.filter(|process| !(cfg!(windows) && unknown(process))) {
        let mib = match process.used_gpu_memory {
            NOT_AVAILABLE => 0,
            bytes => bytes >> 20,
        };
        let slot = by_pid.entry(process.pid).or_insert(0);
        *slot = mib.max(*slot);
    }
    let mut merged: Vec<(Pid, Mib)> = by_pid
        .into_iter()
        .map(|(pid, mib)| (Pid::from(pid), Mib::from(mib)))
        .collect();
    merged.sort_by_key(|&(pid, mib)| (std::cmp::Reverse(mib), pid));
    merged
}

/// Names for the clocks-event bits that mean the card is running below its capability.
///
/// Deduplicated and in a fixed order (idle, power_cap, thermal, hw_slowdown). Application
/// clocks (0x2), sync boost (0x10) and display clocks (0x100) are settings, not slowdowns.
pub(crate) fn throttle_reasons(mask: u64) -> Vec<&'static str> {
    const REASONS: [(&str, u64); 4] = [
        ("idle", 0x1),
        ("power_cap", 0x4),
        ("thermal", 0x20 | 0x40),
        ("hw_slowdown", 0x8 | 0x80),
    ];
    REASONS
        .iter()
        .filter(|(_, bits)| mask & bits != 0)
        .map(|(name, _)| *name)
        .collect()
}

#[cfg(test)]
impl Readings {
    pub(crate) fn for_tests() -> Self {
        Self {
            name: "NVIDIA GeForce RTX 5090".into(),
            utilization: Utilization {
                gpu: 97,
                memory: 60,
            },
            memory: MemoryInfo::V1(Memory {
                total: 32607 << 20,
                free: 2882 << 20,
                used: 29725 << 20,
            }),
            temperature_c: 61,
            power_draw_mw: 452_000,
            power_limit_mw: 480_000,
            graphics_clock_mhz: Some(2512),
            memory_clock_mhz: Some(16801),
            throttle_mask: Some(0x4),
            energy_mj: Some(123_456_789),
            compute: vec![ProcessInfo {
                pid: 10,
                used_gpu_memory: 27900 << 20,
                ..Default::default()
            }],
            graphics: vec![ProcessInfo {
                pid: 12,
                used_gpu_memory: 526 << 20,
                ..Default::default()
            }],
        }
    }
}

#[cfg(test)]
mod nvml_tests {
    use super::*;

    fn full() -> Readings {
        Readings::for_tests()
    }

    fn pair(pid: u32, mib: u64) -> (Pid, Mib) {
        (Pid::from(pid), Mib::from(mib))
    }

    #[test]
    fn process_info_matches_the_nvml_v2_layout() {
        // nvmlProcessInfo_t used by the *_v3 process calls: u32 pid, (pad), u64 mem, u32, u32
        assert_eq!(std::mem::size_of::<ProcessInfo>(), 24);
    }

    #[test]
    fn throttle_mask_decodes_to_stable_names() {
        assert_eq!(throttle_reasons(0), Vec::<&str>::new());
        assert_eq!(throttle_reasons(0x1), vec!["idle"]);
        assert_eq!(throttle_reasons(0x4), vec!["power_cap"]);
        assert_eq!(throttle_reasons(0x4 | 0x40), vec!["power_cap", "thermal"]);
        assert_eq!(throttle_reasons(0x8 | 0x80), vec!["hw_slowdown"]);
        assert_eq!(throttle_reasons(0x20), vec!["thermal"]);
    }

    #[test]
    fn throttle_mask_ignores_bits_that_are_not_a_slowdown() {
        // 0x2 application clocks, 0x10 sync boost, 0x100 display clocks
        assert_eq!(throttle_reasons(0x2 | 0x10 | 0x100), Vec::<&str>::new());
        assert_eq!(
            throttle_reasons(0x1 | 0x4 | 0x20 | 0x8),
            vec!["idle", "power_cap", "thermal", "hw_slowdown"]
        );
    }

    #[test]
    fn merge_processes_keeps_max_per_pid_and_skips_unavailable_memory() {
        let compute = [ProcessInfo {
            pid: 10,
            used_gpu_memory: 2 << 20,
            ..Default::default()
        }];
        let graphics = [
            ProcessInfo {
                pid: 10,
                used_gpu_memory: 1 << 20,
                ..Default::default()
            },
            ProcessInfo {
                pid: 11,
                used_gpu_memory: u64::MAX,
                ..Default::default()
            },
            ProcessInfo {
                pid: 12,
                used_gpu_memory: 5 << 20,
                ..Default::default()
            },
        ];
        let mut expected = vec![pair(12, 5), pair(10, 2)];
        // WDDM names a process and not its memory: unknown there, never zero.
        if !cfg!(windows) {
            expected.push(pair(11, 0));
        }
        assert_eq!(merge_processes(&compute, &graphics), expected);
    }

    #[test]
    fn merge_processes_orders_equal_memory_by_pid() {
        let graphics = [
            ProcessInfo {
                pid: 30,
                used_gpu_memory: 3 << 20,
                ..Default::default()
            },
            ProcessInfo {
                pid: 20,
                used_gpu_memory: 3 << 20,
                ..Default::default()
            },
        ];
        assert_eq!(
            merge_processes(&[], &graphics),
            vec![pair(20, 3), pair(30, 3)]
        );
    }

    #[test]
    fn from_parts_converts_units_and_merges_process_lists() {
        let sample = NvmlSample::from_parts(0, full());
        assert_eq!(sample.name, "NVIDIA GeForce RTX 5090");
        assert_eq!(
            (
                sample.mem_total_mib.get(),
                sample.mem_used_mib.get(),
                sample.mem_free_mib.get()
            ),
            (32607, 29725, 2882)
        );
        assert_eq!((sample.gpu_util, sample.mem_util), (97, 60));
        assert_eq!(sample.power_draw_w, 452.0);
        assert_eq!(sample.power_limit_w, 480.0);
        assert_eq!(sample.processes, vec![pair(10, 27900), pair(12, 526)]);
        assert_eq!(sample.energy_mj, Some(123_456_789));
    }

    #[test]
    fn memory_v2_struct_and_version_match_nvml() {
        // nvmlMemory_v2_t: u32 version, (4 bytes of padding), then four u64
        assert_eq!(std::mem::size_of::<MemoryV2>(), 40);
        assert_eq!(std::mem::offset_of!(MemoryV2, total), 8);
        assert_eq!(std::mem::offset_of!(MemoryV2, used), 32);
        // NVML_STRUCT_VERSION(Memory, 2) = sizeof | (2 << 24)
        assert_eq!(MEMORY_V2_VERSION, 0x0200_0028);
    }

    #[test]
    fn from_parts_uses_v2_memory_whose_used_excludes_the_reserved_part() {
        // Measured on the target card: v1 used = 3396 MiB (reserved included), while
        // nvidia-smi and v2 report 2990 MiB with the 406 MiB reserved apart.
        let v2 = MemoryV2 {
            version: MEMORY_V2_VERSION,
            total: 32607 << 20,
            reserved: 406 << 20,
            free: 29211 << 20,
            used: 2990 << 20,
        };
        let sample = NvmlSample::from_parts(
            0,
            Readings {
                memory: MemoryInfo::V2(v2),
                ..full()
            },
        );
        assert_eq!(
            (
                sample.mem_total_mib.get(),
                sample.mem_used_mib.get(),
                sample.mem_free_mib.get()
            ),
            (32607, 2990, 29211)
        );
    }

    #[test]
    fn missing_optional_symbols_drop_fields() {
        let sample = NvmlSample::from_parts(
            0,
            Readings {
                graphics_clock_mhz: None,
                memory_clock_mhz: None,
                throttle_mask: None,
                energy_mj: None,
                ..full()
            },
        );
        assert!(sample.graphics_clock_mhz.is_none() && sample.throttle_mask.is_none());
        assert!(sample.memory_clock_mhz.is_none());
        assert!(sample.energy_mj.is_none());
        assert_eq!(sample.power_draw_w, 452.0);
    }

    #[test]
    fn device_name_stops_at_the_first_nul_and_survives_a_missing_one() {
        let mut buffer = [0 as std::ffi::c_char; 8];
        for (slot, byte) in buffer.iter_mut().zip(b"RTX\0junk") {
            *slot = std::ffi::c_char::from_ne_bytes([*byte]);
        }
        assert_eq!(name_from_buffer(&buffer), "RTX");
        let unterminated = [std::ffi::c_char::from_ne_bytes(*b"A"); 4];
        assert_eq!(name_from_buffer(&unterminated), "AAAA");
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU; run with --ignored on the target machine"]
    fn live_energy_counter_runs_forward_on_its_own() {
        let nvml = handle().expect("NVML present on the target machine");
        let first = nvml.energy_mj().expect("the board reports its energy");
        // The driver refreshes the counter every 100 ms or so.
        std::thread::sleep(std::time::Duration::from_millis(400));
        let second = nvml.energy_mj().expect("and again");
        assert!(second > first, "{second} mJ is not past {first} mJ");
    }

    #[test]
    #[ignore = "needs an NVIDIA GPU; run with --ignored on the target machine"]
    fn live_sample_has_the_new_fields() {
        let nvml = handle().expect("NVML present on the target machine");
        let s = nvml.sample().unwrap();
        assert!(
            s.mem_total_mib.get() > 0 && s.graphics_clock_mhz.is_some() && s.energy_mj.is_some()
        );
    }
}
