//! The PolyStrata rows: every option the supervised adapter takes, as a knob row
//! (`POLYSTRATA_KNOBS`, with the rule that judges its value), the options the launcher sets
//! itself (`POLYSTRATA_RESERVED`), the constraints between options (`POLYSTRATA_RULES`) and the
//! rule that reads which engine a runtime holds (`POLYSTRATA_FEATURES`). Data only;
//! `capabilities` gathers it into `POLYSTRATA_SPEC`, and the adapter's option parser reads it
//! from there, as it does Strata's (`strata_knobs`).
//!
//! The rows are the former name lists and value function, one to one, with the same limits.
//! `--skip-weight` and `--tail-skip` are deliberately absent from the rows and listed as
//! reserved: they leave experts out and move the answers, which a supervised profile must not do
//! silently. `--batch`/`--slots` is the one row that was not there (T-029).
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::features::FeatureDecl;
use super::knobs::{Bound, Knob, KnobDecl, RowKey, Rule, ValueRule};
use super::strata_knobs::{ANY_U32, POLY_ENGINE_RULE, U32_MAX};

/// The most requests the engine decodes together (`--batch 0` to `8`).
const MAX_SLOTS: u64 = 8;
/// The engine refuses more experts in flight than this and exits at start.
const MAX_EXPERT_SWAPS: u64 = 64;

/// The options the adapter and the launcher set themselves from the catalog row, and the two the
/// supervised profile must never carry.
pub(super) const POLYSTRATA_RESERVED: &[&str] = &[
    "--runtime-dir",
    "--server-script",
    "--engine-exe",
    "--expert-profile",
    "--model",
    "--served-model-name",
    "--model-name",
    "--host",
    "--port",
    "--max-context",
    "--config",
    "--engine",
    "--slot-save-path",
    "--log",
    "--skip-weight",
    "--tail-skip",
];

/// The rule that tells the engine a runtime holds: the PolyStrata build is the `poly` variant of
/// the Strata family, and its binary is the file that says so.
pub(super) const POLYSTRATA_FEATURES: &[FeatureDecl] = &[POLY_ENGINE_RULE];

/// The PolyStrata options that are knobs or pass through, as the engine reads them (`--opt value`;
/// the adapter forwards what it does not read itself as written). The options that name no knob
/// of D-019 are `Passthrough` rows.
pub(super) const POLYSTRATA_KNOBS: &[KnobDecl] = &[
    // The memory of one request. The adapter writes `--max-context` itself, from the row's
    // `context`, and refuses the option in every source (`POLYSTRATA_RESERVED`): the flag is here so
    // that the command the adapter built reads back, and the row's key (or
    // `profile.context_per_slot`) is where the figure is read and edited. Every request of a batch
    // gets the whole of it (`SlotContext::Replicated`).
    KnobDecl {
        row_key: Some(RowKey::Context),
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--max-context"],
            ValueRule::UInt {
                min: 1,
                max: Some(U32_MAX),
            },
        )
    },
    // Artifacts: the tokenizer directory and the file that seeds the first learned profile.
    KnobDecl::new(
        Knob::Passthrough,
        "tokenizer",
        &["--tokenizer"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "expert_profile_seed",
        &["--expert-profile-seed"],
        ValueRule::NonEmpty,
    ),
    // The draft block comes from another file of the same model.
    KnobDecl::new(
        Knob::Speculative,
        "draft_model",
        &["--draft-model"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "threads",
        &["--threads"],
        ValueRule::UInt {
            min: 1,
            max: Some(1024),
        },
    ),
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["--prompt-batch"],
        ValueRule::UInt {
            min: 1,
            max: Some(4096),
        },
    ),
    // Where the experts live and how they move: the GPU memory the engine leaves free, the staging
    // buffers, the share of the work the CPU takes and the experts swapped in flight.
    KnobDecl::new(
        Knob::Placement,
        "vram_reserve_mib",
        &["--vram-reserve-mib"],
        ANY_U32,
    ),
    KnobDecl::new(
        Knob::Placement,
        "stage_mib",
        &["--stage-mib"],
        ValueRule::UInt {
            min: 1,
            max: Some(U32_MAX),
        },
    ),
    KnobDecl::new(Knob::Placement, "stage_ahead", &["--stage-ahead"], ANY_U32),
    KnobDecl::new(
        Knob::Placement,
        "cpu_share",
        &["--cpu-share"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Placement,
        "expert_swaps",
        &["--expert-swaps"],
        ValueRule::UInt {
            min: 0,
            max: Some(MAX_EXPERT_SWAPS),
        },
    ),
    // Speculative decoding is a draft block plus an n-gram lookup verified in one window; "off" is
    // `--no-draft` with a lookup of 0 and a window of 1, not one flag.
    KnobDecl::new(
        Knob::Speculative,
        "draft_tokens",
        &["--window"],
        ValueRule::UInt {
            min: 1,
            max: Some(16),
        },
    ),
    KnobDecl::new(Knob::Speculative, "lookup", &["--lookup"], ANY_U32),
    // The engine's own prompt and conversation caches: not the slot-save cache of Inference Brain.
    KnobDecl::new(
        Knob::Passthrough,
        "prompt_cache",
        &["--prompt-cache"],
        ANY_U32,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "prompt_cache_every",
        &["--prompt-cache-every"],
        ANY_U32,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "conversation_cache_mib",
        &["--conversation-cache-mib"],
        ANY_U32,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "conversation_cache_slots",
        &["--conversation-cache-slots"],
        ValueRule::UInt {
            min: 1,
            max: Some(U32_MAX),
        },
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "conversation_cache_min_tokens",
        &["--conversation-cache-min-tokens"],
        ANY_U32,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "conversation_cache_min_free_mib",
        &["--conversation-cache-min-free-mib"],
        ANY_U32,
    ),
    // Process defaults of the server for a request that states none. `--top-p` is above zero.
    KnobDecl::new(
        Knob::Sampling,
        "temperature",
        &["--temperature"],
        ValueRule::Float { min: 0.0, max: 2.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "top_p",
        &["--top-p"],
        ValueRule::FloatAbove { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "top_k",
        &["--top-k"],
        ValueRule::UInt {
            min: 1,
            max: Some(64),
        },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "min_p",
        &["--min-p"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    // `xhigh` is the engine's profile; the server's shared settings call it `high`. The typed
    // profile writes it as `reasoning.mode`: `off` is the engine's `none`, and a level is carried
    // as the engine words it.
    KnobDecl {
        words: &[("off", "none")],
        ..KnobDecl::new(
            Knob::Reasoning,
            "effort",
            &["--reasoning-effort"],
            ValueRule::OneOf(&["none", "low", "medium", "high", "xhigh"]),
        )
    },
    // Below the context: a reply as long as the context leaves no room for the prompt. The typed
    // figure (`max_output_tokens`) follows the memory: at or above it, it is lowered to just below.
    KnobDecl {
        follows_context: true,
        ..KnobDecl::new(
            Knob::MaxOutputTokens,
            "tokens",
            &["--default-max-tokens"],
            ValueRule::UIntBelowContext,
        )
    },
    // The flags.
    KnobDecl::new(
        Knob::Speculative,
        "no_draft",
        &["--no-draft"],
        ValueRule::Flag,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "any_node",
        &["--any-node"],
        ValueRule::Flag,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "no_graphs",
        &["--no-graphs"],
        ValueRule::Flag,
    ),
    // Requests the engine decodes together, each with the full context (memory times the count).
    // Zero is one at a time. Answers can differ from a single run unless `--expert-swaps 0`,
    // `--cpu-share 0` and `--window 1` are set; a parallel profile trades determinism for
    // throughput.
    KnobDecl::new(
        Knob::Slots,
        "count",
        &["--batch", "--slots"],
        ValueRule::UInt {
            min: 0,
            max: Some(MAX_SLOTS),
        },
    ),
];

/// The constraints between PolyStrata options. The one the engine shares with Strata is the
/// reply length below the context (R-15).
pub(super) const POLYSTRATA_RULES: &[Rule] = &[Rule::Range {
    id: "R-15",
    knob: Knob::MaxOutputTokens,
    field: "tokens",
    when: None,
    min: Some(Bound::Value(1)),
    max: Some(Bound::Context),
    below: true,
    multiple_of: None,
    why: "`--default-max-tokens` is below the context",
}];
