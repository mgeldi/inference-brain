//! The engine's rule, with one launch's figures read into it: what the fit judges.
//!
//! `row_fit` asks **this** module for the rule of a launch, and the rule of the verdict, and it
//! dispatches on the data of `backend_kind::fit_rules` — never on `BackendKind` (rule 12). The
//! engine says which flag states which placement; the plan reader (`launcher::preflight`) says
//! what the launch states; this module turns the pair into the figures a verdict is a function
//! of, and into the parts the row publishes.
//!
//! The readings of a launch:
//!
//! - [`FitRule::Resident`] — llama.cpp and NInfer, and the FreeToken row that stands on its card:
//!   [`resident`], the OOM preflight's own rule. A llama.cpp launch that states no layer count
//!   and leaves the engine's fit on ([`ResolvedRule::AutoFit`]) has the same parts and the
//!   verdict of the engine's own behaviour: every layer on the card when the estimate fits it,
//!   layers in system memory when it does not.
//! - [`FitRule::Pack`] — Strata and PolyStrata: the dense part on the card beside the KV window
//!   the engine keeps there, the reserve it leaves free, its projector, its draft head and its
//!   allowance; the routed experts in a GPU cache the engine sizes, and system memory for the
//!   rest, held as the engine's arena or through its file cache.
//! - [`FitRule::Share`] — vLLM: a share of the card, decided by the row's own
//!   `--gpu-memory-utilization`, and the weights and the cache have to live inside it.
//! - [`FitRule::Folder`] — Edge0: the Pack rule's arithmetic over the files of its released
//!   folder and the engine words inside `--strata-arg` ([`folder`]).
//! - [`FitRule::Stream`] — FreeToken: resident while the row states no knob that moves weights,
//!   on the card its `--gpu` names or the first.
//!
//! A figure the plan does not state is no figure: the rule answers
//! [`FitVerdict::Unknown`], and never a guess of one. The MiB of a part is the bytes divided by
//! 1 048 576, whole: the estimate's own rounding, so a row's parts and its `vram_estimate_mib`
//! add up the same way for the launches they both describe.

use super::super::preflight::LaunchFacts;
use super::folder;
use super::pack;
use super::resident;
use super::resident::ResidentSplit;
use super::screen_reserve;
use super::share;
use super::stream;
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::{FitRule, ResolvedRule};
use crate::launcher::preflight::MemoryFacts;
use crate::protocol::models::{FitCommitDto, FitReserveDto, FitSplitDto, FitVerdict};

/// The rule of `kind`'s launch, with the figures of this plan read into it, and `None` when the
/// engine's rule has nothing to say about this launch: a FreeToken row that states a knob that
/// moves weights, or an option no source documents, is placed nowhere the daemon can judge.
pub(crate) fn resolve(
    kind: BackendKind,
    facts: &LaunchFacts,
    weights_bytes: Option<u64>,
) -> Option<ResolvedRule> {
    match kind.capabilities().fit {
        FitRule::Resident if facts.flags.auto_fit => Some(ResolvedRule::AutoFit),
        FitRule::Resident => Some(ResolvedRule::Resident),
        FitRule::Pack(rule) => Some(ResolvedRule::Pack(pack::figures(
            rule,
            facts,
            weights_bytes,
        ))),
        FitRule::Share(rule) => share::figures(rule, facts, weights_bytes).map(ResolvedRule::Share),
        FitRule::Stream(_) => stream::figures(facts).map(ResolvedRule::Stream),
        FitRule::Folder(rule) => folder::figures(rule, facts).map(ResolvedRule::Pack),
    }
}

/// The parts of the launch, placed where its rule says they stand: the resident rule's parts for
/// a launch that stands its weights on the card, the Pack rule's for a launch that splits the
/// model over the card and system memory, and so on. `None` for a launch with nothing to place.
pub(crate) fn split(
    rule: Option<ResolvedRule>,
    resident: &ResidentSplit<'_>,
) -> Option<FitSplitDto> {
    match rule {
        None => None,
        Some(ResolvedRule::Resident | ResolvedRule::AutoFit) => resident::split(resident),
        Some(ResolvedRule::Pack(figures)) => pack::split(figures),
        Some(ResolvedRule::Share(figures)) => share::split(figures),
        // A launch that stands on its card has the resident parts, and the resident rule judges
        // them: the split is worked out the same way, gate and floor included, with the
        // calibration's cache where the model file states no dimensions.
        Some(ResolvedRule::Stream(_)) => resident::split(resident),
    }
}

/// The parts of the launch as its verdict places them on `memory`: the Pack rule moves the share
/// of the experts the card's cache holds onto the card, the engine's own fit moves the weights
/// into system memory when the card cannot hold them, every other rule's parts are already where
/// they stand.
///
/// The Pack rule's share is placed on the card emptied less the screen reserve
/// ([`screen_reserve::emptied`]), the yardstick the recommendation offers the row with
/// (`pairs::judge::prepared_card_mib`): what the model needs on the card is one figure, whichever
/// model happens to run and whatever the other programs hold now. The verdict is still
/// judged on `memory`.
pub(crate) fn placed(rule: ResolvedRule, split: FitSplitDto, memory: &MemoryFacts) -> FitSplitDto {
    match rule {
        ResolvedRule::Pack(figures) => {
            pack::placed(figures, split, &screen_reserve::emptied(memory))
        }
        ResolvedRule::AutoFit => resident::auto_fit_placed(split, memory),
        ResolvedRule::Resident | ResolvedRule::Share(_) | ResolvedRule::Stream(_) => split,
    }
}

/// The verdict on `split`, judged by the rule that placed it against `memory`.
pub(crate) fn verdict(rule: ResolvedRule, split: &FitSplitDto, memory: &MemoryFacts) -> FitVerdict {
    match rule {
        ResolvedRule::Resident => resident::verdict(split, memory),
        ResolvedRule::AutoFit => resident::auto_fit_verdict(split, memory),
        ResolvedRule::Pack(figures) => pack::verdict(figures, memory),
        ResolvedRule::Share(figures) => share::verdict(figures, memory),
        ResolvedRule::Stream(_)
            if split
                .weights_ram_mib
                .zip(memory.ram_total_mib)
                .is_some_and(|(pinned, ram)| pinned > ram) =>
        {
            FitVerdict::DoesNotFit
        }
        ResolvedRule::Stream(_) => resident::verdict(split, memory),
    }
}

/// The commit shortfall of a placed Pack launch on `memory`; no other rule charges the commit.
pub(crate) fn commit_tight(rule: ResolvedRule, memory: &MemoryFacts) -> Option<FitCommitDto> {
    match rule {
        ResolvedRule::Pack(figures) => pack::commit_tight(figures, memory),
        ResolvedRule::Resident
        | ResolvedRule::AutoFit
        | ResolvedRule::Share(_)
        | ResolvedRule::Stream(_) => None,
    }
}

/// The screen-reserve notice of a placed Pack launch on `memory`; no other rule has a reserve it
/// states.
pub(crate) fn reserve_short(rule: ResolvedRule, memory: &MemoryFacts) -> Option<FitReserveDto> {
    match rule {
        ResolvedRule::Pack(figures) => screen_reserve::short(figures, memory),
        ResolvedRule::Resident
        | ResolvedRule::AutoFit
        | ResolvedRule::Share(_)
        | ResolvedRule::Stream(_) => None,
    }
}
