//! The llama.cpp rows: the build features its options and cache types need, the file rules that
//! detect them in an installed build, and the knob declarations that say what each option of
//! `llama-server` means (`LLAMA_CPP_KNOBS`, where to start). Data only; `capabilities` gathers it
//! into `LLAMA_CPP_SPEC` and re-exports the three feature constants.
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::features::{Detect, Feature, FeatureDecl};
use super::knobs::{
    AsymmetricKey, Cond, EdgeValue, ElementBytes, FileRule, Knob, KnobDecl, KvEngineRules,
    KvTypeBytes, Precedence, RawCarrier, RowKey, Rule, Test, ValueRule,
};

/// The build accepts the TurboQuant KV cache types (`turbo2`, `turbo3`, `turbo4`). The needle is
/// the name of the type as the argument parser matches it, which stays in a stripped program
/// where a function name does not.
pub(crate) const KV_TURBO: Feature = Feature("kv-turbo");
/// The build has `--load-mode` (`-lm`), the one option that replaces `--mlock`, `--no-mmap` and
/// `--direct-io`.
pub(crate) const LOAD_MODE: Feature = Feature("load-mode");
/// The build has `--moe-expert-cache-size`, which keeps hot experts in GPU memory.
pub(crate) const MOE_EXPERT_CACHE: Feature = Feature("moe-expert-cache");

/// What a llama.cpp build can do, read from its files and never by starting it (no process, so
/// no CUDA next to a serving model, M-21). `llama-server` of a build with shared libraries is a
/// small launcher: the argument names are in `libllama-common` and the type names in
/// `libggml-base`, so each rule reads the program and the libraries beside it (the names are the
/// CMake targets `llama-common` and `ggml-base` as the platform spells a shared library). A
/// feature is absent only when a file read holds `--ctx-size`, a text only the option parser has;
/// a layout the rule does not know reads unknown. The needles of `kv-turbo` and `load-mode` and
/// the marker were checked against the TurboQuant build of this host (`grep -c`);
/// `--moe-expert-cache-size` belongs to two fork runtimes that are not installed here, so its
/// needle is unverified against a real build.
pub(super) const LLAMA_CPP_FEATURES: &[FeatureDecl] = &[
    FeatureDecl {
        feature: KV_TURBO,
        detect: Detect::ProgramContains {
            // The type names are in ggml; the parser marker is in the common library.
            libraries: &[
                "libggml-base.so",
                "libllama-common.so",
                "ggml-base.dll",
                "llama-common.dll",
                "libggml-base.dylib",
                "libllama-common.dylib",
            ],
            needle: "turbo3",
            parser: LLAMA_PARSER_MARKER,
        },
    },
    FeatureDecl {
        feature: LOAD_MODE,
        detect: Detect::ProgramContains {
            libraries: LLAMA_COMMON_LIBRARIES,
            needle: "--load-mode",
            parser: LLAMA_PARSER_MARKER,
        },
    },
    FeatureDecl {
        feature: MOE_EXPERT_CACHE,
        detect: Detect::ProgramContains {
            libraries: LLAMA_COMMON_LIBRARIES,
            needle: "--moe-expert-cache-size",
            parser: LLAMA_PARSER_MARKER,
        },
    },
];

/// The option every llama.cpp option parser has, and nothing else in a build does: proof that a
/// file read is (or holds) the parser, so that a feature missing from it is missing from the build.
const LLAMA_PARSER_MARKER: &str = "--ctx-size";

/// The shared library the option parser is in, as each platform spells it.
const LLAMA_COMMON_LIBRARIES: &[&str] = &[
    "libllama-common.so",
    "llama-common.dll",
    "libllama-common.dylib",
];

/// The KV cache types only the TurboQuant build knows, in the names the argument parser matches
/// and in the `_0` names of the type's C identifier.
const TURBO_KV_TYPES: &[(&str, Feature)] = &[
    ("turbo2", KV_TURBO),
    ("turbo3", KV_TURBO),
    ("turbo4", KV_TURBO),
    ("turbo2_0", KV_TURBO),
    ("turbo3_0", KV_TURBO),
    ("turbo4_0", KV_TURBO),
];

/// The llama.cpp options that are knobs, as `llama-server` reads them. Rendering stays verbatim
/// (31 argument orders in 48 rows): these rows only say what an argument means. `llama-server`
/// reads `_` for `-` in any long option; a row reads the hyphen spelling (and `--ctx_size`, which
/// the adapter always handled). An option the table does not list has no reading and is never
/// refused. Value rules describe the server's own domain, which a build can widen.
pub(super) const LLAMA_CPP_KNOBS: &[KnobDecl] = &[
    // The context is the total over the slots (`-c` divided by `--parallel` unless the KV cache
    // is unified). The first `-c` counts: the adapter takes the request's, else the preset's,
    // else the row's `context` and writes the one it chose, first.
    KnobDecl {
        precedence: Precedence::FirstWins,
        row_key: Some(RowKey::Context),
        closure: &["count", "unified"],
        ..KnobDecl::new(
            Knob::Slots,
            "context",
            &["-c", "--ctx-size", "--ctx_size"],
            ValueRule::UInt { min: 0, max: None },
        )
    },
    // A whole number, or `-1` for auto (four slots with a unified KV cache); not a `UInt`.
    KnobDecl {
        closure: &["context", "unified"],
        ..KnobDecl::new(
            Knob::Slots,
            "count",
            &["-np", "--parallel"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl {
        off: &["--no-kv-unified", "-no-kvu"],
        closure: &["context", "count"],
        words: &[("shared_pool", "on"), ("split_evenly", "off")],
        ..KnobDecl::new(
            Knob::Slots,
            "unified",
            &["--kv-unified", "-kvu"],
            ValueRule::Flag,
        )
    },
    // A number, `auto` or `all`.
    KnobDecl {
        closure: &["fit"],
        ..KnobDecl::new(
            Knob::Placement,
            "gpu_layers",
            &["-ngl", "--gpu-layers", "--n-gpu-layers"],
            ValueRule::NonEmpty,
        )
    },
    // Auto-fit changes only what the launch leaves unset: stating the layers or the experts'
    // placement turns it off for them (R-03).
    KnobDecl {
        closure: &[
            "gpu_layers",
            "cpu_moe_layers",
            "cpu_moe",
            "tensor_overrides",
        ],
        words: &[("fit", "on"), ("manual", "off")],
        ..KnobDecl::new(
            Knob::Placement,
            "fit",
            &["-fit", "--fit"],
            ValueRule::OneOf(&[
                "on", "enabled", "true", "1", "off", "disabled", "false", "0",
            ]),
        )
    },
    // `PATTERN=BUFFER_TYPE,...`; every occurrence adds its patterns, in order. `-ot`, `-cmoe` and
    // `--n-cpu-moe` make one ordered list of rules in which the first one that matches a tensor
    // decides, so these three are `ordered`, and a typed render writes them in this order.
    KnobDecl {
        precedence: Precedence::Accumulate,
        closure: &["fit"],
        ordered: true,
        ..KnobDecl::new(
            Knob::Placement,
            "tensor_overrides",
            &["-ot", "--override-tensor"],
            ValueRule::Text,
        )
    },
    // The experts of the first N layers stay in system memory. Every occurrence adds the rules
    // for layers 0 to N-1, so the largest N counts: the readings are never summed.
    KnobDecl {
        precedence: Precedence::Accumulate,
        closure: &["fit"],
        ordered: true,
        ..KnobDecl::new(
            Knob::Placement,
            "cpu_moe_layers",
            &["--n-cpu-moe", "-ncmoe"],
            ValueRule::UInt { min: 0, max: None },
        )
    },
    KnobDecl {
        closure: &["fit"],
        ordered: true,
        ..KnobDecl::new(
            Knob::Placement,
            "cpu_moe",
            &["--cpu-moe", "-cmoe"],
            ValueRule::Flag,
        )
    },
    // The deprecated `--mlock`, `--no-mmap` and `--direct-io` set the same slot, the last flag
    // of the four winning (the server warns); they have no row, so a raw `--mlock` after
    // `--load-mode mmap` is the mode that counts while this reads `mmap`.
    KnobDecl {
        needs: Some(LOAD_MODE),
        ..KnobDecl::new(
            Knob::Placement,
            "load_mode",
            &["--load-mode", "-lm"],
            ValueRule::OneOf(&["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"]),
        )
    },
    // How many experts the cache keeps in GPU memory.
    KnobDecl {
        needs: Some(MOE_EXPERT_CACHE),
        ..KnobDecl::new(
            Knob::Placement,
            "moe_cache_size",
            &["--moe-expert-cache-size"],
            ValueRule::UInt { min: 0, max: None },
        )
    },
    // K and V are two options. The names depend on the build: the f32/f16/bf16/q* types are
    // everywhere, the turbo types only in the TurboQuant build. A quantised V needs flash
    // attention (R-01).
    KnobDecl {
        value_needs: TURBO_KV_TYPES,
        closure: &["v"],
        ..KnobDecl::new(
            Knob::Kv,
            "k",
            &["-ctk", "--cache-type-k"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl {
        value_needs: TURBO_KV_TYPES,
        closure: &["k"],
        ..KnobDecl::new(
            Knob::Kv,
            "v",
            &["-ctv", "--cache-type-v"],
            ValueRule::NonEmpty,
        )
    },
    // A comma list of methods; every occurrence adds its methods (`draft-mtp,ngram-mod`).
    KnobDecl {
        precedence: Precedence::Accumulate,
        words: &[
            ("off", "none"),
            ("mtp", "draft-mtp"),
            ("draft", "draft-simple"),
            ("ngram", "ngram-mod"),
        ],
        ..KnobDecl::new(
            Knob::Speculative,
            "method",
            &["--spec-type"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl::new(
        Knob::Speculative,
        "draft_tokens",
        &["--spec-draft-n-max"],
        ValueRule::UInt { min: 0, max: None },
    ),
    KnobDecl::new(
        Knob::Speculative,
        "draft_tokens_min",
        &["--spec-draft-n-min"],
        ValueRule::UInt { min: 0, max: None },
    ),
    KnobDecl::new(
        Knob::Speculative,
        "draft_p_min",
        &["--spec-draft-p-min", "--draft-p-min"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    // A path: the catalog has expanded its placeholders by the time it is rendered.
    KnobDecl::new(
        Knob::Speculative,
        "draft_model",
        &["-md", "--spec-draft-model", "--model-draft"],
        ValueRule::Text,
    ),
    KnobDecl {
        value_needs: TURBO_KV_TYPES,
        ..KnobDecl::new(
            Knob::Speculative,
            "draft_type_k",
            &["--spec-draft-type-k", "-ctkd", "--cache-type-k-draft"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl {
        value_needs: TURBO_KV_TYPES,
        ..KnobDecl::new(
            Knob::Speculative,
            "draft_type_v",
            &["--spec-draft-type-v", "-ctvd", "--cache-type-v-draft"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl::new(
        Knob::Speculative,
        "ngram_n_match",
        &["--spec-ngram-mod-n-match"],
        ValueRule::UInt {
            min: 1,
            max: Some(1024),
        },
    ),
    KnobDecl::new(
        Knob::Speculative,
        "ngram_n_min",
        &["--spec-ngram-mod-n-min"],
        ValueRule::UInt {
            min: 0,
            max: Some(1024),
        },
    ),
    KnobDecl::new(
        Knob::Speculative,
        "ngram_n_max",
        &["--spec-ngram-mod-n-max"],
        ValueRule::UInt {
            min: 0,
            max: Some(1024),
        },
    ),
    // `--reasoning` and the `enable_thinking` key of `--chat-template-kwargs` write one value into
    // the template's arguments, the later in the command winning.
    KnobDecl {
        carriers: &[RawCarrier {
            flags: &["--chat-template-kwargs"],
            key: "enable_thinking",
        }],
        ..KnobDecl::new(
            Knob::Reasoning,
            "mode",
            &["--reasoning", "-rea"],
            ValueRule::OneOf(&[
                "on", "enabled", "true", "1", "off", "disabled", "false", "0", "auto", "-1",
            ]),
        )
    },
    // `-1` is unlimited and `0` ends the thinking at once; not a `UInt`.
    KnobDecl {
        words: &[("unlimited", "-1")],
        ..KnobDecl::new(
            Knob::Reasoning,
            "budget",
            &["--reasoning-budget"],
            ValueRule::NonEmpty,
        )
    },
    KnobDecl::new(
        Knob::Reasoning,
        "budget_message",
        &["--reasoning-budget-message"],
        ValueRule::Text,
    ),
    KnobDecl::new(
        Knob::Reasoning,
        "format",
        &["--reasoning-format"],
        ValueRule::OneOf(&["none", "auto", "deepseek", "deepseek-legacy"]),
    ),
    // Whether the next turn keeps the thinking of the earlier ones. The flag pair and the
    // `preserve_thinking` key of `--chat-template-kwargs` are carriers of this one setting (the
    // mode tables write the key and, where the request decides, the flag too, and they agree), so
    // a lift of the field refuses while the row's tail holds the key, and a typed value is not
    // written next to a request (a runtime mode) that states the key: the mode's value stands.
    KnobDecl {
        off: &["--no-reasoning-preserve"],
        carriers: &[RawCarrier {
            flags: &["--chat-template-kwargs"],
            key: "preserve_thinking",
        }],
        ..KnobDecl::new(
            Knob::Reasoning,
            "preserve",
            &["--reasoning-preserve"],
            ValueRule::Flag,
        )
    },
    // A JSON object in one argument, carried as written (M-8). The server merges the keys of
    // every occurrence, the later winning per key, so every occurrence is a reading. `--reasoning`
    // and `--reasoning-preserve` write into the same map (`enable_thinking`,
    // `preserve_thinking`) and win or lose against a blob by position: that is not modelled
    // (a lift only refuses while the tail holds such a key, see the carriers).
    KnobDecl {
        precedence: Precedence::Accumulate,
        ..KnobDecl::new(
            Knob::Reasoning,
            "template_kwargs",
            &["--chat-template-kwargs"],
            ValueRule::JsonObject,
        )
    },
    KnobDecl {
        off: &["--no-prefill-assistant"],
        ..KnobDecl::new(
            Knob::Reasoning,
            "prefill_assistant",
            &["--prefill-assistant"],
            ValueRule::Flag,
        )
    },
    KnobDecl::new(
        Knob::Sampling,
        "temperature",
        &["--temp", "--temperature"],
        ValueRule::Float { min: 0.0, max: 2.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "top_k",
        &["--top-k"],
        ValueRule::UInt { min: 0, max: None },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "top_p",
        &["--top-p"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "min_p",
        &["--min-p"],
        ValueRule::Float { min: 0.0, max: 1.0 },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "repeat_penalty",
        &["--repeat-penalty"],
        ValueRule::Float {
            min: 0.0,
            max: f64::MAX,
        },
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
    KnobDecl::new(
        Knob::Sampling,
        "dry_multiplier",
        &["--dry-multiplier"],
        ValueRule::Float {
            min: 0.0,
            max: f64::MAX,
        },
    ),
    KnobDecl::new(
        Knob::Sampling,
        "mirostat",
        &["--mirostat"],
        ValueRule::OneOf(&["0", "1", "2"]),
    ),
    // The projector is the row's `mmproj` (read as the path the command names) or a raw
    // `--mmproj`. `--no-mmproj`, `--no-mmproj-auto` and `--mmproj-auto` have no row: they only
    // decide whether `-hf` downloads a projector, and the server loads any `--mmproj` path it is
    // given whatever they say, so a reading of `off` would be false. With no path there is no
    // reading.
    KnobDecl {
        row_key: Some(RowKey::Mmproj),
        ..KnobDecl::new(
            Knob::Vision,
            "projector",
            &["--mmproj", "-mm"],
            ValueRule::Text,
        )
    },
    KnobDecl {
        off: &["--no-mmproj-offload"],
        ..KnobDecl::new(
            Knob::Vision,
            "offload",
            &["--mmproj-offload"],
            ValueRule::Flag,
        )
    },
    // `-1` is unlimited and `-2` fills the context; not a `UInt`.
    KnobDecl {
        words: &[("unlimited", "-1")],
        ..KnobDecl::new(
            Knob::MaxOutputTokens,
            "tokens",
            &["-n", "--predict", "--n-predict"],
            ValueRule::NonEmpty,
        )
    },
    // The logical and the physical batch of the prompt.
    KnobDecl::new(
        Knob::PrefillChunk,
        "tokens",
        &["-b", "--batch-size"],
        ValueRule::UInt { min: 1, max: None },
    ),
    KnobDecl::new(
        Knob::PrefillChunk,
        "physical_tokens",
        &["-ub", "--ubatch-size"],
        ValueRule::UInt { min: 1, max: None },
    ),
    // The three come as a set (R-16): a scale and an original context mean nothing without the
    // scaling method.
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
            ValueRule::UInt { min: 0, max: None },
        )
    },
];

/// The words with which `-fit` says it is on.
const FIT_ON: &[&str] = &["on", "enabled", "true", "1"];

/// The constraints between llama.cpp options that the server enforces, or ignores without a word:
/// a finding on a row that states them, a refusal on a typed knob. Rules R-02 (head size) and
/// R-10 (an MTP head in the weights) need facts about the model file and are
/// [`LLAMA_CPP_FILE_RULES`] beside them.
pub(super) const LLAMA_CPP_RULES: &[Rule] = &[
    // The server fails to create the context with a quantised V cache and flash attention off.
    Rule::ObservesRawFlag {
        id: "R-01",
        flag: &["-fa", "--flash-attn"],
        reads: Test::In(&["off", "0", "false", "disabled"]),
        with: Cond::field(Knob::Kv, "v", Test::NotIn(&["f32", "f16", "bf16"])),
        why: "a quantised V cache needs flash attention, which `-fa off` turns off",
    },
    // Auto-fit only changes what the launch leaves unset: stating the placement turns it off.
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Placement, "fit", Test::In(FIT_ON)),
        b: Cond::field(Knob::Placement, "gpu_layers", Test::Set),
        why: "`-fit on` fits only the layers the launch leaves unset, so the stated layers turn it off",
    },
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Placement, "fit", Test::In(FIT_ON)),
        b: Cond::field(Knob::Placement, "cpu_moe_layers", Test::Set),
        why: "`-fit on` leaves the experts' placement alone once `--n-cpu-moe` states it",
    },
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Placement, "fit", Test::In(FIT_ON)),
        b: Cond::field(Knob::Placement, "cpu_moe", Test::Set),
        why: "`-fit on` leaves the experts' placement alone once `--cpu-moe` states it",
    },
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Placement, "fit", Test::In(FIT_ON)),
        b: Cond::field(Knob::Placement, "tensor_overrides", Test::Set),
        why: "`-fit on` leaves the tensor placement alone once `-ot` states it",
    },
    Rule::Excludes {
        id: "R-03",
        a: Cond::field(Knob::Placement, "fit", Test::In(FIT_ON)),
        b: Cond::raw(&["-ts", "--tensor-split"], Test::Set),
        why: "`-fit on` leaves the split across GPUs alone once `--tensor-split` states it",
    },
    // The streaming KV arena is one slot's.
    Rule::Implies {
        id: "R-04",
        when: Cond::raw(&["--kv-stream-arena-mib"], Test::NotIn(&["0"])),
        then: Cond::field(Knob::Slots, "count", Test::In(&["1"])),
        why: "`--kv-stream-arena-mib` needs `-np 1`",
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
];

/// The K/V cache types `llama-server` accepts for `-ctk` / `-ctv`, matched **exactly** as the
/// server matches them (`ggml_type_name(type) == word`, so `Q8_0` is refused), with the block of
/// each as the engine lays it out: the bytes one block takes and the values it holds (`q8_0` is a
/// half-float delta and 32 int8 quants: 34 bytes of 32 values). This is the one statement of the
/// block: the memory estimate (`launch::kv_precision`) costs a cache by the bytes, and R-02 (the
/// block must divide the attention head) divides by the values.
///
/// The list is the TurboQuant build's `kv_cache_types` (`common/arg.cpp`) and the sizes are the
/// `static_assert`s of `ggml/src/ggml-common.h` (`block_turbo4_0` is 66 bytes with the default
/// `TURBO4_USE_4BIT=1`; the legacy layout is 68). A word the server refuses, or one a fork adds,
/// is not here, and a launch that states it has a cache the estimate does not name: unknown, and
/// never f16. The `turbo*` types pad the attention head to a multiple of 128 before the block
/// divides it (`llama-kv-cache.cpp`, "turbo zero-padding"), which is `padded(128)`: R-02 then
/// never finds a head at fault and the estimate counts the padded head.
pub(super) const LLAMA_CPP_KV_TYPES: &[KvTypeBytes] = &[
    KvTypeBytes::both("f32", ElementBytes::plain(4)),
    KvTypeBytes::both("f16", ElementBytes::plain(2)),
    KvTypeBytes::both("bf16", ElementBytes::plain(2)),
    KvTypeBytes::both(
        "q8_0",
        ElementBytes {
            bytes: 34,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "q4_0",
        ElementBytes {
            bytes: 18,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "q4_1",
        ElementBytes {
            bytes: 20,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "iq4_nl",
        ElementBytes {
            bytes: 18,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "q5_0",
        ElementBytes {
            bytes: 22,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "q5_1",
        ElementBytes {
            bytes: 24,
            elements: 32,
        },
    ),
    KvTypeBytes::both(
        "turbo2",
        ElementBytes {
            bytes: 34,
            elements: 128,
        },
    )
    .padded(128),
    KvTypeBytes::both(
        "turbo3",
        ElementBytes {
            bytes: 50,
            elements: 128,
        },
    )
    .padded(128),
    KvTypeBytes::both(
        "turbo4",
        ElementBytes {
            bytes: 66,
            elements: 128,
        },
    )
    .padded(128),
];

/// What the TurboQuant build does to the types a launch states, from its `llama-kv-cache.cpp`:
///
/// * **Auto-asymmetric K.** When K and V state the same turbo type, the model is not MLA and its
///   grouped-query ratio `n_head / n_head_kv` (layer 0) is 6 or more, the key side is allocated
///   as `q8_0`. `TURBO_AUTO_ASYMMETRIC=0` turns it off.
/// * **Boundary V.** When V is `turbo2` and the model has 8 layers or more, the values of the
///   first 2 and the last 2 layers are allocated as `q8_0`. `TURBO_LAYER_ADAPTIVE` selects the
///   layer-adaptive modes (0 turns this one off, 1 to 7 name other layouts the estimate does not
///   model).
///
/// A launch whose environment names either variable is unknown where a rule applies.
pub(super) const LLAMA_CPP_KV_RULES: KvEngineRules = KvEngineRules {
    asymmetric_key: Some(AsymmetricKey {
        types: &["turbo2", "turbo3", "turbo4"],
        gqa_at_least: 6,
        key_becomes: "q8_0",
    }),
    edge_value: Some(EdgeValue {
        value_type: "turbo2",
        min_layers: 8,
        edge_layers: 2,
        becomes: "q8_0",
    }),
    env: &["TURBO_AUTO_ASYMMETRIC", "TURBO_LAYER_ADAPTIVE"],
};

/// The constraints that need a fact of the model file: R-02 (the block of the K/V cache type
/// against the attention head) and R-10 (the MTP head the weights must hold).
/// `launch::file_rules` judges them over a resolved launch and the metadata of the file that
/// launch names, and both are warnings: the row launches as it always did.
///
/// The `turbo*` cache types pad the attention head up to a multiple of 128 inside the engine
/// before the block (128) divides it, so the head they quantise is a whole number of blocks by
/// construction and the rule never finds one at fault; the type's row says so (`padded(128)`),
/// and the judge pads the head before it divides.
///
/// R-10 is asked for by `draft-mtp` among the `--spec-type` items (the option takes a comma list
/// and may repeat). With a draft model the engine loads the MTP head from that file and not from
/// the main one (a head shipped as a file of its own), so a launch that names one, as a path in
/// any of its three spellings or as a Hugging Face repository in any of its four, makes no
/// finding about the main file.
pub(super) const LLAMA_CPP_FILE_RULES: &[FileRule] = &[
    FileRule::CacheBlockDividesHead {
        id: "R-02",
        k: Cond::field(Knob::Kv, "k", Test::Set),
        v: Cond::field(Knob::Kv, "v", Test::Set),
        blocks: LLAMA_CPP_KV_TYPES,
        why: "the block of a quantised K/V cache type must divide the attention head size",
    },
    FileRule::SpeculativeNeedsFileHead {
        id: "R-10",
        when: Cond::field(Knob::Speculative, "method", Test::Item(&["draft-mtp"])),
        unless: &[
            Cond::field(Knob::Speculative, "draft_model", Test::Set),
            Cond::raw(
                &["--spec-draft-hf", "-hfd", "-hfrd", "--hf-repo-draft"],
                Test::Set,
            ),
        ],
        why: "speculative decoding by MTP runs the MTP head of the weights; a file without one fails at start-up",
    },
];
