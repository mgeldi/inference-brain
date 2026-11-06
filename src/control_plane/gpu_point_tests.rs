//! One board sample as the telemetry ring records it: `observation::gpu_point` reads the three
//! numbers off the collector's DTO, so it is plain data and builds on every target. The board
//! shapes are the `gpu_samples` fixtures, the same ones the unix route tests of this plane use.
use super::gpu_samples;
use super::observation::gpu_point;
use crate::telemetry_history::GpuPoint;

/// The three numbers the ring samples, read off the collector's DTO: what a shape does not
/// have is `None`, which the ring writes as `null`, and not a zero.
#[test]
fn gpu_point_reads_what_the_sample_has() {
    // NVML reports all three.
    assert_eq!(
        gpu_point(&gpu_samples::sampled(97, 478.2, Some(123_456_789))),
        GpuPoint {
            util: Some(97),
            power_w: Some(478.2),
            energy_mj: Some(123_456_789),
        }
    );
    // Read through nvidia-smi: no energy counter.
    assert_eq!(
        gpu_point(&gpu_samples::sampled(3, 60.0, None)),
        GpuPoint {
            util: Some(3),
            power_w: Some(60.0),
            energy_mj: None,
        }
    );
    // The pending body and a board that could not be read say nothing of a board.
    let nothing = GpuPoint {
        util: None,
        power_w: None,
        energy_mj: None,
    };
    assert_eq!(gpu_point(&gpu_samples::pending()), nothing);
    assert_eq!(gpu_point(&gpu_samples::unavailable("no GPU")), nothing);
}
