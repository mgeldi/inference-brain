//! The ranking of the pair recommendation: for each purpose the top pair, up to three alternatives
//! with the role each plays, and the pair that is set up by hand. Start at `recommend`.
//!
//! Per purpose, over the candidates that list it:
//!
//! 1. **The engine must be usable**: installed, or its route available. Else the pair is counted
//!    `engine_unavailable`. Two candidates of one model file on different engines and of the same
//!    route (both by one button, or both by hand) keep the one whose engine has the better place in
//!    the engine ranking; a pair by hand never takes the place of the pair by one button. The
//!    engine's rank is a filter, a tie-break and the words of the route; it is never a multiplier.
//! 2. **The route**: one button when the engine reads the GGUF file as it comes from the hub and the
//!    candidate states its size and digest, and the engine is installed or installs by itself;
//!    otherwise by hand. The first usable pair by hand (file order) is listed and never judged.
//! 3. **Judge** each one-button pair (`judge`): where it runs and with how much context. A pair that
//!    fits nowhere is `too_big`; one whose download does not fit the disk is `disk_short`. Nothing is
//!    judged, or counted, when no memory of the PC was read.
//! 4. **Speed** (`speed`). A pair under `TOO_SLOW_TPS` is `too_slow` and left out, unless no pair
//!    reaches it: then the fastest alone is offered, as the only fit.
//!    A legacy pair (`standing`) is left out of the list while a current pair without a caution is on
//!    it. A pair that may not lead (legacy, or `leads = "where_backed"` where it is neither measured
//!    on this rig nor curated for this class) ranks behind every pair that may, before the caution.
//! 5. **Score** = quality points x min(1, speed / 25 tokens per second) x a factor for the context
//!    (1.0 from 32K, 0.85 from 16K, 0.65 from 8K, 0.5 below). Highest first; ties go to the faster,
//!    then the smaller download, then the file order.
//! 6. **The top** is the first. **Alternatives** (at most 3, each a repository not yet shown) are the
//!    first match per role: better answers, faster, longer memory, smaller download; then the best
//!    of the rest as "also good".
//! 7. **Nothing fits** names the first cause that holds: memory unread, no candidate, disk, or the
//!    least demanding candidate being too big for the memory.

use super::curation::{Standing, backing};
use super::judge::{self, DISK_MARGIN_BYTES};
use super::offer::Offer;
use super::speed::{self, COMFORT_TPS, TOO_SLOW_TPS};
use super::types::{
    EngineList, JudgedOn, LeftOut, ManualBecause, NothingFits, Pair, PairBasis, PairLead,
    PairMachine, PairRecommendation, PairRole, PairSpeed, Placement, Pool, Purpose, PurposeList,
    QualityTier, SetupRoute, SpeedClass,
};
use super::world::{EngineFact, World};
use crate::backend_kind::ModelFormat;
use crate::product::{InstallRoute, Unavailable};
use std::cmp::Ordering;

/// The line rate the download time is worked out at, megabit per second.
pub(crate) const REFERENCE_MBIT: u32 = 100;
/// How many alternatives a list shows beside its top.
const MAX_ALTERNATIVES: usize = 3;
/// The roles an alternative can take on its own merit, in the order they are looked for.
const ROLES: [PairRole; 4] = [
    PairRole::BetterAnswers,
    PairRole::Faster,
    PairRole::LongerMemory,
    PairRole::SmallerDownload,
];
/// How much faster than the top a pair must be to be offered as "faster".
const FASTER_FACTOR: f64 = 1.5;

/// A pair that was judged, with the figures the order is made of.
#[derive(Clone)]
struct Scored {
    pair: Pair,
    /// The place in the candidate list: the last tie-break.
    index: usize,
    tps: f64,
    score: f64,
    context: u32,
    short_disk: bool,
    /// The maintainer's `legacy` standing.
    legacy: bool,
    /// Whether the pair may be the overall top here (`Curation::may_lead`).
    may_lead: bool,
}

/// Every judged pair of one purpose, apart by whether its download fits the disk.
#[derive(Default)]
struct Judged {
    fits: Vec<Scored>,
    short: Vec<Scored>,
}

/// The recommendation for `world` over `offers`, in file order: one list per purpose.
pub(crate) fn recommend(world: &World<'_>, offers: &[&Offer]) -> PairRecommendation {
    let lists = [Purpose::General, Purpose::Coding]
        .into_iter()
        .map(|purpose| list_for(world, offers, purpose))
        .collect::<Vec<_>>();
    let measured = lists
        .iter()
        .flat_map(|list| list.top.iter().chain(&list.alternatives))
        .any(|pair| matches!(pair.speed, Some(PairSpeed::Measured { .. })));
    PairRecommendation {
        basis: if measured {
            PairBasis::Measured
        } else {
            PairBasis::Estimated
        },
        machine: Some(machine_of(world)),
        lists,
        skipped: Vec::new(),
    }
}

fn machine_of(world: &World<'_>) -> PairMachine {
    PairMachine {
        judged_on: world.pools.judged_on(),
        card_mib: world.pools.card_mib,
        cards: u32::try_from(world.pools.cards).unwrap_or(u32::MAX),
        ram_mib: world.pools.ram_mib,
        free_disk_bytes: world.free_disk_bytes,
    }
}

fn list_for(world: &World<'_>, offers: &[&Offer], purpose: Purpose) -> PurposeList {
    let mut left_out = LeftOut::default();
    let usable = usable_offers(world, offers, purpose, &mut left_out);
    let (by_hand, one_button): (Vec<_>, Vec<_>) = usable
        .iter()
        .copied()
        .partition(|(_, offer)| route_of(world, offer) != SetupRoute::OneButton);
    let manual = by_hand
        .first()
        .map(|(_, offer)| manual_pair(world, offer))
        .into_iter()
        .collect();
    let judged = if world.pools.judged_on() == JudgedOn::Unknown {
        Judged::default()
    } else {
        judge_all(world, &one_button, &mut left_out)
    };
    let fits = without_legacy(trim_slow(judged.fits, &mut left_out));
    let by_engine = engine_lists(&fits);
    let (top, alternatives) = pick(fits);
    let nothing = top
        .is_none()
        .then(|| nothing_fits(world, &one_button, &judged.short));
    PurposeList {
        purpose,
        top,
        alternatives,
        by_engine,
        manual,
        left_out,
        nothing,
    }
}

/// The same ranking grouped by engine, in the order of each engine's best pair: the first pair of a
/// group is that engine's recommendation, so the top of the list heads its own engine's group.
fn engine_lists(fits: &[Scored]) -> Vec<EngineList> {
    let mut ranked = fits.to_vec();
    ranked.sort_by(order);
    let mut backends = Vec::new();
    for scored in &ranked {
        if !backends.contains(&scored.pair.backend) {
            backends.push(scored.pair.backend);
        }
    }
    backends
        .into_iter()
        .filter_map(|backend| {
            let of_engine = ranked.iter().filter(|s| s.pair.backend == backend);
            let (top, alternatives) = pick(of_engine.cloned().collect());
            top.map(|top| EngineList {
                backend,
                top,
                alternatives,
            })
        })
        .collect()
}

/// The candidates of `purpose` whose engine can be used, one engine per model file.
fn usable_offers<'a>(
    world: &World<'_>,
    offers: &[&'a Offer],
    purpose: Purpose,
    left_out: &mut LeftOut,
) -> Vec<(usize, &'a Offer)> {
    let mut usable = Vec::new();
    for (index, offer) in offers.iter().copied().enumerate() {
        if !offer.lists(purpose) {
            continue;
        }
        if world.engine(offer.backend).is_some_and(EngineFact::usable) {
            usable.push((index, offer));
        } else {
            left_out.engine_unavailable += 1;
        }
    }
    let place = |offer: &Offer| {
        world
            .engine(offer.backend)
            .map_or(u32::MAX, |engine| engine.rank.place)
    };
    // A pair by hand does not take the place of the pair by one button of the same repository, nor
    // the other way: each route keeps its best-placed engine.
    let by_hand = |offer: &Offer| route_of(world, offer) != SetupRoute::OneButton;
    usable
        .iter()
        .copied()
        .filter(|(index, offer)| {
            !usable.iter().any(|(other_index, other)| {
                other.repo == offer.repo
                    && other.file == offer.file
                    && by_hand(other) == by_hand(offer)
                    && (place(other), *other_index) < (place(offer), *index)
            })
        })
        .collect()
}

/// How a candidate is set up on this PC.
fn route_of(world: &World<'_>, offer: &Offer) -> SetupRoute {
    route_for(world.engine(offer.backend), offer)
}

/// How a candidate is set up with `engine`, which is its backend's row of the engine ranking (`None`
/// for an engine this build does not rank). The setup asks the same before it starts (`setup::validate`),
/// so that a request is refused for a pair the list would not have offered.
pub(super) fn route_for(engine: Option<&EngineFact>, offer: &Offer) -> SetupRoute {
    let Some(engine) = engine else {
        return SetupRoute::Manual {
            because: ManualBecause::NeedsPreparedModel,
        };
    };
    // A prepared model with a preparation to run (and, by `check`, a download to verify) is set up
    // like a GGUF one.
    let format = match offer.format() {
        ModelFormat::GgufPrepared if offer.prepares() => ModelFormat::Gguf,
        other => other,
    };
    let because = match (format, &engine.rank.route, &engine.installed) {
        (ModelFormat::GgufPrepared | ModelFormat::Own, _, _) => {
            Some(ManualBecause::NeedsPreparedModel)
        }
        (ModelFormat::Gguf, InstallRoute::Guided { .. }, None) => Some(ManualBecause::EngineGuided),
        (ModelFormat::Gguf, InstallRoute::Adopt, None) => Some(ManualBecause::EngineAdopt),
        (ModelFormat::Gguf, _, _) if !offer.has_download_facts() => {
            Some(ManualBecause::NeedsPreparedModel)
        }
        (ModelFormat::Gguf, _, _) => None,
    };
    because.map_or(SetupRoute::OneButton, |because| SetupRoute::Manual {
        because,
    })
}

fn judge_all(world: &World<'_>, one_button: &[(usize, &Offer)], left_out: &mut LeftOut) -> Judged {
    let mut judged = Judged::default();
    for (index, offer) in one_button {
        match judge_one(world, *index, offer) {
            None => left_out.too_big += 1,
            Some(scored) if scored.short_disk => {
                left_out.disk_short += 1;
                judged.short.push(scored);
            }
            Some(scored) => judged.fits.push(scored),
        }
    }
    judged
}

/// Where `offer` runs, how fast, and what it scores; `None` when it fits nowhere.
fn judge_one(world: &World<'_>, index: usize, offer: &Offer) -> Option<Scored> {
    let placement = judge::place(offer, &world.pools)?;
    let rate = speed::speed_of(offer, &placement, world)?;
    let context = placement.context;
    let cautions = judge::cautions(offer, &placement, &world.pools);
    let backed = backing(world, offer, &placement);
    let mut pair = pair_of(
        world,
        offer,
        SetupRoute::OneButton,
        Some((placement, rate.shown)),
    );
    pair.cautions = cautions;
    Some(Scored {
        legacy: offer.curation.standing == Standing::Legacy,
        may_lead: offer.curation.may_lead(backed),
        score: score_of(offer.quality, rate.tokens_per_second, context),
        short_disk: judge::disk_short(pair.download_bytes, world.free_disk_bytes),
        pair,
        index,
        tps: rate.tokens_per_second,
        context,
    })
}

/// A pair that is set up by hand: listed, never judged.
fn manual_pair(world: &World<'_>, offer: &Offer) -> Pair {
    let because = match route_of(world, offer) {
        SetupRoute::Manual { because } => because,
        SetupRoute::OneButton => ManualBecause::NeedsPreparedModel,
    };
    let mut pair = pair_of(world, offer, SetupRoute::Manual { because }, None);
    pair.role = PairRole::ManualSetup;
    pair
}

fn pair_of(
    world: &World<'_>,
    offer: &Offer,
    setup: SetupRoute,
    judged: Option<(Placement, PairSpeed)>,
) -> Pair {
    let engine = world.engine(offer.backend);
    let already_here = world.already_here(&offer.repo, &offer.file);
    let download_bytes = if already_here.is_some() {
        0
    } else {
        offer.total_bytes().unwrap_or(0)
    };
    let needs = judge::needs(offer);
    let (placement, speed) = judged.unzip();
    Pair {
        id: offer.id.clone(),
        label: offer.label.clone(),
        summary: offer.summary.clone(),
        summary_de: offer.summary_de.clone(),
        role: PairRole::AlsoGood,
        backend: offer.backend,
        engine_installed: engine.and_then(|engine| engine.installed.clone()),
        engine_route: engine.map_or(InstallRoute::Unavailable(Unavailable::Platform), |engine| {
            engine.rank.route.clone()
        }),
        repo: offer.repo.clone(),
        file: offer.file.clone(),
        quant: offer.quant.clone(),
        licence: offer.licence.clone(),
        size_bytes: offer.total_bytes(),
        already_here,
        quality: offer.quality,
        purposes: offer.purposes.clone(),
        placement,
        speed,
        download_bytes,
        download_seconds: seconds_for(download_bytes),
        reference_mbit: REFERENCE_MBIT,
        setup,
        lead: None,
        needs_card_mib: needs.card_mib,
        needs_ram_mib: needs.ram_mib,
        cautions: Vec::new(),
    }
}

/// `ceil(bytes * 8 / (REFERENCE_MBIT * 1_000_000))`.
fn seconds_for(bytes: u64) -> u64 {
    bytes
        .saturating_mul(8)
        .div_ceil(u64::from(REFERENCE_MBIT) * 1_000_000)
}

fn points(quality: QualityTier) -> u8 {
    match quality {
        QualityTier::Basic => 1,
        QualityTier::Good => 2,
        QualityTier::Strong => 3,
        QualityTier::VeryStrong => 4,
    }
}

fn context_factor(context: u32) -> f64 {
    match context {
        32_768.. => 1.0,
        16_384.. => 0.85,
        8_192.. => 0.65,
        _ => 0.5,
    }
}

/// quality x speed x context.
fn score_of(quality: QualityTier, tokens_per_second: f64, context: u32) -> f64 {
    f64::from(points(quality))
        * (tokens_per_second / COMFORT_TPS).min(1.0)
        * context_factor(context)
}

/// A pair that may lead first (a legacy pair, or one that leads only where backed and is not, ranks
/// behind every pair that may), then a pair without a caution, then highest score first, then the
/// faster, then the smaller download, then the file order. A caution is a fact of the PC's present
/// state (see `PairCaution`): a pair that carries one is never ahead of one that does not, and stays
/// in its engine's list.
fn order(left: &Scored, right: &Scored) -> Ordering {
    right
        .may_lead
        .cmp(&left.may_lead)
        .then_with(|| (right.pair.cautions.is_empty()).cmp(&left.pair.cautions.is_empty()))
        .then_with(|| right.score.total_cmp(&left.score))
        .then_with(|| right.tps.total_cmp(&left.tps))
        .then_with(|| left.pair.download_bytes.cmp(&right.pair.download_bytes))
        .then_with(|| left.index.cmp(&right.index))
}

/// The pairs that answer fast enough to offer. When none does, the fastest alone: an answer that is
/// slow is better than none.
fn trim_slow(fits: Vec<Scored>, left_out: &mut LeftOut) -> Vec<Scored> {
    let count = fits.len();
    let (quick, slow): (Vec<_>, Vec<_>) = fits
        .into_iter()
        .partition(|scored| scored.tps >= TOO_SLOW_TPS);
    let kept = if quick.is_empty() {
        slow.into_iter()
            .max_by(|left, right| {
                left.tps
                    .total_cmp(&right.tps)
                    .then_with(|| right.index.cmp(&left.index))
            })
            .into_iter()
            .collect()
    } else {
        quick
    };
    left_out.too_slow += u32::try_from(count - kept.len()).unwrap_or(u32::MAX);
    kept
}

/// A legacy pair is left out of the list while a current pair without a caution is on it; with no
/// such pair every pair stays, so that a small PC keeps its model (`order` ranks legacy last).
fn without_legacy(fits: Vec<Scored>) -> Vec<Scored> {
    if fits.iter().any(|s| !s.legacy && s.pair.cautions.is_empty()) {
        return fits.into_iter().filter(|s| !s.legacy).collect();
    }
    fits
}

/// The top pair and its alternatives.
fn pick(mut fits: Vec<Scored>) -> (Option<Pair>, Vec<Pair>) {
    fits.sort_by(order);
    if fits.is_empty() {
        return (None, Vec::new());
    }
    let only = fits.len() == 1;
    let mut top = fits.remove(0);
    top.pair.role = PairRole::Recommended;
    top.pair.lead = Some(if only {
        PairLead::OnlyFit
    } else if answers_slowly(&top) {
        PairLead::BestButSlow
    } else {
        PairLead::BestBalance
    });
    let alternatives = alternatives(&top, fits);
    (Some(top.pair), alternatives)
}

/// Whether the top pair answers at a speed this PC makes slow: an estimate in the `slow` class, or
/// a measured figure below the line `class_of` draws for `smooth`. A judged pair always carries a
/// speed; one that is absent for some reason says nothing slow.
fn answers_slowly(top: &Scored) -> bool {
    match top.pair.speed.as_ref() {
        Some(PairSpeed::Estimated { class }) => *class == SpeedClass::Slow,
        Some(PairSpeed::Measured { .. }) => speed::class_of(top.tps) == SpeedClass::Slow,
        None => false,
    }
}

/// The first pair per role in the order of the roles, then the best of the rest, each from a
/// repository not yet shown.
fn alternatives(top: &Scored, mut rest: Vec<Scored>) -> Vec<Pair> {
    let mut chosen: Vec<Pair> = Vec::new();
    for role in ROLES {
        if chosen.len() >= MAX_ALTERNATIVES {
            break;
        }
        let at = rest
            .iter()
            .position(|other| fresh(top, &chosen, other) && plays(role, top, other));
        take(&mut rest, at, role, &mut chosen);
    }
    while chosen.len() < MAX_ALTERNATIVES {
        let at = rest.iter().position(|other| fresh(top, &chosen, other));
        if at.is_none() {
            break;
        }
        take(&mut rest, at, PairRole::AlsoGood, &mut chosen);
    }
    chosen
}

fn take(rest: &mut Vec<Scored>, at: Option<usize>, role: PairRole, chosen: &mut Vec<Pair>) {
    if let Some(at) = at {
        let mut taken = rest.remove(at);
        taken.pair.role = role;
        chosen.push(taken.pair);
    }
}

/// Whether `other` is from a repository that is not shown yet.
fn fresh(top: &Scored, chosen: &[Pair], other: &Scored) -> bool {
    other.pair.repo != top.pair.repo && chosen.iter().all(|pair| pair.repo != other.pair.repo)
}

/// Whether `other` has the merit of `role` against `top`. Every role but better answers allows
/// answers one step below the top's.
fn plays(role: PairRole, top: &Scored, other: &Scored) -> bool {
    let near = points(other.pair.quality) + 1 >= points(top.pair.quality);
    match role {
        PairRole::BetterAnswers => other.pair.quality > top.pair.quality,
        PairRole::Faster => other.tps >= FASTER_FACTOR * top.tps && near,
        PairRole::LongerMemory => other.context > top.context && near,
        PairRole::SmallerDownload => {
            other.pair.download_bytes.saturating_mul(2) <= top.pair.download_bytes && near
        }
        PairRole::Recommended | PairRole::AlsoGood | PairRole::ManualSetup => false,
    }
}

/// Why a purpose has no pair: the first cause that holds.
fn nothing_fits(
    world: &World<'_>,
    one_button: &[(usize, &Offer)],
    short: &[Scored],
) -> NothingFits {
    if world.pools.judged_on() == JudgedOn::Unknown {
        return NothingFits::MemoryUnread;
    }
    if let Some(best) = short.iter().min_by(|left, right| order(left, right)) {
        return NothingFits::DiskShort {
            label: best.pair.label.clone(),
            needed_bytes: best.pair.download_bytes.saturating_add(DISK_MARGIN_BYTES),
            free_bytes: world.free_disk_bytes.unwrap_or(0),
        };
    }
    too_small(world, one_button).unwrap_or(NothingFits::NoCandidates)
}

/// The candidate that asks least of the pool the list is judged on, against the pool's budget. System
/// memory is the pool whenever it was read: the processor is the last place a model can run, so it is
/// the memory a PC with a card falls back on too. The card is the pool only when system memory was
/// not read. The label is the candidate with the smallest whole need in that pool.
fn too_small(world: &World<'_>, one_button: &[(usize, &Offer)]) -> Option<NothingFits> {
    let pool = if world.pools.ram_budget().is_some() {
        Pool::System
    } else {
        Pool::Card
    };
    let (offer, needs_mib) = one_button
        .iter()
        .filter_map(|(_, offer)| Some((*offer, judge::demand_mib(offer, pool)?)))
        .min_by_key(|(_, demand)| *demand)?;
    Some(NothingFits::TooSmall {
        label: offer.label.clone(),
        pool,
        needs_mib,
        have_mib: world.pools.budget(pool).unwrap_or(0),
    })
}
