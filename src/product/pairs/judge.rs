//! Where a candidate runs on a machine, and with how much memory (context): the judge of the pair
//! recommendation. Start at `place`.
//!
//! The arithmetic is the daemon's own, so that the recommendation and the later `/models` verdict of
//! the same row agree. The weights are the file's size from the hub, the cache is the header's figures
//! through `launch::kv_shape` and `launch::kv_size` at the engine's default precision, and the sum is
//! `launch::estimate`'s (the weights, a fixed 2 GiB allowance and the cache); a card placement is
//! judged by the resident rule of the fit (`launcher::fit::resident::verdict`) against the machine
//! emptied, less a comfort reserve. What this module adds is the part no `/models` row can say before
//! a file is on disk: two placements that only the recommendation uses, and the reserves.
//!
//! **Placements**, in the order they are tried, the first that fits wins:
//! 1. `Card`: every weight on the card (the card with the most memory; several cards are judged on
//!    the largest).
//! 2. `ExpertsInMemory`: a mixture-of-experts model whose shared tensors, allowance and cache fit the
//!    card and whose experts fit system memory. **This is a rule of the recommendation only**: the
//!    shared offload verdict counts every weight in system memory and none on the card, so it cannot
//!    judge this placement, and the row of the model gets `placement.moe_experts_in_ram` when it is
//!    set up. A prepared model (Strata) is judged by its floor, and the card figure it is offered
//!    with is the Pack rule's (`launcher::fit::pack::card_holds_mib`) for the row its setup writes:
//!    its engine fills the card with experts, and the model list says the same of that row.
//! 3. `Processor`: the whole model in system memory. It is the only placement of a PC with no card
//!    whose memory is known, and the last one tried on a PC whose card cannot hold the model in
//!    either of the other ways (a small card still has a processor and memory to run on). It carries
//!    `gpu_layers = 0`, so that the row told to run it does not put layers on a card it does not fit.
//!
//! **A pack of an engine's own format** (a Basalt `.basalt` file) states no head shapes, so none of
//! the above applies: it is placed by the floor it states alone, on the card (`own_pack`).
//!
//! Partial offload of a dense model is never offered: llama.cpp's own `--fit` would run it, but it is
//! too slow to recommend, and a person who wants it chooses it.
//!
//! **Context.** The ladder starts at the candidate's `context` and halves while the result stays at
//! or above its `min_context`; the first rung that fits is the offer, and `Placement::lowered_from`
//! says the candidate's own was lowered.
//!
//! **The picture reader.** `place_with` counts a reader's bytes where the model runs: beside the
//! weights on the card, with the shared tensors of an experts placement and in the Pack rule's card
//! and commit figures, and in system memory on the processor. `place` is it with no reader. What a
//! reader changes of a pair is `vision`'s to say.
//!
//! **Reserves** are comfort rules of the recommendation, not fit rules. They keep the desktop, the
//! browser and the rest of the system out of the models' way: a share of the card
//! (`CARD_RESERVE_*`) and of system memory (`RAM_RESERVE_*`), each with a floor.

use super::candidate::CandidateFloor;
use super::gpus;
use super::offer::{Experts, Offer};
use super::own_pack;
use super::types::{JudgedOn, PairCaution, Placement, PlacementKind, Pool, ProcessorBecause};
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, PackFigures, PleIo};
use crate::launch::estimate::{EstimateInput, EstimateParts, FIXED_MIB};
use crate::launch::kv_size::KvSize;
use crate::launch::projector::ProjectorBytes;
use crate::launcher::fit::{pack, ram_margin, resident, screen_reserve};
use crate::launcher::preflight::{Holding, MemoryFacts, MemoryReading};
use crate::product::engine_recommendation::Machine;
use crate::product::service::hf::SPACE_MARGIN_BYTES;
use crate::protocol::models::FitVerdict;

const MIB: u64 = 1_048_576;

/// The least the card keeps for the desktop and the browser, in MiB: the floor of
/// `launcher::fit::screen_reserve`, which also flags a hand-written row below it.
pub(crate) const CARD_RESERVE_MIN_MIB: u64 = screen_reserve::SCREEN_RESERVE_MIN_MIB;
/// The card keeps this fraction of itself (1 in `CARD_RESERVE_DIVISOR`) when that is more than
/// `CARD_RESERVE_MIN_MIB`; the same floor.
pub(crate) const CARD_RESERVE_DIVISOR: u64 = screen_reserve::SCREEN_RESERVE_DIVISOR;
/// The least system memory keeps for everything else on the PC, in MiB. A comfort rule of the
/// recommendation, not a fit rule.
pub(crate) const RAM_RESERVE_MIN_MIB: u64 = ram_margin::RESERVE_MIN_MIB;
/// System memory keeps this fraction of itself (1 in `RAM_RESERVE_DIVISOR`) when that is more than
/// `RAM_RESERVE_MIN_MIB`. A comfort rule of the recommendation, not a fit rule.
pub(crate) const RAM_RESERVE_DIVISOR: u64 = 4;
/// What the engine needs beside the weights and the cache when it runs on the processor alone, in
/// MiB: buffers and the runtime. A comfort rule of the recommendation, not a fit rule.
pub(crate) const PROCESSOR_ALLOWANCE_MIB: u64 = 1_024;
/// The layers a processor placement puts on the card: none. The setup writes it into the row
/// (`placement.gpu_layers`), so that a PC with a card the model does not fit runs it on the
/// processor all the same (`chain::fields_of`).
pub(crate) const PROCESSOR_GPU_LAYERS: u32 = 0;
/// The free disk space a download leaves, which a pair that does not fit there is left out for: the
/// download's own margin.
pub(crate) const DISK_MARGIN_BYTES: u64 = SPACE_MARGIN_BYTES;
/// What a pack placement keeps free of the host's commit beside its charge, MiB: the launch rule's own
/// 4 GiB of headroom, kept here for the programs the host runs. A comfort rule of the recommendation.
pub(crate) const COMMIT_HEADROOM_MIB: u64 = 4_096;
/// The commit figures of a caution are rounded to this many MiB, so that a snapshot does not move
/// with every program the host starts.
const COMMIT_STEP_MIB: u64 = 256;

/// The memory of a machine as the judge reads it: the card with the most memory, its count, the
/// system memory, the bandwidth of that card, and the bandwidth of that system memory. A figure of
/// zero is as unknown as an absent one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pools {
    pub(crate) card_mib: Option<u64>,
    pub(crate) cards: usize,
    pub(crate) ram_mib: Option<u64>,
    /// The memory bandwidth of the largest card, GB/s: `gpus` answers it by the card's name, and
    /// the class of its memory size where the table carries no name (see [`Self::of`]). `None` for
    /// a machine with no card whose memory is known, and for a rig that states no name at all (the
    /// rig of a measurement), whose estimate falls back to the class of its memory.
    pub(crate) card_gbps: Option<u32>,
    /// The card is the graphics built into the processor: with no named bandwidth they read the
    /// system memory's, not the class of their size.
    pub(crate) processor_graphics: bool,
    /// The memory bandwidth of this PC's system memory, GB/s, **measured on it** (`membw`). `None`
    /// while no figure of this PC is kept: the estimate then assumes
    /// [`speed::SYSTEM_BANDWIDTH_GBPS`](super::speed::SYSTEM_BANDWIDTH_GBPS).
    pub(crate) system_gbps: Option<f64>,
    /// The Windows commit this PC can still grant, MiB (`platform::machine`), read once per
    /// recommendation by whoever builds the pools. `None` where the host reports none (Linux): no
    /// pair is cautioned.
    pub(crate) commit_free_mib: Option<u64>,
}

impl Pools {
    pub(crate) fn of(machine: &Machine) -> Self {
        let card_mib = machine.largest_card_mib().filter(|mib| *mib > 0);
        Self {
            card_gbps: card_mib.and_then(|mib| {
                gpus::card_gbps(machine.largest_card_name(), mib, machine.processor_graphics)
            }),
            processor_graphics: machine.processor_graphics,
            card_mib,
            cards: machine.card_count(),
            ram_mib: machine.ram_mib.filter(|mib| *mib > 0),
            system_gbps: None,
            commit_free_mib: None,
        }
    }

    /// What the list is judged on.
    pub(crate) fn judged_on(&self) -> JudgedOn {
        match (self.card_mib, self.ram_mib, self.cards) {
            (None, None, _) => JudgedOn::Unknown,
            (Some(_), _, _) => JudgedOn::Card,
            (None, Some(_), 0) => JudgedOn::Processor {
                because: ProcessorBecause::NoCard,
            },
            (None, Some(_), _) => JudgedOn::Processor {
                because: ProcessorBecause::CardMemoryUnknown,
            },
        }
    }

    /// The card memory the models may use: the card less its reserve, MiB.
    pub(crate) fn card_budget(&self) -> Option<u64> {
        self.card_mib
            .map(|card| card.saturating_sub(card_reserve(card)))
    }

    /// The system memory the models may use: the memory less its reserve, MiB.
    pub(crate) fn ram_budget(&self) -> Option<u64> {
        self.ram_mib.map(|ram| ram.saturating_sub(ram_reserve(ram)))
    }

    /// The budget of the pool, `None` when it was not read.
    pub(crate) fn budget(&self, pool: Pool) -> Option<u64> {
        match pool {
            Pool::Card => self.card_budget(),
            Pool::System => self.ram_budget(),
        }
    }
}

pub(super) fn card_reserve(card_mib: u64) -> u64 {
    screen_reserve::floor_mib(card_mib)
}

/// The `--vram-reserve-mib` the setup writes on a card of `card_mib` (`{reserve}` of a row).
pub(super) fn launch_reserve(card_mib: u64) -> u64 {
    screen_reserve::launch_mib(card_mib)
}

/// What the recommendation keeps of the system memory: a quarter of it, and never less than the
/// reserve every fit keeps ([`ram_margin::reserve_mib`]).
fn ram_reserve(ram_mib: u64) -> u64 {
    ram_margin::reserve_mib(ram_mib).max(ram_mib / RAM_RESERVE_DIVISOR)
}

/// The smallest total of a pool that leaves `demand_mib` after its reserve (`min_mib`, or 1 in
/// `divisor` of the total, whichever is more).
fn smallest_total(demand_mib: u64, min_mib: u64, divisor: u64) -> u64 {
    let flat = demand_mib.saturating_add(min_mib);
    // Up to `min_mib * divisor` the reserve is the floor, and the demand plus the floor is the answer.
    if flat <= min_mib.saturating_mul(divisor) {
        return flat;
    }
    let left = |total: u64| total.saturating_sub(total / divisor);
    let mut total = demand_mib
        .saturating_mul(divisor)
        .div_ceil(divisor.saturating_sub(1).max(1));
    while left(total) < demand_mib {
        total += 1;
    }
    while total > 1 && left(total - 1) >= demand_mib {
        total -= 1;
    }
    total
}

/// The contexts the candidate may be offered with, the largest first.
fn ladder(offer: &Offer) -> impl Iterator<Item = u32> {
    let least = offer.min_context;
    std::iter::successors(Some(offer.context), |context| Some(context / 2))
        .take_while(move |context| *context >= least)
}

/// The estimate of a launch that keeps every weight on the card, at `tokens` of context.
fn resident_parts(
    offer: &Offer,
    kv: KvSize,
    tokens: u32,
    projector: ProjectorBytes,
) -> EstimateParts {
    EstimateInput {
        kind: offer.backend,
        weights_bytes: offer
            .total_bytes()
            .map(|bytes| bytes.saturating_sub(offer.host_table_bytes())),
        offloads_weights: false,
        weights_on_the_card: true,
        tokens: u64::from(tokens),
        copies: 1,
        kv: Some(kv),
        projector,
    }
    .parts()
}

/// The machine as the fit judges it: the card emptied less its reserve, and the system memory.
pub(super) fn memory_of(card_mib: u64, ram_mib: Option<u64>) -> MemoryFacts {
    MemoryFacts::of(&MemoryReading {
        total_mib: Some(card_mib),
        free_mib: Some(card_mib.saturating_sub(card_reserve(card_mib))),
        ram_total_mib: ram_mib,
        holding: Holding::Absent,
    })
}

fn placement(
    kind: PlacementKind,
    offer: &Offer,
    context: u32,
    card_mib: Option<u64>,
    ram_mib: Option<u64>,
) -> Placement {
    Placement {
        kind,
        context,
        lowered_from: (context < offer.context).then_some(offer.context),
        card_mib,
        ram_mib,
        gpu_layers: (kind == PlacementKind::Processor).then_some(PROCESSOR_GPU_LAYERS),
        low_ram: false,
    }
}

/// Where `offer` runs on a machine with `pools`, and with how much context; `None` when it does not
/// fit anywhere the judge allows, or when the candidate states too little to size it.
pub(crate) fn place(offer: &Offer, pools: &Pools) -> Option<Placement> {
    place_with(offer, pools, ProjectorBytes::Absent)
}

/// [`place`] with the picture reader of `projector` bytes counted where the model runs: on the card
/// beside the weights, or in system memory when the model runs on the processor.
pub(crate) fn place_with(
    offer: &Offer,
    pools: &Pools,
    projector: ProjectorBytes,
) -> Option<Placement> {
    if offer.is_own_pack() {
        return own_pack::place(offer, pools);
    }
    let kv = offer.kv()?;
    offer.total_bytes()?;
    // A prepared model and a folder that states its floor (Edge0) run only with their experts split
    // over the card and system memory: never on the processor alone.
    if splits_experts(offer) {
        return with_experts(offer, kv, pools, pools.card_mib?, projector);
    }
    let Some(card) = pools.card_mib else {
        return on_processor(offer, kv, pools, projector);
    };
    on_card(offer, kv, pools, card, projector)
        .or_else(|| with_experts(offer, kv, pools, card, projector))
        .or_else(|| on_processor(offer, kv, pools, projector))
}

/// Every weight on the card: the resident rule of the fit, on the card less its reserve.
fn on_card(
    offer: &Offer,
    kv: KvSize,
    pools: &Pools,
    card: u64,
    projector: ProjectorBytes,
) -> Option<Placement> {
    let host_mib = offer.host_table_bytes().div_ceil(MIB);
    if host_mib > pools.ram_budget().unwrap_or(0) {
        return None;
    }
    let memory = memory_of(card, pools.ram_mib);
    ladder(offer).find_map(|context| {
        let parts = resident_parts(offer, kv, context, projector);
        let split = resident::resident_split(&parts);
        (resident::verdict(&split, &memory) == FitVerdict::Gpu).then(|| {
            placement(
                PlacementKind::Card,
                offer,
                context,
                parts.total_mib,
                (host_mib > 0).then_some(host_mib),
            )
        })
    })
}

/// The shared tensors on the card, the experts of a mixture-of-experts model in system memory. A
/// rule of the recommendation only (see the module header). A prepared model's `floor` (system
/// memory, and system memory with the card) stands for the check of the experts, because its
/// engine also caches experts on the card.
fn with_experts(
    offer: &Offer,
    kv: KvSize,
    pools: &Pools,
    card: u64,
    projector: ProjectorBytes,
) -> Option<Placement> {
    let experts = offer.experts()?;
    let size = offer.total_bytes()?;
    let (card_budget, ram_budget) = (pools.card_budget()?, pools.ram_budget()?);
    let memory = memory_of(card, pools.ram_mib);
    let host_weights_mib = offer.expert_bytes()? / MIB + offer.host_table_bytes().div_ceil(MIB);
    let ram = pools.ram_mib?;
    let in_memory = match offer.floor {
        Some(floor) => meets(floor, card, ram) || low_ram_applies(offer, pools),
        None => host_weights_mib <= ram_budget && memory.exceeded_by(size / MIB).is_none(),
    };
    ladder(offer).find_map(|context| {
        let card_part = card_part(experts, kv, context) + reader_mib(projector);
        (in_memory && card_part <= card_budget).then(|| {
            let on_card =
                prepared_card_mib(offer, pools, card, context, projector).unwrap_or(card_part);
            let in_ram = prepared_ram_mib(offer, pools, card, context, projector)
                .unwrap_or_else(|| host_weights_mib.saturating_add(engine_host_mib(offer)));
            let low_ram = low_ram_applies(offer, pools);
            // In the low-RAM mode the engine holds what the RAM can spare and reads the rest from
            // the SSD (the sentence `low_ram` stands for): no figure above the RAM's budget.
            let in_ram = if low_ram {
                in_ram.min(ram_budget)
            } else {
                in_ram
            };
            Placement {
                low_ram,
                ..placement(
                    PlacementKind::ExpertsInMemory,
                    offer,
                    context,
                    Some(on_card),
                    Some(in_ram),
                )
            }
        })
    })
}

/// Whether a machine with a card of `card` MiB and `ram` MiB of system memory reaches `floor`.
pub(super) fn meets(floor: CandidateFloor, card: u64, ram: u64) -> bool {
    ram >= floor.ram_mib && card.saturating_add(ram) >= floor.memory_mib
}

/// Whether the pair runs on `pools` only in its low-RAM mode: the machine is below its `floor` and
/// reaches its `low_ram` floor. The setup then adds the low-RAM arguments to the row
/// (`prepared::row_fields_on`), and the placement holds in system memory only the experts the card's
/// cache does not (`ExpertHold::FileCache`).
pub(crate) fn low_ram_applies(offer: &Offer, pools: &Pools) -> bool {
    let (Some(floor), Some(low), Some(card), Some(ram)) = (
        offer.floor,
        offer.low_ram.as_ref(),
        pools.card_mib,
        pools.ram_mib,
    ) else {
        return false;
    };
    !meets(floor, card, ram) && meets(low.floor(), card, ram)
}

/// How the experts the card does not hold stand in system memory for the row the setup writes on
/// `pools`.
fn hold_on(offer: &Offer, pools: &Pools) -> ExpertHold {
    if low_ram_applies(offer, pools) {
        ExpertHold::FileCache
    } else {
        ExpertHold::Arena
    }
}

/// The least floor of a pair: its low-RAM floor where it states one, else its floor.
fn least_floor(offer: &Offer) -> Option<CandidateFloor> {
    offer
        .low_ram
        .as_ref()
        .map(super::candidate::CandidateLowRam::floor)
        .or(offer.floor)
}

/// What a prepared model keeps on the card at `context`, MiB: the Pack rule's placement of the row
/// its setup writes (the screen reserve `{reserve}`, the expert cache `auto` filling what the card
/// has left) on the card emptied less the share the desktop and the other programs are counted
/// with ([`memory_of`]), which is the figure the model list shows for that row once it is set up
/// and runs (`launcher::fit::board_holding` counts them with the same share). `card_part` is only the least the card must hold; the engine takes the rest for experts.
/// `None` for a model that does not prepare (or is no folder with a floor), or that the rule does not
/// place.
fn prepared_card_mib(
    offer: &Offer,
    pools: &Pools,
    card: u64,
    context: u32,
    projector: ProjectorBytes,
) -> Option<u64> {
    splits_experts(offer).then_some(())?;
    let figures = setup_figures(offer, pools, card, context, projector)?;
    pack::card_holds_mib(figures, &memory_of(card, pools.ram_mib))
}

/// What a prepared model keeps in system memory at `context`, MiB, by the same placement as
/// [`prepared_card_mib`]: every expert under the arena, only those the card does not hold in the
/// low-RAM mode, with the engine's host part.
fn prepared_ram_mib(
    offer: &Offer,
    pools: &Pools,
    card: u64,
    context: u32,
    projector: ProjectorBytes,
) -> Option<u64> {
    splits_experts(offer).then_some(())?;
    let figures = setup_figures(offer, pools, card, context, projector)?;
    pack::ram_holds_mib(figures, &memory_of(card, pools.ram_mib))
}

/// The pack figures of the row the setup writes on `pools`: its reserve and how its experts stand.
fn setup_figures(
    offer: &Offer,
    pools: &Pools,
    card: u64,
    context: u32,
    projector: ProjectorBytes,
) -> Option<PackFigures> {
    Some(PackFigures {
        reserve_mib: Some(launch_reserve(card)),
        default_reserve_mib: None,
        hold: hold_on(offer, pools),
        ..pack_figures(offer, context, projector)?
    })
}

/// What the engine's own process holds in system memory beside the experts, MiB: Swift 1.5 IQ3_S
/// was announced with 46.8 GB of system memory (its experts alone) and its Strata process held
/// 51.7 GB once loaded (RTX 5090, 94 GiB, 2026-11-14), of which the engine's host part is counted
/// here; the rest is the conversation cache the engine sizes from the free memory. Only a model
/// whose engine splits the experts over the card and system memory (a prepared model, Edge0's
/// folder); an engine that states none adds nothing.
fn engine_host_mib(offer: &Offer) -> u64 {
    if !splits_experts(offer) {
        return 0;
    }
    offer
        .backend
        .capabilities()
        .fit
        .engine_host_mib()
        .unwrap_or(0)
}

/// What the picture reader of `projector` bytes takes where the model runs, MiB.
fn reader_mib(projector: ProjectorBytes) -> u64 {
    projector.mib().unwrap_or(0)
}

/// What the shared tensors, the allowance and the cache hold on the card at `context`, MiB.
fn card_part(experts: Experts, kv: KvSize, context: u32) -> u64 {
    experts.dense_bytes / MIB + FIXED_MIB + kv.mib(u64::from(context), 1)
}

/// The whole model in system memory: the placement of a machine with no card whose memory is known,
/// and the last resort of one whose card holds the model in no other way.
fn on_processor(
    offer: &Offer,
    kv: KvSize,
    pools: &Pools,
    projector: ProjectorBytes,
) -> Option<Placement> {
    let budget = pools.ram_budget()?;
    let size = offer.total_bytes()?;
    ladder(offer).find_map(|context| {
        let need = processor_need(size, kv, context) + reader_mib(projector);
        (need <= budget)
            .then(|| placement(PlacementKind::Processor, offer, context, None, Some(need)))
    })
}

/// What the processor placement holds in system memory at `context`, MiB.
fn processor_need(size_bytes: u64, kv: KvSize, context: u32) -> u64 {
    size_bytes / MIB + PROCESSOR_ALLOWANCE_MIB + kv.mib(u64::from(context), 1)
}

/// The hardware class of a pair: the smallest card, and the smallest system memory, that hold it at
/// its minimum context, each with its reserve added back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Needs {
    /// As `Card`, every weight on the card.
    pub(crate) card_mib: Option<u64>,
    /// As `Processor`, the whole model in system memory.
    pub(crate) ram_mib: Option<u64>,
}

pub(crate) fn needs(offer: &Offer) -> Needs {
    if let Some(needs) = pack_floor_needs(offer) {
        return needs;
    }
    let (Some(kv), Some(size)) = (offer.kv(), offer.total_bytes()) else {
        return Needs {
            card_mib: None,
            ram_mib: None,
        };
    };
    let least = offer.min_context;
    if let (Some((_, experts)), Some(floor)) = (prepared(offer), least_floor(offer)) {
        let card = smallest_total(
            card_part(experts, kv, least),
            CARD_RESERVE_MIN_MIB,
            CARD_RESERVE_DIVISOR,
        );
        return Needs {
            card_mib: Some(card.max(floor.memory_mib.saturating_sub(floor.ram_mib))),
            ram_mib: Some(floor.ram_mib),
        };
    }
    Needs {
        card_mib: resident_parts(offer, kv, least, ProjectorBytes::Absent)
            .total_mib
            .map(|demand| smallest_total(demand, CARD_RESERVE_MIN_MIB, CARD_RESERVE_DIVISOR)),
        ram_mib: Some(smallest_total(
            processor_need(size, kv, least),
            RAM_RESERVE_MIN_MIB,
            RAM_RESERVE_DIVISOR,
        )),
    }
}

/// The hardware class a pack of an engine's own format (a Basalt `.basalt` file) gives: the floor
/// it states, which is measured with the pack loaded, and the figure `own_pack::place` holds the PC
/// against. The pack states no header the judge could size a launch from, so the floor is all
/// `needs` answers for it; what a launch of the pack takes the memory check at the start and the
/// engine decide. None when the pack states no floor.
fn pack_floor_needs(offer: &Offer) -> Option<Needs> {
    let floor = offer.floor?;
    offer.is_own_pack().then(|| Needs {
        card_mib: Some(floor.memory_mib.saturating_sub(floor.ram_mib)),
        ram_mib: Some(floor.ram_mib),
    })
}

/// Whether the engine of `offer` splits its experts over the card and system memory by itself: a
/// prepared model, and a folder that states its floor (Edge0).
fn splits_experts(offer: &Offer) -> bool {
    offer.prepares() || prepared(offer).is_some()
}

/// The floor and the experts of a prepared model, which `with_experts` places by.
fn prepared(offer: &Offer) -> Option<(CandidateFloor, Experts)> {
    // A model folder whose engine caches experts on the card states its floor too (Edge0).
    (offer.prepares() || offer.is_folder()).then_some(())?;
    Some((offer.floor?, offer.experts()?))
}

/// What the candidate asks of `pool` at its minimum context, MiB, without the reserve: the figure to
/// hold against the pool's budget. On the card it is the resident need (the card pool is judged on
/// its own only when system memory was not read, and then no experts placement exists); in system
/// memory it is the whole model, which is where the processor runs it. A prepared
/// model asks its floor of system memory and its shared tensors of the card.
pub(crate) fn demand_mib(offer: &Offer, pool: Pool) -> Option<u64> {
    let (kv, size) = (offer.kv()?, offer.total_bytes()?);
    let least = offer.min_context;
    if let (Some((_, experts)), Some(floor)) = (prepared(offer), least_floor(offer)) {
        return Some(match pool {
            Pool::System => floor.ram_mib,
            Pool::Card => card_part(experts, kv, least),
        });
    }
    match pool {
        Pool::System => Some(processor_need(size, kv, least)),
        Pool::Card => resident_parts(offer, kv, least, ProjectorBytes::Absent).total_mib,
    }
}

/// Whether a download of `download_bytes` does not fit the free space `free_bytes`, with the
/// margin the download keeps. Nothing to download never fills a disk.
pub(crate) fn disk_short(download_bytes: u64, free_bytes: Option<u64>) -> bool {
    download_bytes > 0
        && free_bytes.is_some_and(|free| download_bytes.saturating_add(DISK_MARGIN_BYTES) > free)
}

/// The cautions of `placement` of `offer` on a machine with `pools`: what the machine's present
/// state speaks against, though the hardware holds the pair. Empty where nothing is known or nothing
/// speaks against it.
pub(crate) fn cautions(offer: &Offer, placement: &Placement, pools: &Pools) -> Vec<PairCaution> {
    cautions_with(offer, placement, pools, ProjectorBytes::Absent)
}

/// [`cautions`] with the picture reader of `projector` bytes counted in the commit.
pub(crate) fn cautions_with(
    offer: &Offer,
    placement: &Placement,
    pools: &Pools,
    projector: ProjectorBytes,
) -> Vec<PairCaution> {
    commit_caution(offer, placement, pools, projector)
        .into_iter()
        .collect()
}

/// A pack placement (a prepared model with its experts split over the card and system memory) whose
/// commit charge, with [`COMMIT_HEADROOM_MIB`] beside it, is more than the host can still grant.
/// The charge is the launch rule's own (`launcher::fit::pack::commit_shortfall`), asked with the
/// card's budget in place of the card's free memory.
fn commit_caution(
    offer: &Offer,
    placement: &Placement,
    pools: &Pools,
    projector: ProjectorBytes,
) -> Option<PairCaution> {
    let free = pools.commit_free_mib?;
    if !splits_experts(offer) || placement.kind != PlacementKind::ExpertsInMemory {
        return None;
    }
    let figures = PackFigures {
        hold: hold_on(offer, pools),
        ..pack_figures(offer, placement.context, projector)?
    };
    let mut memory = memory_of(pools.card_mib?, pools.ram_mib);
    memory.commit_free_mib = Some(free);
    let short = pack::commit_shortfall(figures, &memory, COMMIT_HEADROOM_MIB)?;
    // The need the window words is the charge with the headroom beside it, which is what was
    // compared: the charge alone could read below the free commit it is cautioned against.
    let needs = short.need_mib.saturating_add(COMMIT_HEADROOM_MIB);
    Some(PairCaution::CommitTight {
        needs_mib: needs.next_multiple_of(COMMIT_STEP_MIB),
        free_mib: short.free_mib - short.free_mib % COMMIT_STEP_MIB,
    })
}

/// The header of `offer` as the figures of the pack rule, at `context`: the one adapter between
/// what a candidate states and what the launch rule reads of a row. The experts are the file less
/// the dense part and the table; the table stands in no commit (the engine reads it from disk), no
/// KV is pinned, and the experts the card does not hold stand whole in system memory.
fn pack_figures(offer: &Offer, context: u32, projector: ProjectorBytes) -> Option<PackFigures> {
    let experts = offer.experts()?;
    let table = offer.header.table_bytes.unwrap_or(0);
    Some(PackFigures {
        dense_mib: Some(experts.dense_bytes / MIB),
        expert_mib: Some(offer.expert_bytes()? / MIB),
        table_mib: Some(table / MIB),
        kv_window_mib: Some(offer.kv()?.mib(u64::from(context), 1)),
        kv_pinned_mib: Some(0),
        reserve_mib: Some(0),
        default_reserve_mib: None,
        projector_mib: projector.mib(),
        draft_mib: Some(0),
        expert_cache: Some(ExpertCache::Auto),
        hold: ExpertHold::Arena,
        ple_io: Some(PleIo::Direct),
        allowance_mib: FIXED_MIB,
        engine_host_mib: offer.backend.capabilities().fit.engine_host_mib()?,
    })
}
