//! The listing per engine, for `rank`: each engine with a pair here gets its pick and its
//! alternatives, an engine with only a legacy pair keeps that one as `older_model`, and legacy
//! pairs are kept out of every list while a current pair is offered. The orders that decide an
//! engine's pick and the overall top among the picks (`engine_order`) live here too.

use super::{Scored, by_merit, lead, order};
use crate::backend_kind::BackendKind;
use crate::product::pairs::curation::CuratedRole;
use crate::product::pairs::types::{EngineList, PairRole};
use std::cmp::Ordering;

/// The candidates by engine, each group with its pick first (`engine_order`) and the rest by `order`.
/// The groups follow their picks by `engine_order`, so the first group's pick is the overall top.
pub(super) fn engine_groups(fits: &[Scored]) -> Vec<Vec<Scored>> {
    let mut ranked = fits.to_vec();
    ranked.sort_by(order);
    let mut backends: Vec<BackendKind> = Vec::new();
    for scored in &ranked {
        if !backends.contains(&scored.pair.backend) {
            backends.push(scored.pair.backend);
        }
    }
    let mut groups = Vec::new();
    for backend in backends {
        let mut group: Vec<Scored> = ranked
            .iter()
            .filter(|s| s.pair.backend == backend)
            .cloned()
            .collect();
        if let Some(at) = (0..group.len()).min_by(|a, b| engine_order(&group[*a], &group[*b])) {
            let pick = group.remove(at);
            group.insert(0, pick);
        }
        groups.push(group);
    }
    groups.sort_by(|left, right| engine_order(&left[0], &right[0]));
    groups
}

/// One engine's recommendation and alternatives. A pick that a curated `balanced` statement gave
/// this PC's class is marked `balanced`; one the order chose carries no role of its own.
pub(super) fn engine_list(mut group: Vec<Scored>) -> Option<EngineList> {
    if group.is_empty() {
        return None;
    }
    let top = group.remove(0);
    let role = if top.class(CuratedRole::Balanced).is_some() {
        PairRole::Balanced
    } else {
        PairRole::Recommended
    };
    let backend = top.pair.backend;
    // The engine catalog opens setup by pair id. Keep each fitting multi-file choice
    // accessible there even when the general shortlist groups its tiers together.
    let catalog: Vec<_> = group
        .iter()
        .filter(|s| s.catalog_setup)
        .map(|s| s.pair.clone())
        .collect();
    let (top, mut alternatives) = lead(top, group, role);
    for pair in catalog {
        if !alternatives.iter().any(|other| other.id == pair.id) {
            alternatives.push(pair);
        }
    }
    Some(EngineList {
        backend,
        top,
        alternatives,
    })
}

/// The pick of an engine, and the overall top among the picks: as `order`, but among pairs of one
/// standing that may lead and have no caution the one with a `balanced` statement for this class goes
/// first (the higher class when several have one), ahead of the score.
fn engine_order(left: &Scored, right: &Scored) -> Ordering {
    let balanced = |s: &Scored| s.class(CuratedRole::Balanced);
    may_lead_clean(left, right)
        .then_with(|| balanced(right).cmp(&balanced(left)))
        .then_with(|| by_merit(left, right))
}

/// A current pair before a legacy one, then a pair that may lead, then one without a caution.
pub(super) fn may_lead_clean(left: &Scored, right: &Scored) -> Ordering {
    (left.legacy.cmp(&right.legacy))
        .then_with(|| right.may_lead.cmp(&left.may_lead))
        .then_with(|| right.clean().cmp(&left.clean()))
}

/// A legacy pair is left out of the list while any current pair is on it, whatever its cautions;
/// with no current pair every pair stays, so that a small PC keeps its model (`order` ranks legacy
/// last). The second part is the best legacy pair of each engine that has no current pair, which
/// the per-engine list keeps (`older_list`).
pub(super) fn split_legacy(fits: Vec<Scored>) -> (Vec<Scored>, Vec<Scored>) {
    if fits.iter().all(|s| s.legacy) {
        return (fits, Vec::new());
    }
    let (current, mut legacy): (Vec<_>, Vec<_>) = fits.into_iter().partition(|s| !s.legacy);
    legacy.sort_by(engine_order);
    let mut older: Vec<Scored> = Vec::new();
    for scored in legacy {
        let backend = scored.pair.backend;
        if ![&current, &older]
            .iter()
            .any(|list| list.iter().any(|s| s.pair.backend == backend))
        {
            older.push(scored);
        }
    }
    (current, older)
}

/// The list of an engine that has only a legacy pair here: that pair, marked `older_model`, alone.
pub(super) fn older_list(mut top: Scored) -> EngineList {
    top.pair.role = PairRole::OlderModel;
    EngineList {
        backend: top.pair.backend,
        top: top.pair,
        alternatives: Vec::new(),
    }
}
