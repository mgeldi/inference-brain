//! The screen reserve of a Pack row: the floor the setup writes, and the notice a hand-written
//! row below it carries.
//!
//! The card keeps [`floor_mib`] — 1 GiB, or a sixteenth of itself when that is more — for the
//! desktop and the browser, and the setup writes `--vram-reserve-mib` as [`launch_mib`], a little
//! more, because the engine spends part of its reserve (`pairs::prepared`).
//! A hand-written Pack row (Strata, PolyStrata) states any value, and the fit counts it against
//! the card's live free memory, which is arithmetically honest. It does not tell that the same
//! card gets two yardsticks. [`short`] adds that one sentence: a row that fits and states less
//! than the floor carries the figures. **The verdict is not moved, nothing is refused or raised**:
//! no start has failed at a low reserve (1500 MiB ran), a card with no screen on it needs none,
//! and the engine uses the value as stated.
//!
//! Two measurements, on one engine and one card (RTX 5090, 32607 MiB): the engine spends about
//! 600 MiB of its reserve once it has sized its cache. 1500 MiB stated left 866 MiB free; the
//! floor, 2037 MiB, left about 1438 MiB. What a short reserve does to the person is not measured,
//! so no text names stutter or paging. Start at [`short`].

use super::pack;
use crate::backend_kind::fit_rules::PackFigures;
use crate::launcher::preflight::MemoryFacts;
use crate::protocol::models::{FitReserveDto, FitVerdict};

/// The least the card keeps for the desktop and the browser, in MiB.
pub(crate) const SCREEN_RESERVE_MIN_MIB: u64 = 1_024;
/// The card keeps this fraction of itself (1 in `SCREEN_RESERVE_DIVISOR`) when that is more than
/// `SCREEN_RESERVE_MIN_MIB`.
pub(crate) const SCREEN_RESERVE_DIVISOR: u64 = 16;

/// The floor below which a Pack row carries the notice, and the share of the card the fit and the
/// recommendation keep off it.
pub(crate) fn floor_mib(card_mib: u64) -> u64 {
    SCREEN_RESERVE_MIN_MIB.max(card_mib / SCREEN_RESERVE_DIVISOR)
}

/// The setup's launch reserve is a twelfth of the card where that is more than the floor.
pub(crate) const LAUNCH_RESERVE_DIVISOR: u64 = 12;

/// The least `--vram-reserve-mib` the setup writes on any card, MiB: the twelfth of a 32 GB card,
/// the first value that left the owner's screen steady (2026-11-14). What the desktop, the browser
/// and the chat apps need does not shrink with the card, so a 24 GB card (a twelfth: 2047 MiB, the
/// value that flickered) and a 16 GB card (1364 MiB) get this too; the maintainer decided it on
/// 2026-11-14. Every Strata launch leaves at least this when its row states no reserve
/// (`backends::strata`); every Edge0 launch leaves its own 4096 MiB (`backends::edge0`).
pub(crate) const LAUNCH_RESERVE_MIN_MIB: u64 =
    crate::backend_kind::fit_rules::STRATA_LAUNCH_RESERVE_MIB;

/// The `--vram-reserve-mib` the setup writes for a card of `card_mib`: [`LAUNCH_RESERVE_MIN_MIB`],
/// or a twelfth of the card when that is more. The engine spends about 600 MiB of its reserve once
/// it has sized its cache, so the floor of a 32 GB card (2037 MiB) left only 1.4 to 1.75 GiB free,
/// and with a browser, chat apps and the desktop growing after the load the card stood at 31.6 of
/// 31.8 GiB and the owner's screen flickered (2026-11-14). 2717 MiB there leaves about 2 GiB.
pub(crate) fn launch_mib(card_mib: u64) -> u64 {
    LAUNCH_RESERVE_MIN_MIB
        .max(floor_mib(card_mib))
        .max(card_mib / LAUNCH_RESERVE_DIVISOR)
}

/// `memory` with its card emptied of every model and every other program, less [`floor_mib`]:
/// the card a Pack row's parts are placed on, so the figure the window says for what the model
/// needs on the card does not move with what runs (`fit::rules::placed`). The recommendation's
/// `pairs::judge::memory_of` is the same card. A card of unknown size stays unknown.
pub(crate) fn emptied(memory: &MemoryFacts) -> MemoryFacts {
    MemoryFacts {
        vram_free_mib: memory
            .vram_total_mib
            .map(|total| total.saturating_sub(floor_mib(total))),
        engine_holds_mib: None,
        ..*memory
    }
}

/// The notice of a Pack row that the card holds (`gpu` or `system_memory`) and whose stated
/// reserve is below the floor of the card; `None` where the row states no reserve, the card's size
/// is unknown, or the row does not fit.
pub(crate) fn short(figures: PackFigures, memory: &MemoryFacts) -> Option<FitReserveDto> {
    let placed = matches!(
        pack::verdict(figures, memory),
        FitVerdict::Gpu | FitVerdict::SystemMemory
    );
    let stated = figures.reserve_mib?;
    let floor = floor_mib(memory.vram_total_mib?);
    (placed && stated < floor).then_some(FitReserveDto {
        stated_mib: stated,
        floor_mib: floor,
    })
}
