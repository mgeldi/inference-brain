//! The running model's share of the card and of system memory, as the window draws it: always a
//! figure while a model the daemon started is loaded, and always the best source there is.
//!
//! A board that lists the model's processes reports the share (`reported`). `nvidia-smi` under the
//! Windows display driver model (WDDM) names the processes and lists no memory for any of them; there
//! the system-memory share is the working set of the backend's Job (`reported`, mapped model pages
//! in RAM included, as Task Manager shows them), and where a figure is not read the share is what this
//! launch's load took: the free card memory the supervisor read just before the spawn less the free
//! memory now (`load_rise`), and the same of the machine's memory in use. The rise is taken while
//! the model loads and kept from the first reading after it is ready, so a program started later is
//! never counted as the model. Without a baseline (a reading that failed) the row's own estimate
//! stands in (`estimate`). Every figure is clamped to what is in use, so the model's part and the
//! other programs' part are one sum.
//!
//! Start at [`ModelShare::attribute`]. Pure over the board and the figures it is handed; every
//! platform.

use crate::protocol::gpu::{GpuBoardDto, GpuDto, ModelShareDto, ShareSource};
use crate::units::Generation;

/// What was free on the card and in use of the machine's memory just before the model's spawn,
/// read by the supervisor after the card was released by the model before it. `None` for a
/// figure that could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LaunchBaseline {
    pub(crate) card_free_mib: Option<u64>,
    pub(crate) ram_used_mib: Option<u64>,
}

/// The figures one observation hands the attribution beside the board.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ShareReading {
    /// The launch the board describes; a new one starts the rise over.
    pub(crate) generation: Option<Generation>,
    /// Whether the launch reported ready: from then on the rise is kept as it was.
    pub(crate) ready: bool,
    pub(crate) baseline: LaunchBaseline,
    /// The machine's memory in use now (`host.memory_used_mib`).
    pub(crate) ram_used_mib: Option<u64>,
    /// The launch's own estimate, on the card and in system memory (the row's `fit.split`).
    pub(crate) estimate_card_mib: Option<u64>,
    pub(crate) estimate_ram_mib: Option<u64>,
}

/// The rise of one launch, kept from its first ready reading.
#[derive(Debug, Default)]
pub(crate) struct ModelShare {
    generation: Option<Generation>,
    card_at_ready: Option<u64>,
    ram_at_ready: Option<u64>,
}

/// One pool's inputs: what the host reported, the rise now, what is in use and the estimate.
struct Pool {
    reported: Option<u64>,
    rise_now: Option<u64>,
    used: u64,
    estimate: Option<u64>,
}

impl ModelShare {
    /// Writes the model's share of the card and of system memory into `gpu`'s board. A sample
    /// that is not a board, or a board with no model on it, carries no share.
    pub(crate) fn attribute(&mut self, gpu: &mut GpuDto, reading: &ShareReading) {
        if self.generation != reading.generation {
            *self = Self {
                generation: reading.generation,
                ..Self::default()
            };
        }
        let GpuDto::Board(board) = gpu else {
            return;
        };
        if board.model_pid.is_none() {
            board.share = ModelShareDto::default();
            return;
        }
        let card = Pool {
            reported: board.model_memory_mib.map(u64::from),
            rise_now: reading
                .baseline
                .card_free_mib
                .map(|before| before.saturating_sub(u64::from(board.memory_free_mib))),
            used: u64::from(board.memory_used_mib),
            estimate: reading.estimate_card_mib,
        };
        let ram = ram_pool(board, reading);
        let (card_mib, card_source) = settle(&card, reading.ready, &mut self.card_at_ready);
        let (ram_mib, ram_source) = ram.map_or((None, None), |pool| {
            settle(&pool, reading.ready, &mut self.ram_at_ready)
        });
        board.share = ModelShareDto {
            model_share_mib: card_mib,
            model_share_source: card_source,
            model_ram_share_mib: ram_mib,
            model_ram_share_source: ram_source,
        };
    }
}

/// System memory's inputs; `None` when the host names no memory in use.
fn ram_pool(board: &GpuBoardDto, reading: &ShareReading) -> Option<Pool> {
    let used = reading.ram_used_mib?;
    Some(Pool {
        reported: board.model_rss_mib.map(u64::from),
        rise_now: reading
            .baseline
            .ram_used_mib
            .map(|before| used.saturating_sub(before)),
        used,
        estimate: reading.estimate_ram_mib,
    })
}

/// The share of one pool and where it came from: the host's report, else the rise of the load
/// (kept from the first ready reading in `at_ready`), else the estimate; clamped to the use.
fn settle(
    pool: &Pool,
    ready: bool,
    at_ready: &mut Option<u64>,
) -> (Option<u32>, Option<ShareSource>) {
    let (mib, source) = if let Some(reported) = pool.reported {
        (reported, ShareSource::Reported)
    } else if let Some(rise) = pool.rise_now {
        let kept = if ready {
            *at_ready.get_or_insert(rise)
        } else {
            rise
        };
        (kept, ShareSource::LoadRise)
    } else if let Some(estimate) = pool.estimate {
        (estimate, ShareSource::Estimate)
    } else {
        return (None, None);
    };
    let clamped = u32::try_from(mib.min(pool.used)).unwrap_or(u32::MAX);
    (Some(clamped), Some(source))
}
