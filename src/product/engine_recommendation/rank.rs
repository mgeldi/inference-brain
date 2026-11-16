//! The ranking itself: a pure function over the facts of a machine, the support rows of the
//! product and the measured evidence. Start at `recommend`.
//!
//! Three steps, in this order of authority:
//!
//! 1. **Can it be used here?** An engine the product cannot run on this system, or one that needs a
//!    card this PC does not have, is unavailable and comes last, in the product's order; it is never
//!    recommended.
//! 2. **What does it declare?** The engines that can be used are put in the **declared** order: by
//!    what each is built for, read against this machine (`declared`), so that the engines that
//!    declare a strength this PC can use come before the general one, and the general one before
//!    those that declare a strength this PC cannot use. A tie goes to the engine that is easier to
//!    get onto the PC, then to the product's order. Nothing here names an engine.
//! 3. **Was it measured?** Engines measured against one another on the same model on comparable
//!    hardware (`evidence::compare`) form groups. A measurement reorders only the members of a
//!    group, inside the slots the group already held in the declared order, by their shares of the
//!    fastest figure. An engine nobody measured, and the place of a group among the others, never
//!    move: a measurement says nothing about engines it did not compare.

use super::evidence::{self, Comparison, Contender, Evidence, Standing};
use super::machine::Machine;
use super::types::{EngineRank, EngineRanking, InstallRoute, RankingBasis, Reason, Unavailable};
use crate::backend_kind::{BackendKind, EngineProfile, GpuNeed, ModelFormat, ThroughputFocus};
use crate::product::recipes::{guided_route, ninfer_card, tested_version};
use crate::product::{BackendSupport, ProductPlatform};
use std::cmp::Ordering;

/// An engine that declares a strength this PC cannot use, or that is only frugal.
const TIER_BELOW: u8 = 1;
/// The general engine, and the one built for many requests, which a single chat does not use.
const TIER_BASELINE: u8 = 2;
/// An engine built for one card, on a PC that has one it can use.
const TIER_SINGLE_CARD: u8 = 3;
/// An engine built for large mixture-of-experts models, on a PC with the memory to hold the experts.
const TIER_OFFLOAD: u8 = 4;
/// How many times the card's memory the system memory must be for the experts to have room: the
/// experts a card cannot hold wait in system memory, next to the other weights and the cache.
const OFFLOAD_RAM_PER_CARD: u64 = 2;

/// What an engine declares, read against one machine.
struct Declared {
    tier: u8,
    /// What it is built for, when this PC can use that.
    strength: Option<Reason>,
    /// What this PC takes from the engine: no room for the experts, or no card to run on.
    limits: Vec<Reason>,
}

/// An engine on its way to its place.
struct Ranked {
    kind: BackendKind,
    /// The product's own order, the last tie-break.
    index: usize,
    route: InstallRoute,
    declared: Declared,
    /// The build the person gets, when the product knows it: the registered one, or the one the
    /// product installs.
    reference: Option<String>,
    standing: Option<Standing>,
}

/// The facts of the product that are not the machine's: which engines are registered, with which
/// version.
pub(crate) type Registered<'a> = &'a [(BackendKind, String)];

/// Every engine of `support` in order of recommendation, and what the order rests on.
pub(crate) fn recommend(
    machine: &Machine,
    support: &[BackendSupport],
    registered: Registered<'_>,
    evidence: &[Evidence],
) -> EngineRanking {
    let mut ranked = support
        .iter()
        .enumerate()
        .filter(|(_, row)| row.adapter_present)
        .filter_map(|(index, row)| ranked_engine(machine, index, row, registered))
        .collect::<Vec<_>>();
    ranked.sort_by(declared_order);
    let contenders = ranked
        .iter()
        .filter(|engine| engine.route.is_available())
        .map(|engine| Contender {
            kind: engine.kind,
            reference: engine.reference.clone(),
        })
        .collect::<Vec<_>>();
    let comparison = evidence::compare(machine, evidence, &contenders);
    let basis = if comparison.standings.is_empty() {
        RankingBasis::Declared
    } else {
        RankingBasis::Measured
    };
    let ranked = reordered(ranked, comparison);
    EngineRanking {
        basis,
        engines: ranked
            .iter()
            .enumerate()
            .map(|(place, engine)| rank_of(place, engine))
            .collect(),
        skipped: Vec::new(),
    }
}

/// `ranked` with each group of compared engines put in the order of their shares, in the slots the
/// group held, and the standings given to the engines.
fn reordered(mut ranked: Vec<Ranked>, comparison: Comparison) -> Vec<Ranked> {
    for (kind, standing) in comparison.standings {
        if let Some(engine) = ranked.iter_mut().find(|engine| engine.kind == kind) {
            engine.standing = Some(standing);
        }
    }
    let share = |engine: &Ranked| {
        engine
            .standing
            .as_ref()
            .map_or(0.0, |standing| standing.share)
    };
    let mut source = (0..ranked.len()).collect::<Vec<_>>();
    for group in &comparison.groups {
        let slots = ranked
            .iter()
            .enumerate()
            .filter(|(_, engine)| group.contains(&engine.kind))
            .map(|(slot, _)| slot)
            .collect::<Vec<_>>();
        let mut members = slots.clone();
        members.sort_by(|left, right| {
            share(&ranked[*right])
                .total_cmp(&share(&ranked[*left]))
                .then_with(|| left.cmp(right))
        });
        for (slot, member) in slots.into_iter().zip(members) {
            source[slot] = member;
        }
    }
    let mut taken = ranked.into_iter().map(Some).collect::<Vec<_>>();
    source
        .into_iter()
        .filter_map(|from| taken.get_mut(from).and_then(Option::take))
        .collect()
}

fn ranked_engine(
    machine: &Machine,
    index: usize,
    row: &BackendSupport,
    registered: Registered<'_>,
) -> Option<Ranked> {
    let kind = row.backend.parse::<BackendKind>().ok()?;
    let profile = kind.capabilities().profile;
    let route = route_of(kind, row, machine, &profile);
    let reference = reference_build(kind, registered, &route, &row.platform);
    Some(Ranked {
        kind,
        index,
        route,
        declared: declared(&profile, machine),
        reference,
        standing: None,
    })
}

/// The build the person gets of `kind`, which a measurement is compared against: the registered one,
/// else the one the product installs when it installs the engine by itself. A registered build whose
/// version nobody could read (an engine of the catalog) names no build to measure, and the tested one
/// is not put in its place.
pub(crate) fn reference_build(
    kind: BackendKind,
    registered: Registered<'_>,
    route: &InstallRoute,
    platform: &ProductPlatform,
) -> Option<String> {
    match registered.iter().find(|(candidate, _)| *candidate == kind) {
        Some((_, version)) => Some(version.clone()).filter(|version| !version.is_empty()),
        None => (*route == InstallRoute::Automatic)
            .then(|| tested_version(kind, platform).map(str::to_owned))
            .flatten(),
    }
}

/// How the engine gets onto this PC, or why it cannot.
fn route_of(
    kind: BackendKind,
    row: &BackendSupport,
    machine: &Machine,
    profile: &EngineProfile,
) -> InstallRoute {
    let guided = guided_route(kind, &row.platform);
    if !row.native_supported && guided.is_none() {
        return InstallRoute::Unavailable(Unavailable::Platform);
    }
    // NInfer is built for the RTX 5090 only, from its release on Windows and from its source on
    // Linux (`recipes::linux_source`): offered on a PC without one, the one button would fail at the
    // install.
    let matches_ninfer =
        kind != BackendKind::NInfer || machine.cards.iter().any(|card| ninfer_card(&card.name));
    // FreeToken runs without a card elsewhere, but its Windows install is a CUDA build that asks
    // for an NVIDIA card (`recipes::windows_python::plan`): offered on a PC without one, the one
    // button would fail at the install.
    let matches_windows_freetoken = kind != BackendKind::FreeToken
        || row.platform != ProductPlatform::Windows
        || (machine.cards.iter()).any(|card| card.vendor == crate::backend_kind::GpuVendor::Nvidia);
    if !machine.satisfies(profile) || !matches_ninfer || !matches_windows_freetoken {
        return InstallRoute::Unavailable(Unavailable::NeedsGpu {
            vendors: profile.vendors.to_vec(),
        });
    }
    if row.install_available {
        InstallRoute::Automatic
    } else if let Some(route) = guided {
        InstallRoute::Guided {
            layer: route.layer.to_owned(),
        }
    } else {
        InstallRoute::Adopt
    }
}

/// What the engine declares to be built for, against this machine: its tier, the strength to name,
/// and what this PC takes from it. System memory must be at least `OFFLOAD_RAM_PER_CARD` times the
/// card's for a mixture-of-experts engine to have somewhere to keep the experts.
fn declared(profile: &EngineProfile, machine: &Machine) -> Declared {
    let cards = machine.usable_cards(profile);
    let uses_gpu = !cards.is_empty();
    let card_mib = cards.iter().filter_map(|card| card.memory_mib).max();
    let memory_holds_experts = matches!(
        (machine.ram_mib, card_mib),
        (Some(ram), Some(card)) if ram >= card.saturating_mul(OFFLOAD_RAM_PER_CARD)
    );
    let (tier, strength) = match profile.focus {
        ThroughputFocus::General => (TIER_BASELINE, Some(Reason::ReadsMostModels)),
        ThroughputFocus::ManyRequests => (TIER_BASELINE, Some(Reason::ManyRequests)),
        ThroughputFocus::Frugal => (TIER_BELOW, Some(Reason::Frugal)),
        ThroughputFocus::SingleCard if uses_gpu => (TIER_SINGLE_CARD, Some(Reason::SingleCard)),
        ThroughputFocus::SingleCard => (TIER_BELOW, Some(Reason::SingleCard)),
        ThroughputFocus::MoeOffload if uses_gpu && memory_holds_experts => {
            (TIER_OFFLOAD, Some(Reason::MoeOffload))
        }
        ThroughputFocus::MoeOffload => (TIER_BELOW, None),
    };
    let mut limits = Vec::new();
    if profile.focus == ThroughputFocus::MoeOffload && !memory_holds_experts && uses_gpu {
        limits.push(match (machine.ram_mib, card_mib) {
            (Some(_), Some(_)) => Reason::MoeNeedsMemory,
            _ => Reason::MoeMemoryUnknown,
        });
    }
    if profile.gpu == GpuNeed::Optional && !uses_gpu {
        limits.push(if machine.card_count() == 0 {
            Reason::NoGpuFound
        } else {
            Reason::RunsOnProcessor
        });
    }
    Declared {
        tier,
        strength,
        limits,
    }
}

/// The declared order of two engines: usable first, then by tier, then the easier route, then the
/// product's order. Two engines that cannot be used here keep the product's order: a declaration
/// against a machine that cannot run them says nothing.
fn declared_order(left: &Ranked, right: &Ranked) -> Ordering {
    let (left_usable, right_usable) = (left.route.is_available(), right.route.is_available());
    if !left_usable && !right_usable {
        return left.index.cmp(&right.index);
    }
    right_usable
        .cmp(&left_usable)
        .then_with(|| right.declared.tier.cmp(&left.declared.tier))
        .then_with(|| effort_of(&left.route).cmp(&effort_of(&right.route)))
        .then_with(|| left.index.cmp(&right.index))
}

/// How much the person has to do: nothing, a walk through, or an installation of their own.
fn effort_of(route: &InstallRoute) -> u8 {
    match route {
        InstallRoute::Automatic => 0,
        InstallRoute::Guided { .. } => 1,
        InstallRoute::Adopt => 2,
        InstallRoute::Unavailable(_) => 3,
    }
}

fn rank_of(place: usize, engine: &Ranked) -> EngineRank {
    EngineRank {
        backend: engine.kind,
        place: u32::try_from(place + 1).unwrap_or(u32::MAX),
        recommended: place == 0 && engine.route.is_available(),
        route: engine.route.clone(),
        reasons: reasons_of(engine),
        cautions: cautions_of(engine),
    }
}

/// The reasons for an engine's place, the strongest first: the measurement, then what it is built
/// for. An engine that cannot be used here has none: its route says why.
fn reasons_of(engine: &Ranked) -> Vec<Reason> {
    if !engine.route.is_available() {
        return Vec::new();
    }
    let measured = engine.standing.as_ref().map(measured_reason);
    measured
        .into_iter()
        .chain(engine.declared.strength.clone())
        .collect()
}

/// What the person should know before choosing the engine: what this PC takes from it, and the
/// models it needs.
fn cautions_of(engine: &Ranked) -> Vec<Reason> {
    if !engine.route.is_available() {
        return Vec::new();
    }
    let models = match engine.kind.capabilities().profile.models {
        ModelFormat::Gguf => None,
        ModelFormat::GgufPrepared => Some(Reason::PreparedModels),
        ModelFormat::Own => Some(Reason::OwnModelFormat),
    };
    engine
        .declared
        .limits
        .iter()
        .cloned()
        .chain(models)
        .collect()
}

fn measured_reason(standing: &Standing) -> Reason {
    let build = standing.build.clone();
    let tokens_per_second = (standing.tokens_per_second * 10.0).round() / 10.0;
    let build_differs = standing.build_differs;
    match standing.slower_than {
        None => Reason::MeasuredFastest {
            build,
            tokens_per_second,
            build_differs,
        },
        Some(fastest) => Reason::MeasuredSlower {
            build,
            tokens_per_second,
            fastest,
            build_differs,
        },
    }
}
