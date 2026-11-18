//! How fast a pair answers: measured when a tuning recipe measured this model on this engine on
//! hardware of this PC's class, and otherwise worked out from the bytes a token reads and the
//! bandwidth of the memory they sit in. Start at `speed_of`.
//!
//! **Measured** is the class rule of the engine ranking (`engine_recommendation::measured_for`): a
//! card within a factor of two of this PC's, the same number of cards, and so on. A figure from a rig
//! of another class is ignored, never scaled. It must also have been taken the way this PC would run
//! the model: the judge, run on the measured rig, must place the model as it places it here (every
//! weight on the card, the experts in system memory, the processor), because a figure measured fully
//! on a 24 GiB card says nothing about the same model with its experts in memory on a 12 GiB one.
//!
//! **A pack of an engine's own format** (a Basalt `.basalt` file) is never estimated: it states no
//! shape to work the bytes of a token from, so its speed is a measurement of this PC's class or
//! nothing (`estimated_tps_at`). Its class of system memory is its own floor, not a factor of two
//! around the rig it was measured on (`measured_for_pack`): the placement has checked the PC against
//! the floor, so a figure measured on a PC with more memory holds for every PC that meets it, on a
//! card of the same class.
//!
//! **Estimated** is a model of a decoder that waits for memory: every token reads the weights it
//! works on *and the cache its context has grown to*, at the bandwidth of the memory they sit in, and
//! pays a fixed cost of its own. The bytes are `active_bytes` and the cache of the working depth
//! ([`WORKING_DEPTH_TOKENS`]), sized by the judge's own arithmetic (`Offer::kv` over the shape of the
//! candidate's header, sliding windows included); the card's bandwidth is the published figure for
//! its name (`gpus`, `pairs/gpus.toml`) and the class of its memory size where the name is unknown,
//! and the bandwidth of system memory is this PC's own measured figure where `membw` has one and the
//! assumed [`SYSTEM_BANDWIDTH_GBPS`] until it does.
//! The constants below were **fitted on 16 llama.cpp figures** of one rig (RTX 5090, Ryzen 7
//! 9800X3D, 91 GiB DDR5, llama.cpp `b11574`), which are the `MEASURED` table of `speed_tests`: this
//! code's estimate is within a third of every one of the 16, a mean of 11 % off and a worst of 27 %
//! (the fit the constants come from says 9 %). A measurement of a rig of this PC's class replaces
//! them, and every estimate with it. **The figures this PC has of *other* candidates say how far off
//! an estimate is here**: `calibrate` takes the median of their measured-over-estimated ratios per
//! placement kind, and an estimate of that kind is multiplied by it before its class is drawn, so
//! that constants fitted on one rig are read as what this PC measured. An estimate orders the list,
//! and only its class (fast, smooth, slow) crosses the wire, never an invented tokens-per-second
//! figure.

use super::gpus;
use super::judge::{self, Pools};
use super::offer::Offer;
use super::types::{PairSpeed, Placement, PlacementKind, SpeedClass};
use super::world::World;
use crate::product::engine_recommendation::{Evidence, measured_for, measured_for_pack};

/// The bandwidth of system memory, GB/s: **the fallback until this PC's own figure is measured**
/// (`membw`), which is what the estimate uses as soon as it has one.
pub(crate) const SYSTEM_BANDWIDTH_GBPS: f64 = 60.0;
/// The share of the card's bandwidth a decoder reaches: a token reads the active weights and the
/// cache whole. Fitted on 16 llama.cpp figures, 2026-11; a measurement replaces it.
pub(crate) const CARD_EFFICIENCY: f64 = 0.85;
/// The same, of system memory, where a token shares the bus with the rest of the PC. Fitted on 16
/// llama.cpp figures, 2026-11; a measurement replaces it.
pub(crate) const SYSTEM_EFFICIENCY: f64 = 0.95;
/// What each token costs beside the bytes it waits for: the step over the layers, the sampler.
/// Fitted on 16 llama.cpp figures, 2026-11; a measurement replaces it.
pub(crate) const PER_TOKEN_SECONDS: f64 = 0.0006;
/// The context a working conversation reaches; the decode at depth is what the person feels. The
/// cache of that many tokens is what each token reads, on top of the weights.
pub(crate) const WORKING_DEPTH_TOKENS: u64 = 16_384;
/// Below this rate a pair is left out of the list, tokens per second.
pub(crate) const TOO_SLOW_TPS: f64 = 4.0;
/// From this rate on an estimate reads "fast", tokens per second.
const FAST_TPS: f64 = 30.0;
/// From this rate on an estimate reads "smooth", tokens per second.
const SMOOTH_TPS: f64 = 12.0;
/// From this rate on (the smooth line) a pair counts in full; below it, in proportion.
pub(crate) const FULL_CREDIT_TPS: f64 = SMOOTH_TPS;

const MIB: u64 = 1_048_576;
const GB: f64 = 1e9;

/// The speed of one pair: the rate the ranking uses, and what the window is told.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Speed {
    pub(crate) tokens_per_second: f64,
    pub(crate) shown: PairSpeed,
}

/// The class of an estimated rate.
pub(crate) fn class_of(tokens_per_second: f64) -> SpeedClass {
    if tokens_per_second >= FAST_TPS {
        SpeedClass::Fast
    } else if tokens_per_second >= SMOOTH_TPS {
        SpeedClass::Smooth
    } else {
        SpeedClass::Slow
    }
}

/// The bytes each token reads: the dense tensors and the `used` of `count` experts of a mixture of
/// experts, or the whole file of a dense model.
pub(crate) fn active_bytes(offer: &Offer) -> Option<u64> {
    let size = offer.total_bytes()?;
    let Some(experts) = offer.experts() else {
        return Some(size);
    };
    let routed = u128::from(offer.expert_bytes()?);
    let active = routed * u128::from(experts.used) / u128::from(experts.count.max(1));
    Some(
        experts
            .dense_bytes
            .saturating_add(u64::try_from(active).ok()?),
    )
}

/// The depth the estimate sizes the cache at: the context the pair is offered with halved, capped
/// at [`WORKING_DEPTH_TOKENS`].
fn working_depth(placement: &Placement) -> u64 {
    (u64::from(placement.context) / 2).min(WORKING_DEPTH_TOKENS)
}

/// The bytes of the cache of `depth` tokens, by the same arithmetic the judge sizes the cache of
/// the offered context with: `Offer::kv` is the shape of the candidate's header at the engine's
/// default precision, a layer that states its window counted at that window. Zero for a candidate
/// whose header states too little to size a cache: the weights are read alone then, as they were
/// before the depth was modelled.
fn kv_bytes(offer: &Offer, depth: u64) -> f64 {
    offer
        .kv()
        .map_or(0, |kv| kv.mib(depth, 1).saturating_mul(MIB)) as f64
}

/// The bandwidth of the memory the card offers, bytes a second: the published figure for the
/// card's name, the class of its memory size where the table carries no name, times the share a
/// decoder reaches. The graphics of a processor the table does not name read the system memory
/// ([`system_bytes`]), shared with the processor.
fn card_bytes(pools: &Pools) -> f64 {
    match (pools.card_gbps, pools.processor_graphics) {
        (None, true) => system_bytes(pools),
        (gbps, _) => {
            let gbps = gbps.unwrap_or_else(|| gpus::class_gbps(pools.card_mib.unwrap_or(0)));
            f64::from(gbps) * GB * CARD_EFFICIENCY
        }
    }
}

/// The bandwidth of system memory, bytes a second, at the share a decoder reaches there: this PC's
/// own measured figure (`membw`) when the snapshot has one, the assumed fallback until then.
fn system_bytes(pools: &Pools) -> f64 {
    pools.system_gbps.unwrap_or(SYSTEM_BANDWIDTH_GBPS) * GB * SYSTEM_EFFICIENCY
}

/// The rate worked out for `placement` at the depth of the context it is offered with, tokens per
/// second. `None` for a candidate that states no size.
pub(crate) fn estimated_tps(offer: &Offer, placement: &Placement, pools: &Pools) -> Option<f64> {
    estimated_tps_at(offer, placement, pools, working_depth(placement))
}

/// The rate worked out for `placement` with the cache of `depth` tokens read for every token,
/// tokens per second: the model of a decoder that waits for memory. Each term is the seconds a
/// token spends on one pool; `PER_TOKEN_SECONDS` is the token's own cost on top of the waiting.
/// `None` for a pack of an engine's own format (`own_pack`): it states neither the bytes a token reads
/// nor a cache, so its speed is a measurement of its class or nothing, and `calibrate` has no
/// estimate of it to set a figure against.
pub(crate) fn estimated_tps_at(
    offer: &Offer,
    placement: &Placement,
    pools: &Pools,
    depth: u64,
) -> Option<f64> {
    if offer.is_own_pack() {
        return None;
    }
    let active = active_bytes(offer)? as f64;
    if active <= 0.0 {
        return None;
    }
    let (card, system, kv) = (
        card_bytes(pools),
        system_bytes(pools),
        kv_bytes(offer, depth),
    );
    Some(match placement.kind {
        PlacementKind::Card => one_token((active + kv) / card),
        PlacementKind::Processor => one_token((active + kv) / system),
        PlacementKind::ExpertsInMemory => {
            let dense = offer.experts()?.dense_bytes as f64;
            one_token((dense + kv) / card + (active - dense) / system)
        }
    })
}

/// The rate of a token that waits `seconds` for its bytes and pays its own cost besides.
fn one_token(seconds: f64) -> f64 {
    1.0 / (seconds + PER_TOKEN_SECONDS)
}

/// Whether the judge, run on the rig `figure` was taken on, places `offer` as `kind`: the figure was
/// measured the way this PC runs the model. A rig that states no system memory places no experts
/// and no processor, and a model that does not fit the rig at all was not measured there.
/// `calibrate` asks the same before it counts a figure as one of this PC's.
pub(crate) fn same_placement(offer: &Offer, figure: &Evidence, kind: PlacementKind) -> bool {
    let rig = Pools {
        card_mib: figure.card_mib.filter(|mib| *mib > 0),
        cards: usize::try_from(figure.gpu_count.unwrap_or(1)).unwrap_or(1),
        ram_mib: figure.ram_mib.filter(|mib| *mib > 0),
        // A measurement names no card: its bandwidth is the class of its memory, as it was.
        card_gbps: None,
        processor_graphics: false,
        // The rig of a measurement is another PC: this PC's own figure says nothing about it.
        system_gbps: None,
        commit_free_mib: None,
    };
    judge::place(offer, &rig).is_some_and(|placed| placed.kind == kind)
}

/// The speed of `offer` at `placement`: the measured figure when one passes the class rule, else the
/// estimate of that placement kind multiplied by what this PC's figures say of it (`calibrate`). A
/// measured candidate is never multiplied: its own figure is the measurement.
pub(crate) fn speed_of(offer: &Offer, placement: &Placement, world: &World<'_>) -> Option<Speed> {
    let reference = world
        .engine(offer.backend)
        .and_then(|engine| engine.reference.as_deref());
    // A figure measured with every expert in RAM says nothing of the low-RAM mode, which reads
    // experts from the file: that placement is estimated.
    let low_ram = super::judge::low_ram_applies(offer, &world.pools);
    let comparable = world
        .evidence
        .iter()
        .filter(|figure| !low_ram && same_placement(offer, figure, placement.kind))
        .cloned()
        .collect::<Vec<_>>();
    // A pack's class of system memory is its own floor, which the placement has checked.
    let measure = if offer.is_own_pack() {
        measured_for_pack
    } else {
        measured_for
    };
    if let Some(measured) = measure(
        world.machine,
        &comparable,
        offer.backend,
        &offer.model_key(),
        reference,
    ) {
        return Some(Speed {
            tokens_per_second: measured.tokens_per_second,
            shown: PairSpeed::Measured {
                // One decimal, as the engine ranking shows a measured figure.
                tokens_per_second: (measured.tokens_per_second * 10.0).round() / 10.0,
                build: measured.build,
                flavour: measured.flavour,
                build_differs: measured.build_differs,
                measured_on: measured.measured_on,
                vram_mib: measured.card_mib,
                gpu_count: measured.gpu_count,
                ram_mib: measured.ram_mib,
            },
        });
    }
    let tokens_per_second =
        estimated_tps(offer, placement, &world.pools)? * world.calibration.factor(placement.kind);
    Some(Speed {
        tokens_per_second,
        shown: PairSpeed::Estimated {
            class: class_of(tokens_per_second),
        },
    })
}
