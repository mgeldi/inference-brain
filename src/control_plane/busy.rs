//! The refresher's pass, and what it still does while the lifecycle lock is held: a stop or a start
//! holds it for as long as the model takes, and the figures of the machine (the card, the memory,
//! the processor's power) are none of the Supervisor's to wait for.
//!
//! Start at [`ControlPlane::refresh_or_observe`]. A free lock is the full refresh; a held one leaves
//! the published document as it is but for the board and the `host` part. The model's share of the
//! card needs the Supervisor to be measured, so the last one is carried over: what other programs
//! held then is taken off what is in use now, and it falls as the model's memory comes back.

use super::{ControlPlane, host_memory};
use crate::protocol::gpu::GpuDto;
use crate::supervisor::Supervisor;
use crate::sync::{LockExt, RwLockExt};
use crate::units::Pid;
use std::sync::{Arc, Mutex};

impl ControlPlane {
    /// The full refresh when the Supervisor is free, else the machine's own figures.
    pub(super) fn refresh_or_observe(
        &self,
        supervisor: &Arc<Mutex<Supervisor>>,
        sample_gpu: impl FnOnce(Option<Pid>, Option<Pid>) -> GpuDto,
    ) {
        if !self.try_refresh(supervisor) {
            self.observe_machine(sample_gpu);
        }
    }

    /// [`ControlPlane::refresh`] without waiting for the Supervisor; `false` when it was held.
    fn try_refresh(&self, supervisor: &Arc<Mutex<Supervisor>>) -> bool {
        if supervisor.try_lock_recover().is_none() {
            return false;
        }
        // best effort: the outcome stays readable as `configuration.last_error`
        let _ = self.reload_config(supervisor);
        let Some(reads) = supervisor
            .try_lock_recover()
            .map(|guard| guard.kv_shape_reads())
        else {
            return false;
        };
        reads.run();
        let Some(parts) = supervisor
            .try_lock_recover()
            .map(|guard| guard.control_snapshot())
        else {
            return false;
        };
        self.publish_parts(parts);
        true
    }

    fn observe_machine(&self, sample_gpu: impl FnOnce(Option<Pid>, Option<Pid>) -> GpuDto) {
        let (model, approval) = match &self.published.read_recover().gpu {
            GpuDto::Board(board) => (board.model_pid, board.approval_pid),
            GpuDto::Unavailable(_) | GpuDto::Pending(_) => (None, None),
        };
        let mut gpu = sample_gpu(model, approval);
        let memory = (self.host_memory)();
        let mut host = self.host_cpu.lock_recover().host_dto();
        host_memory::fill(&mut host, memory);
        let mut published = self.published.write_recover();
        carry_share(&published.gpu, &mut gpu);
        published.gpu = gpu;
        published.host = host;
    }
}

/// Puts the model's share of `before` on the board `now`, less what has come back since.
fn carry_share(before: &GpuDto, now: &mut GpuDto) {
    let (GpuDto::Board(before), GpuDto::Board(now)) = (before, now) else {
        return;
    };
    now.share = before.share;
    now.share.model_share_mib = before.share.model_share_mib.map(|share| {
        let others = before.memory_used_mib.saturating_sub(share);
        share.min(now.memory_used_mib.saturating_sub(others))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_plane::gpu_samples;
    use std::sync::atomic::AtomicBool;

    fn board(used: u32, share: Option<u32>) -> GpuDto {
        let mut gpu = gpu_samples::sampled(50, 100.0, None);
        if let GpuDto::Board(board) = &mut gpu {
            board.memory_used_mib = used;
            board.share.model_share_mib = share;
        }
        gpu
    }

    fn figures(gpu: &GpuDto) -> (u32, Option<u32>) {
        match gpu {
            GpuDto::Board(board) => (board.memory_used_mib, board.share.model_share_mib),
            GpuDto::Unavailable(_) | GpuDto::Pending(_) => (0, None),
        }
    }

    #[test]
    fn the_board_moves_while_the_supervisor_is_held_and_the_share_falls_with_it() {
        let config =
            crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
            config, None, false, None,
        )));
        let (plane, _receiver) =
            ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
        plane.refresh(&supervisor);
        plane.published.write_recover().gpu = board(22_000, Some(20_000));

        let held = supervisor.lock_recover();
        for (used, share) in [(22_000, 20_000), (12_000, 10_000), (1_500, 0)] {
            plane.refresh_or_observe(&supervisor, |_, _| board(used, None));
            let seen = figures(&plane.published.read_recover().gpu);
            assert_eq!(seen, (used, Some(share)));
            plane.published.write_recover().gpu = board(22_000, Some(20_000));
        }
        drop(held);

        plane.refresh_or_observe(&supervisor, |_, _| {
            unreachable!("a free supervisor is refreshed")
        });
    }
}
