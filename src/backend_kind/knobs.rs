//! The knobs an engine exposes, as data: what a setting is called across backends (`Knob`), which
//! flags write it on one engine, what values they take and how repeats and sources combine
//! (`KnobDecl`, `ValueRule`, `Precedence`), and the rules that tie two options together (`Rule`).
//!
//! A knob is a group of flags, not one flag (M-3): every spelling, the inline `--flag=value` form
//! and a repeated flag belong to one declaration, which says which repeat counts. Reading them
//! against a launch is `launch::knobs`. A declaration describes; reading never refuses, and a
//! flag no declaration lists has no reading and stays in the raw tail. A value rule is for the
//! adapter that does refuse (Strata's option parser) and for typed edits (`launch::lift`).
//!
//! A `Rule` (R-01 to R-18) is a requirement, an exclusion, a bound, a multiple, or a watch on a
//! raw option no declaration lists. `launch::resolve` judges them: a finding on what a launch
//! states, a refusal on what only a typed knob states. A `FileRule` (R-02, R-10) is the same kind
//! of constraint with a fact of the **model file** on the other side: `launch::file_rules` judges
//! it over the launch's readings, and its finding is always a warning. What one KV cache type of
//! the engine costs per element (`KvTypeBytes`), and what the engine does to the types a launch
//! states before it allocates (`KvEngineRules`), are data of the same family: the engine names
//! its types in its own words, and `launch::kv_size` sizes the memory estimate's cache term from
//! the pair a launch states and the model file's own dimensions.
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

use super::features::Feature;

/// A setting that more than one backend has, named after what it does and not after a flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Knob {
    /// How many requests run at once and how much context one of them gets.
    Slots,
    /// Where weights and experts live (GPU layers, experts in system RAM, the weight cache).
    Placement,
    /// The precision of the KV cache.
    Kv,
    /// Speculative decoding.
    Speculative,
    /// Whether and how the model reasons before it answers.
    Reasoning,
    /// The sampling defaults the server applies to a request that states none.
    Sampling,
    /// Whether the server loads the vision projector and takes images.
    Vision,
    /// The most tokens a reply is given when the request names no limit.
    MaxOutputTokens,
    /// How many prompt tokens one scheduling step takes in.
    PrefillChunk,
    /// Stretching the context past what the model was trained on (RoPE scaling, YaRN).
    Rope,
    /// An option that names no knob (an artifact, a loader switch), kept so that a launch reads
    /// it and a refusing adapter still lists it.
    Passthrough,
}

impl Knob {
    /// The name the knob has in findings and refusals.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Slots => "slots",
            Self::Placement => "placement",
            Self::Kv => "kv",
            Self::Speculative => "speculative",
            Self::Reasoning => "reasoning",
            Self::Sampling => "sampling",
            Self::Vision => "vision",
            Self::MaxOutputTokens => "max_output_tokens",
            Self::PrefillChunk => "prefill_chunk",
            Self::Rope => "rope",
            Self::Passthrough => "passthrough",
        }
    }
}

/// What a flag of a knob takes after it. Governs typed values and the values a refusing adapter
/// accepts (`accepts`); reading ignores it, except that a `Flag` takes no value at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ValueRule {
    /// The flag stands alone; present means on.
    Flag,
    /// Any text but the empty one.
    NonEmpty,
    /// One of the listed words.
    OneOf(&'static [&'static str]),
    /// A whole number in `min..=max` (no upper bound for `None`).
    UInt { min: u64, max: Option<u64> },
    /// A whole number of at least one and below the context.
    UIntBelowContext,
    /// A whole number of at least one and at most the context.
    UIntAtMostContext,
    /// A decimal number in `min..=max`.
    Float { min: f64, max: f64 },
    /// A decimal number above `min` and at most `max` (`--top-p`: more than 0, at most 1).
    FloatAbove { min: f64, max: f64 },
    /// What any one of the rules admits (`auto` or a whole number).
    AnyOf(&'static [ValueRule]),
    /// Text the engine reads and Inference Brain does not (a JSON value, a path): carried as
    /// written, the `Other(String)` arm of a typed value (H17).
    Text,
    /// A JSON object in one argument, carried as written and never re-serialised (M-8): an edit
    /// of one key rewrites that key's text and nothing else.
    JsonObject,
}

/// Which occurrences of a knob's flags count, within one list of arguments and across the three
/// sources of a launch. Across sources the request beats the preset and the preset beats the
/// row, for every mode but `Accumulate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Precedence {
    /// The first occurrence counts, because the adapter takes the first (llama.cpp reads the first
    /// `-c`). The request, then the preset, then the row is the adapter's own choice of source,
    /// not the order of the arguments.
    FirstWins,
    /// The last occurrence counts, as for a server that reads its arguments left to right: the
    /// row's arguments come first, then the preset's, then the request's.
    LastWins,
    /// Every occurrence counts, in the order the arguments give them: the row's, then the
    /// preset's, then the request's (`-ot`, `--n-cpu-moe`).
    Accumulate,
}

/// A key of the catalog row that is not an argument but states a knob (the row's `context`,
/// its `mmproj`). Its reading ranks below the row's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKey {
    Context,
    Mmproj,
}

/// One knob field on one engine: the flags that write it, the rule for its value and how its
/// repeats combine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KnobDecl {
    pub(crate) knob: Knob,
    /// The part of the knob this declaration is (`ceiling` and `count` of the slots). Unique
    /// within a knob on one engine.
    pub(crate) field: &'static str,
    /// Every spelling of the option, each flag in one group. Unique within an engine.
    pub(crate) flags: &'static [&'static str],
    pub(crate) value: ValueRule,
    pub(crate) precedence: Precedence,
    /// Spellings that stand alone and switch the field off (`--no-kv-unified`); they read `off`,
    /// next to the `on` of a `Flag`. With no `flags`, the value of the field comes from `row_key`
    /// and an `off` spelling overrides it.
    pub(crate) off: &'static [&'static str],
    /// The key of the catalog row that also states this field.
    pub(crate) row_key: Option<RowKey>,
    /// What the engine does when nothing states the field (FreeToken runs four requests at a
    /// time). A launch reads it with source `Default`.
    pub(crate) default: Option<&'static str>,
    /// The build feature the flag needs. A reading is never refused for a missing feature, only
    /// shown as unverified (M-6).
    pub(crate) needs: Option<Feature>,
    /// The build features that single values of the field need, on top of `needs` (the turbo KV
    /// types need a build that has them; the flag exists in every build).
    pub(crate) value_needs: &'static [(&'static str, Feature)],
    /// The other fields of this knob that an edit of this one lifts with it (M-3 rule 2).
    pub(crate) closure: &'static [&'static str],
    /// The server applies the occurrences of this field in the order of the arguments together
    /// with those of the other `ordered` fields of the knob, and the first match decides (`-ot`,
    /// `--n-cpu-moe`, `--cpu-moe`): a lift keeps their relative order or leaves them all raw.
    pub(crate) ordered: bool,
    /// Raw arguments the engine reads as this same setting (llama.cpp's `--reasoning` and the
    /// `enable_thinking` key of `--chat-template-kwargs` write one value, the later winning). A
    /// lift of the field refuses while the row's tail holds one, because moving the field ahead
    /// of it would change which wins. A typed value of the field is not written for a launch
    /// whose request states a carrier: the request beats the row, and the command carries one
    /// value.
    pub(crate) carriers: &'static [RawCarrier],
    /// Words of the typed profile the engine has no spelling for (`unlimited` for a count of
    /// tokens that must be a number). A typed row that states one is refused, naming the field.
    pub(crate) unspellable: &'static [&'static str],
    /// An occurrence in the row's arguments outranks the preset's context option, which in turn
    /// outranks the row's `context` key (vLLM: the preset's `--ctx-size` stands in front of the
    /// key, an explicit `--max-model-len` in front of both). A typed figure takes the place of
    /// the key, so lifting such an argument would let the preset win: it stays raw.
    pub(crate) outranks_preset: bool,
    /// The words of the typed profile this field spells differently on the engine, as pairs of
    /// the profile's word and the engine's (`mtp` is `draft-mtp` to llama.cpp, `off` of a rope
    /// scaling is `none`). A word not listed is the engine's own: it reads and renders as it is.
    /// An engine word that is empty says the option is left out (`off` for an engine that has no
    /// switch for it: no `--spec` at all).
    pub(crate) words: &'static [(&'static str, &'static str)],
    /// The engine's own bound of this field depends on the memory (`UIntBelowContext`,
    /// `UIntAtMostContext`), and a typed figure above it is lowered to the bound when the launch
    /// is rendered, not refused: the figure follows the memory, so every size of memory can be
    /// applied with the figure the row states (`launch::follow`). A raw argument is not lowered:
    /// the engine judges it as written.
    pub(crate) follows_context: bool,
    /// The flags are words of the engine's own command line, which the launch carries behind an
    /// option of its own: one occurrence of `wrapper` per word (Edge0's `--strata-arg`:
    /// `--strata-arg --reasoning-effort --strata-arg low`). The flag and its value stand in the
    /// split form only, and a field with a wrapper is no standing flag (`ValueRule::Flag`, `off`).
    /// Reading, lifting and rendering all see the words; a raw argument that states the field in
    /// this form lifts like any other.
    pub(crate) wrapper: Option<&'static str>,
}

/// A raw option that sets a key of a JSON object the engine merges into the same setting as a
/// declared field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawCarrier {
    /// The spellings of the option that takes the JSON object.
    pub(crate) flags: &'static [&'static str],
    /// The key of the object that is this setting.
    pub(crate) key: &'static str,
}

/// What a rule looks at: a field of a knob the engine declares, or a raw option no row lists
/// (`-fa`), by its spellings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    Field(Knob, &'static str),
    Raw(&'static [&'static str]),
}

/// What a rule asks of its subject. A word is compared as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Test {
    /// Something states it.
    Set,
    /// It is stated, and is one of these words.
    In(&'static [&'static str]),
    /// It is stated, and is none of these words.
    NotIn(&'static [&'static str]),
    /// A field that takes a comma list and adds up its occurrences: some occurrence names, as
    /// one item of its list, one of these words (`ngram-mod,draft-mtp`, or two flags, one for
    /// each of the types). Unlike the tests above it looks at every occurrence, not the last. A
    /// list that names `none` states nothing at all: the engine's own parse of such a list turns
    /// off the feature, whatever else the list names, so no word of a list that contains one
    /// counts.
    Item(&'static [&'static str]),
    /// It is not stated as one of these words: unstated, or stated as another.
    Never(&'static [&'static str]),
    /// It is stated as a whole number above this one.
    Above(u64),
}

/// One condition of a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cond {
    pub(crate) subject: Subject,
    pub(crate) test: Test,
}

impl Cond {
    pub(crate) const fn field(knob: Knob, field: &'static str, test: Test) -> Self {
        Self {
            subject: Subject::Field(knob, field),
            test,
        }
    }

    pub(crate) const fn raw(flags: &'static [&'static str], test: Test) -> Self {
        Self {
            subject: Subject::Raw(flags),
            test,
        }
    }
}

/// What one side of a KV cache costs per element: `bytes` of storage for `elements` values. An
/// unquantised type is one value per block (`f16` is 2 bytes of 1, `f32` 4 of 1); a quantised
/// ggml type is **its block** — `q8_0` is 34 bytes for 32 values (a half-float delta and 32 int8
/// quants), `turbo4` 66 bytes for 128. Two whole numbers, so a consumer that scales a cache by
/// one never rounds in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ElementBytes {
    pub(crate) bytes: u64,
    pub(crate) elements: u64,
}

impl ElementBytes {
    /// One value per element: an unquantised type of `bytes` bytes.
    pub(crate) const fn plain(bytes: u64) -> Self {
        Self { bytes, elements: 1 }
    }
}

/// One KV cache type of an engine, in the words its option takes, with what it costs on each
/// side of the cache. A type that quantises K and V apart (`k8v4`) states the two pairs; a type
/// for both sides is `both`. The row is the **one** statement of a cache type's block: the memory
/// estimate (`launch::kv_precision`) reads its bytes, and the file rule R-02 reads the values in
/// its block to divide the attention head by. An engine that declares no table has no cache type
/// the estimate can name: a launch that states one is counted as unknown, never as f16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KvTypeBytes {
    pub(crate) name: &'static str,
    pub(crate) k: ElementBytes,
    pub(crate) v: ElementBytes,
    /// The engine zero-pads the attention head of a cache of this type up to a multiple of this
    /// many values before it quantises it (the TurboQuant types pad to 128). 1 is no padding.
    pub(crate) pads_head_to: u64,
}

impl KvTypeBytes {
    /// A type whose two sides cost the same.
    pub(crate) const fn both(name: &'static str, side: ElementBytes) -> Self {
        Self {
            name,
            k: side,
            v: side,
            pads_head_to: 1,
        }
    }

    /// A type that quantises the key side and the value side apart.
    pub(crate) const fn apart(name: &'static str, k: ElementBytes, v: ElementBytes) -> Self {
        Self {
            name,
            k,
            v,
            pads_head_to: 1,
        }
    }

    /// The same type, which the engine pads the attention head of to a multiple of `multiple`.
    pub(crate) const fn padded(self, multiple: u64) -> Self {
        Self {
            pads_head_to: multiple,
            ..self
        }
    }
}

/// What an engine does to the cache types a launch states before it allocates the cache, as data.
/// The memory estimate has to follow it where the engine's own source states it: a cache that is
/// not the one the launch's words name is a cache the estimate would otherwise under-count. An
/// engine with no such behaviour is [`Self::NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KvEngineRules {
    /// The key side is raised to a higher precision for a model that serves many query heads from
    /// few key/value heads.
    pub(crate) asymmetric_key: Option<AsymmetricKey>,
    /// The first and last layers cache their values at a higher precision.
    pub(crate) edge_value: Option<EdgeValue>,
    /// Environment variables of the engine that switch either rule off or change it: a launch
    /// whose environment names one is counted as unknown where a rule applies, because the
    /// estimate cannot tell which way the variable sets it.
    pub(crate) env: &'static [&'static str],
}

/// The key side raised when both sides state the same type of a family and the model's grouped-
/// query ratio (query heads over key/value heads) is high.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AsymmetricKey {
    /// The cache types the rule applies to (the family), when K and V state the same one.
    pub(crate) types: &'static [&'static str],
    /// The ratio at which the key side is raised.
    pub(crate) gqa_at_least: u64,
    /// The cache type the key side becomes.
    pub(crate) key_becomes: &'static str,
}

/// The value side of the first and last layers raised, for a value type of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EdgeValue {
    /// The value type the rule applies to.
    pub(crate) value_type: &'static str,
    /// The fewest layers a model has for the rule to apply.
    pub(crate) min_layers: u64,
    /// How many layers at each end are raised.
    pub(crate) edge_layers: u64,
    /// The cache type those layers' values become.
    pub(crate) becomes: &'static str,
}

impl KvEngineRules {
    /// An engine that caches exactly the types a launch states.
    pub(crate) const NONE: Self = Self {
        asymmetric_key: None,
        edge_value: None,
        env: &[],
    };
}

/// The number a bound of a range is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Value(u64),
    /// The row's context, in tokens.
    Context,
    /// What another field reads.
    Field(Knob, &'static str),
}

/// A constraint on what a launch states, as data (R-01 to R-18). A rule is a finding on a reading
/// (a warning: the row launches today and goes on launching, M-6) and a refusal on a typed knob.
/// Each says why in a sentence, which the finding carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// `when` holds, so `needs` must: one field states another (`--draft-tokens` needs `--spec`).
    Requires {
        id: &'static str,
        when: Cond,
        needs: Cond,
        why: &'static str,
    },
    /// The two cannot both hold (auto-fit and manual placement).
    Excludes {
        id: &'static str,
        a: Cond,
        b: Cond,
        why: &'static str,
    },
    /// A value of one forces a value of another: `when` holds, so `then` must (the arena needs
    /// one slot). Evaluated like `Requires`; it is the rule that names values and not presence.
    Implies {
        id: &'static str,
        when: Cond,
        then: Cond,
        why: &'static str,
    },
    /// A whole number in bounds, in a multiple, when `when` holds (or always).
    Range {
        id: &'static str,
        knob: Knob,
        field: &'static str,
        when: Option<Cond>,
        min: Option<Bound>,
        max: Option<Bound>,
        /// Whether `max` itself is out of range.
        below: bool,
        multiple_of: Option<u64>,
        why: &'static str,
    },
    /// A raw option no row lists reads as `reads` while `with` holds: the rule watches a token
    /// the table does not know (`-fa off` with a quantised V cache).
    ObservesRawFlag {
        id: &'static str,
        flag: &'static [&'static str],
        reads: Test,
        with: Cond,
        why: &'static str,
    },
}

impl Rule {
    /// The identifier of the rule in the knob mapping (`R-01`).
    pub(crate) const fn id(&self) -> &'static str {
        match self {
            Self::Requires { id, .. }
            | Self::Excludes { id, .. }
            | Self::Implies { id, .. }
            | Self::Range { id, .. }
            | Self::ObservesRawFlag { id, .. } => id,
        }
    }

    /// Why the rule holds.
    pub(crate) const fn why(&self) -> &'static str {
        match self {
            Self::Requires { why, .. }
            | Self::Excludes { why, .. }
            | Self::Implies { why, .. }
            | Self::Range { why, .. }
            | Self::ObservesRawFlag { why, .. } => why,
        }
    }
}

/// A rule that needs a **fact of the model file** (R-02, R-10), as data: what it reads of the
/// launch, which fact of the file it is judged against, and why. `launch::file_rules` judges
/// these over a resolved launch and the metadata of the file it names. They are always a finding
/// and never a refusal: the launch goes ahead exactly as it always did, and what the file does
/// not state says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileRule {
    /// The block of a quantised K/V cache type must divide the attention head the file states:
    /// the engine quantises the cache head by head.
    CacheBlockDividesHead {
        id: &'static str,
        /// The field of the cache knob that states the K type, and the one that states the V.
        k: Cond,
        v: Cond,
        /// The cache types of the engine, whose rows give the number of values in a block and
        /// the size the engine pads a head to before the block divides it (`pads_head_to`). A
        /// type that is not listed states no block the rule can divide by.
        blocks: &'static [KvTypeBytes],
        why: &'static str,
    },
    /// The speculative method the launch states is run by a head that lives in the model file:
    /// without one the engine fails at start-up.
    SpeculativeNeedsFileHead {
        id: &'static str,
        /// What the launch states for the rule to apply, as the engine spells the method.
        when: Cond,
        /// What, once the launch states it, takes the head from another file (a draft model, in
        /// any spelling the engine reads): the file named by the launch is then not where the
        /// head lives, and the rule says nothing about it.
        unless: &'static [Cond],
        why: &'static str,
    },
}

impl FileRule {
    /// The identifier of the rule in the knob mapping (`R-02`).
    pub(crate) const fn id(&self) -> &'static str {
        match self {
            Self::CacheBlockDividesHead { id, .. } | Self::SpeculativeNeedsFileHead { id, .. } => {
                id
            }
        }
    }

    /// Why the rule holds.
    pub(crate) const fn why(&self) -> &'static str {
        match self {
            Self::CacheBlockDividesHead { why, .. }
            | Self::SpeculativeNeedsFileHead { why, .. } => why,
        }
    }
}

/// `value` as a whole number, the way Rust reads one (`+3` counts).
fn whole_number(value: &str) -> Option<u64> {
    value.parse().ok()
}

/// `value` as a decimal, unless it is `NaN` or infinite.
fn finite_decimal(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

/// Whether `value` is one JSON object.
fn json_object(value: &str) -> bool {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(value).is_ok()
}

impl ValueRule {
    /// What the rule admits, as a phrase for a refusal to say ("a whole number from 0 to 20").
    pub(crate) fn describe(&self) -> String {
        match *self {
            Self::Flag => "no value".to_owned(),
            Self::NonEmpty => "any text but the empty one".to_owned(),
            Self::Text => "any text".to_owned(),
            Self::JsonObject => "a JSON object".to_owned(),
            Self::OneOf(words) => {
                let quoted: Vec<String> = words.iter().map(|word| format!("`{word}`")).collect();
                format!("one of {}", quoted.join(", "))
            }
            Self::UInt {
                min,
                max: Some(max),
            } => format!("a whole number from {min} to {max}"),
            Self::UInt { min, max: None } => format!("a whole number of at least {min}"),
            Self::UIntBelowContext => {
                "a whole number of at least 1 and below the context".to_owned()
            }
            Self::UIntAtMostContext => {
                "a whole number of at least 1 and at most the context".to_owned()
            }
            Self::Float { min, max } if max == f64::MAX => {
                format!("a decimal number of at least {min}")
            }
            Self::Float { min, max } => format!("a decimal number from {min} to {max}"),
            Self::FloatAbove { min, max } => {
                format!("a decimal number above {min} and at most {max}")
            }
            Self::AnyOf(rules) => {
                let parts: Vec<String> = rules.iter().map(Self::describe).collect();
                parts.join(" or ")
            }
        }
    }

    /// Whether a field of this rule **names a cache type**: the words of the engine's cache
    /// table (`EngineSpec::kv_types`), which `launch::kv_precision` reads a type from. A rule
    /// that takes a whole number, a decimal, a flag, a JSON value or free text of its own takes
    /// no word of the table, so a field of the cache knob written this way states how **much**
    /// cache there is (Strata's `--kv-resident`, a count of tokens) and not at what precision:
    /// the cache reading skips it. Without that, the resident window of a Strata row would read
    /// as a cache type the table does not name, and the launch's whole cache would be unknown.
    pub(crate) const fn names_a_type(self) -> bool {
        matches!(
            self,
            Self::OneOf(_) | Self::NonEmpty | Self::Text | Self::AnyOf(_)
        )
    }

    /// The largest whole number the rule admits for a launch that serves `context` tokens, for a
    /// rule whose bound is the memory; `None` for any other rule, and for a memory too small to
    /// admit a number at all.
    pub(crate) const fn context_ceiling(self, context: u32) -> Option<u32> {
        match self {
            Self::UIntBelowContext if context > 1 => Some(context - 1),
            Self::UIntAtMostContext if context > 0 => Some(context),
            _ => None,
        }
    }

    /// Whether `value` is one the rule admits for a launch that serves `context` tokens. A number
    /// is read the way Rust reads one, so `+3` is a number and `NaN`, `inf` and `-inf` are
    /// decimals that no decimal rule admits. A `Flag` takes no value, so none is admitted.
    pub(crate) fn accepts(&self, value: &str, context: u32) -> bool {
        let whole = || whole_number(value);
        let decimal = || finite_decimal(value);
        match *self {
            Self::Flag => false,
            Self::NonEmpty => !value.is_empty(),
            Self::OneOf(words) => words.contains(&value),
            Self::UInt { min, max } => {
                whole().is_some_and(|number| number >= min && max.is_none_or(|max| number <= max))
            }
            Self::UIntBelowContext => {
                whole().is_some_and(|number| (1..u64::from(context)).contains(&number))
            }
            Self::UIntAtMostContext => {
                whole().is_some_and(|number| (1..=u64::from(context)).contains(&number))
            }
            Self::Float { min, max } => {
                decimal().is_some_and(|number| (min..=max).contains(&number))
            }
            Self::FloatAbove { min, max } => {
                decimal().is_some_and(|number| number > min && number <= max)
            }
            Self::Text => true,
            Self::JsonObject => json_object(value),
            Self::AnyOf(rules) => rules.iter().any(|rule| rule.accepts(value, context)),
        }
    }
}

impl KnobDecl {
    /// A declaration read last-wins, with no off spellings, row key, default or feature need:
    /// what a plain `--flag value` option is. A row that needs more says so with
    /// `KnobDecl { precedence: .., ..KnobDecl::new(..) }`.
    pub(crate) const fn new(
        knob: Knob,
        field: &'static str,
        flags: &'static [&'static str],
        value: ValueRule,
    ) -> Self {
        Self {
            knob,
            field,
            flags,
            value,
            precedence: Precedence::LastWins,
            off: &[],
            row_key: None,
            default: None,
            needs: None,
            value_needs: &[],
            closure: &[],
            ordered: false,
            carriers: &[],
            unspellable: &[],
            outranks_preset: false,
            words: &[],
            follows_context: false,
            wrapper: None,
        }
    }

    /// The memory a typed figure of this field is judged against: the row's own, or none at all
    /// (the largest there is) for a field that follows the memory, whose figure is lowered to the
    /// bound when the launch is rendered and so has no upper limit but the engine's integer.
    pub(crate) const fn typed_context(&self, context: u32) -> u32 {
        if self.follows_context {
            u32::MAX
        } else {
            context
        }
    }

    /// What a typed figure of this field may be, said in the profile's words: the value rule's
    /// words with the engine's own mapped back, so that a refusal names `off` where the engine
    /// spells it `none`.
    pub(crate) fn describe_typed(&self) -> String {
        match self.value {
            ValueRule::OneOf(words) if !self.words.is_empty() => {
                let quoted: Vec<String> = words
                    .iter()
                    .map(|word| format!("`{}`", self.profile_word(word)))
                    .collect();
                format!("one of {}", quoted.join(", "))
            }
            rule => rule.describe(),
        }
    }

    /// The engine's word for the profile's `word`, and the profile's for the engine's: the words
    /// are pairs, so the same table reads both ways. A word that is in no pair is its own.
    pub(crate) fn engine_word<'a>(&self, profile_word: &'a str) -> &'a str {
        self.words
            .iter()
            .find(|(profile, _)| *profile == profile_word)
            .map_or(profile_word, |(_, engine)| *engine)
    }

    pub(crate) fn profile_word<'a>(&self, engine_word: &'a str) -> &'a str {
        self.words
            .iter()
            .find(|(_, engine)| *engine == engine_word)
            .map_or(engine_word, |(profile, _)| *profile)
    }

    /// The features `value` needs: those of the field, then the one declared for that value.
    pub(crate) fn needs_for(&self, value: &str) -> impl Iterator<Item = Feature> + '_ {
        let for_value = self
            .value_needs
            .iter()
            .find_map(|(named, feature)| (*named == value).then_some(*feature));
        self.needs.into_iter().chain(for_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;

    const TURBO: Feature = Feature("kv-turbo");
    const LOAD_MODE: Feature = Feature("load-mode");

    #[test]
    fn a_new_declaration_is_a_plain_last_wins_option() {
        let decl = KnobDecl::new(Knob::Kv, "dtype", &["--kv"], ValueRule::NonEmpty);
        assert_eq!(decl.precedence, Precedence::LastWins);
        assert!(decl.off.is_empty() && decl.value_needs.is_empty() && decl.closure.is_empty());
        assert_eq!((decl.row_key, decl.default, decl.needs), (None, None, None));
    }

    #[test]
    fn a_value_needs_the_features_of_the_field_and_of_the_value() {
        const DECL: KnobDecl = KnobDecl {
            value_needs: &[("turbo3_0", TURBO), ("turbo4_0", TURBO)],
            ..KnobDecl::new(Knob::Kv, "k", &["-ctk"], ValueRule::NonEmpty)
        };
        let needs = |decl: &KnobDecl, value: &str| decl.needs_for(value).collect::<Vec<_>>();
        assert_eq!(needs(&DECL, "turbo3_0"), [TURBO]);
        assert_eq!(needs(&DECL, "turbo4_0"), [TURBO]);
        assert!(needs(&DECL, "q8_0").is_empty());
        let gated = KnobDecl {
            needs: Some(LOAD_MODE),
            ..DECL
        };
        assert_eq!(needs(&gated, "q8_0"), [LOAD_MODE]);
        assert_eq!(needs(&gated, "turbo3_0"), [LOAD_MODE, TURBO]);
    }

    /// The values of `values` that `rule` admits, for a launch that serves `context` tokens.
    fn admitted<'a>(rule: ValueRule, context: u32, values: &[&'a str]) -> Vec<&'a str> {
        let admits = |value: &&str| rule.accepts(value, context);
        values.iter().copied().filter(admits).collect()
    }

    #[test]
    fn a_whole_number_rule_admits_its_range_and_nothing_else() {
        let bounded = ValueRule::UInt {
            min: 0,
            max: Some(8),
        };
        let values = [
            "-1",
            "0",
            "1",
            "8",
            "9",
            "+3",
            "1.5",
            "",
            "oops",
            "4294967296",
        ];
        assert_eq!(admitted(bounded, 0, &values), ["0", "1", "8", "+3"]);
        let open = ValueRule::UInt { min: 1, max: None };
        assert_eq!(
            admitted(open, 0, &["0", "1", "4294967296", "18446744073709551615"]),
            ["1", "4294967296", "18446744073709551615"]
        );
    }

    #[test]
    fn the_context_rules_count_from_one_to_below_or_up_to_the_context() {
        let values = ["0", "1", "99", "100", "101", "-1", "x"];
        assert_eq!(
            admitted(ValueRule::UIntBelowContext, 100, &values),
            ["1", "99"]
        );
        assert_eq!(
            admitted(ValueRule::UIntAtMostContext, 100, &values),
            ["1", "99", "100"]
        );
        assert!(admitted(ValueRule::UIntBelowContext, 1, &values).is_empty());
    }

    #[test]
    fn a_decimal_rule_admits_finite_numbers_in_its_range() {
        let values = [
            "-0.1", "0", "0.5", "1", "1.1", "NaN", "inf", "-inf", "1e0", "x", "",
        ];
        let unit = ValueRule::Float { min: 0.0, max: 1.0 };
        assert_eq!(admitted(unit, 0, &values), ["0", "0.5", "1", "1e0"]);
        let above = ValueRule::FloatAbove { min: 0.0, max: 1.0 };
        assert_eq!(admitted(above, 0, &values), ["0.5", "1", "1e0"]);
        // A smallest positive number is above zero.
        assert!(above.accepts("1e-320", 0));
        let open = ValueRule::Float {
            min: 1.0,
            max: f64::MAX,
        };
        assert_eq!(
            admitted(open, 0, &["0.5", "1", "1e300", "inf"]),
            ["1", "1e300"]
        );
    }

    #[test]
    fn every_rule_says_what_it_takes() {
        const AUTO_OR_NUMBER: ValueRule = ValueRule::AnyOf(&[
            ValueRule::OneOf(&["auto"]),
            ValueRule::UInt {
                min: 1,
                max: Some(9),
            },
        ]);
        for (rule, said) in [
            (ValueRule::Flag, "no value"),
            (ValueRule::NonEmpty, "any text but the empty one"),
            (ValueRule::Text, "any text"),
            (ValueRule::JsonObject, "a JSON object"),
            (ValueRule::OneOf(&["a", "b"]), "one of `a`, `b`"),
            (
                ValueRule::UInt {
                    min: 0,
                    max: Some(20),
                },
                "a whole number from 0 to 20",
            ),
            (
                ValueRule::UInt { min: 1, max: None },
                "a whole number of at least 1",
            ),
            (
                ValueRule::UIntBelowContext,
                "a whole number of at least 1 and below the context",
            ),
            (
                ValueRule::UIntAtMostContext,
                "a whole number of at least 1 and at most the context",
            ),
            (
                ValueRule::Float { min: 0.0, max: 2.0 },
                "a decimal number from 0 to 2",
            ),
            (
                ValueRule::Float {
                    min: 1.0,
                    max: f64::MAX,
                },
                "a decimal number of at least 1",
            ),
            (
                ValueRule::FloatAbove { min: 0.0, max: 1.0 },
                "a decimal number above 0 and at most 1",
            ),
            (
                AUTO_OR_NUMBER,
                "one of `auto` or a whole number from 1 to 9",
            ),
        ] {
            assert_eq!(rule.describe(), said);
        }
    }

    #[test]
    fn words_text_and_alternatives_admit_what_they_name() {
        let words = ValueRule::OneOf(&["none", "yarn"]);
        assert_eq!(
            admitted(words, 0, &["none", "yarn", "Yarn", ""]),
            ["none", "yarn"]
        );
        assert_eq!(
            admitted(ValueRule::NonEmpty, 0, &["", "x", " "]),
            ["x", " "]
        );
        assert!(ValueRule::Text.accepts("{\"a\":1}", 0) && ValueRule::Text.accepts("", 0));
        assert!(!ValueRule::Flag.accepts("", 0) && !ValueRule::Flag.accepts("on", 0));
        const AUTO_OR_NUMBER: ValueRule = ValueRule::AnyOf(&[
            ValueRule::OneOf(&["auto"]),
            ValueRule::UInt {
                min: 1,
                max: Some(9),
            },
        ]);
        assert_eq!(
            admitted(AUTO_OR_NUMBER, 0, &["auto", "1", "9", "0", "10", "off"]),
            ["auto", "1", "9"]
        );
    }

    /// `decl` shares neither its field nor a spelling with the declarations before it.
    fn assert_distinct(kind: BackendKind, decl: &KnobDecl, earlier: &[KnobDecl]) {
        let name = kind.as_str();
        assert!(
            !(decl.flags.is_empty() && decl.off.is_empty() && decl.row_key.is_none()),
            "{name} {} has no way to be written",
            decl.field
        );
        for other in earlier {
            assert!(
                (decl.knob, decl.field) != (other.knob, other.field),
                "{name}: {:?} {} is declared twice",
                decl.knob,
                decl.field
            );
            let shared = decl
                .flags
                .iter()
                .chain(decl.off)
                .copied()
                .find(|name| other.flags.contains(name) || other.off.contains(name));
            assert_eq!(
                shared, None,
                "{name}: a spelling belongs to two declarations"
            );
        }
    }

    /// A closure names other fields of the same knob on the same engine, never its own field.
    #[test]
    fn every_closure_names_other_fields_of_its_own_knob() {
        for kind in BackendKind::ALL {
            let decls = kind.spec().knobs;
            let closures = decls
                .iter()
                .flat_map(|decl| decl.closure.iter().map(move |named| (decl, *named)));
            for (decl, named) in closures {
                assert_ne!(named, decl.field, "{}: {}", kind.as_str(), decl.field);
                let exists = decls
                    .iter()
                    .any(|other| (other.knob, other.field) == (decl.knob, named));
                assert!(exists, "{}: {} names {named}", kind.as_str(), decl.field);
            }
        }
    }

    /// Whether `decl` names a closure, or another field of its knob names it.
    fn in_a_group(decls: &[KnobDecl], decl: &KnobDecl) -> bool {
        let named =
            |other: &KnobDecl| other.knob == decl.knob && other.closure.contains(&decl.field);
        !decl.closure.is_empty() || decls.iter().any(named)
    }

    /// The lift refuses an edit of a field whose raw option outranks a preset, or that an
    /// abbreviation in the tail could override, and checks only the edited field: so no such field
    /// may be the group-mate of another, or lifted along with it unchecked.
    #[test]
    fn a_field_the_lift_guards_is_in_a_group_of_its_own() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            for decl in spec.knobs {
                let guarded = decl.outranks_preset || spec.long_option_prefixes;
                assert!(
                    !guarded || !in_a_group(spec.knobs, decl),
                    "{}: {} is guarded and in a group",
                    kind.as_str(),
                    decl.field
                );
            }
        }
    }

    /// The words behind a wrapper are `option value` pairs: a field that is carried so takes a
    /// value, states its flags and has no standing or `off` spelling (reading, lifting and
    /// rendering all assume it).
    #[test]
    fn a_field_carried_behind_a_wrapper_takes_a_value_and_has_no_off_spelling() {
        for kind in BackendKind::ALL {
            for decl in kind
                .spec()
                .knobs
                .iter()
                .filter(|decl| decl.wrapper.is_some())
            {
                let name = format!("{} {}", kind.as_str(), decl.field);
                assert_ne!(decl.value, ValueRule::Flag, "{name}");
                assert!(decl.off.is_empty() && !decl.flags.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn every_engine_declares_unique_fields_and_flags() {
        for kind in BackendKind::ALL {
            let decls = kind.spec().knobs;
            for (index, decl) in decls.iter().enumerate() {
                assert_distinct(kind, decl, &decls[..index]);
            }
        }
    }
}
