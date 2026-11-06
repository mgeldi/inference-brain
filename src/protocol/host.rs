//! The body of `GET /host`: what the daemon reads of the machine it runs on, apart from any
//! model. Today that is the CPU package's power and the machine's memory.
//!
//! The source is known before its first reading, the power only while the source can be read, and
//! without a source the body is an empty object: an unknown key is absent, never `null`. The two
//! memory keys are read by `control_plane::host_memory`, which asks the system once a publish; a
//! system that does not report its memory leaves both out, as every unknown key of this document
//! is left out.
use serde::Serialize;

/// The `host` component of the published snapshot.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct HostDto {
    /// The package's power in watts, to a tenth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_power_w: Option<f64>,
    /// `rapl` or `hwmon`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_source: Option<String>,
    /// The machine's installed memory in MiB, the kernel's `MemTotal`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_total_mib: Option<u64>,
    /// What stands in use of it, in MiB: the installed size less what the kernel counts as free
    /// for a new process (`MemAvailable`), so every process of the machine is counted and the
    /// page cache is not. Absent where the total is, as on a host the system says nothing of, and
    /// on a kernel that names no available figure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_used_mib: Option<u64>,
}
