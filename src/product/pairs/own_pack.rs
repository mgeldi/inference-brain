//! Where a pack of an engine's own format runs (a Basalt `.basalt` file): from the floor the
//! candidate states, against the pools of the PC. Start at [`place`].
//!
//! A pack holds the weights, the tokenizer, the template, the drafter and the picture reader in one
//! file, and states no head shapes: the judge has no cache size to work out a launch from, and the
//! engine places the pack by itself (Basalt's expert cache `auto` fills what the card has left, the
//! experts the card does not hold wait in page-locked RAM). What the candidate states is the load,
//! **measured** with the pack ready: its `floor` (system memory, and system memory with the card; the
//! card's share is the difference), with the hardware, the build and the method beside it in
//! `pairs/candidates.toml`. So the rule is the floor against the two budgets of
//! [`Pools`] and no other: the card less its reserve ([`Pools::card_budget`]) and the system memory
//! less its quarter ([`Pools::ram_budget`]), the margins every other placement of the judge keeps.
//!
//! **The place is `Card`.** It is the one kind whose row carries no placement field
//! (`chain::fields_of`): a Basalt row names the file and leaves the placement to the engine's own
//! expert cache (`--expert-cache auto`), where `ExpertsInMemory` would write `moe_experts_in_ram` and
//! a `-ub` batch argument into the row. The figures of the placement are the floor's, the card's and
//! the system memory's. **The memory
//! (context) is the candidate's own and is never lowered**: the floor does not count the cache and a
//! pack states no figure per token to size one from, so the start's memory check and the engine
//! decide what a launch holds.
//!
//! **A pack's speed is a measurement or nothing** (`speed::estimated_tps_at`): there is no shape to
//! estimate from. The figures are the two recipes of `pairs/measured/`, which `speed::speed_of`
//! reads by the class rule of every measurement with one change (`measured_for_pack`): the card
//! must be within a factor of two of the measured one (and the same number of cards), but the class
//! of **system memory is the pack's own floor** and not a factor of two around the 91 GiB the figures
//! were taken on. The floor is what [`place`] has already checked, so a figure measured on a bigger
//! PC holds for every PC that meets the floors on the same class of card: the 27B pack keeps all but
//! 2.4 GiB of token embedding on the card, its speed does not depend on system memory, and it gets
//! its figure on a PC of 32 GiB; Flash-Next keeps 40.3 GiB in memory, so its floor excludes a small
//! PC by itself. A PC of another card class (more than twice or less than half of the 32 GB one)
//! gets no figure and no estimate, and its pair, which no speed can place, is listed with its needs
//! among those that fit nowhere. The card the engine runs on is `Machine::runs`'s, asked by the
//! ranking before the judge.

use super::judge::Pools;
use super::offer::Offer;
use super::types::{Placement, PlacementKind};

/// Where `offer`, a pack, runs on a machine with `pools`: on the card, with the figures of its
/// floor, when the card less its reserve holds the card's share of the floor and the system memory
/// less its reserve holds the rest. `None` for a candidate that is no pack, for a pack that states
/// no floor, for a PC with no card or no system memory read, and for a PC below the floor.
pub(super) fn place(offer: &Offer, pools: &Pools) -> Option<Placement> {
    let floor = offer.floor.filter(|_| offer.is_own_pack())?;
    let card_mib = floor.memory_mib.saturating_sub(floor.ram_mib);
    // Strata states physical hardware classes, including headroom for its expert cache.
    let holds = if offer.is_strata_pack() {
        pools.card_mib? >= card_mib && pools.ram_mib? >= floor.ram_mib
    } else {
        pools.card_budget()? >= card_mib && pools.ram_budget()? >= floor.ram_mib
    };
    holds.then_some(Placement {
        kind: PlacementKind::Card,
        context: offer.context,
        lowered_from: None,
        card_mib: Some(card_mib),
        ram_mib: Some(floor.ram_mib),
        gpu_layers: None,
        low_ram: false,
    })
}
