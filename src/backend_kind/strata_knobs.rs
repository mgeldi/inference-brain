//! The Strata rows: every option the supervised adapter takes, as a knob row (`STRATA_KNOBS`,
//! with the rule that judges its value), the options the launcher sets itself (`STRATA_RESERVED`),
//! the constraints between options (`STRATA_RULES`) and the rules that read a checkout for what
//! the staged capture of a prompt cache needs (`STRATA_FEATURES`). Data only; `capabilities`
//! gathers it into `STRATA_SPEC`, and the
//! adapter's option parser and the staged-capture qualification read it from there, so a row is
//! the one place that says an option exists and what it takes.
//!
//! The rows are the former name lists and value function, one to one, with the same limits. The
//! engine accepts more than the adapter lets through (`--kv` has four types and only `int8` is
//! qualified); a limit here is the adapter's, not the engine's. `--batch`/`--slots` is the one
//! row that was not there: the slots knob (T-029).
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::engine::VariantRule;
use super::features::{Anchor, Detect, Feature, FeatureDecl};
use super::knobs::{
    Bound, Cond, ElementBytes, Knob, KnobDecl, KvTypeBytes, RowKey, Rule, Test, ValueRule,
};

/// The largest `uint32` a Strata option takes.
pub(super) const U32_MAX: u64 = u32::MAX as u64;

/// The largest `--session-min-free-mib` whose byte count still fits the server's `int64`.
const SESSION_MIB_MAX: u64 = i64::MAX.unsigned_abs() / (1024 * 1024);

/// The most requests the engine decodes together (its batch window); it warns and lowers a larger
/// count, and Inference Brain refuses one instead.
const MAX_SLOTS: u64 = 8;

/// `auto`, or a whole number of at least one.
const AUTO_OR_POSITIVE: ValueRule = ValueRule::AnyOf(&[
    ValueRule::OneOf(&["auto"]),
    ValueRule::UInt {
        min: 1,
        max: Some(U32_MAX),
    },
]);

/// A whole `uint32`, zero included.
pub(super) const ANY_U32: ValueRule = ValueRule::UInt {
    min: 0,
    max: Some(U32_MAX),
};

/// The options the adapter and the launcher set themselves from the catalog row (the runtime,
/// the model, where the server listens, the slot cache and the expert profile it learns). A row,
/// a preset and a request may not carry them.
pub(super) const STRATA_RESERVED: &[&str] = &[
    "--runtime-dir",
    "--server-script",
    "--engine-exe",
    "--expert-profile",
    "--expert-profile-save",
    "--vision-exe",
    "--model",
    "--native",
    "--ple-gguf",
    "--tokenizer",
    "--mmproj",
    "--served-model-name",
    "--model-name",
    "--host",
    "--port",
    "--max-context",
    "--config",
    "--engine",
    "--slot-save-path",
    "--slot-save-stage-path",
];

/// The Strata options that are knobs or pass through, as the embedded adapter's `argparse` reads
/// them (`--opt value` or `--opt=value`; a flag stands alone, with no `=value`). The options that
/// name no knob of D-019 are `Passthrough` rows: the artifacts and the loader switches that an
/// operator sets and Inference Brain only forwards.
pub(super) const STRATA_KNOBS: &[KnobDecl] = &[
    // The memory of one request. The adapter writes `--max-context` itself, from the row's
    // `context`, and refuses the option in every source (`STRATA_RESERVED`): the flag is here so
    // that the command the adapter built reads back, and the row's key (or
    // `profile.context_per_slot`) is where the figure is read and edited. Every request of a batch
    // gets the whole of it (`SlotContext::Replicated`). A figure past the 262144 positions the
    // model was trained on needs `--rope-scaling` next to it (`rope`); the engine runs it
    // unscaled otherwise.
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
    // Artifacts: the pack directory, the MTP directory and the ready-made pack's two tables.
    KnobDecl::new(Knob::Passthrough, "pack", &["--pack"], ValueRule::NonEmpty),
    KnobDecl::new(Knob::Passthrough, "mtp", &["--mtp"], ValueRule::NonEmpty),
    KnobDecl::new(
        Knob::Passthrough,
        "ple_shard",
        &["--ple-shard"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "ple_file",
        &["--ple-file"],
        ValueRule::NonEmpty,
    ),
    KnobDecl::new(
        Knob::Passthrough,
        "embd_file",
        &["--embd-file"],
        ValueRule::NonEmpty,
    ),
    // Experts kept in GPU memory: a count or `auto`.
    KnobDecl::new(
        Knob::Placement,
        "expert_cache",
        &["--expert-cache"],
        AUTO_OR_POSITIVE,
    ),
    // Which learned profile the engine starts from. The adapter forwards `coder` and drops
    // `standard`, which is what it runs without the option.
    KnobDecl::new(
        Knob::Passthrough,
        "expert_profile_kind",
        &["--expert-profile-kind"],
        ValueRule::OneOf(&["standard", "coder"]),
    ),
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["--prefill"],
        AUTO_OR_POSITIVE,
    ),
    KnobDecl::new(
        Knob::Placement,
        "ple_io",
        &["--ple-io"],
        ValueRule::OneOf(&["direct", "mmap", "ram"]),
    ),
    // The draft depth. MTP drafting is on only from 2 (R-18); that is a warning on a reading, so
    // any `uint32` is taken here.
    KnobDecl::new(Knob::Speculative, "draft_tokens", &["--spec"], ANY_U32),
    KnobDecl::new(
        Knob::Speculative,
        "draft_p_min",
        &["--spec-min-p"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    // The engine knows `fp16`, `int8`, `q4_0`, `q4` and `k8v4`; only `int8` is qualified.
    KnobDecl::new(Knob::Kv, "dtype", &["--kv"], ValueRule::OneOf(&["int8"])),
    // Tokens of KV kept in GPU memory, the rest streams to pinned memory: within the context. The
    // typed figure (`kv_resident`) follows the memory: above it, it is lowered to the memory.
    KnobDecl {
        follows_context: true,
        ..KnobDecl::new(
            Knob::Kv,
            "resident_tokens",
            &["--kv-resident"],
            ValueRule::UIntAtMostContext,
        )
    },
    // The three come as a set (R-16).
    KnobDecl {
        closure: &["scale", "original_context"],
        words: &[("off", "none")],
        ..KnobDecl::new(
            Knob::Rope,
            "scaling",
            &["--rope-scaling"],
            ValueRule::OneOf(&["none", "linear", "yarn"]),
        )
    },
    KnobDecl {
        closure: &["scaling", "original_context"],
        ..KnobDecl::new(
            Knob::Rope,
            "scale",
            &["--rope-scale"],
            ValueRule::Float {
                min: 1.0,
                max: f64::MAX,
            },
        )
    },
    KnobDecl {
        closure: &["scaling", "scale"],
        ..KnobDecl::new(
            Knob::Rope,
            "original_context",
            &["--yarn-orig-ctx"],
            ValueRule::UInt {
                min: 1,
                max: Some(U32_MAX),
            },
        )
    },
    // The GPU memory the engine leaves free; a vision launch needs it stated.
    KnobDecl::new(
        Knob::Placement,
        "vram_reserve_mib",
        &["--vram-reserve-mib"],
        ANY_U32,
    ),
    // The most tokens one image takes; a vision launch needs it stated.
    KnobDecl::new(
        Knob::Vision,
        "image_max_tokens",
        &["--image-max-tokens"],
        ValueRule::UInt {
            min: 1,
            max: Some(1024),
        },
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
    // `xhigh` is the native profile; the server's shared settings call it `high`. This is the
    // level for a request that names none; a request's own `reasoning_effort` (or the chat
    // template's `enable_thinking`) wins. The typed profile writes it as `reasoning.mode`: `off`
    // is the engine's `none`, and a level is carried as the engine words it.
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
    KnobDecl::new(
        Knob::Passthrough,
        "session_min_free_mib",
        &["--session-min-free-mib"],
        ValueRule::UInt {
            min: 0,
            max: Some(SESSION_MIB_MAX),
        },
    ),
    // The flags. `--vision` needs the row's projector, `--image-max-tokens` and
    // `--vram-reserve-mib`. It has no place in the typed profile: `vision.projector = "auto"`
    // states nothing here (the server decides, and without the flag it loads no projector), so
    // the switch is the row's own argument and the window shows it as it reads it.
    KnobDecl::new(Knob::Vision, "enabled", &["--vision"], ValueRule::Flag),
    KnobDecl::new(
        Knob::Placement,
        "mmap_experts",
        &["--mmap-experts"],
        ValueRule::Flag,
    ),
    KnobDecl::new(
        Knob::Placement,
        "resident_experts",
        &["--resident-experts"],
        ValueRule::Flag,
    ),
    // Requests the engine decodes together, each with the full context (memory times the count).
    // Zero and one both mean one at a time, which is why the capability's single-slot value is
    // zero; the adapter passes the engine `--batch` only from two on, and never the server's own
    // `--parallel`, which conflicts with an explicit batch (A-6).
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

/// The KV cache types of Strata's `--kv`, and what one value of each costs (engine 0.1.55,
/// `strata --help`).
///
/// > `--kv fp16|int8   KV storage: int8 codes + fp16 scale per 64 values, half the VRAM`
/// > `--kv k8v4 … 816 B/cell (vs int8's 1,056)`
///
/// So `int8` is **a block of 64 values in 66 bytes** (64 codes and one half-float scale):
/// 1056 bytes for the 16 blocks of a 1024-value cell, the help's own figure. Counted as a byte a
/// value the cache is 3.1% too small.
///
/// `int8` is the word the adapter lets a row state today (`ValueRule::OneOf(&["int8"])`); `fp16`
/// is a word the engine knows that the row's table does not accept yet, so its cost is declared
/// and the adapter stays the gate. A launch that states **no** `--kv` caches at f16, which
/// `launch::kv_precision` knows as its own default and never reads from this table. A word the
/// table does not name (`q4_0`, `q4`, `k8v4`: the engine's own words, for none of which the
/// format's block layout is stated here) is a cache the estimate cannot size: `unknown`, never a
/// guess of a byte count.
pub(super) const STRATA_KV_TYPES: &[KvTypeBytes] = &[
    KvTypeBytes::both(
        "int8",
        ElementBytes {
            bytes: 66,
            elements: 64,
        },
    ),
    KvTypeBytes::both("fp16", ElementBytes::plain(2)),
];

/// The constraints between Strata options: a finding on a row that breaks one, a refusal on a
/// typed knob that does. The engine takes more than the adapter lets through; a rule here is one
/// the adapter or the engine enforces or silently works around.
pub(super) const STRATA_RULES: &[Rule] = &[
    // A vision launch needs the projector (the row's `mmproj`, which the adapter checks), the
    // most tokens one image takes and the GPU memory left free.
    Rule::Requires {
        id: "R-14",
        when: Cond::field(Knob::Vision, "enabled", Test::Set),
        needs: Cond::field(Knob::Vision, "image_max_tokens", Test::Set),
        why: "`--vision` needs `--image-max-tokens`",
    },
    Rule::Requires {
        id: "R-14",
        when: Cond::field(Knob::Vision, "enabled", Test::Set),
        needs: Cond::field(Knob::Placement, "vram_reserve_mib", Test::Set),
        why: "`--vision` needs `--vram-reserve-mib`",
    },
    // Within the context.
    Rule::Range {
        id: "R-15",
        knob: Knob::Kv,
        field: "resident_tokens",
        when: None,
        min: Some(Bound::Value(1)),
        max: Some(Bound::Context),
        below: false,
        multiple_of: None,
        why: "`--kv-resident` is at most the context",
    },
    Rule::Range {
        id: "R-15",
        knob: Knob::MaxOutputTokens,
        field: "tokens",
        when: None,
        min: Some(Bound::Value(1)),
        max: Some(Bound::Context),
        below: true,
        multiple_of: None,
        why: "`--default-max-tokens` is below the context",
    },
    // A scale and an original context mean nothing without the method.
    Rule::Requires {
        id: "R-16",
        when: Cond::field(Knob::Rope, "scale", Test::Set),
        needs: Cond::field(Knob::Rope, "scaling", Test::Set),
        why: "`--rope-scale` means nothing without `--rope-scaling`",
    },
    Rule::Requires {
        id: "R-16",
        when: Cond::field(Knob::Rope, "original_context", Test::Set),
        needs: Cond::field(Knob::Rope, "scaling", Test::Set),
        why: "`--yarn-orig-ctx` means nothing without `--rope-scaling`",
    },
    // MTP drafting is on only with the MTP directory and a depth of at least two.
    Rule::Requires {
        id: "R-18",
        when: Cond::field(Knob::Speculative, "draft_tokens", Test::Above(1)),
        needs: Cond::field(Knob::Passthrough, "mtp", Test::Set),
        why: "`--spec` of two or more drafts with MTP only when `--mtp` names the directory",
    },
    Rule::Range {
        id: "R-18",
        knob: Knob::Speculative,
        field: "draft_tokens",
        when: Some(Cond::field(Knob::Passthrough, "mtp", Test::Set)),
        min: Some(Bound::Value(2)),
        max: None,
        below: false,
        multiple_of: None,
        why: "MTP drafting is on only from `--spec 2`",
    },
];

/// The checkout holds the serializer the staged capture of a prompt cache is qualified for: the
/// five sources that fix the bytes of a saved session and the size bound, by digest.
pub(crate) const STAGED_CAPTURE: Feature = Feature("staged-capture");
/// The checkout's build record (`engine/BUILD.json`) names a version. The version is read for the
/// engine check; it decides nothing about the staged capture.
pub(crate) const ENGINE_BUILD: Feature = Feature("engine-build");
/// The file of the build record, relative to the checkout, and the pointer of its version in it.
/// The adopt-by-folder look reads the same string (`ProgramSpec::version`).
pub(crate) const ENGINE_BUILD_PATH: &str = "engine/BUILD.json";
pub(crate) const ENGINE_BUILD_POINTER: &str = "/version";

/// What the staged capture needs to know of a Strata checkout, read from its files (no process).
///
/// Only what fixes the bytes of a saved session and the size bound is pinned: the file format,
/// the KV layout and the model geometry. Runtime internals (`generate.cpp`, snapshot copies)
/// change every release and are not pinned; a staged capture is still checked against the native
/// header, its length and the bound, and any failure falls back to the synchronous save. Re-pin,
/// after reading the diff of these files, only when one of them changes. FNV-1a 64 of the bytes.
pub(super) const STRATA_FEATURES: &[FeatureDecl] = &[
    FeatureDecl {
        feature: STAGED_CAPTURE,
        detect: Detect::SourceHashes {
            anchor: Anchor::RuntimeDir,
            files: &[
                ("include/strata/kernels/qsa.hpp", 0x934e_e799_5b10_5d93),
                ("include/strata/core/geometry.hpp", 0x4303_bd8c_76e6_d2f3),
                ("include/strata/kernels/ngram.hpp", 0x74f4_cae1_bdb4_1b61),
                ("src/core/conversation_file.cpp", 0x1c34_a48e_e210_1498),
                (
                    "include/strata/core/conversation_file.hpp",
                    0xff9a_ffce_157b_b166,
                ),
            ],
        },
    },
    FeatureDecl {
        feature: ENGINE_BUILD,
        detect: Detect::JsonField {
            anchor: Anchor::RuntimeDir,
            path: ENGINE_BUILD_PATH,
            pointer: ENGINE_BUILD_POINTER,
            at_least: None,
        },
    },
    POLY_ENGINE_RULE,
];

/// The runtime holds the PolyStrata engine (`engine-poly/strata-poly`): a build with it is the
/// `poly` variant of the Strata family.
pub(crate) const POLY_ENGINE: Feature = Feature("poly-engine");
pub(crate) const POLY_ENGINE_PATH: &str = if cfg!(windows) {
    "engine-poly/strata-poly.exe"
} else {
    "engine-poly/strata-poly"
};

/// The rule behind [`POLY_ENGINE`]: the file exists. A runtime directory without it holds the main
/// line (the rule is absent); a directory the rule cannot read says nothing.
pub(super) const POLY_ENGINE_RULE: FeatureDecl = FeatureDecl {
    feature: POLY_ENGINE,
    detect: Detect::FileExists {
        anchor: Anchor::RuntimeDir,
        path: POLY_ENGINE_PATH,
    },
};

/// A runtime that holds the PolyStrata engine is the `poly` variant of the Strata family, which
/// the kind `polystrata` declares and the kind `strata` does not; the doctor compares the two.
pub(super) const POLY_VARIANT: VariantRule = VariantRule {
    feature: POLY_ENGINE,
    when_present: "poly",
};

/// The versions of Strata tried against Inference Brain: the fixtures of its status document
/// record 0.1.41 and 0.1.44. A checkout at another version (the local 0.1.50) is `Untested`, a
/// warning; the staged capture does not refuse it for that.
pub(super) const STRATA_QUALIFIED_VERSIONS: &[&str] = &["0.1.41", "0.1.44"];
