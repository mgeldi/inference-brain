//! The fit of one `/models` row on the machine the daemon publishes, as the daemon judges it.
//!
//! The question a client used to answer for itself: does this model's launch stand on the card,
//! does it need system memory, is it past both, or is there too little known to say. It is
//! answered in two steps, because its inputs have two owners. [`launch_figures`] belongs to the
//! launch: the supervisor works the parts of the default launch's estimate out of its plan when it
//! builds the row (the weights on the card, the KV cache of the plan's footprint **at the types
//! that plan caches at, over the dimensions of the model file**, the projector its card holds, the
//! engine's allowance), and they are a fact of the launch, not of the load of the card. [`row_fit`]
//! belongs to the machine: the control plane compares those parts with the card it has just read
//! ([`row_memory`], the board sample of the same publish) and does no arithmetic of its own.
//!
//! The parts came from **one** rule at first, because one placement was known: the launch that
//! stands every weight on the card, as llama.cpp and NInfer do. Three more engines state their
//! placement in their own flags, and the rules are the engine's data
//! (`backend_kind::fit_rules`, rule 12), read off the resolved plan the way the estimate reads
//! the cache types:
//!
//! - [`fit::resident`](resident) — llama.cpp, NInfer, and the FreeToken row that stands on its
//!   card: the OOM preflight's rule for the same plan and the same machine, `gpu` is `Fits`,
//!   `does_not_fit` is its `Warn` or its `Block`, `unknown` is its `Unknown`; the offload is the
//!   fit's own rule, which the preflight does not judge.
//! - [`fit::pack`](pack) — Strata and PolyStrata: the dense part, the KV window the engine keeps
//!   on the card, the reserve it leaves free, its projector, its draft head and its allowance on
//!   the card; the routed experts in a GPU cache the engine sizes, and system memory for the
//!   rest (the engine's arena or its file cache); the per-layer table on the card in no case.
//! - [`fit::share`](share) — vLLM: `--gpu-memory-utilization` of the card, and the weights and
//!   the cache have to live inside it.
//! - [`fit::stream`](stream) — FreeToken: `--gpu` is a device index; a row that states it and
//!   no knob that moves weights is a resident launch, any other FreeToken row is `unknown`, and
//!   a directory artifact whose `config.json` states no cache dimensions.
//! - [`fit::draft`](draft) and [`fit::flags`](flags) are the readers of the plan the Pack, Share
//!   and Stream rules share: the draft head a Strata launch loads, and the flags of the row.
//!
//! `fit::rules` is the dispatch: a `match` on that data, never on the kind.
//!
//! The reading of the card is the preflight's as well ([`MemoryReading::free_after`], through
//! [`MemoryFacts::of`]): what is free plus what the model that runs now holds, capped at the card.
//! A model that runs whose holding the host did not report (`nvidia-smi` under WDDM, always on
//! Windows) is read as holding at most the card's use less the screen reserve ([`board_holding`]),
//! never a zero. The preflight leaves the same holding unknown.
//!
//! Unknown inputs answer [`FitVerdict::Unknown`] and never a guess: no board, no weights on disk,
//! a file under the 1 MiB floor the preflight and the fit share (`preflight::card_weights`, read
//! once at [`launch_figures`], so no engine's rule sees a stub as a weight to place),
//! a placement flag the plan does not state (Strata's `--expert-cache` and reserve), a model file the daemon could not weigh whole (a
//! quantisation type the table lacks, a shard that does not parse, experts the file states and
//! does not hold, a ready-made pack's tables), an expert cache stated as a count of
//! experts and not a figure of bytes, a launch with no card to place the block rule on, a
//! projector whose file is not there, and a cache the estimate cannot size (a cache type the
//! engine's table does not name). A figure the host did not report stays `null` in the machine object, and the host's own
//! memory, which the block rule and the Pack and Stream rules judge beside the card, stays out of
//! it: the list names the card it was judged against.

use super::preflight::{Holding, LaunchFacts, MemoryFacts, MemoryReading, card_weights};
use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::ResolvedRule;
use crate::protocol::gpu::{BoardMemory, GpuDto};
use crate::protocol::models::{
    FitDto, FitLaunch, FitMachineDto, FitSplitDto, FitVerdict, ModelRowDto,
};

pub(crate) mod draft;
pub(crate) mod flags;
pub(crate) mod folder;
#[cfg(test)]
mod folder_tests;
pub(crate) mod pack;
pub(crate) mod ram_margin;
#[cfg(test)]
mod ram_margin_tests;
pub(crate) mod resident;
pub(crate) use resident::ResidentSplit;
#[cfg(test)]
mod pack_pinned_tests;
#[cfg(test)]
mod pack_tests;
mod rules;
pub(crate) mod screen_reserve;
#[cfg(test)]
mod screen_reserve_tests;
mod share;
#[cfg(test)]
mod share_tests;
mod stream;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
pub(crate) mod tests;

const BYTES_PER_MIB: u64 = 1_048_576;

/// What a default launch is expected to need, as the row publishes it: the estimate the OOM
/// preflight would state, the parts of it where the launch places them, and the **rule** those
/// parts are judged by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaunchFigures {
    /// The row's `vram_estimate_mib`: the weights, the engine's allowance, the KV cache at the
    /// launch's precision and the projector on the card; `None` when the estimate says nothing
    /// (weights not on the card for this launch, a launch that offloads them, no artifact on
    /// disk, a projector file not weighed, a placement the engine's rule places by its own
    /// arithmetic and the estimate does not count).
    pub(crate) estimate_mib: Option<u64>,
    /// The row's parts, `None` for a launch with nothing to place: an artifact that is not on
    /// disk, a file under the preflight's floor, a row whose rule states no placement.
    pub(crate) split: Option<FitSplitDto>,
    /// The engine's rule with this launch's figures read into it; `None` with the split, for a
    /// launch no rule judges.
    pub(crate) rule: Option<ResolvedRule>,
}

/// The figures of a launch of `kind` with `weights_bytes` on disk, over the [`LaunchFacts`] of
/// one plan (its KV footprint, its cache precision, its projector, the placement flags its engine
/// reads, and the split of the model file's weights): the resident arithmetic
/// (`launch::estimate`) for the estimate and for the parts of a launch that stands its weights on
/// the card, and the engine's own rule beside them for every launch that places them another way.
///
/// The weights reach the **placement** through [`preflight::card_weights`], the floor the
/// preflight's judgement and this fit share: a file under 1 MiB is no model's weights, so the
/// Pack, Share, Stream and resident rules are handed `None` for them and are left with nothing to
/// place — no split, `unknown`. One floor, at the one entry (rule 11), not one per engine's rule.
/// The estimate and the row's `artifact_bytes` keep the bytes: the floor governs where a launch
/// stands its weights, not what the disk holds.
pub(crate) fn launch_figures(
    kind: BackendKind,
    weights_bytes: Option<u64>,
    offloads_weights: bool,
    facts: &LaunchFacts,
) -> LaunchFigures {
    let estimate = facts.parts(kind, weights_bytes, offloads_weights);
    // The cache of a context, the projector the card holds, and the engine's allowance stand on
    // the card whatever the launch does with its weights, which is why the split reads them from
    // the resident arithmetic: the figures are the estimate's, and an offload changes only where
    // the weights stand.
    let resident_parts = facts.parts(kind, weights_bytes, false);
    // The shared floor, taken with the gate left open: where a launch's weights stand is each
    // rule's own question (`LaunchFacts::weights_on_the_card` for the resident split, the plan's
    // placement flags for the Stream rule, the model file's tensor split for the Pack rule), and
    // the floor — is there a model's weights to place at all — is asked once, here.
    let weights = card_weights(true, weights_bytes);
    let resident = ResidentSplit {
        kind,
        weights_bytes: weights,
        offloads_weights,
        facts,
        parts: &resident_parts,
    };
    let rule = rules::resolve(kind, facts, weights);
    let split = rules::split(rule, &resident);
    // The estimate is the resident arithmetic over the calibration where the model file states
    // no dimensions.
    LaunchFigures {
        estimate_mib: estimate.total_mib,
        split,
        rule,
    }
}

impl LaunchFigures {
    /// The row's typed hand-off to the control plane: the parts and the rule that placed them,
    /// `None` for a launch nothing was worked out for.
    pub(crate) fn launch(self) -> Option<FitLaunch> {
        let split = self.split?;
        let rule = self.rule?;
        Some(FitLaunch { split, rule })
    }
}

/// The machine of the board sample `gpu`, beside `ram_total_bytes` of system memory: the reading
/// [`row_fit`] judges a row against. A sample that is not a board leaves every card figure
/// unknown. The machine object names the model's holding only where the board listed it: a bound
/// ([`board_holding`]) is not the model's own figure.
pub(crate) fn row_memory(
    gpu: &GpuDto,
    ram_total_bytes: Option<u64>,
    commit_free_mib: Option<u64>,
) -> MemoryFacts {
    let board = gpu.memory();
    let facts = MemoryFacts::of(&MemoryReading {
        total_mib: board.memory_total_mib,
        free_mib: board.memory_free_mib,
        ram_total_mib: ram_total_bytes.map(|bytes| bytes / BYTES_PER_MIB),
        holding: board_holding(&board),
    });
    MemoryFacts {
        commit_free_mib,
        engine_holds_mib: board.model_memory_mib.and(facts.engine_holds_mib),
        ..facts
    }
}

/// What the model holds on the card of `board`, the one rule the model list and the window's
/// preview judge a switch by: the memory the board lists for the model's processes, nothing when
/// no model runs, and for a process the board names with no memory (`nvidia-smi` under WDDM, which
/// reports no per-process allocation) at most the card's use less the screen reserve
/// ([`screen_reserve::floor_mib`]). The reserve is the share the desktop and the other programs are
/// counted with while the model's own figure is unknown, the share the recommendation leaves them
/// on an empty card, so a row is judged against the card less it either way. Where the daemon
/// attributed the model's share without a listed figure (`gpu::model_share`: the rise of its load),
/// that share is the holding, the figure the window draws as the model's.
pub(crate) fn board_holding(board: &BoardMemory) -> Holding {
    match (
        board.model_memory_mib.or(board.model_share_mib),
        board.model_pid,
    ) {
        (Some(held), _) => Holding::Known(held),
        (None, Some(_)) => board.memory_total_mib.zip(board.memory_free_mib).map_or(
            Holding::Unreadable,
            |(total, free)| {
                Holding::Known(
                    total
                        .saturating_sub(free)
                        .saturating_sub(screen_reserve::floor_mib(total)),
                )
            },
        ),
        (None, None) => Holding::Absent,
    }
}

/// The `fit_machine` object of a model list: the card the rows were judged against.
pub(crate) fn fit_machine(memory: &MemoryFacts) -> FitMachineDto {
    FitMachineDto {
        gpu_budget_mib: memory.vram_free_mib,
        gpu_total_mib: memory.vram_total_mib,
        gpu_held_by_model_mib: memory.engine_holds_mib,
    }
}

/// The `fit` of `row` against `memory`: the verdict on its parts, judged by the rule that placed
/// them, and the parts. A row the supervisor worked no parts out for — nothing to place, no rule
/// that judges this launch — is `unknown` and carries no split.
pub(crate) fn row_fit(row: &ModelRowDto, memory: &MemoryFacts) -> FitDto {
    launch_fit(row.fit_launch, memory)
}

/// The `fit` of one launch's parts against `memory`: what [`row_fit`] answers for a published row,
/// and what the window's preview answers for a launch that is only staged (a new memory size on
/// the slider), so the two never judge one launch by two rules.
pub(crate) fn launch_fit(launch: Option<FitLaunch>, memory: &MemoryFacts) -> FitDto {
    let (split, verdict, commit_tight, reserve_short) = match launch {
        None => (None, FitVerdict::Unknown, None, None),
        Some(FitLaunch { split, rule }) => (
            Some(rules::placed(rule, split, memory)),
            rules::verdict(rule, &split, memory),
            rules::commit_tight(rule, memory),
            rules::reserve_short(rule, memory),
        ),
    };
    FitDto {
        verdict,
        split,
        commit_tight,
        reserve_short,
    }
}
