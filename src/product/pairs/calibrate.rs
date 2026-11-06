//! How far off an estimate is **on this PC**, worked out from what this PC has measured: the factor
//! an estimate is multiplied by. Start at `factors`.
//!
//! The constants of `speed`'s estimate were fitted on one rig. On another PC of the same class they
//! can be off by tens of percent, while that PC may already have measured figures — the shipped
//! `pairs/measured/`, the recipes of `<data root>/recipes`, its own use (`usage`) — of **other**
//! candidates. Each of those says what an estimate is worth here: its measured figure over the
//! estimate the same candidate would be given **here**, at an empty context. Which figures count is
//! the rule `speed` already has — `measured_for` accepts the figure for this PC (the class rule of the
//! engine ranking) and the rig the figure was taken on must place the candidate as this PC places it
//! (`same_placement`) — **plus one of its own**: the rig must be this PC's *own hardware*, to the
//! MiB — the same number of cards, the rig's card exactly this PC's largest card's MiB, and, where
//! the placement reads system memory, the rig's memory exactly this PC's ([`own_hardware`]) —
//! because **a calibration speaks only for the hardware it was measured on, and a memory size names
//! no card**: cards of 32 GB differ by a factor of two in bandwidth (a Tesla V100 at 900 GB/s reports
//! the same 32510 to 32768 MiB an RTX 5090 at 1792 GB/s reports as 32607), and a tolerance, however
//! small, admits one card's figures to calibrate another's. A figure that passes the class rule and
//! not this one is still shown as the measured speed of its own candidate — `measured_for` is
//! untouched — it only does not calibrate the rest. The **median** of the ratios of one placement
//! kind is its factor; a kind with fewer than [`MIN_FIGURES`] figures has none, and the factor is
//! clamped to [`MIN_FACTOR`]..=[`MAX_FACTOR`]: one rig's figures may not move an estimate by more than
//! a factor of two.
//!
//! **The depth.** The estimate a figure is compared with is the estimate at a depth of nothing,
//! because that is the context the figures were taken at: the shipped recipes are
//! `llama-bench … -n 128` on an empty context, and this PC's own use is an average over the
//! conversations it ran, which the median absorbs. The factor is then applied to the estimate at the
//! working depth, where it is the same relative distance.
//!
//! **Nothing is invented.** `estimated_tps` and `estimated_tps_at` stay the pure model they are: the
//! factor is applied by the caller (`speed_of`), to an **estimated** candidate of that placement
//! kind, before its class is drawn. A measured candidate keeps its figure, and a calibrated estimate
//! is still shown as `estimated` with a class, never as a tokens-per-second figure.
//! [`factors`] is asked once per recommendation (`World::calibrate`), never per candidate.

use super::judge::{self, Pools};
use super::offer::Offer;
use super::speed::{estimated_tps_at, same_placement};
use super::types::PlacementKind;
use super::world::EngineFact;
use crate::product::engine_recommendation::{Evidence, Machine, measured_for};

/// The most one rig's figures may raise an estimate: a factor of two.
pub(crate) const MAX_FACTOR: f64 = 2.0;
/// The most one rig's figures may lower an estimate: the same factor of two, the other way.
pub(crate) const MIN_FACTOR: f64 = 0.5;
/// The least number of figures of one placement kind that calibrate it: one rig's single figure is
/// the story of that rig, not of this PC's class.
pub(crate) const MIN_FIGURES: usize = 2;
/// The context the figures were taken at: an empty one (see the module header), which is the depth
/// the estimate a figure is compared with is worked out at.
const MEASURED_DEPTH_TOKENS: u64 = 0;
/// Every placement kind, in the order of the judge's ladder.
pub(crate) const KINDS: [PlacementKind; 3] = [
    PlacementKind::Card,
    PlacementKind::ExpertsInMemory,
    PlacementKind::Processor,
];
/// What a kind with no figures is multiplied by: nothing at all.
const UNCHANGED: f64 = 1.0;

/// One candidate this PC has a measured figure for: the estimate that candidate would be given
/// **here** at an empty context, and the figure measured on hardware of this PC's class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Figure {
    pub(crate) kind: PlacementKind,
    pub(crate) estimate: f64,
    pub(crate) measured: f64,
}

/// The factor of `kind`: the median of `measured / estimate` over the figures of that placement
/// kind, `None` with fewer than [`MIN_FIGURES`] of them, clamped to [`MIN_FACTOR`]..=[`MAX_FACTOR`].
/// Figures of another kind are not asked about: card figures say nothing about the processor.
pub(crate) fn factor(kind: PlacementKind, figures: impl Iterator<Item = Figure>) -> Option<f64> {
    let mut ratios = figures
        .filter(|figure| figure.kind == kind)
        .filter_map(ratio)
        .collect::<Vec<_>>();
    (ratios.len() >= MIN_FIGURES)
        .then(|| median(&mut ratios))
        .flatten()
        .map(|middle| middle.clamp(MIN_FACTOR, MAX_FACTOR))
}

/// What one figure says: `measured / estimate`. `None` when one side is not a rate to compare — a
/// candidate the estimate cannot size, or a figure of nothing.
fn ratio(figure: Figure) -> Option<f64> {
    (figure.estimate > 0.0 && figure.measured > 0.0)
        .then(|| figure.measured / figure.estimate)
        .filter(|ratio| ratio.is_finite())
}

/// The median of the ratios, sorted here: the middle one, and the mean of the two middle ones when
/// their number is even. `None` for no ratios at all.
fn median(ratios: &mut [f64]) -> Option<f64> {
    ratios.sort_by(f64::total_cmp);
    let middle = ratios.len() / 2;
    let high = ratios.get(middle)?;
    if ratios.len() % 2 == 1 {
        return Some(*high);
    }
    ratios.get(middle - 1).map(|low| (low + high) / 2.0)
}

/// The factor of each placement kind, and nothing for a kind this PC has too few figures of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Calibration {
    card: Option<f64>,
    experts: Option<f64>,
    processor: Option<f64>,
}

impl Calibration {
    /// The calibration each kind's figures give: one factor per kind, of that kind's figures alone.
    fn of(figures: &[Figure]) -> Self {
        let mut calibration = Self::default();
        for kind in KINDS {
            calibration.set(kind, factor(kind, figures.iter().copied()));
        }
        calibration
    }

    /// The factor an estimate of `kind` is multiplied by: [`UNCHANGED`] when nothing calibrates it.
    pub(crate) fn factor(&self, kind: PlacementKind) -> f64 {
        match kind {
            PlacementKind::Card => self.card,
            PlacementKind::ExpertsInMemory => self.experts,
            PlacementKind::Processor => self.processor,
        }
        .unwrap_or(UNCHANGED)
    }

    fn set(&mut self, kind: PlacementKind, value: Option<f64>) {
        match kind {
            PlacementKind::Card => self.card = value,
            PlacementKind::ExpertsInMemory => self.experts = value,
            PlacementKind::Processor => self.processor = value,
        }
    }
}

/// The factors of this PC's estimates, over `offers`: for every candidate `measured_for` gives this
/// PC a figure for, the ratio of that figure to the candidate's own estimate here at an empty
/// context, taken as the median per placement kind. A candidate nobody measured here has no figure
/// of its own to give; it is the one the factors are for.
pub(crate) fn factors(
    offers: &[&Offer],
    machine: &Machine,
    engines: &[EngineFact],
    pools: &Pools,
    evidence: &[Evidence],
) -> Calibration {
    Calibration::of(
        &offers
            .iter()
            .filter_map(|offer| figure(offer, machine, engines, pools, evidence))
            .collect::<Vec<_>>(),
    )
}

/// What one candidate says about this PC, as a [`Figure`]: `None` for a candidate that fits nowhere
/// here, that this PC has no figure for, whose figure was taken on other than this PC's own hardware,
/// or that the estimate cannot size.
fn figure(
    offer: &Offer,
    machine: &Machine,
    engines: &[EngineFact],
    pools: &Pools,
    evidence: &[Evidence],
) -> Option<Figure> {
    let placement = judge::place(offer, pools)?;
    let reference = engines
        .iter()
        .find(|engine| engine.kind == offer.backend)
        .and_then(|engine| engine.reference.as_deref());
    let comparable = evidence
        .iter()
        .filter(|measured| {
            same_placement(offer, measured, placement.kind)
                && own_hardware(measured, pools, placement.kind)
        })
        .cloned()
        .collect::<Vec<_>>();
    let measured = measured_for(
        machine,
        &comparable,
        offer.backend,
        &offer.model_key(),
        reference,
    )?;
    let estimate = estimated_tps_at(offer, &placement, pools, MEASURED_DEPTH_TOKENS)?;
    Some(Figure {
        kind: placement.kind,
        estimate,
        measured: measured.tokens_per_second,
    })
}

/// Whether the rig `figure` was taken on is this PC's own hardware: the same number of cards, the
/// rig's card memory **exactly** this PC's largest card's MiB, and — for a placement that reads
/// system memory, the processor and the experts in memory — the rig's system memory exactly this
/// PC's MiB. **A calibration speaks only for the hardware it was measured on, to the MiB, because a
/// memory size names no card.** The class rule of `measured_for` is generous — a card within a factor
/// of two — and that is right for showing one candidate's measured figure here, where the rate of a
/// near card is a fair statement about that candidate. A factor is not a figure: it is a rig's rate
/// over this PC's estimate, so the gap between two cards is worth that much of every estimate here —
/// and cards of one memory size are not one card: a 32 GB Tesla V100 reports 32510 to 32768 MiB at
/// 900 GB/s, the RTX 5090 the shipped figures were taken on reports 32607 MiB at 1792 GB/s. A rig
/// that states no memory of a pool the placement reads is not this PC's own hardware, save where this
/// PC states none of it either. A `Card` placement reads no system memory, so the rig's is not asked.
fn own_hardware(figure: &Evidence, pools: &Pools, kind: PlacementKind) -> bool {
    let same_cards = usize::try_from(figure.gpu_count.unwrap_or(1)) == Ok(pools.cards);
    let same_card = stated(figure.card_mib) == stated(pools.card_mib);
    let same_ram = stated(figure.ram_mib) == stated(pools.ram_mib);
    same_cards && same_card && (kind == PlacementKind::Card || same_ram)
}

/// The memory of a pool as this rule reads it: `None` for a pool that states nothing, since a figure
/// of zero is as unknown as an absent one. Two `None`s are equal: a PC whose card was never read is
/// only met by a rig that states none.
fn stated(mib: Option<u64>) -> Option<u64> {
    mib.filter(|mib| *mib > 0)
}
