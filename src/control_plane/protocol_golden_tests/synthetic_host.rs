//! The host a golden test runs its supervisor on. The goldens pin what a daemon answers, so they
//! must not depend on the GPU of the machine that runs them: here the card is readable, idle and
//! roomy (24000 of 32000 MiB free, nothing held by any process group), the availability window
//! of the model list never moves, and processes are the system's, because the fixtures run real
//! fake servers.
use crate::platform::host::{CardMemory, GpuError, GpuProbe, Host, HostClock};
use crate::process_lifecycle::SystemProcessHost;
use crate::units::{Mib, Pid};
use std::sync::Arc;

const TOTAL_MIB: u64 = 32_000;
const FREE_MIB: u64 = 24_000;

/// A card with the same answer for every question, whatever the machine has.
#[derive(Debug)]
struct IdleCard;

impl GpuProbe for IdleCard {
    fn free_mib(&self) -> Result<Mib, GpuError> {
        Ok(Mib::from(FREE_MIB))
    }

    fn memory_mib(&self) -> Result<CardMemory, GpuError> {
        Ok(CardMemory {
            total: Mib::from(TOTAL_MIB),
            free: Mib::from(FREE_MIB),
        })
    }

    fn release_sample(&self, _pid: Pid) -> Option<(Mib, Mib)> {
        Some((Mib::from(FREE_MIB), Mib::from(0)))
    }
}

#[derive(Debug)]
struct FixedWindow;

impl HostClock for FixedWindow {
    fn availability_epoch(&self) -> u64 {
        0
    }
}

pub(crate) fn synthetic_host() -> Host {
    Host {
        process: Arc::new(SystemProcessHost),
        gpu: Arc::new(IdleCard),
        clock: Arc::new(FixedWindow),
    }
}
