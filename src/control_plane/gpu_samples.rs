//! The board samples a test hands the observer: the three shapes `/gpu` serves, as the DTOs the
//! collector builds. A test never writes the board's text; the byte shape of that text is pinned
//! where the DTO is built (`gpu::wire_tests`) and by `wire_tests` of this plane. The DTOs are
//! portable, so a test of the plain board reading (`gpu_point_tests`) uses them on every target;
//! only `board`, which names the model's process memory, is for the unix-gated observer tests.

use crate::protocol::gpu::{GpuBoardDto, GpuDto, GpuUnavailableDto};
#[cfg(unix)]
use crate::units::Pid;

/// One card's readings, the fields every board sample of a test has in common.
fn fields() -> GpuBoardDto {
    GpuBoardDto {
        available: true,
        cached: false,
        index: 0,
        name: "Synthetic Board".into(),
        gpu_utilization_pct: 25,
        memory_utilization_pct: 3,
        memory_total_mib: 32_607,
        memory_used_mib: 2_290,
        memory_free_mib: 30_317,
        temperature_c: 40,
        power_draw_w: 26.1,
        power_limit_w: 480.0,
        model_pid: None,
        model_memory_mib: None,
        model_rss_mib: None,
        model_mapped_mib: None,
        model_disk_only_mib: None,
        approval_pid: None,
        approval_memory_mib: None,
        share: crate::protocol::gpu::ModelShareDto::default(),
        graphics_clock_mhz: None,
        memory_clock_mhz: None,
        throttle: None,
        energy_mj: None,
        processes: None,
    }
}

/// A board that was read, listing `model_memory_mib` as the device memory of the model's process
/// (`None`: the card does not list it, which is unknown and not zero). Only the observer tests
/// ask for it, and they sit behind the unix gate of this plane.
#[cfg(unix)]
pub(super) fn board(model_memory_mib: Option<u32>) -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        model_memory_mib,
        ..fields()
    }))
}

/// A board with the model's process on it and no device memory listed for it: the host names the
/// process and does not attribute memory to it (`nvidia-smi` on WDDM, WSL), which is an unreadable
/// holding and not a model that holds nothing.
#[cfg(unix)]
pub(super) fn board_with_unlisted_holding() -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        model_pid: Some(Pid::from(4_242)),
        model_memory_mib: None,
        ..fields()
    }))
}

/// The same board with the three numbers the telemetry ring samples, `energy_mj` for a card whose
/// counter NVML reports (`None` for the `nvidia-smi` path, which has none).
pub(super) fn sampled(util: u32, power_w: f64, energy_mj: Option<u64>) -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        gpu_utilization_pct: util,
        power_draw_w: power_w,
        energy_mj,
        ..fields()
    }))
}

/// The shape `/gpu` serves before the first observation has run.
pub(super) fn pending() -> GpuDto {
    GpuDto::pending()
}

/// The shape `/gpu` serves when no board could be read.
pub(super) fn unavailable(error: &str) -> GpuDto {
    GpuDto::Unavailable(GpuUnavailableDto::new(error))
}
