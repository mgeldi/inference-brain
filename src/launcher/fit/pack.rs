//! The Pack rule: a model split over the card and system memory (Strata, PolyStrata).
//!
//! The Strata engines load the **dense** part of a mixture-of-experts model onto the card — the
//! attention, the embeddings, the norms, the router and the shared expert, which every token runs
//! through — and cache as many of the **routed experts** there as the card has left. What the
//! card does not hold stands in system memory, and **how** it stands there is the engine's
//! documented default or one of two opt-outs (`backend_kind::fit_rules` quotes the help):
//!
//! - **The resident arena** is the default. Every expert is loaded into RAM at start, before the
//!   card's cache is sized, and stays there beside the copies the cache holds (0.1.57: "loaded
//!   46.84 GiB", 50 GiB of resident memory with 22 GiB of experts on the card); the engine
//!   refuses to start when the RAM is short ("the expert arena needs %.2f GiB of RAM but %.2f
//!   GiB is available").
//! - **`--mmap-experts`** opts out of it, back to a mapping of the files: the OS file cache holds
//!   what the card does not, and there is no RAM gate. **`--resident-experts`** is the low-RAM
//!   mode built on it — "plain mmap if it does not fit" — and gives "the same answers as
//!   --mmap-experts for the same placement". PolyStrata reads every expert the card's cache
//!   misses through the file cache, the same way.
//!
//! The card also holds the window of the KV cache the engine keeps there (`--kv-resident`; the
//! whole K/V then stands in pinned RAM; a row that states none streams nothing, the engine's
//! documented default `0`, and the whole cache stands on the card), the device memory the engine
//! leaves free
//! (`--vram-reserve-mib`), the vision projector its row loads, the MTP draft head
//! (`launcher::fit::draft`) and the allowance a CUDA launch costs. The model's
//! **per-layer token-embedding table** (`per_layer_token_embd.weight`, tens of GiB on a real
//! pack) stands on the card in no case: `--ple-io direct` (the default) reads it from the SSD and
//! `mmap` pages it through the file cache, so it is nowhere in the sums; `ram` locks the whole
//! table in RAM at start.
//!
//! ```text
//! card_min = dense + kv_window + reserve + projector + draft_head + allowance
//! left     = budget − card_min                      (the engine's expert cache gets this)
//! on_card  = min(expert, left)                       (what the card's cache holds)
//! locked   = kv_pinned + (ple_table  iff  --ple-io ram)        (RAM the engine locks)
//! in_ram   = the arena: expert  |  the mapping: expert − on_card   (what system memory holds)
//! usable   = ram − reserve                          (the engine's own 4 GiB headroom, or 5 % of the RAM)
//!
//! does_not_fit   iff  card_min > budget  or  locked > usable
//!                     or  the arena and  in_ram + locked > usable
//! gpu            iff  on_card = expert
//! system_memory  otherwise (the mapping has no gate beyond `locked`)
//!
//! commit   = dense + kv_window + projector + draft_head + allowance + kv_pinned + table_in_ram
//!            + engine_host + (arena: expert + on_card  |  mapping: on_card)
//! commit_tight   iff  the row is placed (gpu or system_memory), the host reports its free commit
//!                     (only with a fixed commit limit: `HostMemory::limiting_commit_bytes`)
//!                     and  commit > commit_free        (the verdict stays the placement's)
//! ```
//!
//! Windows grants memory against the commit limit, and under WDDM every allocation on the card is
//! charged to the commit as well (Strata-Control `setup.py`, 0.1.57); a host with little free
//! commit may refuse a launch the sums above accept, or start it because Windows grew the page
//! file by itself (measured: 99.6 to 105.7 GiB, free commit down to 0.45 GiB), so a shortfall of
//! the commit alone marks the row tight and does not refuse it. The arena stays whole in RAM beside the copies
//! the card's cache holds (0.1.57 on an RTX 5090: "loaded 46.84 GiB", then "expert cache ... 22.18
//! GiB of VRAM", 77.1 GiB of commit gone), so it counts the card's experts a second time; the
//! mapping holds none in RAM. Linux reports no commit and the rule is as above.
//!
//! The daemon reads the host's **total** memory, and the engine judges its arena against the
//! memory *available*: the reserve ([`ram_margin::reserve_mib`]: the engine's own 4 GiB headroom for
//! its resident copy, or 5 % of the RAM where that is more) stands in for what the operating system
//! and other programs hold, and is the one reserve every judgement of system memory keeps. A busy
//! host can still refuse a launch this rule calls `system_memory`, and the model page, which knows
//! what the programs running now hold, says so against the same reserve.
//!
//! The parts of the model are the bytes of its tensors as the GGUF's own tensor-info table names
//! them (`model_file::gguf_weights`), summed over every shard and only when every shard weighed.
//! A figure the file or the plan does not give leaves the row `unknown`:
//!
//! - a tensor of a quantisation type the table lacks, a shard that does not parse, a file that
//!   states `<arch>.expert_count` experts and holds no routed-expert tensor, a row that names a
//!   ready-made pack's own tables (`--ple-file`) or a draft model's file — the model file is then
//!   not the model;
//! - `--expert-cache` stated as a count of experts (no figure for their bytes) or not stated;
//! - a `--vram-reserve-mib` not stated, a KV cache the estimate cannot size, a projector or a
//!   draft head not weighed;
//! - a model that has a per-layer table on an engine that names no `--ple-io`.
//!
//! The reserve and the projector are two card parts, not one counted twice. The reserve is the
//! room left for **other programs** ("keep more VRAM free than the default" for a card that
//! drives a desktop, Strata's `docs/AMD_HIP.md`); the vision encoder is a process of its own whose
//! "~1.4 GB of VRAM [are] taken from the expert cache" (`docs/DETAILS.md`, troubleshooting), that
//! is, a card part like the dense one. Nothing in the engine's documents puts the encoder inside
//! `--vram-reserve-mib`.
//!
//! That part is **the reader while it runs**. Strata 0.1.57 and later starts it with the first
//! picture and stops it after 120 s without one, and runs it on the processor when the card has no
//! room (measured on 0.1.59 with the card full: a picture read, the card's memory the same before
//! and after). A launch that decodes one request at a time therefore holds none of it between
//! pictures, and its projector is `Absent` here (`launch::projector::stands_on_card`); with two
//! requests or more at once the reader stays on the card and its file counts as above.
//!
//! The projector of a Strata launch is the row's `mmproj`, which the adapter puts on the command
//! only for a launch that states `--vision` (R-14). Strata names no knob field for that path, so
//! `launch::projector` reads it by the **flag** the engine's artifact table declares it under
//! and the fit weighs that file.

use super::super::preflight::{LaunchFacts, MemoryFacts};
use super::ram_margin;
use crate::backend_kind::fit_rules::{ExpertCache, ExpertHold, PackFigures, PackRule, PleIo};
use crate::launch::estimate::FIXED_MIB;
use crate::model_file::gguf_weights::WeightBytes;
use crate::protocol::models::{FitCommitDto, FitSplitDto, FitVerdict};

const BYTES_PER_MIB: u64 = 1_048_576;

/// The Pack rule's figures for one launch: the split of its model file, the KV window the engine
/// keeps on the card and the pinned copy of the whole cache, the reserve, the projector, the
/// draft head and the allowance.
pub(crate) fn figures(
    rule: PackRule,
    facts: &LaunchFacts,
    weights_bytes: Option<u64>,
) -> PackFigures {
    let weights = split_of(facts, weights_bytes);
    let (kv_window_mib, kv_pinned_mib) = kv_parts(rule, facts);
    let mib = |part: fn(&WeightBytes) -> u64| {
        weights
            .as_ref()
            .map(|weights| part(weights) / BYTES_PER_MIB)
    };
    PackFigures {
        dense_mib: mib(|weights| weights.dense_bytes),
        expert_mib: mib(|weights| weights.expert_bytes),
        table_mib: mib(|weights| weights.table_bytes),
        kv_window_mib,
        kv_pinned_mib,
        reserve_mib: facts.flags.reserve_mib,
        default_reserve_mib: rule.default_reserve_mib,
        projector_mib: facts.projector.mib(),
        draft_mib: facts.draft_head.mib(),
        expert_cache: facts.flags.expert_cache,
        hold: facts.flags.hold.unwrap_or(ExpertHold::Arena),
        ple_io: facts.flags.ple_io,
        allowance_mib: FIXED_MIB,
        engine_host_mib: rule.engine_host_mib,
    }
}

/// The parts of the row, machine-independent: the dense part on the card, the experts and the
/// table where the row's flags put them in system memory, the KV window with the reserve in the
/// card's overhead. `None` for a row with no model to place. [`placed`] moves the share of the
/// experts the card's cache holds once the machine is known.
pub(crate) fn split(figures: PackFigures) -> Option<FitSplitDto> {
    // Nothing to place without the dense part: a row whose artifact is not on disk, or whose
    // file is not the whole model, has no split of it, and a table of nulls would read as parts
    // the daemon worked out.
    let dense = figures.dense_mib?;
    Some(FitSplitDto {
        weights_gpu_mib: Some(dense),
        weights_ram_mib: figures
            .expert_mib
            .map(|experts| in_memory(figures, experts)),
        kv_mib: figures.kv_window_mib,
        projector_mib: figures.projector_mib,
        // What the engine itself takes beside the model: the reserve it leaves free, the draft
        // head it loads and its allowance.
        overhead_mib: figures
            .reserve()
            .zip(figures.draft_mib)
            .map(|(reserve, draft)| {
                reserve
                    .saturating_add(draft)
                    .saturating_add(figures.allowance_mib)
            }),
    })
}

/// The parts of the row as the verdict places them on `memory`: the experts the card's cache
/// holds are on the card (`weights_gpu_mib`), so a `gpu` row has every expert there. One meaning
/// for `weights_ram_mib` for every rule: what system memory holds — under the arena every expert,
/// the card's copies beside it, and under the mapping only the rest; with the engine's host part. A row with no verdict to
/// place (unknown, or past the card) keeps the parts of the file.
pub(crate) fn placed(
    figures: PackFigures,
    split: FitSplitDto,
    memory: &MemoryFacts,
) -> FitSplitDto {
    let Placement {
        verdict: FitVerdict::Gpu | FitVerdict::SystemMemory,
        on_card: Some(on_card),
    } = place(figures, memory)
    else {
        return split;
    };
    let (Some(dense), Some(expert)) = (figures.dense_mib, figures.expert_mib) else {
        return split;
    };
    FitSplitDto {
        weights_gpu_mib: Some(dense.saturating_add(on_card)),
        weights_ram_mib: Some(in_memory(
            figures,
            experts_in_ram(figures.hold, expert, on_card),
        )),
        ..split
    }
}

/// What system memory holds for the launch beside `experts`: the per-layer table where the row
/// reads it from memory, the KV cache the engine pins there while it streams a window (the whole
/// cache: at a million tokens that is 12 GiB the verdict already counts, so the figure shown says
/// it too), and the engine's own host part (`PackRule::engine_host_mib`), so the model list says
/// the figure the recommendation offers the model with (`pairs::judge`). A row that states no
/// window pins nothing and is as it was.
fn in_memory(figures: PackFigures, experts: u64) -> u64 {
    experts
        .saturating_add(table_in_ram(figures).unwrap_or(0))
        .saturating_add(figures.kv_pinned_mib.unwrap_or(0))
        .saturating_add(figures.engine_host_mib)
}

/// What a placed launch keeps on the card, in MiB: the card parts of [`placed`] added up (the
/// weights the card holds with the experts its cache takes, the KV window, the projector and the
/// overhead), the figure the model list draws for the row. `None` for a launch that is not placed.
/// The pair recommendation asks it of the row its setup writes, so both say one need.
pub(crate) fn card_holds_mib(figures: PackFigures, memory: &MemoryFacts) -> Option<u64> {
    if !matches!(
        verdict(figures, memory),
        FitVerdict::Gpu | FitVerdict::SystemMemory
    ) {
        return None;
    }
    let parts = placed(figures, split(figures)?, memory);
    Some(
        parts
            .weights_gpu_mib?
            .saturating_add(parts.kv_mib?)
            .saturating_add(parts.projector_mib?)
            .saturating_add(parts.overhead_mib?),
    )
}

/// What a placed launch keeps in system memory, in MiB: `weights_ram_mib` of [`placed`] (the
/// experts the row's hold keeps there, the table where it stands in RAM, the engine's host part).
/// `None` for a launch that is not placed.
pub(crate) fn ram_holds_mib(figures: PackFigures, memory: &MemoryFacts) -> Option<u64> {
    if !matches!(
        verdict(figures, memory),
        FitVerdict::Gpu | FitVerdict::SystemMemory
    ) {
        return None;
    }
    placed(figures, split(figures)?, memory).weights_ram_mib
}

/// The verdict on a Pack launch against `memory`, per the module header. A figure the row does
/// not state, and a machine figure the host did not report, leave `unknown`.
pub(crate) fn verdict(figures: PackFigures, memory: &MemoryFacts) -> FitVerdict {
    place(figures, memory).verdict
}

/// The commit shortfall of a placed launch, for the row's `commit_tight` marker; the verdict is not
/// moved by it.
pub(crate) fn commit_tight(figures: PackFigures, memory: &MemoryFacts) -> Option<FitCommitDto> {
    let short = commit_shortfall(figures, memory, 0)?;
    Some(FitCommitDto {
        needs_mib: short.need_mib,
        free_mib: short.free_mib,
    })
}

/// The verdict and the share of the experts the card's cache holds.
struct Placement {
    verdict: FitVerdict,
    on_card: Option<u64>,
}

impl Placement {
    const UNKNOWN: Self = Self {
        verdict: FitVerdict::Unknown,
        on_card: None,
    };
}

/// The one arithmetic behind the verdict and the placed parts.
fn place(figures: PackFigures, memory: &MemoryFacts) -> Placement {
    let (Some(budget), Some(ram), Some(dense), Some(expert), Some(window), Some(reserve)) = (
        memory.vram_free_mib,
        memory.ram_total_mib,
        figures.dense_mib,
        figures.expert_mib,
        figures.kv_window_mib,
        figures.reserve(),
    ) else {
        return Placement::UNKNOWN;
    };
    let (Some(projector), Some(draft), Some(pinned), Some(table)) = (
        figures.projector_mib,
        figures.draft_mib,
        figures.kv_pinned_mib,
        table_in_ram(figures),
    ) else {
        return Placement::UNKNOWN;
    };
    // A count states a number of experts and no figure for their bytes; an engine that names the
    // flag while the launch states nothing places the experts nowhere the daemon can see.
    if !matches!(
        figures.expert_cache,
        Some(ExpertCache::Auto | ExpertCache::Own)
    ) {
        return Placement::UNKNOWN;
    }
    let card_min = dense
        .saturating_add(window)
        .saturating_add(reserve)
        .saturating_add(projector)
        .saturating_add(draft)
        .saturating_add(figures.allowance_mib);
    let usable = ram.saturating_sub(ram_margin::reserve_mib(ram));
    let locked = pinned.saturating_add(table);
    if card_min > budget || locked > usable {
        return Placement {
            verdict: FitVerdict::DoesNotFit,
            on_card: None,
        };
    }
    let left = budget - card_min;
    let on_card = expert.min(left);
    let in_ram = experts_in_ram(figures.hold, expert, on_card);
    let verdict = if figures.hold == ExpertHold::Arena && in_ram.saturating_add(locked) > usable {
        FitVerdict::DoesNotFit
    } else if on_card == expert {
        FitVerdict::Gpu
    } else {
        FitVerdict::SystemMemory
    };
    Placement {
        verdict,
        on_card: Some(on_card),
    }
}

/// The experts system memory holds when the card's cache holds `on_card` of them: the arena keeps
/// every expert, loaded in full before the cache is sized; the mapping only those the cache does
/// not hold.
fn experts_in_ram(hold: ExpertHold, expert: u64, on_card: u64) -> u64 {
    match hold {
        ExpertHold::Arena => expert,
        ExpertHold::FileCache => expert.saturating_sub(on_card),
    }
}

/// What the launch charges the host's commit, per the module header: the arena counts every
/// expert in RAM and, beside it, the `on_card` experts of the card's cache (WDDM charges each card
/// allocation to the commit as well); the mapping counts only `on_card`; the engine's host process
/// adds what its rule states (`PackRule::engine_host_mib`). `None` where a part is unknown.
fn commit_need(figures: PackFigures, on_card: u64) -> Option<u64> {
    let experts = match figures.hold {
        ExpertHold::Arena => figures.expert_mib?.saturating_add(on_card),
        ExpertHold::FileCache => on_card,
    };
    Some(
        figures
            .dense_mib?
            .saturating_add(figures.kv_window_mib?)
            .saturating_add(figures.projector_mib?)
            .saturating_add(figures.draft_mib?)
            .saturating_add(figures.allowance_mib)
            .saturating_add(figures.kv_pinned_mib?)
            .saturating_add(table_in_ram(figures)?)
            .saturating_add(figures.engine_host_mib)
            .saturating_add(experts),
    )
}

/// What a launch charges the host's commit and what the host can still grant, in MiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommitShort {
    pub(crate) need_mib: u64,
    pub(crate) free_mib: u64,
}

/// The commit a placed launch charges ([`commit_need`]) when it, with `headroom_mib` beside it, is
/// more than the host reports free. `None` where the host reports none (Linux), where the row is
/// not placed on the card and in memory, and where the figures do not add up.
fn commit_short(
    placement: &Placement,
    figures: PackFigures,
    memory: &MemoryFacts,
    headroom_mib: u64,
) -> Option<CommitShort> {
    let (FitVerdict::Gpu | FitVerdict::SystemMemory, Some(on_card), Some(free_mib)) =
        (placement.verdict, placement.on_card, memory.commit_free_mib)
    else {
        return None;
    };
    let need_mib = commit_need(figures, on_card)?;
    (need_mib.saturating_add(headroom_mib) > free_mib).then_some(CommitShort { need_mib, free_mib })
}

/// The shortfall of a launch against the free commit of `memory`, asked before a model is on disk
/// (the pair recommendation's rule): the launch rule's own arithmetic with `headroom_mib` kept
/// beside the charge.
pub(crate) fn commit_shortfall(
    figures: PackFigures,
    memory: &MemoryFacts,
    headroom_mib: u64,
) -> Option<CommitShort> {
    commit_short(&place(figures, memory), figures, memory, headroom_mib)
}

/// The MiB of the per-layer table that stand locked in RAM: all of it for `--ple-io ram`, none
/// for `direct` and `mmap` (read from the SSD, paged through the file cache) and none for a
/// model that has no table. `None` for a table on an engine that names no `--ple-io`, and for a
/// word the daemon cannot read: where the table stands is unknown.
fn table_in_ram(figures: PackFigures) -> Option<u64> {
    let table = figures.table_mib?;
    if table == 0 {
        return Some(0);
    }
    match figures.ple_io? {
        PleIo::Direct | PleIo::Mmap => Some(0),
        PleIo::Ram => Some(table),
        PleIo::NotNamed => None,
    }
}

/// The KV the card holds, and the KV the engine pins in RAM, in MiB. The window of
/// `--kv-resident` stands on the card and the **whole** cache of the launch (every slot's) in
/// pinned RAM; `0`, the engine's default and so a row that states none, and a window that covers
/// the context are not streamed, and an engine that names no window keeps the whole cache on the
/// card.
fn kv_parts(rule: PackRule, facts: &LaunchFacts) -> (Option<u64>, Option<u64>) {
    let whole = facts.kv_mib(facts.tokens);
    let stated = rule.kv_resident.and(facts.flags.kv_resident);
    match stated {
        Some(window) if window > 0 && window < facts.tokens => (facts.kv_mib(window), whole),
        _ => (whole, Some(0)),
    }
}

/// The weights of the model file, split into dense, experts and table, when the file is the whole
/// model: an artifact on disk over the 1 MiB floor (`fit::launch_figures` applies it once, for
/// every rule), read in full, whose experts are in it, and a row that names no file of its own
/// for what the model file lacks. Anything else leaves both parts unknown: the dense part of a
/// file that cannot be read is not "all of it".
fn split_of(facts: &LaunchFacts, weights_bytes: Option<u64>) -> Option<WeightBytes> {
    weights_bytes?;
    if facts.flags.unplaced {
        return None;
    }
    facts.weights
}
