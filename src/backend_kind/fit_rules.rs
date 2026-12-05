//! What each engine's **fit** reads of a launch, as data.
//!
//! `launcher::fit` answers whether a `/models` row's launch stands on this machine. The answer
//! is a rule, and the rule is a different question per engine: llama.cpp and NInfer put their
//! weights on the card and are judged as the OOM preflight judges them; Strata and PolyStrata
//! split the model into a dense part on the card and routed experts in a cache the engine sizes;
//! vLLM takes a share of the card (`--gpu-memory-utilization`) and lives inside it; FreeToken is
//! a CUDA engine whose weights stand on the card unless a placement knob of its own moves them.
//! Rule 12: the difference is this table, and `launcher::fit` dispatches on **it**, never on
//! `BackendKind`.
//!
//! A row is a flag name, not a reading: which knob field (`KnobField`) the plan is asked for,
//! or which argv flag (`&'static str`) the built command is asked for when the option is no
//! knob of this engine. `None` for a field names **this engine has no such flag**: the question
//! is not asked and the placement that flag would have stated is the engine's documented one.
//! An absent flag on an engine that names one is a real state of a real row
//! (`backends::strata` writes no placement flag of its own but the reserve, which the rule names
//! as `default_reserve_mib`) and the rule for it is `unknown`, never a guess.
//!
//! **Where each rule comes from.** Every placement below is read off the engine's own help, and
//! the quotes sit beside the constant that reads them. The engines' versions are the ones the
//! workstation runs: Strata engine 0.1.55 (`strata --help`), the PolyStrata engine of the local
//! checkout (`strata-poly --help`) and Strata's `docs/DETAILS.md` ("Memory modes"). A flag the
//! help does not define leaves the row `unknown`; the rules never fill a gap with a guess.
//!
//! The same module declares the rule **with one launch's figures read into it**
//! ([`ResolvedRule`]): the MiB the plan reader gathered for that launch, beside the declaration
//! that asked for them. `launcher::fit` builds it, `protocol::models::FitLaunch` hands it to the
//! control plane, and the verdict is a function of it and the machine the plane published. It is
//! plain numbers so the pair stays `Copy`: the row's parts are on the wire, the rule is not.
//!
//! A leaf of the catalog: it names `knobs::Knob` and nothing above the backend table.

use super::knobs::Knob;

/// A field of a knob the plan is asked for: `LaunchPlan::command_states(knob, field)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KnobField {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
}

impl KnobField {
    /// The same field of the same knob, declared twice for two engines: a test of the table.
    pub(crate) const fn new(knob: Knob, field: &'static str) -> Self {
        Self { knob, field }
    }
}

/// A field of the row and the word of it that states a condition: `on` for a bare flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StatedWord {
    pub(crate) field: KnobField,
    pub(crate) word: &'static str,
}

/// How the routed experts the card's cache does not hold stand in system memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpertsRule {
    /// The engine's resident arena is the **default**: the experts are copied into RAM, the ones
    /// the card holds handed back, and the engine refuses to start when the RAM is short. The
    /// fields opt out of it, back to a mapping of the files whose pages the OS file cache holds.
    Arena { opt_out: &'static [StatedWord] },
    /// The experts are read through the file cache, whatever the RAM: there is no hard gate.
    FileCache,
}

/// The directory of the draft head the engine loads onto the card, and the files of it that
/// stand there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DraftHeadRule {
    /// `--mtp`: the directory. Not stated: the engine runs without a draft layer.
    pub(crate) option: KnobField,
    /// The files of it the card holds: `dense.bin` and `experts.bin`.
    pub(crate) files: &'static [&'static str],
}

/// The engine that splits the model over the card and system memory (Strata, PolyStrata).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackRule {
    /// `--expert-cache`: `auto`, or a count. `None` on an engine that names no such flag and
    /// caches experts on the card by itself, sized by its reserve (PolyStrata).
    pub(crate) expert_cache: Option<KnobField>,
    /// `--kv-resident`: the tokens of KV the engine keeps on the card, the whole cache in pinned
    /// RAM; a row that states none streams nothing (the engine's default, `0`). `None` on an
    /// engine that names no window: the whole cache stands on the card.
    pub(crate) kv_resident: Option<KnobField>,
    /// `--vram-reserve-mib`: the device memory the engine leaves free.
    pub(crate) reserve: KnobField,
    /// The reserve the engine leaves when the row states none, as the most of its documented
    /// defaults; `None` for an engine whose rows always state one (Strata's setup writes it).
    pub(crate) default_reserve_mib: Option<u64>,
    /// How the experts the card's cache does not hold stand in system memory.
    pub(crate) experts: ExpertsRule,
    /// `--ple-io`: where the per-layer token-embedding table is read from. `None` on an engine
    /// that names no such flag: a model with a table is placed nowhere the daemon can read.
    pub(crate) ple_io: Option<KnobField>,
    /// The draft head the card holds, from the directory a flag names. `None` on an engine whose
    /// draft layer is a tensor of the model file (counted in the dense part).
    pub(crate) draft_head: Option<DraftHeadRule>,
    /// Fields that, when stated, put weights where the model file does not say: a ready-made
    /// pack's own tables (the GGUF is then only its dense part) and a draft model's own file.
    pub(crate) unplaced: &'static [KnobField],
    /// The commit the engine's host process charges beyond the parts the rule sums, where it was
    /// measured ([`STRATA_ENGINE_HOST_MIB`]); 0 for an engine nobody measured.
    pub(crate) engine_host_mib: u64,
}

/// The commit the engine's host process charges beyond the parts the rule sums: the CUDA host
/// context, the pinned staging buffers and the copies of the prompt buffers. Measured on
/// 2026-11-12 on one RTX 5090 (32 GB, 94 GiB of RAM, Windows 11, Strata 0.1.57 cuda13, arena,
/// context 32768) with three models whose experts weigh 40, 47 and 56 GiB: the engine's peak private
/// commit was 2499, 2486 and 2476 MiB above the sum without this term, the same for all three. The
/// host itself held about 3.5 GiB; the card term charges about 1 GiB more than the engine takes,
/// because it counts the whole budget of an empty card while the engine sizes its cache from the
/// card's free memory. The constant stays just below the smallest gap, so the need never reads
/// higher than what was measured.
pub(crate) const STRATA_ENGINE_HOST_MIB: u64 = 2_400;

/// The least `--vram-reserve-mib` a Strata launch leaves on the card, MiB: the setup's floor
/// (`launcher::fit::screen_reserve::LAUNCH_RESERVE_MIN_MIB` is this value) and what `backends::strata`
/// adds to a launch whose sources state no reserve (a row of an older build, a hand-written row, an
/// own file added while the card was unknown), so the fit counts it for such a row.
pub(crate) const STRATA_LAUNCH_RESERVE_MIB: u64 = 2_717;

/// The engine that takes a share of the card and lives inside it (vLLM). The flags are no knob
/// of the engine — the adapter passes the row's arguments through — so they are read off the
/// built command, in the `--flag value` and the `--flag=value` spelling, and in the underscore
/// spelling vLLM's `FlexibleArgumentParser` maps to the dashed one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShareRule {
    /// `--gpu-memory-utilization`: a decimal of the card, read as a permille.
    pub(crate) utilization: &'static [&'static str],
    /// What the engine takes when the launch states none: vLLM's own default, 0.9.
    pub(crate) default_permille: u32,
    /// `--cpu-offload-gb`: the GiB of the weights the launch keeps in system memory.
    pub(crate) offload: &'static [&'static str],
    /// The options that spread the model over several cards (`--tensor-parallel-size`,
    /// `--pipeline-parallel-size`): above one, the weights are not one card's.
    pub(crate) parallel: &'static [&'static str],
}

/// The engine whose weights stand on the card named by `--gpu` unless a placement knob of its
/// own moves them (FreeToken). `--gpu` is a device **index**, not a statement about memory: the
/// launch is judged as a resident one only while nothing else in the row says where weights go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamRule {
    /// The knob fields that move weights off the card or size a cache on it: an offload
    /// strategy, a cache of expert slots or a memory ratio. Stated, the row is
    /// placed by a rule nobody has sourced: `unknown`.
    pub(crate) placement: &'static [KnobField],
    /// The PLE table can be priced separately for an artifact with a known table layout.
    pub(crate) ple_backend: KnobField,
    /// Options no source documents for this engine (`--device`): stated, the launch's placement
    /// is unreadable.
    pub(crate) unsourced: &'static [&'static str],
}

/// How one engine's launch is placed on the machine, as data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FitRule {
    /// Every weight stands on the card, as llama.cpp and NInfer put them: the preflight's rule.
    Resident,
    /// The dense part on the card, the routed experts in a cache the engine sizes (Strata,
    /// PolyStrata).
    Pack(PackRule),
    /// A share of the card, decided by the row's own fraction (vLLM).
    Share(ShareRule),
    /// Resident, on the card `--gpu` names or the first, while the row states no placement knob
    /// (FreeToken).
    Stream(StreamRule),
    /// A released model folder whose files are the parts, behind a launcher that hands the
    /// engine's placement options on inside a wrapper option (Edge0's `--strata-arg`, one word
    /// each): the Pack rule's arithmetic over the folder's files weighed (`launcher::fit::folder`).
    Folder(FolderRule),
}

/// The parts of a released model folder and the words of its launcher that place them (Edge0).
/// The engine below the launcher is a Strata fork (0.1.55), so the placement is the Pack rule's:
/// the files the card holds, the routed experts in a GPU cache the engine sizes (`--expert-cache
/// auto`, the launch template's) and the resident arena in RAM, the per-layer table where
/// `ple-io` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FolderRule {
    /// The launcher's model option: the folder.
    pub(crate) model_option: &'static str,
    /// The launcher's option whose value is a `key=value` word of the model's own options.
    pub(crate) model_options: &'static str,
    /// The launcher's option whose value is one word of the engine's command line.
    pub(crate) engine_word: &'static str,
    /// The GGUF of the folder whose header states the model's dimensions and the context it was
    /// trained at (`<arch>.context_length`): the skeleton.
    pub(crate) header_file: &'static str,
    /// The files the card holds whatever the options: the skeleton (with the token embedding the
    /// template puts on the card) and the dense layers.
    pub(crate) card_files: &'static [&'static str],
    /// The model option that picks the D/U projection file, and the file of each word; the first
    /// is the launcher's default.
    pub(crate) projection_key: &'static str,
    pub(crate) projection_files: &'static [(&'static str, &'static str)],
    /// The draft head the template loads onto the card (`--mtp <folder>/mtp`).
    pub(crate) draft_files: &'static [&'static str],
    /// The routed experts.
    pub(crate) expert_file: &'static str,
    /// The per-layer token-embedding table, and the model option that says where it is read from.
    pub(crate) table_file: &'static str,
    pub(crate) table_key: &'static str,
    /// The table's place when the launch states no `table_key`: the launcher's default.
    pub(crate) table_default: PleIo,
    /// The engine's words that place: the reserve, the KV window, and the opt-outs of the arena.
    pub(crate) reserve_word: &'static str,
    pub(crate) kv_resident_word: &'static str,
    pub(crate) mapped_words: &'static [&'static str],
    /// The reserve when the launch states none, MiB.
    pub(crate) default_reserve_mib: u64,
    /// The KV of one context token on the card, bytes: the template's `--kv int8` over the layers
    /// with full attention.
    pub(crate) kv_bytes_per_token: u64,
    /// The recurrent state and the compute buffers beside the KV, MiB.
    pub(crate) state_mib: u64,
    /// The commit of the engine's host process ([`PackRule::engine_host_mib`]).
    pub(crate) engine_host_mib: u64,
}

/// The llama.cpp rule, with the weights on the card.
const FIT_RESIDENT: FitRule = FitRule::Resident;

/// Strata's placement flags (engine 0.1.55, `strata --help` and `docs/DETAILS.md`).
///
/// > `--expert-cache N` R4: keep N expert blobs resident in VRAM … `--expert-cache auto` sizes it
/// > from what the card has left (the engine's log: "expert cache auto: %.2f GiB free, %d MiB
/// > reserved (+%lld MiB for the draft head)").
///
/// > `--kv-resident N` KV streaming: keep N cells of each QSA layer in VRAM (min 20480) and the
/// > whole K/V in pinned RAM; the freed VRAM goes to expert slots. 0 (default): all of it in
/// > VRAM. A context of N cells or fewer is not streamed.
///
/// > `--vram-reserve-mib` VRAM the engine leaves free beside the expert cache.
const PACK_STRATA: PackRule = PackRule {
    expert_cache: Some(KnobField::new(Knob::Placement, "expert_cache")),
    kv_resident: Some(KnobField::new(Knob::Kv, "resident_tokens")),
    reserve: KnobField::new(Knob::Placement, "vram_reserve_mib"),
    default_reserve_mib: Some(STRATA_LAUNCH_RESERVE_MIB),
    experts: ExpertsRule::Arena {
        opt_out: &MAPPED_STRATA,
    },
    ple_io: Some(KnobField::new(Knob::Placement, "ple_io")),
    draft_head: Some(DraftHeadRule {
        option: KnobField::new(Knob::Passthrough, "mtp"),
        files: &["dense.bin", "experts.bin"],
    }),
    unplaced: &UNPLACED_STRATA,
    engine_host_mib: STRATA_ENGINE_HOST_MIB,
};

/// The two flags that leave the engine's resident arena, from `strata --help`:
///
/// > `--mmap-experts` R2.1: opt OUT of the resident expert arena, back to MapViewOfFile. The A/B
/// > arm: the mmap's rate depends on the OS page cache holding 34 GB …
///
/// > `--resident-experts` the low-RAM PC's resident mode (setup): --mmap-experts
/// > --resident-cpu-experts with the copy page-locked when possible, 4 GiB headroom, plain mmap
/// > if it does not fit. Same answers as --mmap-experts for the same placement.
///
/// and the engine's refusal for the default arena (`strata` strings): "the expert arena needs
/// %.2f GiB of RAM but %.2f GiB is available … run with less RAM: --mmap-experts with
/// --resident-budget-gib N". So the arena is the default and has a hard RAM gate; both flags
/// above are the low-RAM modes, a page cache with none. Both are bare flags (`on`).
const MAPPED_STRATA: [StatedWord; 2] = [
    StatedWord {
        field: KnobField::new(Knob::Placement, "mmap_experts"),
        word: "on",
    },
    StatedWord {
        field: KnobField::new(Knob::Placement, "resident_experts"),
        word: "on",
    },
];

/// The fields of a Strata row that put weights where the GGUF does not say (the adapter, R-14's
/// neighbour): a ready-made NVFP4 pack keeps its experts in the pack's own `experts.bin`, and the
/// n-gram table and the BF16 token embedding in files of their own. The model file is then only
/// the dense part (`strata_adapter.py`: "the experts are the pack's experts.bin and --model is
/// only the dense GGUF").
const UNPLACED_STRATA: [KnobField; 2] = [
    KnobField::new(Knob::Passthrough, "ple_file"),
    KnobField::new(Knob::Passthrough, "embd_file"),
];

/// PolyStrata (the engine of the local checkout, `strata-poly --help`) caches routed experts on
/// the card by itself and reads the rest through the OS file cache:
///
/// > `--vram-reserve-mib N` VRAM left free beside the expert cache, 256 at least (default: a
/// > thirty-second of the card, 256 to 768, or a sixteenth, 512 to 1024, when the PC's free RAM
/// > is within 4 GiB of the model's files, and then kept whole; else half of it after the first
/// > request)
///
/// > `--no-gpu-experts` keep every routed expert on the CPU (no knob of Inference Brain: the
/// > adapter refuses an option no row names)
///
/// and the engine's log: "%d of %d routed experts in VRAM", and, when the files do not fit the
/// RAM, "the model's files are %.1f GiB … the file cache cannot hold them …, so answers will read
/// experts from the disk" — a speed question, not a gate. The default reserve is a function of
/// the card **and** the PC's free RAM, at most 1024 MiB, so a row that states none is judged with
/// that most (`default_reserve_mib`), which errs toward "tight" and never toward "fits"; the cache is
/// always the engine's (`expert_cache: None`), the window of the KV cache is not a flag (the
/// whole cache stands on the card, `--kv-whole` or grown with the conversation), and the draft
/// block is a tensor of the model file unless the row names `--draft-model`.
///
/// From 0.1.45-poly.8 on (`--ram-experts-mib`, no knob, so every row has the default): when the
/// experts outside VRAM and 4 GiB do not fit in the RAM free at load, the engine holds the most
/// used of them in a budget of that free RAM less 4 GiB and reads the rest from the SSD; otherwise
/// all of them stay in RAM as before. The budget is taken from free RAM, so the judge's verdict
/// stands ("never refused, slower with little RAM"); the commit it adds is not counted here.
const PACK_POLYSTRATA: PackRule = PackRule {
    expert_cache: None,
    kv_resident: None,
    reserve: KnobField::new(Knob::Placement, "vram_reserve_mib"),
    default_reserve_mib: Some(1_024),
    experts: ExpertsRule::FileCache,
    ple_io: None,
    draft_head: None,
    unplaced: &[KnobField::new(Knob::Speculative, "draft_model")],
    // Not measured on PolyStrata: the commit counts the parts alone.
    engine_host_mib: 0,
};

/// vLLM: the row's `--gpu-memory-utilization` of the card (0.9 stated by no flag), and
/// `--cpu-offload-gb` of the weights in system memory. Neither is a knob; both reach the built
/// command as written. vLLM's parser maps `--gpu_memory_utilization` to the dashed option.
const SHARE_VLLM: ShareRule = ShareRule {
    utilization: &["--gpu-memory-utilization", "--gpu_memory_utilization"],
    default_permille: 900,
    offload: &["--cpu-offload-gb", "--cpu_offload_gb"],
    parallel: &[
        "--tensor-parallel-size",
        "--tensor_parallel_size",
        "-tp",
        "--pipeline-parallel-size",
        "--pipeline_parallel_size",
        "-pp",
    ],
};

/// FreeToken (0.2.4 knob table): `--gpu <index>` selects the device; the knob rows
/// `--moe-strategy auto|fused|offload|cpu|hybrid`, `--moe-cache-size` ("expert slots in GPU
/// memory"), `--memory-ratio` and `--ple-backend pinned|disk` move weights off the card or size
/// what stays there, and no source here says by how much. `--device` is in no knob table, no
/// adapter and no document of this repository: a row that carries it is unreadable.
const STREAM_FREETOKEN: StreamRule = StreamRule {
    placement: &[
        KnobField::new(Knob::Placement, "moe_strategy"),
        KnobField::new(Knob::Placement, "moe_cache_size"),
        KnobField::new(Knob::Placement, "memory_ratio"),
    ],
    ple_backend: KnobField::new(Knob::Placement, "ple_backend"),
    unsourced: &["--device"],
};

/// llama.cpp's row of the table.
pub(crate) const FIT_LLAMA_CPP: FitRule = FIT_RESIDENT;
/// NInfer's row of the table.
pub(crate) const FIT_NINFER: FitRule = FIT_RESIDENT;
/// Strata's row of the table.
pub(crate) const FIT_STRATA: FitRule = FitRule::Pack(PACK_STRATA);
/// PolyStrata's row of the table.
pub(crate) const FIT_POLYSTRATA: FitRule = FitRule::Pack(PACK_POLYSTRATA);
/// vLLM's row of the table.
pub(crate) const FIT_VLLM: FitRule = FitRule::Share(SHARE_VLLM);
/// FreeToken's row of the table.
pub(crate) const FIT_FREETOKEN: FitRule = FitRule::Stream(STREAM_FREETOKEN);

/// What the plan says about the expert cache, as a placement figure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpertCache {
    /// `--expert-cache auto`: the engine caches on the card what the card has left; system
    /// memory holds the rest.
    Auto,
    /// `--expert-cache N`: a number of experts, not a number of bytes. The daemon has no figure
    /// for the bytes of N experts of this model, so the row says nothing.
    Count,
    /// The engine names no expert-cache flag and caches by itself (PolyStrata): the card holds
    /// what its reserve leaves, as `auto` does.
    Own,
    /// The engine names the flag and the launch states nothing: no placement to judge.
    Unstated,
}

/// How the experts the card's cache does not hold stand in system memory, for one launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpertHold {
    /// The engine's resident arena, copied into RAM at start; short of RAM, it refuses to start.
    Arena,
    /// Read from the files through the OS file cache: slower with little RAM, never refused for it.
    FileCache,
}

/// Where the per-layer token-embedding table is read from, for one launch (`--ple-io`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PleIo {
    /// The engine names no `--ple-io`: where it keeps the table is unread.
    NotNamed,
    /// `direct` (the engine's default): unbuffered SSD reads, the table in neither RAM nor the
    /// file cache.
    Direct,
    /// `mmap`: mapped, paged in as the file cache holds it; locked nowhere.
    Mmap,
    /// `ram`: the whole table locked in RAM at start.
    Ram,
}

impl PleIo {
    /// The word of the flag as the engine reads it; `None` for a word the knob does not take.
    pub(crate) fn stated(word: &str) -> Option<Self> {
        match word {
            "direct" => Some(Self::Direct),
            "mmap" => Some(Self::Mmap),
            "ram" => Some(Self::Ram),
            _ => None,
        }
    }
}

/// The Pack rule with one launch's figures read into it, in MiB. A part the plan does not state
/// is `None`, and the verdict is then `unknown` — never a guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackFigures {
    /// The dense part of the model: what the card holds.
    pub(crate) dense_mib: Option<u64>,
    /// The routed experts: the card's cache and system memory together.
    pub(crate) expert_mib: Option<u64>,
    /// The per-layer token-embedding table, which the card never holds.
    pub(crate) table_mib: Option<u64>,
    /// The KV the card holds: the `--kv-resident` window, the whole cache where the engine names
    /// no window or the window covers the context.
    pub(crate) kv_window_mib: Option<u64>,
    /// The KV pinned in system memory: the whole cache of the launch when the window is below
    /// the context (the engine streams it), 0 otherwise.
    pub(crate) kv_pinned_mib: Option<u64>,
    /// `--vram-reserve-mib`, as the row states it.
    pub(crate) reserve_mib: Option<u64>,
    /// The reserve the engine leaves when the row states none ([`PackRule::default_reserve_mib`]).
    pub(crate) default_reserve_mib: Option<u64>,
    /// The vision projector the card holds; `None` when its file was not weighed.
    pub(crate) projector_mib: Option<u64>,
    /// The draft head the card holds (`--mtp`); `None` when its files were not weighed.
    pub(crate) draft_mib: Option<u64>,
    /// What the expert cache is: `Auto`, a count (no figure), unstated, or the engine's own.
    pub(crate) expert_cache: Option<ExpertCache>,
    /// How the experts the card's cache does not hold stand in system memory.
    pub(crate) hold: ExpertHold,
    /// Where the per-layer table is read from; `None` for a word the daemon cannot read.
    pub(crate) ple_io: Option<PleIo>,
    /// The engine's allowance for the context and the compute buffers.
    pub(crate) allowance_mib: u64,
    /// The commit of the engine's host process ([`PackRule::engine_host_mib`]).
    pub(crate) engine_host_mib: u64,
}

impl PackFigures {
    /// The reserve the engine leaves free: the row's, else the engine's default.
    pub(crate) fn reserve(self) -> Option<u64> {
        self.reserve_mib.or(self.default_reserve_mib)
    }
}

impl Default for PackFigures {
    fn default() -> Self {
        Self {
            dense_mib: None,
            expert_mib: None,
            table_mib: None,
            kv_window_mib: None,
            kv_pinned_mib: None,
            reserve_mib: None,
            default_reserve_mib: None,
            projector_mib: None,
            draft_mib: None,
            expert_cache: None,
            hold: ExpertHold::Arena,
            ple_io: None,
            allowance_mib: 0,
            engine_host_mib: 0,
        }
    }
}

/// The Share rule with one launch's figures read into it, in MiB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShareFigures {
    /// The weights on disk: `None` for a remote reference the backend fetches itself.
    pub(crate) weights_mib: Option<u64>,
    /// The KV cache of the launch: `None` when the model's own dimensions were not read (a
    /// directory artifact states none) or the estimate cannot size it.
    pub(crate) kv_mib: Option<u64>,
    /// The vision projector the card holds; `None` when its file was not weighed.
    pub(crate) projector_mib: Option<u64>,
    /// `--gpu-memory-utilization` as a permille, the engine's default where nothing states one.
    pub(crate) permille: u32,
    /// `--cpu-offload-gb` in MiB; 0 when the launch states none.
    pub(crate) offload_mib: u64,
    /// The engine's allowance for the context and the compute buffers.
    pub(crate) allowance_mib: u64,
}

/// The Stream rule read into one launch: the launch is a resident one (the row states nothing
/// that moves weights). Its cache is the estimate's, the calibration's where a directory states
/// no dimensions, as every other figure of the estimate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamFigures;

/// The engine's rule with one launch's figures read into it: what `row_fit` judges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedRule {
    /// The weights stand on the card: the generic rule of the parts, and the block rule.
    Resident,
    /// The resident parts of a llama.cpp launch that leaves the layer count to the engine's fit
    /// (`-ngl auto`, `--fit on`, the pinned build's defaults): the launch stands on the card
    /// whenever the resident estimate does, and when it does not the engine moves layers to
    /// system memory instead of failing, so the verdict is the offload's then.
    AutoFit,
    /// The dense part on the card, the experts in the engine's cache or in system memory.
    Pack(PackFigures),
    /// A share of the card the engine takes for itself.
    Share(ShareFigures),
    /// A resident launch of an engine whose cache the model file does not size.
    Stream(StreamFigures),
}

/// The three `as_*` readings below ask one rule of every kind. They belong to the **tests of this
/// table** (`fit_rules_tests`), which read what each engine declares; the production readers of
/// the rule are a `match` on the variant, in `launcher::fit` and `launcher::fit::flags`, each
/// arm asking its own rule, so no call site outside a test needs one. `engine_host_mib` is the one
/// figure the pair recommendation reads of a rule.
impl FitRule {
    /// The Pack rule's data, for a reader that asks the engine for its placement flags: `None`
    /// for an engine the rule places another way.
    #[cfg(test)]
    pub(crate) fn as_pack(self) -> Option<PackRule> {
        match self {
            Self::Pack(rule) => Some(rule),
            _ => None,
        }
    }

    /// The commit of the engine's host process, for a rule that splits the model over the card and
    /// system memory (Pack, Folder); `None` for every other rule.
    pub(crate) fn engine_host_mib(self) -> Option<u64> {
        match self {
            Self::Pack(rule) => Some(rule.engine_host_mib),
            Self::Folder(rule) => Some(rule.engine_host_mib),
            _ => None,
        }
    }

    /// The Share rule's data, as [`Self::as_pack`].
    #[cfg(test)]
    pub(crate) fn as_share(self) -> Option<ShareRule> {
        match self {
            Self::Share(rule) => Some(rule),
            _ => None,
        }
    }

    /// The Stream rule's data, as [`Self::as_pack`].
    #[cfg(test)]
    pub(crate) fn as_stream(self) -> Option<StreamRule> {
        match self {
            Self::Stream(rule) => Some(rule),
            _ => None,
        }
    }
}

impl ExpertCache {
    /// The word of the flag, as the plan reads it.
    pub(crate) fn stated(word: &str) -> Self {
        if word == "auto" {
            Self::Auto
        } else {
            Self::Count
        }
    }
}
