//! The running model's share of the card and of system memory, as the window draws it: always a
//! figure while a model the daemon started is loaded, and always the best source there is.
//!
//! A board that lists the model's processes reports the share (`reported`). `nvidia-smi` under the
//! Windows display driver model (WDDM) names the processes and lists no memory for any of them; there
//! the system-memory share is the working set of the backend's Job (`reported`, mapped model pages
//! in RAM included, as Task Manager shows them), and where a figure is not read the share is what this
//! launch's load took: the free card memory the supervisor read just before the spawn less the free
//! memory now (`load_rise`), and the same of the machine's memory in use. The rise is taken while
//! the model loads, and once it is ready it never falls below its first ready reading and follows
//! the rise up: llama.cpp and vLLM take more of the card after they report ready (Mistral Small
//! read 13.5 GB as the model and 8.1 as other programs that held about 2.7, 2026-11-14), and the
//! window shows the loaded model's share in the model's colour with a real figure. A program
//! started later is counted as the model only within the card's check below, which caps the share
//! at the launch's estimate plus the tolerance; system memory keeps its first ready reading. Without a baseline (a reading that failed) the row's own estimate
//! stands in (`estimate`). Every figure is clamped to what is in use, so the model's part and the
//! other programs' part are one sum.
//!
//! The card's rise drives every fit verdict (`launcher::fit::board_holding`), and other programs
//! move the card's memory during a load too: a game that exits makes the rise too small, one that
//! starts makes it too large. So the card's rise is checked against the launch's own estimate:
//! a rise below it by more than [`RISE_TOLERANCE_PCT`] is the estimate (`estimate`), and a rise
//! above it by more is capped at the estimate plus that tolerance. A launch with no estimate (a
//! Strata row) keeps its rise, but a rise of nothing is no figure at all, never a share of 0 for a
//! model that holds memory: the fit then reads the card's use, as it does without a share. The
//! baseline is the first card's, as the board is (a model split over two cards is measured on
//! card 0 alone).
//!
//! Start at [`ModelShare::attribute`]. Pure over the board and the figures it is handed; every
//! platform.

use crate::protocol::gpu::{GpuBoardDto, GpuDto, ModelShareDto, ShareSource};
use crate::units::{Generation, Mib};

/// How far the card's rise may stray from the launch's estimate, in percent of the estimate, and
/// still be the model's. The estimate sums the weights, the K/V cache, the projector and the
/// overhead the fit planned; an engine's own buffers (its CUDA context, the compute graph) move a
/// real load from it by a few GiB at most, well inside half of any model that loads. A rise
/// outside half of the estimate is another program's memory moving during the load.
const RISE_TOLERANCE_PCT: u64 = 50;

/// Whether the host lists no per-process device memory, so the share is the load's rise and the
/// baseline is worth its `nvidia-smi` call: Windows, where `nvidia-smi` under WDDM names the
/// engine's process with no memory. Elsewhere the board reports the share itself.
pub(crate) const CARD_BASELINE_NEEDED: bool = cfg!(windows);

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
    card_measured: Option<Mib>,
}

/// One pool's inputs: what the host reported, the rise now, what is in use and the estimate.
struct Pool {
    reported: Option<u64>,
    rise_now: Option<u64>,
    used: u64,
    estimate: Option<u64>,
    /// Whether the rise is checked against the estimate ([`rise_share`]): the card's, which
    /// drives the fit verdicts.
    checked: bool,
}

impl ModelShare {
    /// What the ready launch `generation` was measured to hold on the card (its load's rise), for
    /// a stop on a host that lists no memory for it. An estimate is no measurement and gives none.
    pub(crate) fn measured_card_mib(&self, generation: Option<Generation>) -> Option<Mib> {
        self.card_measured
            .filter(|_| generation.is_some() && self.generation == generation)
    }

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
            checked: true,
        };
        let ram = ram_pool(board, reading);
        let (card_mib, card_source) = settle(&card, reading.ready, &mut self.card_at_ready);
        self.card_measured = card_mib
            .filter(|mib| reading.ready && *mib > 0 && card_source == Some(ShareSource::LoadRise))
            .map(|mib| Mib::from(u64::from(mib)));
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
        checked: false,
    })
}

/// The share of one pool and where it came from: the host's report, else the rise of the load
/// (kept from the first ready reading in `at_ready`, checked against the estimate where the pool
/// asks it), else the estimate; clamped to the use.
fn settle(
    pool: &Pool,
    ready: bool,
    at_ready: &mut Option<u64>,
) -> (Option<u32>, Option<ShareSource>) {
    let (mib, source) = if let Some(reported) = pool.reported {
        (reported, ShareSource::Reported)
    } else if let Some(rise) = pool.rise_now {
        let kept = if ready {
            let first = *at_ready.get_or_insert(rise);
            // The card follows the rise up within its check; system memory, unchecked, keeps its
            // first ready reading (a browser opened later is not the model).
            if pool.checked { first.max(rise) } else { first }
        } else {
            rise
        };
        let Some(share) = rise_share(pool, kept.min(pool.used), ready) else {
            return (None, None);
        };
        share
    } else if let Some(estimate) = pool.estimate {
        (estimate, ShareSource::Estimate)
    } else {
        return (None, None);
    };
    let clamped = u32::try_from(mib.min(pool.used)).unwrap_or(u32::MAX);
    (Some(clamped), Some(source))
}

/// The share a `rise`, already within the use, gives the pool: as it is where the pool is not
/// checked; else checked against the launch's estimate ([`RISE_TOLERANCE_PCT`]). A rise above the
/// estimate by more is capped there, while it loads too; once the launch is ready, a rise below it
/// by more is the estimate. Without an estimate the rise stands, and a ready rise of nothing is no
/// figure (`None`).
fn rise_share(pool: &Pool, rise: u64, ready: bool) -> Option<(u64, ShareSource)> {
    if !pool.checked {
        return Some((rise, ShareSource::LoadRise));
    }
    let Some(estimate) = pool.estimate.filter(|estimate| *estimate > 0) else {
        return (rise > 0 || !ready).then_some((rise, ShareSource::LoadRise));
    };
    let slack = estimate.saturating_mul(RISE_TOLERANCE_PCT) / 100;
    if ready && rise < estimate.saturating_sub(slack) {
        return Some((estimate, ShareSource::Estimate));
    }
    Some((
        rise.min(estimate.saturating_add(slack)),
        ShareSource::LoadRise,
    ))
}
