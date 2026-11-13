//! The screen reserve of a Pack row: the floor the setup writes, and the notice a hand-written
//! row below it carries.
//!
//! The setup writes `--vram-reserve-mib` as [`floor_mib`] of the card (`pairs::prepared`): the
//! card keeps 1 GiB, or a sixteenth of itself when that is more, for the desktop and the browser.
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

/// The reserve the setup writes for a card of `card_mib`, and the floor below which a Pack row
/// carries the notice.
pub(crate) fn floor_mib(card_mib: u64) -> u64 {
    SCREEN_RESERVE_MIN_MIB.max(card_mib / SCREEN_RESERVE_DIVISOR)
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
