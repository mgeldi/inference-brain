//! The body of `GET /gpu`, and the `gpu` part of `GET /dashboard`: one board's utilisation,
//! memory, temperature and power, with the clocks, throttle reasons, energy counter and the
//! processes holding device memory when NVML is the source, the word that the board cannot be
//! read, or the word that the daemon has not looked yet.
//!
//! The daemon builds a [`GpuDto`] and serializes it; the fields are declared in the order the
//! document has always listed its keys, and a reading that only NVML reports is left out of the
//! document, not written as `null`. The control plane keeps the DTO and asks it the seven numbers
//! it reads (`model_pid`, `model_memory_mib`, `memory_total_mib`, `memory_free_mib`,
//! `gpu_utilization_pct`, `power_draw_w`, `energy_mj`), so a board sample is never read back out of
//! its own text; each is `None` for a sample that is not a board.
use crate::units::Pid;
use serde::{Deserialize, Serialize};

/// What `GET /gpu` answers: a board, the reason there is none, or that nobody has looked yet.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum GpuDto {
    Board(Box<GpuBoardDto>),
    Unavailable(GpuUnavailableDto),
    /// Before the first observation of the board; the control plane publishes it.
    Pending(GpuPendingDto),
}

impl GpuDto {
    /// The body served until the first observation has run.
    pub(crate) fn pending() -> Self {
        Self::Pending(GpuPendingDto {
            available: false,
            error: "GPU observation pending",
        })
    }

    /// The board, when the sample is one: the two other shapes say nothing of a board.
    fn board(&self) -> Option<&GpuBoardDto> {
        match self {
            Self::Board(board) => Some(board),
            Self::Unavailable(_) | Self::Pending(_) => None,
        }
    }

    /// The process the board attributes to the model, `None` for a sample that is not a board and
    /// for a board with no model on it. Beside [`Self::model_memory_mib`] it tells a card with no
    /// model apart from a model whose holding the host did not report: a pid with no memory.
    pub(crate) fn model_pid(&self) -> Option<Pid> {
        self.board().and_then(|board| board.model_pid)
    }

    /// The device memory of the model's process, as the board listed it. `None` for a sample that
    /// is not a board, and for a board that does not list the process: unknown, not zero.
    pub(crate) fn model_memory_mib(&self) -> Option<u32> {
        self.board().and_then(|board| board.model_memory_mib)
    }

    /// The whole device memory of the board's card, `None` for a sample that is not a board. The
    /// row's `fit` asks this to name the card it judged against (`launcher::fit::row_memory`).
    pub(crate) fn memory_total_mib(&self) -> Option<u64> {
        self.board().map(|board| u64::from(board.memory_total_mib))
    }

    /// The device memory free on the board's card as it stands now, `None` for a sample that is
    /// not a board. Not the memory a restart of a model will have: that adds
    /// [`Self::model_memory_mib`] to this, capped at [`Self::memory_total_mib`].
    pub(crate) fn memory_free_mib(&self) -> Option<u64> {
        self.board().map(|board| u64::from(board.memory_free_mib))
    }

    /// The memory figures of the board: what the fit of a row judges by.
    pub(crate) fn memory(&self) -> BoardMemory {
        BoardMemory {
            memory_total_mib: self.memory_total_mib(),
            memory_free_mib: self.memory_free_mib(),
            model_pid: self.model_pid(),
            model_memory_mib: self.model_memory_mib().map(u64::from),
            model_share_mib: self
                .board()
                .and_then(|board| board.share.model_share_mib)
                .map(u64::from),
        }
    }

    /// The board's utilisation, `None` for a sample that is not a board.
    pub(crate) fn gpu_utilization_pct(&self) -> Option<u32> {
        self.board().map(|board| board.gpu_utilization_pct)
    }

    /// The board's power draw, `None` for a sample that is not a board.
    pub(crate) fn power_draw_w(&self) -> Option<f64> {
        self.board().map(|board| board.power_draw_w)
    }

    /// The board's running energy counter, which only NVML reports.
    pub(crate) fn energy_mj(&self) -> Option<u64> {
        self.board().and_then(|board| board.energy_mj)
    }

    /// The processes the board lists, for the control plane to mark with the lease holder each
    /// belongs to (`gpu::lease_holder`). `None` for a sample that is not a board and for a board
    /// that lists none (only NVML does).
    pub(crate) fn processes_mut(&mut self) -> Option<&mut [GpuProcessDto]> {
        match self {
            Self::Board(board) => board.processes.as_deref_mut(),
            Self::Unavailable(_) | Self::Pending(_) => None,
        }
    }
}

/// The memory figures of a board: the card, and what the daemon attributed to the model it runs.
/// The fit of the model list reads them off its own sample ([`GpuDto::memory`]) and the window
/// off the dashboard's `gpu` (which a sample that is not a board leaves all `None`), so both read
/// the board by one rule (`launcher::fit::board_holding`). Only the daemon can attribute: on
/// Windows the model's processes are its Job object's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct BoardMemory {
    pub memory_total_mib: Option<u64>,
    pub memory_free_mib: Option<u64>,
    pub model_pid: Option<Pid>,
    pub model_memory_mib: Option<u64>,
    /// The model's share of the card as the daemon attributed it (`gpu::model_share`): the
    /// reported figure, else the rise of this launch's load, else its estimate.
    pub model_share_mib: Option<u64>,
}

/// A board that was read. `cached` says the sample is the one a request up to a second ago
/// took; the memory attribution is computed again for every request.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GpuBoardDto {
    /// Always `true`.
    pub available: bool,
    pub cached: bool,
    pub index: u32,
    pub name: String,
    pub gpu_utilization_pct: u32,
    pub memory_utilization_pct: u32,
    pub memory_total_mib: u32,
    pub memory_used_mib: u32,
    pub memory_free_mib: u32,
    pub temperature_c: u32,
    pub power_draw_w: f64,
    pub power_limit_w: f64,
    pub model_pid: Option<Pid>,
    /// The device memory of the model's process or of its process group; `null` for no rows.
    pub model_memory_mib: Option<u32>,
    /// What the model's processes hold in **system** memory, in MiB: the resident part
    /// (`anon` + `shmem`) of the systemd scope the backend runs in, else the `VmRSS` of the
    /// backend's processes summed; on Windows the working sets of the backend's Job (mapped model
    /// pages in RAM included, as Task Manager counts them). `null` when the host cannot read it —
    /// no model on the board, no scope and no `/proc`, a process that is gone, a system that is
    /// neither Linux nor Windows. Never a guess: the figure is read
    /// from the kernel next to the device memory (`platform::machine::backend_resident_mib`).
    pub model_rss_mib: Option<u32>,
    /// What the model's **own files** the backend's processes have mapped, in MiB: the sum of the
    /// `Size` of every mapping of a file of the model — the artifact of its row and what lies
    /// beside it in its directory — read of the kernel's `smaps`
    /// (`platform::machine::backend_model_mapping`). The engine maps tables it reads on demand;
    /// this is how much of the model stands open. `null` when the host cannot say: no model on the
    /// board, a row that names no artifact, no `smaps` to read, a system that is not Linux. Served
    /// from a reading at most five seconds old (the walk of a 78 GiB mapping is the dearest read
    /// this document asks for).
    pub model_mapped_mib: Option<u32>,
    /// What of the mapped model files is **not in RAM right now**, in MiB: `model_mapped_mib` less
    /// the resident part (`Rss`) of the same mappings. What lies on the disk and is read when the
    /// engine touches it. `null` whenever `model_mapped_mib` is, and never a negative.
    pub model_disk_only_mib: Option<u32>,
    pub approval_pid: Option<Pid>,
    pub approval_memory_mib: Option<u32>,
    /// The running model's share of the card and of system memory, with where each came from
    /// (`gpu::model_share`); every key absent while no model runs.
    #[serde(flatten)]
    pub share: ModelShareDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphics_clock_mhz: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_clock_mhz: Option<u32>,
    /// The reasons the clocks are held down; an empty list is an idle board, an absent key an
    /// unknown mask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub throttle: Option<Vec<&'static str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_mj: Option<u64>,
    /// Every process holding device memory, largest first. Only NVML sees graphics clients as
    /// well as compute ones, so only its samples carry the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<GpuProcessDto>>,
}

/// The running model's share of the card (`model_share_mib`) and of system memory
/// (`model_ram_share_mib`), each with its source. Set by the control plane's observer, never by
/// the collector; a key is absent when there is no model or no figure to attribute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ModelShareDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_share_mib: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_share_source: Option<ShareSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_ram_share_mib: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_ram_share_source: Option<ShareSource>,
}

/// Where a share came from: the host's per-process figure, the rise of the launch's load, or the
/// launch's estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShareSource {
    Reported,
    LoadRise,
    Estimate,
}

/// One process holding device memory.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GpuProcessDto {
    pub pid: Pid,
    /// The process's name, or `?` when it is gone or unreadable.
    pub name: String,
    pub used_mib: u32,
    pub is_model: bool,
    /// The name of the GPU lease holder this process belongs to — it is the holder's process or
    /// one of its descendants — and absent for every other process. A borrower's GPU memory is
    /// usually held by children of the process the lease names, not by that process itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease_holder: Option<String>,
}

/// No board could be read: no driver, no tool, or an answer that was not a row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GpuUnavailableDto {
    /// Always `false`.
    pub available: bool,
    /// Always `false`: an error is never served from the cache.
    pub cached: bool,
    pub error: String,
}

/// The board has not been observed yet. Unlike [`GpuUnavailableDto`] it has no `cached` key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GpuPendingDto {
    /// Always `false`.
    pub available: bool,
    pub error: &'static str,
}

impl GpuUnavailableDto {
    pub(crate) fn new(error: &str) -> Self {
        Self {
            available: false,
            cached: false,
            error: error.to_string(),
        }
    }
}
