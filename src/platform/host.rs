//! The host as the supervisor sees it: three seams for what it asks of the machine around it,
//! so a test can answer them without a process that outlives SIGKILL, a GPU driver or a
//! wall-clock tick.
//!
//! * [`ProcessHost`]: tearing a child down and asking whether a lease holder still runs.
//! * [`GpuProbe`]: the device-memory reads that follow a stop.
//! * [`HostClock`]: the window the model list's availability checks are cached for.
//!
//! The system implementations live next to the code they wrap (`process_lifecycle`, `gpu` and
//! `supervisor::host`); `supervisor::host::system_host` composes them into one [`Host`].
//! Host performance profiles keep their own seam, `host_performance::ProfileProvider`.
//!
//! This module imports nothing upward: the error type of the GPU reads is defined here.

use super::process::{Teardown, Termination};
use super::scope::{Placement, ScopeError, ScopeRequest};
use crate::units::{Mib, Pid};
use std::ffi::CString;
use std::fmt::Debug;
use std::io;
use std::process::Child;
use std::string::FromUtf8Error;
use std::sync::Arc;
use std::time::Duration;

/// Why a device read failed, whether through `nvidia-smi` or through NVML. The `Display` text of
/// each variant is the message the GPU code reported before this type existed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GpuError {
    /// `nvidia-smi` could not be started, or the spawn queue refused it.
    #[error("nvidia-smi failed: {0}")]
    Spawn(#[source] io::Error),
    /// The helper did not answer within its total budget (queueing, spawn and reading included);
    /// the look for the exit of a helper that was killed can add up to 250 ms to the call.
    #[error("nvidia-smi timed out after {}ms", .timeout.as_millis())]
    TimedOut { timeout: Duration },
    /// The helper that an earlier call had to abandon could not be reaped.
    #[error("reap previous GPU helper: {0}")]
    ReapPrevious(#[source] io::Error),
    /// The helper could not be waited for, or its output could not be collected.
    #[error("nvidia-smi wait failed: {0}")]
    Wait(#[source] io::Error),
    #[error("GPU helper response exceeds 1 MiB")]
    ResponseTooLarge,
    /// The helper exited with an error; carries what it printed on its error stream.
    #[error("nvidia-smi failed: {0}")]
    Failed(String),
    /// The helper's output was not text. Transparent: the message is the decoder's own, and it
    /// must appear once however a caller prints the chain.
    #[error(transparent)]
    Utf8(FromUtf8Error),
    #[error("nvidia-smi reported no free memory value")]
    NoFreeValue,
    /// The helper printed no GPU row at all.
    #[error("no GPU rows reported")]
    NoRows,
    /// The helper's first GPU row has missing or non-numeric columns.
    #[error("malformed GPU row reported")]
    MalformedRow,
    /// NVML was not loaded: the driver library is absent, or the nvidia-smi path was forced.
    #[error("NVML unavailable")]
    NvmlUnavailable,
    #[error("NVIDIA NVML library unavailable")]
    NvmlLibraryMissing,
    #[error("NVML symbol {0:?} missing")]
    NvmlSymbolMissing(CString),
    #[error("nvmlInit_v2 failed")]
    NvmlInit,
    #[error("no NVML device {index}")]
    NvmlNoDevice { index: u32 },
    /// A required NVML call returned something but success.
    #[error("{call} failed with NVML error {code}")]
    NvmlCall { call: &'static str, code: i32 },
}

/// Process matters the supervisor decides, and a test must be able to decide for it.
pub(crate) trait ProcessHost: Send + Sync + Debug {
    /// Tear `child` down: TERM, KILL, a bounded wait, then the background reaper.
    fn terminate(&self, child: Child, teardown: Teardown) -> Termination;
    /// Whether the process that took a GPU lease still runs; `birth` is its recorded start time.
    fn holder_alive(&self, pid: Pid, birth: Option<u64>) -> bool;
    /// Makes the kernel's out-of-memory killer `adj` (-1000..=1000) more willing to pick `pid`.
    /// A host without such a killer has nothing to steer and succeeds.
    fn set_oom_score_adj(&self, pid: Pid, adj: i32) -> io::Result<()>;
    /// Moves the process of `request` into a transient systemd user scope of its own, so that a
    /// userspace out-of-memory killer that picks a whole cgroup can pick it without the daemon and
    /// the desktop around it. A host without a user manager answers [`ScopeError::Unavailable`],
    /// which is not a failure.
    fn place_in_scope(&self, request: &ScopeRequest<'_>) -> Result<Placement, ScopeError>;
}

/// The device memory of the first card, in MiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardMemory {
    pub total: Mib,
    pub free: Mib,
}

/// Device memory, as the release gate and the lease watchdog read it.
pub(crate) trait GpuProbe: Send + Sync + Debug {
    /// Free device memory in MiB.
    fn free_mib(&self) -> Result<Mib, GpuError>;
    /// Total and free device memory of the first card: what the launch preflight reads before the
    /// running model is touched.
    fn memory_mib(&self) -> Result<CardMemory, GpuError>;
    /// `(free, held)` in MiB for the process group led by `pid`, or `None` when either cannot
    /// be read: an unreadable GPU is not "nothing held".
    fn release_sample(&self, pid: Pid) -> Option<(Mib, Mib)>;
}

/// Time as the supervisor's caches see it.
pub(crate) trait HostClock: Send + Sync + Debug {
    /// The current availability window of the model list: it moves when the files and
    /// executables the list checks may have changed.
    fn availability_epoch(&self) -> u64;
}

/// The three seams a supervisor is built on.
#[derive(Clone, Debug)]
pub(crate) struct Host {
    pub process: Arc<dyn ProcessHost>,
    pub gpu: Arc<dyn GpuProbe>,
    pub clock: Arc<dyn HostClock>,
}

// Compiled on both targets: the seams keep one signature, whichever implementation answers.
const _: fn(&dyn ProcessHost, Child, Teardown) -> Termination =
    |host, child, teardown| host.terminate(child, teardown);
const _: fn(&dyn ProcessHost, Pid, Option<u64>) -> bool =
    |host, pid, birth| host.holder_alive(pid, birth);
const _: fn(&dyn ProcessHost, Pid, i32) -> io::Result<()> =
    |host, pid, adj| host.set_oom_score_adj(pid, adj);
const _: fn(&dyn ProcessHost, &ScopeRequest<'_>) -> Result<Placement, ScopeError> =
    |host, request| host.place_in_scope(request);
const _: fn(&dyn GpuProbe) -> Result<Mib, GpuError> = |gpu| gpu.free_mib();
const _: fn(&dyn GpuProbe) -> Result<CardMemory, GpuError> = |gpu| gpu.memory_mib();
const _: fn(&dyn GpuProbe, Pid) -> Option<(Mib, Mib)> = |gpu, pid| gpu.release_sample(pid);
const _: fn(&dyn HostClock) -> u64 = |clock| clock.availability_epoch();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let timeout = Duration::from_millis(1500);
        let utf8 = String::from_utf8(vec![0xff]).unwrap_err();
        let utf8_text = utf8.to_string();
        let cases = vec![
            (
                GpuError::Spawn(io()),
                "nvidia-smi failed: denied".to_owned(),
            ),
            (
                GpuError::TimedOut { timeout },
                "nvidia-smi timed out after 1500ms".to_owned(),
            ),
            (
                GpuError::ReapPrevious(io()),
                "reap previous GPU helper: denied".to_owned(),
            ),
            (
                GpuError::Wait(io()),
                "nvidia-smi wait failed: denied".to_owned(),
            ),
            (
                GpuError::ResponseTooLarge,
                "GPU helper response exceeds 1 MiB".to_owned(),
            ),
            (
                GpuError::Failed("no devices".into()),
                "nvidia-smi failed: no devices".to_owned(),
            ),
            (GpuError::Utf8(utf8), utf8_text),
            (
                GpuError::NoFreeValue,
                "nvidia-smi reported no free memory value".to_owned(),
            ),
            (GpuError::NoRows, "no GPU rows reported".to_owned()),
            (
                GpuError::MalformedRow,
                "malformed GPU row reported".to_owned(),
            ),
            (GpuError::NvmlUnavailable, "NVML unavailable".to_owned()),
            (
                GpuError::NvmlLibraryMissing,
                "NVIDIA NVML library unavailable".to_owned(),
            ),
            (
                GpuError::NvmlSymbolMissing(CString::from(c"nvmlInit_v2")),
                "NVML symbol \"nvmlInit_v2\" missing".to_owned(),
            ),
            (GpuError::NvmlInit, "nvmlInit_v2 failed".to_owned()),
            (
                GpuError::NvmlNoDevice { index: 3 },
                "no NVML device 3".to_owned(),
            ),
            (
                GpuError::NvmlCall {
                    call: "nvmlDeviceGetName",
                    code: 9,
                },
                "nvmlDeviceGetName failed with NVML error 9".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn a_utf8_error_prints_its_message_once() {
        let decoded = String::from_utf8(vec![b'a', 0xff]).unwrap_err();
        let decoder_message = decoded.to_string();
        let error = GpuError::Utf8(decoded);

        // The text is the decoder's own, as before the error type existed.
        assert!(!decoder_message.is_empty());
        assert_eq!(error.to_string(), decoder_message);
        let chain = crate::testkit::error_chain(&error);
        assert_eq!(
            chain.matches(&decoder_message).count(),
            1,
            "the message repeats down the chain: {chain:?}"
        );
    }
}
