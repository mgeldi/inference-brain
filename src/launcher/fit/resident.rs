//! The resident rule: the launch that stands its weights on the card, as llama.cpp and NInfer
//! place them and as a FreeToken row the adapter put on the card places them.
//!
//! This is the rule the OOM preflight judges with, moved here unchanged: the block rule
//! on the weights, then the card's share — the weights on it, the KV cache at the launch's
//! precision, the projector it loads and the engine's allowance — against the device memory the
//! launch will have. `launcher::fit_tests` pins the two together for every resident fixture row:
//! `gpu` is the preflight's `Fits`, `does_not_fit` its `Warn` or its `Block`, `unknown` its
//! `Unknown`.
//!
//! The split reads the cache, the projector and the allowance from the **resident** arithmetic
//! even for a launch that offloads: those three stand on the card whatever the launch does with
//! its weights, and the offload changes only where the weights stand.

use super::super::preflight::{LaunchFacts, MemoryFacts, card_weights};
use crate::backend_kind::BackendKind;
use crate::launch::estimate::EstimateParts;
use crate::protocol::models::{FitSplitDto, FitVerdict};

const BYTES_PER_MIB: u64 = 1_048_576;

/// The resident arithmetic of one launch, as `launcher::fit` worked it out of the plan: the
/// engine, the bytes of its weights on disk, whether the launch keeps them on the card, the
/// facts of the plan and the parts of the resident estimate. One bundle, so the split and the
/// rule read the same figures and a call site passes one argument (rule 10).
pub(crate) struct ResidentSplit<'a> {
    pub(crate) kind: BackendKind,
    pub(crate) weights_bytes: Option<u64>,
    pub(crate) offloads_weights: bool,
    pub(crate) facts: &'a LaunchFacts,
    pub(crate) parts: &'a EstimateParts,
}

/// The parts of a resident launch: the weights where the launch puts them, and the cache, the
/// projector and the allowance, which stand on the card whatever happens to the weights. `None`
/// for a launch with no weights to place: no artifact on disk, a file under the preflight's
/// floor, an engine whose weights do not stand on the card.
pub(crate) fn split(launch: &ResidentSplit<'_>) -> Option<FitSplitDto> {
    let ResidentSplit {
        kind,
        weights_bytes,
        offloads_weights,
        facts,
        parts,
    } = *launch;
    card_weights(facts.weights_on_the_card(kind), weights_bytes).map(|weights| {
        let weights_mib = weights / BYTES_PER_MIB;
        let (weights_gpu_mib, weights_ram_mib) = if offloads_weights {
            // Part of the weights stays in system memory: the file's size is what memory must
            // hold, and the share the engine moves onto the card is no figure the daemon has.
            (None, weights_mib)
        } else {
            let host = facts.host_table_bytes(weights);
            let in_ram =
                if facts.stream_ple() == Some(crate::backend_kind::fit_rules::PleIo::Direct) {
                    0
                } else {
                    host / BYTES_PER_MIB
                };
            (Some((weights - host) / BYTES_PER_MIB), in_ram)
        };
        FitSplitDto {
            weights_gpu_mib,
            weights_ram_mib: Some(weights_ram_mib),
            kv_mib: parts.kv_mib,
            projector_mib: parts.projector_mib,
            overhead_mib: Some(parts.engine_mib),
        }
    })
}

/// How the parts of a resident launch stand against `memory`: the preflight's block rule on the
/// weights, then the card's share — the weights on it, the KV cache at the launch's precision,
/// the projector it loads and the engine's allowance — against the device memory the launch will
/// have. A part of that share the caller does not have (a projector whose file is not there)
/// leaves the verdict `unknown`, but never a block refused.
pub(crate) fn verdict(split: &FitSplitDto, memory: &MemoryFacts) -> FitVerdict {
    // The block rule first, as the preflight runs it: weights past the card and the host
    // together fit nowhere, and that is said whatever the rest of the estimate is.
    let weights = split.weights_gpu_mib.unwrap_or(0) + split.weights_ram_mib.unwrap_or(0);
    if memory.exceeded_by(weights).is_some() {
        return FitVerdict::DoesNotFit;
    }
    // Then what the card must hold. Every part of it is needed: a launch that loads a projector
    // the caller could not weigh has no figure to compare with the budget.
    let (Some(kv), Some(overhead), Some(projector)) =
        (split.kv_mib, split.overhead_mib, split.projector_mib)
    else {
        return FitVerdict::Unknown;
    };
    let on_the_card = split.weights_gpu_mib.unwrap_or(0) + kv + overhead + projector;
    match (memory.vram_free_mib, split.weights_gpu_mib) {
        (Some(budget), _) if on_the_card > budget => FitVerdict::DoesNotFit,
        (Some(_), Some(_)) => FitVerdict::Gpu,
        // An offload within the budget: the weights are within the card and the host together
        // only if both totals were reported, which the block rule needs to have said.
        (Some(_), None) if memory.vram_total_mib.is_some() && memory.ram_total_mib.is_some() => {
            FitVerdict::SystemMemory
        }
        _ => FitVerdict::Unknown,
    }
}

/// The verdict on the parts of a launch that leaves the layer count to llama.cpp's fit.
///
/// The engine puts every layer on the card when the parts fit the budget (`gpu`). When they do not,
/// `--fit` lowers the layer count until they do, and the **cache of each layer it moves goes with
/// it** — the cache of a layer is allocated where the layer is — so the weights and the cache both
/// stand in system memory, as far as they must (`system_memory`). Measured with the pinned build's
/// `llama-fit-params`: a 4B Q5_K_M model at `-c 32768`, whose f16 cache alone is about 4.5 GiB, gets
/// `-ngl 7` with a fit target that leaves about 1.5 GiB free, and runs.
///
/// What cannot be moved is the allowance (the CUDA context and the compute buffers) and a projector
/// the card holds; if even those are past the budget nothing loads (`does_not_fit`). The block rule
/// is the host's: the weights and the cache together past the card and the host memory fit nowhere,
/// whatever the engine moves.
pub(crate) fn auto_fit_verdict(split: &FitSplitDto, memory: &MemoryFacts) -> FitVerdict {
    let weights = split.weights_gpu_mib.unwrap_or(0) + split.weights_ram_mib.unwrap_or(0);
    let (Some(kv), Some(overhead), Some(projector)) =
        (split.kv_mib, split.overhead_mib, split.projector_mib)
    else {
        // A part that is not known leaves the rest of the rule nothing to compare, but the weights
        // alone past the machine are `does_not_fit` whatever the cache is.
        return if memory.exceeded_by(weights).is_some() {
            FitVerdict::DoesNotFit
        } else {
            FitVerdict::Unknown
        };
    };
    if memory.exceeded_by(weights + kv).is_some() {
        return FitVerdict::DoesNotFit;
    }
    let Some(budget) = memory.vram_free_mib else {
        return FitVerdict::Unknown;
    };
    if split.weights_gpu_mib.unwrap_or(0) + kv + overhead + projector <= budget {
        return FitVerdict::Gpu;
    }
    // Without a layer on the card, the allowance and the projector still stand there.
    if overhead + projector > budget {
        return FitVerdict::DoesNotFit;
    }
    match (memory.vram_total_mib, memory.ram_total_mib) {
        (Some(_), Some(_)) => FitVerdict::SystemMemory,
        _ => FitVerdict::Unknown,
    }
}

/// The resident parts of an estimate, as the split a row publishes states them for a launch that
/// keeps its weights on the card: what the OOM preflight hands the verdict of a launch that
/// leaves the layer count to the engine's fit, so that it and the row judge one set of figures.
pub(crate) fn resident_split(parts: &EstimateParts) -> FitSplitDto {
    FitSplitDto {
        weights_gpu_mib: parts.weights_mib,
        weights_ram_mib: Some(0),
        kv_mib: parts.kv_mib,
        projector_mib: parts.projector_mib,
        overhead_mib: Some(parts.engine_mib),
    }
}

/// The parts of a launch that leaves the layer count to the engine's fit, as `memory` places
/// them: where the card holds everything the parts stand as the resident rule has them, and where
/// the engine has to move layers to system memory the card's share of the weights is no figure
/// the daemon has — the offload's parts, as [`split`] states them for a launch that says so. The
/// cache goes with the layers (`auto_fit_verdict`): `kv_mib` stays the size of the whole cache,
/// and what of it the card holds is no figure either.
pub(crate) fn auto_fit_placed(split: FitSplitDto, memory: &MemoryFacts) -> FitSplitDto {
    if auto_fit_verdict(&split, memory) != FitVerdict::SystemMemory {
        return split;
    }
    FitSplitDto {
        weights_gpu_mib: None,
        weights_ram_mib: Some(
            split.weights_gpu_mib.unwrap_or(0) + split.weights_ram_mib.unwrap_or(0),
        ),
        ..split
    }
}
