//! The machine-facing seams a `Supervisor` is built on, and the system implementations a daemon
//! runs with. `platform::host` defines the seams; a test builds a supervisor on a fake `Host`
//! instead (`tests::fake_host`).

use crate::gpu::SystemGpuProbe;
use crate::platform::host::{Host, HostClock};
use crate::process_lifecycle::SystemProcessHost;
use std::sync::Arc;

/// How long a cached model list may keep an availability answer (file and
/// executable checks) before the disk is looked at again.
const MODELS_AVAILABILITY_TTL_MS: u64 = 5_000;

/// The wall clock, in windows of [`MODELS_AVAILABILITY_TTL_MS`].
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SystemClock;

impl HostClock for SystemClock {
    fn availability_epoch(&self) -> u64 {
        crate::clock::unix_ms() / MODELS_AVAILABILITY_TTL_MS
    }
}

/// The processes, GPU and clock of the machine the daemon runs on.
pub(super) fn system_host() -> Host {
    Host {
        process: Arc::new(SystemProcessHost),
        gpu: Arc::new(SystemGpuProbe),
        clock: Arc::new(SystemClock),
    }
}
