//! The Share rule: the launch that takes a share of the card and lives inside it (vLLM).
//!
//! vLLM does not place parts: it takes a fraction of the device memory —
//! `--gpu-memory-utilization`, a decimal of the card, 0.9 when the row states none — and its
//! weights, its KV cache, its projector and its context all have to stand inside that share.
//! Outside the share it does not go: it fetches its weights itself, and a launch that would pass
//! its own ceiling is the launch the operator has to resize.
//!
//! ```text
//! share = card_total × permille / 1000
//! gpu            iff weights + kv + allowance + projector <= share  and  share <= budget
//! system_memory  iff weights − offload + kv + allowance + projector <= share
//!                and  share <= budget  and  offload <= ram
//! does_not_fit   otherwise
//! ```
//!
//! `offload` is `--cpu-offload-gb`: the GiB of the weights the launch keeps in system memory,
//! where the engine can reach them. vLLM offloads nothing by default, so an unstated flag is a
//! whole launch on the card, and the second line says nothing about a launch that states no
//! offload.
//!
//! The card's **budget** is the memory the launch will have once the model that runs gives its
//! own back; the **share** is what the engine lets itself take of the whole card. A share above
//! the budget by more than the allowance is a launch that will not get what it asked for, and
//! says `does_not_fit`: the card it was promised is not the card it will have. A share above it by
//! less is judged inside the share like any other (the desktop holding a few hundred MiB more than
//! the share leaves is no reason for a red card; vLLM started natively in that case).
//!
//! The cache is sized from the **model's own dimensions** or not at all. A directory artifact
//! (a vLLM model) states them in its `config.json` (`model_file::hf_config`), which the row reads
//! as a GGUF's header. The calibration is one measured model's 16 KiB a token: a 128k-context row
//! of a bigger model would read `gpu` while vLLM refuses to start because `max_model_len` does not
//! fit its cache. So the cache of a folder whose `config.json` states too little is unstated
//! (`kv_mib: null`), and the rule says what is certain without it: a share past the card, or
//! weights, the allowance and the projector alone past the share, are `does_not_fit` (the cache
//! only adds); everything else is `unknown`.
//!
//! No local artifact (a remote model reference the backend fetches), a directory whose weight
//! files are of more than one format (the safetensors beside a `.bin` copy, an `original/`
//! tree) or of none, no cache figure the estimate can size (vLLM declares no cache type, so a
//! row that states `--kv-cache-dtype` states a cache nobody sizes), a model spread over several
//! cards (`--tensor-parallel-size` or `--pipeline-parallel-size` above one), a
//! `--cpu-offload-gb` that is no whole number of GiB, a `--gpu-memory-utilization` the daemon
//! cannot read, no card total, no budget, and no host memory where an offload decides, all
//! answer `unknown` — never a guess.

use super::super::preflight::LaunchFacts;
use super::super::preflight::MemoryFacts;
use crate::backend_kind::fit_rules::{ShareFigures, ShareRule};
use crate::launch::estimate::FIXED_MIB;
use crate::protocol::models::{FitSplitDto, FitVerdict};

const BYTES_PER_MIB: u64 = 1_048_576;
const MIB_PER_GIB: u64 = 1_024;
/// The permille a utilization of the whole card is written in: 1000 of 1.
const PERMILLE: u64 = 1_000;

/// The Share rule's figures for one launch: the weights on disk (no local artifact, no figure),
/// the cache of the launch's footprint at the types it states, the share of the card its row
/// asks for, and the offload into system memory. `None` for a launch with no weights to place: a
/// remote reference the backend fetches, an artifact that is not there, and a file under the
/// 1 MiB floor — which `fit::launch_figures` applies once for every rule, not this one restating
/// it.
pub(crate) fn figures(
    rule: ShareRule,
    facts: &LaunchFacts,
    weights_bytes: Option<u64>,
) -> Option<ShareFigures> {
    weights_bytes?;
    // The weights are the files of the one format the directory holds: its size on disk counts
    // every file in it (a `.bin` copy beside the safetensors, an `original/` tree, a tokenizer).
    let weights_mib = facts.weights?.total() / BYTES_PER_MIB;
    let flags = &facts.flags;
    // A model over several cards is not one card's weights; an offload the daemon cannot read is
    // not no offload.
    if flags.spread || (flags.offload_stated && flags.offload_gib.is_none()) {
        return None;
    }
    Some(ShareFigures {
        weights_mib: Some(weights_mib),
        kv_mib: facts.sized_kv_mib(facts.tokens),
        projector_mib: facts.projector.mib(),
        permille: share_permille(facts, rule)?,
        offload_mib: flags
            .offload_gib
            .map_or(0, |gib| gib.saturating_mul(MIB_PER_GIB)),
        allowance_mib: FIXED_MIB,
    })
}

/// The permille of the card the launch takes: the row's own `--gpu-memory-utilization`, and
/// where the row states no flag at all the engine's default. A row that **states** a share the
/// daemon cannot read — `1.5` of the card, a word that is no decimal — states no share, and the
/// rule has nothing to judge: the default of the engine that was asked for nothing is not a
/// reading of the launch that was.
fn share_permille(facts: &LaunchFacts, rule: ShareRule) -> Option<u32> {
    match (facts.flags.permille, facts.flags.utilization_stated) {
        (Some(permille), _) => Some(permille),
        (None, true) => None,
        (None, false) => Some(rule.default_permille),
    }
}

/// The parts of the row: what the card holds inside the share, and what the launch keeps in
/// system memory.
pub(crate) fn split(figures: ShareFigures) -> Option<FitSplitDto> {
    let weights = figures.weights_mib?;
    Some(FitSplitDto {
        weights_gpu_mib: Some(weights.saturating_sub(figures.offload_mib)),
        weights_ram_mib: Some(figures.offload_mib),
        kv_mib: figures.kv_mib,
        projector_mib: figures.projector_mib,
        overhead_mib: Some(figures.allowance_mib),
    })
}

/// The verdict on a Share launch against `memory`: the whole launch, or the part of it that stays
/// on the card once the offload goes to system memory, inside the share the row asked for, with
/// the share within the memory the launch will have.
pub(crate) fn verdict(figures: ShareFigures, memory: &MemoryFacts) -> FitVerdict {
    let (Some(total), Some(budget), Some(weights), Some(projector)) = (
        memory.vram_total_mib,
        memory.vram_free_mib,
        figures.weights_mib,
        figures.projector_mib,
    ) else {
        return FitVerdict::Unknown;
    };
    let share = total.saturating_mul(u64::from(figures.permille)) / PERMILLE;
    // A share past the budget by more than the allowance is a card the launch will not get. Past
    // it by less (the desktop's own few hundred MiB on a 32 GB card at the default 0.9), the
    // launch is judged inside its share: it starts there, as a freshly set-up vLLM pair did
    // natively while this rule had painted its card "does not fit".
    if share > budget.saturating_add(figures.allowance_mib) {
        return FitVerdict::DoesNotFit;
    }
    let Some(kv) = figures.kv_mib else {
        // The cache is unstated: what the weights, the allowance and the projector need on the
        // card is a floor, and a floor past the share is a launch that cannot fit.
        let floor = weights
            .saturating_sub(figures.offload_mib)
            .saturating_add(figures.allowance_mib)
            .saturating_add(projector);
        return if floor > share {
            FitVerdict::DoesNotFit
        } else {
            FitVerdict::Unknown
        };
    };
    let standing = |on_card: u64| {
        on_card
            .saturating_add(kv)
            .saturating_add(figures.allowance_mib)
            .saturating_add(projector)
            <= share
    };
    if standing(weights) {
        return FitVerdict::Gpu;
    }
    // The launch does not fit its share as a whole: only an offload into system memory can place
    // it, and a launch that states none has nowhere else for the weights to go.
    if figures.offload_mib == 0 {
        return FitVerdict::DoesNotFit;
    }
    let Some(ram) = memory.ram_total_mib else {
        return FitVerdict::Unknown;
    };
    let card_part = weights.saturating_sub(figures.offload_mib);
    if standing(card_part) && figures.offload_mib <= ram {
        FitVerdict::SystemMemory
    } else {
        FitVerdict::DoesNotFit
    }
}
