//! The ranking of the pair recommendation: for each purpose the top pair, up to three alternatives
//! with the role each plays, and the pair that is set up by hand. Start at `recommend`.
//!
//! Per purpose, over the candidates that list it:
//!
//! 1. **The engine must be usable**: installed, or its route available, and a card of this PC one it
//!    runs on (an engine built for one architecture, Basalt's Blackwell, is no pick on any other
//!    card, nor on one that reports none). Else the pair is counted `engine_unavailable`. Two
//!    candidates of one model file on different engines and of the same route (both by one button,
//!    or both by hand) keep the one whose engine has the better place in the engine ranking; a pair
//!    by hand never takes the place of the pair by one button. The engine's rank is a filter, a
//!    tie-break and the words of the route; it is never a multiplier.
//! 2. **The route**: one button when the engine reads the GGUF file as it comes from the hub and the
//!    candidate states its size and digest, and the engine is installed or installs by itself;
//!    otherwise by hand. The first usable pair by hand (file order) is listed and never judged.
//! 3. **Judge** each one-button pair (`judge`): where it runs and with how much context. A pair that
//!    fits nowhere is `too_big`; one whose download does not fit the disk is `disk_short`. Nothing is
//!    judged, or counted, when no memory of the PC was read.
//! 4. **Speed** (`speed`). A pair under `TOO_SLOW_TPS` is `too_slow` and left out, unless no pair
//!    reaches it: then the fastest alone is offered, as the only fit.
//!    A legacy pair (`standing`) is left out of the list while any current pair is on it, caution
//!    or not (the per-engine list keeps the best legacy pair of an engine with no current one, as
//!    `older_model`, after the other engines); with no current pair it ranks as any other. A pair
//!    that may not lead (`leads = "where_backed"` where it is neither measured on this rig nor
//!    curated for this class) ranks behind every pair that may, before the caution. A caution
//!    demotes a pair unless an applicable `balanced` statement backs it (`Scored::clean`).
//! 5. **Score** = quality points x min(1, speed / 12 tokens per second, the smooth line) x a factor
//!    for the context (1.0 from 32K, 0.85 from 16K, 0.65 from 8K, 0.5 below). Highest first; ties
//!    go to the faster, then the smaller download, then the file order.
//!    A better tier loses only to a worse one that is smooth (12 tokens per second or more) and the
//!    better one is slower than 12 x (lower points / higher points).
//! 6. **The top** is the best of the engines' picks (`engine_order`); an engine's pick is its pair
//!    with a curated `balanced` statement for this class, else its first by `order`.
//!    **Alternatives** (at most 3) are first the pairs of the top's engine curated `speed` and
//!    `quality` here, then, each a repository not yet shown, the first match per role: better
//!    answers, faster, longer memory, smaller download; then the best of the rest as "also good".
//! 7. **Nothing fits** names the first cause that holds: memory unread, no candidate, disk, or the
//!    least demanding candidate being too big for the memory.

mod engines;
mod too_big;

use super::curation::{Curated, CuratedRole, Standing, measured_here};
use super::judge::{self, DISK_MARGIN_BYTES};
use super::offer::Offer;
use super::speed::{self, FULL_CREDIT_TPS, TOO_SLOW_TPS};
use super::types::{
    JudgedOn, LeftOut, ManualBecause, NothingFits, Pair, PairBasis, PairLead, PairMachine,
    PairRecommendation, PairRole, PairSpeed, PickBasis, Placement, Pool, Purpose, PurposeList,
    QualityTier, SetupRoute, SpeedClass,
};
use super::vision;
use super::world::{EngineFact, World};
use crate::backend_kind::ModelFormat;
use crate::product::{InstallRoute, Unavailable};
use engines::{engine_groups, engine_list, older_list, split_legacy};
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
/// The roles a statement gives an alternative, with the role each is shown as, in the order they
/// are looked for.
const STATED_ROLES: [(CuratedRole, PairRole); 2] = [
    (CuratedRole::Speed, PairRole::Faster),
    (CuratedRole::Quality, PairRole::BetterAnswers),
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
    catalog_setup: bool,
    /// The maintainer's `legacy` standing.
    legacy: bool,
    /// Whether the pair's `leads` lets it be the overall top here (`Curation::may_lead`).
    may_lead: bool,
    /// The maintainer's statements whose class this PC reaches.
    stated: Vec<Curated>,
}

impl Scored {
    /// Prefer a maintainer statement, then the largest applicable class (card, then RAM).
    fn class(&self, role: CuratedRole) -> Option<(bool, u64, u64)> {
        let of_role = self.stated.iter().filter(|c| c.role == role);
        of_role.map(|c| (c.maintainer, c.card_mib, c.ram_mib)).max()
    }

    /// Whether the pair ranks as without a caution: it has none, or a `balanced` statement for this
    /// class backs it (the caution is still shown, but does not demote the pair).
    fn clean(&self) -> bool {
        self.pair.cautions.is_empty() || self.class(CuratedRole::Balanced).is_some()
    }
}

/// Every judged pair of one purpose, apart by whether its download fits the disk.
#[derive(Default)]
struct Judged {
    fits: Vec<Scored>,
    short: Vec<Scored>,
    /// The pairs counted `too_big`, listed after the ones that fit (`too_big`).
    too_big: Vec<Pair>,
}

/// The recommendation for `world` over `offers`, in file order: one list per purpose.
pub(crate) fn recommend(world: &World<'_>, offers: &[&Offer]) -> PairRecommendation {
    let lists = [Purpose::General, Purpose::Coding]
        .into_iter()
        .map(|purpose| list_for(world, offers, purpose))
        .collect::<Vec<_>>();
    // The page-level basis follows the pairs' own: a figure from other hardware makes no pair
    // `measured` (`measured_here`), so it does not make the page so either.
    let measured = lists
        .iter()
        .flat_map(|list| {
            let picks = list.by_engine.iter().map(|group| &group.top);
            (list.top.iter().chain(&list.alternatives)).chain(picks)
        })
        .any(|pair| pair.basis == PickBasis::Measured);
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
    let too_big = judged.too_big;
    let (fits, older) = split_legacy(trim_slow(judged.fits, &mut left_out));
    let groups = engine_groups(&fits);
    let best = groups.first().map(|group| group[0].index);
    let by_engine = (groups.into_iter().filter_map(engine_list))
        .chain(older.into_iter().map(older_list))
        .collect();
    let (top, alternatives) = overall(fits, best);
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
        too_big,
    }
}

/// The overall top, which is the pick `best` (an `index`) of the engines, and its alternatives out
/// of every pair of the list.
fn overall(mut fits: Vec<Scored>, best: Option<usize>) -> (Option<Pair>, Vec<Pair>) {
    fits.sort_by(order);
    let Some(at) = fits.iter().position(|s| Some(s.index) == best) else {
        return (None, Vec::new());
    };
    let top = fits.remove(at);
    let (top, alternatives) = lead(top, fits, PairRole::Recommended);
    (Some(top), alternatives)
}

/// The candidates of `purpose` whose engine can be used, one engine per model file (a model folder
/// excepted).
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
        // The engine is usable when it is installed or installs by itself, and a card of this PC is
        // one it runs on (`Machine::runs`): Basalt stops its start on any card but Blackwell.
        let usable_engine = (world.engine(offer.backend))
            .is_some_and(|engine| engine.usable() && engine.reads(offer));
        if usable_engine && world.machine.runs(offer.backend) {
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
    // the other way: each route keeps its best-placed engine. A model folder is a pair the curator
    // states for each engine that reads it (vLLM, FreeToken), so each engine keeps its own.
    let by_hand = |offer: &Offer| route_of(world, offer) != SetupRoute::OneButton;
    usable
        .iter()
        .copied()
        .filter(|(index, offer)| {
            offer.is_folder()
                || !usable.iter().any(|(other_index, other)| {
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
    // A prepared model with a preparation to run (and, by `check`, a download to verify), and a model
    // folder whose files the candidate states, are set up like a GGUF one.
    let format = match offer.format() {
        ModelFormat::GgufPrepared if offer.prepares() => ModelFormat::Gguf,
        ModelFormat::Own if offer.is_folder() => ModelFormat::Gguf,
        // A Basalt pack is one weights file of a size and a digest, like a GGUF: what the button
        // downloads and what the row names differ only in the engine that reads it.
        ModelFormat::Own if offer.is_own_pack() => ModelFormat::Gguf,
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
            None => {
                left_out.too_big += 1;
                judged.too_big.push(too_big::pair(world, offer));
            }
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
    let rate = speed::speed_of(offer, &placement, world);
    // The native packs of two engines (Strata's tiers, a Basalt pack) have publisher hardware
    // recommendations, but no speed estimate: a pack states no shape to work the bytes of a
    // token from, so its speed is a measurement or nothing. Keep the hardware fit without
    // displaying a speed or claiming a speed lead.
    if rate.is_none() && !offer.is_own_pack() {
        return None;
    }
    let tps = rate.as_ref().map_or(0.0, |rate| rate.tokens_per_second);
    let context = placement.context;
    let cautions = judge::cautions(offer, &placement, &world.pools);
    let measured = measured_here(world, offer, &placement);
    let stated: Vec<Curated> = offer.curation.applying(&world.pools).cloned().collect();
    let mut pair = pair_of(
        world,
        offer,
        SetupRoute::OneButton,
        Some((placement, rate.map(|rate| rate.shown))),
    );
    pair.cautions = cautions;
    vision::settle(world, offer, &mut pair);
    // A statement labelled `estimated` orders the list, and the pair it backs reads as estimated.
    let maintainers = stated.iter().any(|statement| statement.maintainer);
    pair.basis = match (measured, maintainers) {
        (true, _) => PickBasis::Measured,
        (false, true) => PickBasis::Curated,
        (false, false) => PickBasis::Estimated,
    };
    Some(Scored {
        catalog_setup: offer.is_strata_pack()
            || (offer.format() == ModelFormat::Gguf && !offer.extra.is_empty()),
        legacy: offer.curation.standing == Standing::Legacy,
        may_lead: offer.curation.may_lead(measured || !stated.is_empty()),
        stated,
        score: score_of(offer.quality, tps, context),
        short_disk: judge::disk_short(pair.download_bytes, world.free_disk_bytes),
        pair,
        index,
        tps,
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
    judged: Option<(Placement, Option<PairSpeed>)>,
) -> Pair {
    let engine = world.engine(offer.backend);
    let already_here = world.already_here(offer);
    let upgrade = world.upgrade(offer);
    // The steps' own fetches (the draft layers) are part of what the setup downloads.
    let steps: u64 = (offer.prepare.iter())
        .filter_map(|step| step.download_bytes)
        .sum();
    // Files already whole in the models folder are taken as they are (a folder fetched before).
    let found_bytes = match already_here {
        Some(_) => 0,
        None => world.found_bytes(offer),
    };
    let (download_bytes, prepare_bytes) = match (&already_here, &upgrade) {
        (_, Some(upgrade)) => (upgrade.download_bytes, upgrade.download_bytes),
        (Some(_), None) => (0, 0),
        (None, None) => (
            (offer.total_bytes().unwrap_or(0))
                .saturating_sub(found_bytes)
                .saturating_add(steps),
            steps,
        ),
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
        upgrade,
        quality: offer.quality,
        purposes: offer.purposes.clone(),
        placement,
        speed: speed.flatten(),
        download_bytes,
        prepare_bytes,
        found_bytes,
        download_seconds: seconds_for(download_bytes),
        reference_mbit: REFERENCE_MBIT,
        setup,
        lead: None,
        needs_card_mib: needs.card_mib,
        needs_ram_mib: needs.ram_mib,
        cautions: Vec::new(),
        basis: PickBasis::default(),
        vision: None,
    }
}

/// `ceil(bytes * 8 / (REFERENCE_MBIT * 1_000_000))`.
pub(super) fn seconds_for(bytes: u64) -> u64 {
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
pub(super) fn score_of(quality: QualityTier, tokens_per_second: f64, context: u32) -> f64 {
    f64::from(points(quality))
        * (tokens_per_second / FULL_CREDIT_TPS).min(1.0)
        * context_factor(context)
}

/// A current pair first (a legacy pair ranks behind every current one), then a pair that may lead
/// (one that leads only where backed and is not ranks behind every pair that may), then a pair
/// without a caution, then highest score first, then the
/// faster, then the smaller download, then the file order. A caution is a fact of the PC's present
/// state (see `PairCaution`): a pair that carries one is never ahead of one that does not, and stays
/// in its engine's list; a `balanced` statement for this class lifts that rule (`Scored::clean`).
fn order(left: &Scored, right: &Scored) -> Ordering {
    engines::may_lead_clean(left, right).then_with(|| by_merit(left, right))
}

fn by_merit(left: &Scored, right: &Scored) -> Ordering {
    (right.score.total_cmp(&left.score))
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
        .partition(|scored| scored.pair.speed.is_none() || scored.tps >= TOO_SLOW_TPS);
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

/// `top` with its `role` (`Balanced` for an engine's pick that a statement chose, else
/// `Recommended`) and its lead, and its alternatives out of `rest`, which is in `order`.
fn lead(mut top: Scored, rest: Vec<Scored>, role: PairRole) -> (Pair, Vec<Pair>) {
    top.pair.role = role;
    top.pair.lead = Some(if rest.is_empty() {
        PairLead::OnlyFit
    } else if answers_slowly(&top) {
        PairLead::BestButSlow
    } else {
        PairLead::BestBalance
    });
    let alternatives = alternatives(&top, rest);
    (top.pair, alternatives)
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

/// First the pairs of the top's own engine that the maintainer gave a role on this class, `speed`
/// as faster and then `quality` as better answers (the best class first; another quantisation of
/// the top's repository may be one; a statement is made against its engine's pick, so a pair of
/// another engine takes a role by its merit alone), then the first pair per role no stated pair
/// holds, in the order of the roles, then the best of the rest, each from a repository not yet
/// shown. A statement of a smaller class also holds on a larger PC (a ladder), so a stated `quality`
/// is given only where the pair's answers are not weaker than the top's: on a 24 GB card with 64 GiB
/// IQ3_S leads, and IQ3_XXS, the better answers beside IQ2_XS on 48 GiB, is no better than it.
fn alternatives(top: &Scored, mut rest: Vec<Scored>) -> Vec<Pair> {
    let mut chosen: Vec<Pair> = Vec::new();
    for (stated, role) in STATED_ROLES {
        let best = (0..rest.len())
            .filter(|at| rest[*at].pair.backend == top.pair.backend)
            .filter(|at| rest[*at].class(stated).is_some())
            .filter(|at| {
                role != PairRole::BetterAnswers || rest[*at].pair.quality >= top.pair.quality
            })
            .min_by(|a, b| rest[*b].class(stated).cmp(&rest[*a].class(stated)));
        take(&mut rest, best, role, &mut chosen);
    }
    for role in ROLES {
        if chosen.len() >= MAX_ALTERNATIVES {
            break;
        }
        // A role a stated pair holds is not given twice: two "Faster" cards side by side, one of
        // another engine, say neither which is meant.
        if chosen.iter().any(|pair| pair.role == role) {
            continue;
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
        PairRole::Faster => {
            top.pair.speed.is_some() && other.tps >= FASTER_FACTOR * top.tps && near
        }
        PairRole::LongerMemory => other.context > top.context && near,
        PairRole::SmallerDownload => {
            other.pair.download_bytes.saturating_mul(2) <= top.pair.download_bytes && near
        }
        PairRole::Recommended
        | PairRole::Balanced
        | PairRole::AlsoGood
        | PairRole::OlderModel
        | PairRole::ManualSetup => false,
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
