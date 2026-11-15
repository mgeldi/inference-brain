//! A pair that fits nowhere on this PC (`left_out.too_big`), as the way an engine is chosen by hand
//! lists it: after the pairs that fit, with what it needs, never recommended. Its place is the one a
//! setup would ask at the pair's least context, which no judge has checked: the setup does not judge
//! the fit again (`setup::validate`), and the daemon's memory check at the start is the gate.

use super::{World, pair_of};
use crate::product::pairs::offer::Offer;
use crate::product::pairs::types::{Pair, PairRole, Placement, PlacementKind, SetupRoute};

/// The listed pair of `offer`, which fits nowhere on the PC of `world`.
pub(super) fn pair(world: &World<'_>, offer: &Offer) -> Pair {
    let mut pair = pair_of(world, offer, SetupRoute::OneButton, None);
    pair.role = PairRole::AlsoGood;
    pair.placement = Some(Placement {
        kind: kind_of(world, offer),
        context: offer.min_context,
        lowered_from: None,
        card_mib: None,
        ram_mib: None,
        gpu_layers: None,
        low_ram: false,
    });
    pair
}

/// Where a setup would ask the model to run: on the processor without a card whose memory is known,
/// the experts in system memory for a mixture of experts, else on the card.
fn kind_of(world: &World<'_>, offer: &Offer) -> PlacementKind {
    if world.pools.card_mib.is_none() {
        PlacementKind::Processor
    } else if offer.experts().is_some() {
        PlacementKind::ExpertsInMemory
    } else {
        PlacementKind::Card
    }
}
