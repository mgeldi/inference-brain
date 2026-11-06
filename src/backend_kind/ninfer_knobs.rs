//! The NInfer rows: every option of `ninfer-serve` that is a knob (`NINFER_KNOBS`) and the rules
//! that tie two of its options together (`NINFER_RULES`: a pool at least as large as the context,
//! a draft depth that fits its method, an option that needs another). Data only; `capabilities`
//! gathers it into `NINFER_SPEC`.
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::knobs::{
    Bound, Cond, ElementBytes, Knob, KnobDecl, KvTypeBytes, RowKey, Rule, Test, ValueRule,
};

/// The largest whole number a `ninfer-serve` option takes (a C `int`), the limit the adapter
/// checks as `launch::SERVER_INT_MAX`; this layer cannot name that, so a test pins them equal.
const NINFER_INT_MAX: u64 = 2_147_483_647;

/// The largest `--default-thinking-budget` (`std::uint32_t`'s maximum in `serve_options.cpp`).
const NINFER_UINT_MAX: u64 = 4_294_967_295;

/// The `--kv-dtype` types and what one costs on each side of the cache, as the bytes of one
/// attention head of 256 values in the storage layout `paged_kv_storage_layout` gives it
/// (`src/core/paged_kv_storage.h` of NInfer and of its `gsq-rco` fork, which adds the `rk*`
/// types): the code plane plus its scale plane. `int8` is 256 codes and 4 FP16 scales (264),
/// `fp8` 256 codes and one scale (258), `nvfp4` 128 packed codes and 16 one-byte scales (144), and
/// an `rk*` type's value plane is 128 packed codes and 8 FP16 scales (144). The key planes of
/// `rk8v4`, `rk4v4` (and its `-e8` spelling) and `rk2v4-e8` are 264, 136 and 72 bytes; `k8v4` keeps
/// an `fp8` key (258) over an `nvfp4` value. The quantised layouts exist only for a head of 256
/// values (any other head throws at start-up), which is why every row is a block of 256.
///
/// `bf16` is the engine's default and the cache the memory estimate is calibrated for (2 bytes a
/// value, as f16 is). The words are the ones `--kv-dtype` takes (`parse_kv_dtype`); a type this
/// table does not name is unknown to the estimate, never f16.
pub(super) const NINFER_KV_TYPES: &[KvTypeBytes] = &[
    KvTypeBytes::both("bf16", ElementBytes::plain(2)),
    KvTypeBytes::both("int8", HEAD_256_INT8),
    KvTypeBytes::both("fp8", HEAD_256_FP8),
    KvTypeBytes::both("nvfp4", HEAD_256_FP4_PLANE),
    KvTypeBytes::apart("k8v4", HEAD_256_FP8, HEAD_256_FP4_PLANE),
    KvTypeBytes::apart("rk8v4", HEAD_256_INT8, HEAD_256_FP4_PLANE),
    KvTypeBytes::apart(
        "rk4v4",
        ElementBytes {
            bytes: 136,
            elements: 256,
        },
        HEAD_256_FP4_PLANE,
    ),
    KvTypeBytes::apart(
        "rk4v4-e8",
        ElementBytes {
            bytes: 136,
            elements: 256,
        },
        HEAD_256_FP4_PLANE,
    ),
    KvTypeBytes::apart(
        "rk2v4-e8",
        ElementBytes {
            bytes: 72,
            elements: 256,
        },
        HEAD_256_FP4_PLANE,
    ),
];

/// A head of 256 values stored as `int8` codes with 4 FP16 scales of 64 values.
const HEAD_256_INT8: ElementBytes = ElementBytes {
    bytes: 264,
    elements: 256,
};
/// A head of 256 values stored as FP8 codes with one FP16 scale.
const HEAD_256_FP8: ElementBytes = ElementBytes {
    bytes: 258,
    elements: 256,
};
/// A head of 256 values stored as 4-bit codes (128 bytes) with 8 FP16 scales (`rk*` values) or 16
/// one-byte scales (`nvfp4`): both planes are 144 bytes.
const HEAD_256_FP4_PLANE: ElementBytes = ElementBytes {
    bytes: 144,
    elements: 256,
};

/// The NInfer options that are knobs. `ninfer-serve` reads each of them as `--flag value` only,
/// with the last occurrence counting; the adapter reads `--max-context` and `--kv-capacity` in
/// the inline form too and writes each once. The value rules are the server's
/// (`serve_options.cpp`); the ones that tie two options together (a pool at least as large as the
/// context, a draft depth that fits the method) are `NINFER_RULES`, below, and the closures name
/// the fields they tie.
pub(super) const NINFER_KNOBS: &[KnobDecl] = &[
    // The per-request ceiling. The row's `context` is its default; the server takes any whole
    // number up to the largest it can hold.
    KnobDecl {
        row_key: Some(RowKey::Context),
        closure: &["kv_pool"],
        ..KnobDecl::new(
            Knob::Slots,
            "ceiling",
            &["--max-context"],
            ValueRule::UInt {
                min: 1,
                max: Some(NINFER_INT_MAX),
            },
        )
    },
    // A number of tokens, or `auto`; at least as large as the ceiling (R-06). When nothing states
    // it the adapter makes the pool as large as the ceiling.
    KnobDecl {
        closure: &["ceiling"],
        ..KnobDecl::new(
            Knob::Slots,
            "kv_pool",
            &["--kv-capacity"],
            ValueRule::AnyOf(&[
                ValueRule::OneOf(&["auto"]),
                ValueRule::UInt {
                    min: 1,
                    max: Some(NINFER_INT_MAX),
                },
            ]),
        )
    },
    KnobDecl::new(
        Knob::Slots,
        "count",
        &["--max-concurrency"],
        ValueRule::UInt {
            min: 1,
            max: Some(8),
        },
    ),
    // `rk8v4`, `rk4v4`, `rk4v4-e8` and `rk2v4-e8` exist only in the ninfer-all line; which build
    // takes which value is for the feature rules NInfer does not declare yet (M4).
    KnobDecl::new(
        Knob::Kv,
        "dtype",
        &["--kv-dtype"],
        ValueRule::OneOf(&[
            "bf16", "int8", "fp8", "nvfp4", "k8v4", "rk8v4", "rk4v4", "rk4v4-e8", "rk2v4-e8",
        ]),
    ),
    // `off` is no `--spec` (the empty word leaves the option out); the engine has no method that
    // is an arbitrary draft model or an n-gram lookup (`dflash` and `dflash2` are its own words).
    KnobDecl {
        closure: &["draft_tokens", "lm_head_draft"],
        words: &[("off", "")],
        unspellable: &["draft", "ngram"],
        ..KnobDecl::new(
            Knob::Speculative,
            "method",
            &["--spec"],
            ValueRule::OneOf(&["mtp", "dflash", "dflash2"]),
        )
    },
    // MTP takes 1 to 5 tokens and DFlash 1 to 15 (R-07): the bound of the method is a rule.
    KnobDecl {
        closure: &["method"],
        ..KnobDecl::new(
            Knob::Speculative,
            "draft_tokens",
            &["--draft-tokens"],
            ValueRule::UInt {
                min: 1,
                max: Some(15),
            },
        )
    },
    KnobDecl {
        closure: &["method"],
        ..KnobDecl::new(
            Knob::Speculative,
            "lm_head_draft",
            &["--lm-head-draft"],
            ValueRule::Flag,
        )
    },
    // Thinking is on unless `--no-thinking` says otherwise: the field reads `off` or nothing, and
    // the profile's `auto` (the server's own choice) is that default too.
    KnobDecl {
        off: &["--no-thinking"],
        words: &[("auto", "")],
        ..KnobDecl::new(Knob::Reasoning, "mode", &[], ValueRule::Flag)
    },
    KnobDecl::new(
        Knob::Reasoning,
        "preserve",
        &["--preserve-thinking"],
        ValueRule::Flag,
    ),
    KnobDecl {
        unspellable: &["unlimited"],
        ..KnobDecl::new(
            Knob::Reasoning,
            "budget",
            &["--default-thinking-budget"],
            ValueRule::UInt {
                min: 1,
                max: Some(NINFER_UINT_MAX),
            },
        )
    },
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
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "top_k",
        &["--top-k"],
        ValueRule::UInt {
            min: 0,
            max: Some(20),
        },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "min_p",
        &["--min-p"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "presence_penalty",
        &["--presence-penalty"],
        ValueRule::Float {
            min: -2.0,
            max: 2.0,
        },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "frequency_penalty",
        &["--frequency-penalty"],
        ValueRule::Float {
            min: -2.0,
            max: 2.0,
        },
    ),
    KnobDecl::new(Knob::Vision, "enabled", &["--vision"], ValueRule::Flag),
    KnobDecl {
        unspellable: &["unlimited"],
        ..KnobDecl::new(
            Knob::MaxOutputTokens,
            "tokens",
            &["--default-max-tokens"],
            ValueRule::UInt {
                min: 1,
                max: Some(NINFER_INT_MAX),
            },
        )
    },
    // A multiple of 128 (R-06), which no value rule states.
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["--prefill-chunk"],
        ValueRule::UInt {
            min: 128,
            max: Some(NINFER_INT_MAX),
        },
    ),
];

/// The constraints between NInfer options, as the server's `serve_options.cpp` enforces them: a
/// finding on a row that breaks one, a refusal on a typed knob that does. The ninfer-all line
/// (GS) adds options the table does not list; the rules that read them name the flag.
pub(super) const NINFER_RULES: &[Rule] = &[
    // The pool holds at least one full request.
    Rule::Range {
        id: "R-06",
        knob: Knob::Slots,
        field: "kv_pool",
        when: None,
        min: Some(Bound::Field(Knob::Slots, "ceiling")),
        max: None,
        below: false,
        multiple_of: None,
        why: "`--kv-capacity` must be at least `--max-context`",
    },
    Rule::Range {
        id: "R-06",
        knob: Knob::Slots,
        field: "count",
        when: None,
        min: Some(Bound::Value(1)),
        max: Some(Bound::Value(8)),
        below: false,
        multiple_of: None,
        why: "`--max-concurrency` is 1 to 8",
    },
    Rule::Range {
        id: "R-06",
        knob: Knob::PrefillChunk,
        field: "tokens",
        when: None,
        min: Some(Bound::Value(128)),
        max: None,
        below: false,
        multiple_of: Some(128),
        why: "`--prefill-chunk` is a multiple of 128",
    },
    // A draft depth and the draft head belong to a method, and a method to its depth.
    Rule::Requires {
        id: "R-07",
        when: Cond::field(
            Knob::Speculative,
            "method",
            Test::In(&["mtp", "dflash", "dflash2"]),
        ),
        needs: Cond::field(Knob::Speculative, "draft_tokens", Test::Set),
        why: "`--spec` needs `--draft-tokens`",
    },
    Rule::Requires {
        id: "R-07",
        when: Cond::field(Knob::Speculative, "draft_tokens", Test::Set),
        needs: Cond::field(Knob::Speculative, "method", Test::Set),
        why: "`--draft-tokens` needs `--spec`",
    },
    Rule::Requires {
        id: "R-07",
        when: Cond::field(Knob::Speculative, "lm_head_draft", Test::Set),
        needs: Cond::field(Knob::Speculative, "method", Test::Set),
        why: "`--lm-head-draft` needs `--spec`",
    },
    Rule::Range {
        id: "R-07",
        knob: Knob::Speculative,
        field: "draft_tokens",
        when: Some(Cond::field(Knob::Speculative, "method", Test::In(&["mtp"]))),
        min: Some(Bound::Value(1)),
        max: Some(Bound::Value(5)),
        below: false,
        multiple_of: None,
        why: "MTP drafts 1 to 5 tokens",
    },
    Rule::Range {
        id: "R-07",
        knob: Knob::Speculative,
        field: "draft_tokens",
        when: Some(Cond::field(
            Knob::Speculative,
            "method",
            Test::In(&["dflash", "dflash2"]),
        )),
        min: Some(Bound::Value(1)),
        max: Some(Bound::Value(15)),
        below: false,
        multiple_of: None,
        why: "DFlash drafts 1 to 15 tokens",
    },
    // The n-gram window of the ninfer-all line.
    Rule::Implies {
        id: "R-07",
        when: Cond::raw(&["--ngram-draft-tokens"], Test::Above(15)),
        // One lane when nothing states the count, which is the engine's default.
        then: Cond::field(
            Knob::Slots,
            "count",
            Test::Never(&["2", "3", "4", "5", "6", "7", "8"]),
        ),
        why: "more than 15 n-gram draft tokens need `--max-concurrency 1`",
    },
    // The vision residency modes of the ninfer-all line.
    Rule::Requires {
        id: "R-08",
        when: Cond::raw(&["--vision-residency"], Test::In(&["overlay", "cpu"])),
        needs: Cond::field(Knob::Vision, "enabled", Test::Set),
        why: "`--vision-residency overlay` and `cpu` need `--vision`",
    },
    // The headroom is for a pool the server sizes itself.
    Rule::Requires {
        id: "R-17",
        when: Cond::raw(&["--kv-headroom-mib", "--vram-headroom-mib"], Test::Set),
        needs: Cond::field(Knob::Slots, "kv_pool", Test::In(&["auto"])),
        why: "`--kv-headroom-mib` needs `--kv-capacity auto`",
    },
];
