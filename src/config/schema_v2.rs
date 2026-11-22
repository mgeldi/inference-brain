//! Schema v2 of the catalog file: the top-level `schema = 2` key and the typed `[models.profile]`
//! table of a row.
//!
//! A file without `schema` is the v1 form; it reads exactly as before and refuses a profile. A
//! profile holds typed knobs only and every knob is optional: an unset knob is the adapter's
//! default. A knob that can be switched off has an explicit `off` value, a knob whose backend
//! takes free text has an `Other` arm that carries the text as written, and a decimal number is
//! text that keeps its spelling (`0.80` stays `0.80`). The row keeps its v1 keys (`backend`,
//! `backend_kind`, `args`, `mmproj`, the `kv` label, `context`); the profile adds to them.
//!
//! `ModelConfig.context` stays the number a v1 row would carry, worked out from the typed fields
//! by `row_context`, which also refuses what the row's backend cannot do. The version is checked
//! before any other refusal, so a newer file is refused by its number whatever else it holds: a text
//! that reads strictly states it (`read_raw`), and the version of a text the strict read refuses is
//! read on its own (`check_version`) before that refusal is reported. Nothing here renders
//! arguments: the adapters read the profile later.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Unexpected, Visitor};

use super::{ConfigError, RawConfig, RawModel};
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::SlotContext;

/// The only `schema` this build reads. A file without the key is the v1 form, and `schema = 1`
/// is not a second spelling of it.
pub(crate) const SCHEMA: u32 = 2;

/// Refuses a file whose `schema` is not the one this build reads. It looks at that key alone, so a
/// newer file that adds keys is refused by its version and not by the first key this build does
/// not know: `parse_config` asks it of a text the strict parse refuses, and the user catalog asks
/// it first.
pub(super) fn check_version(input: &str) -> Result<(), ConfigError> {
    #[cfg(test)]
    PROBES.note(crate::testkit::first_line(input));
    check_schema(toml::from_str::<SchemaProbe>(input)?.schema)
}

/// How many times each catalog text was read for its version alone, by the first line of the text
/// (`testkit::first_line`), for the tests that pin that a text which reads strictly is not.
#[cfg(test)]
static PROBES: crate::testkit::Tally = crate::testkit::Tally::new();

/// How many times a text named `name` was read for its version alone (test builds).
#[cfg(test)]
pub(super) fn probes_of(name: &str) -> usize {
    PROBES.count(name)
}

/// The catalog text read strictly. A file refused by its version is refused by its number,
/// whatever else it holds: a newer file adds keys, and the strict read would name the first one
/// this build does not know. A file that reads strictly states its number in `RawConfig::schema`,
/// so the common case is one parse of the text; the version is read on its own (`check_version`)
/// only for a text the strict read refuses.
pub(super) fn read_raw(input: &str) -> Result<RawConfig, ConfigError> {
    match toml::from_str::<RawConfig>(input) {
        Ok(raw) => {
            check_schema(raw.schema)?;
            Ok(raw)
        }
        Err(error) => {
            check_version(input)?;
            Err(explain_layout(error))
        }
    }
}

/// Refuses a `schema` that is not the one this build reads, for a file whose version is already
/// read: the strict read of a catalog states it (`RawConfig::schema`), so a file that reads
/// strictly is not parsed a second time for its number.
pub(super) fn check_schema(found: Option<u32>) -> Result<(), ConfigError> {
    match found {
        Some(found) if found != SCHEMA => Err(ConfigError::UnsupportedSchema { found }),
        _ => Ok(()),
    }
}

/// The version key of any catalog: every other key is ignored.
#[derive(Deserialize)]
struct SchemaProbe {
    schema: Option<u32>,
}

/// Whether the catalog text `input` is of the newer format, the only one that holds a typed profile
/// (`[models.profile]`): it states `schema`. A file without it is a schema 1 file, which refuses a profile
/// (`ConfigError::ProfileInV1File`). `None` for a text that does not parse, which the loader judges.
pub(crate) fn takes_profile(input: &str) -> Option<bool> {
    toml::from_str::<SchemaProbe>(input)
        .ok()
        .map(|probe| probe.schema.is_some())
}

/// Adds where the key belongs to the parser's refusal of one written under the wrong header: the
/// version below `[settings]`, a row key below `[models.profile]`. Any other refusal is the
/// parser's own. The parser's wording is what tells the two apart; the tests pin it.
pub(super) fn explain_layout(error: toml::de::Error) -> ConfigError {
    let message = error.message();
    if message.starts_with("unknown field `schema`") {
        ConfigError::SchemaBelowTable {
            source: Box::new(error),
        }
    } else if message.starts_with("unknown field")
        && message.contains("expected one of `context_per_slot`")
    {
        ConfigError::KeyBelowProfile {
            source: Box::new(error),
        }
    } else {
        ConfigError::from(error)
    }
}

/// What a file's rows must agree on with its version, checked before any row is built: a file
/// without `schema` (v1) has no profile and gives every row its `context`.
pub(super) fn check_file(
    schema: Option<u32>,
    rows: &[RawModel],
    input: &str,
) -> Result<(), ConfigError> {
    if schema.is_some() {
        return Ok(());
    }
    if rows.iter().any(|row| row.profile.is_some()) {
        return Err(ConfigError::ProfileInV1File);
    }
    rows.iter()
        .find(|row| row.context.is_none())
        .map_or(Ok(()), |row| Err(v1_missing_context(&row.key, input)))
}

/// The v1 error for a row without `context`: what the parser said when the key was required, its
/// message and position included, so a v1 file fails with the text it always did. The re-parse
/// reads the same text that has just parsed, so it fails on exactly that row; the typed error
/// stands in only for a parser that stopped doing so.
fn v1_missing_context(key: &str, input: &str) -> ConfigError {
    toml::from_str::<ContextRows>(input).map_or_else(ConfigError::from, |_| {
        ConfigError::MissingContext {
            key: key.to_owned(),
        }
    })
}

/// The part of a v1 catalog that makes `context` required: any other key is ignored.
#[derive(Deserialize)]
struct ContextRows {
    #[serde(default, rename = "models")]
    _rows: Vec<ContextRow>,
}

#[derive(Deserialize)]
struct ContextRow {
    #[serde(rename = "context")]
    _context: u32,
}

/// The `context` of a row: the key as written (v1 meaning), or the number worked out from the
/// profile's typed fields. A row states one of the two. A profile the row's backend cannot carry
/// out is refused first (`Profile::check`).
pub(super) fn row_context(
    key: &str,
    context: Option<u32>,
    profile: Option<&Profile>,
    kind: BackendKind,
    args: &[String],
) -> Result<u32, ConfigError> {
    let owned_key = || key.to_owned();
    if let Some(profile) = profile {
        profile.check(key, kind)?;
    }
    let typed = profile.filter(|profile| profile.context_per_slot.is_some());
    match (context, typed) {
        (Some(_), Some(_)) => Err(ConfigError::ContextAndProfileContext { key: owned_key() }),
        (Some(context), None) => Ok(context),
        (None, Some(profile)) => profile
            .v1_context(kind, args)
            .ok_or_else(|| ConfigError::ProfileContextOverflow { key: owned_key() }),
        (None, None) => Err(ConfigError::MissingContext { key: owned_key() }),
    }
}

/// The typed knobs of one row. Every field is optional; `Default` leaves them all unset.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Profile {
    /// Tokens one slot can hold (the per-request ceiling where slots share a pool).
    pub(crate) context_per_slot: Option<u32>,
    /// How many requests run at once; unset counts as one when the context is worked out.
    pub(crate) slots: Option<u32>,
    pub(crate) slot_policy: Option<SlotPolicy>,
    /// The shared pool in tokens; unset means the ceiling (`effective_kv_pool`).
    pub(crate) kv_pool: Option<KvPool>,
    pub(crate) placement: Option<Placement>,
    pub(crate) kv: Option<KvPrecision>,
    /// Tokens of the KV cache kept on the GPU, the rest streams to system memory (Strata's
    /// `--kv-resident`). Above the memory it is lowered to it (`launch::follow`).
    pub(crate) kv_resident: Option<u32>,
    pub(crate) speculative: Option<Speculative>,
    pub(crate) reasoning: Option<Reasoning>,
    pub(crate) sampling: Option<Sampling>,
    pub(crate) vision: Option<Vision>,
    pub(crate) max_output_tokens: Option<TokenLimit>,
    pub(crate) prefill_chunk: Option<u32>,
    pub(crate) rope: Option<Rope>,
}

/// How a row's slots share its context.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SlotPolicy {
    /// One total, divided equally (llama.cpp without a unified KV cache).
    SplitEvenly,
    /// One pool; every slot may grow to the per-request ceiling.
    SharedPool,
    /// Every slot gets the whole context, so memory grows with the slot count.
    Replicated,
}

/// Where the weights and the experts of a mixture-of-experts model live.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Placement {
    pub(crate) mode: Option<PlacementMode>,
    pub(crate) gpu_layers: Option<GpuLayers>,
    pub(crate) moe_experts_in_ram: Option<ExpertsInRam>,
    /// Tensor-to-buffer rules in the order they apply.
    pub(crate) offload_rules: Vec<String>,
}

/// Whether the server fits the model to memory itself or the row places it by hand.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlacementMode {
    Fit,
    Manual,
}

/// The KV-cache type, as one value for K and V or as a pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KvPrecision {
    /// One type for both (`kv = "int8"`), the form of the engines that take a single value.
    Both(String),
    /// K and V apart (`kv = { k = "q8_0", v = "turbo4" }`); either may be left to the engine.
    Pair(KvPair),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct KvPair {
    pub(crate) k: Option<String>,
    pub(crate) v: Option<String>,
}

/// Speculative decoding: the method and what tunes it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Speculative {
    pub(crate) mode: Option<SpeculativeMode>,
    /// Tokens drafted per step.
    pub(crate) depth: Option<u32>,
    pub(crate) depth_min: Option<u32>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) p_min: Option<String>,
    /// The draft model: a path, whose `${model_dir}` and `${config_dir}` placeholders expand when
    /// the catalog loads, as they do in `args`.
    pub(crate) model: Option<String>,
    pub(crate) ngram_match: Option<u32>,
    pub(crate) ngram_min: Option<u32>,
    pub(crate) ngram_max: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Reasoning {
    pub(crate) mode: Option<ReasoningMode>,
    pub(crate) budget: Option<ReasoningBudget>,
    /// Whether the thinking of earlier turns stays in the history the next turn is given. One
    /// knob that several options write: `--reasoning-preserve` and `--no-reasoning-preserve` of
    /// llama.cpp (and the `preserve_thinking` key of its `--chat-template-kwargs`), NInfer's
    /// `--preserve-thinking`, and the mode tables.
    pub(crate) preserve: Option<bool>,
}

/// The sampling defaults of the server. Numbers are text that keeps its spelling; `preset` names
/// a built-in set of defaults (`<profile>-<mode>`, from the mode tables of `runtime_modes`) that
/// the typed fields override.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Sampling {
    pub(crate) preset: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) temperature: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) top_p: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) top_k: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) min_p: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) repeat_penalty: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) presence_penalty: Option<String>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) frequency_penalty: Option<String>,
}

/// Whether the vision projector is loaded. Its path is the row key `mmproj`, not part of this.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Vision {
    pub(crate) projector: Option<VisionProjector>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum VisionProjector {
    /// The server decides (a row `mmproj` is loaded, otherwise none).
    Auto,
    /// No projector is loaded.
    Off,
}

/// Stretching the context past what the model was trained on.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rope {
    pub(crate) scaling: Option<RopeScaling>,
    #[serde(deserialize_with = "decimal_text")]
    pub(crate) scale: Option<String>,
    pub(crate) original_context: Option<u32>,
}

impl Profile {
    /// The profile's values that are paths. The catalog expands `${model_dir}` and
    /// `${config_dir}` in them when it loads, exactly as in a row's `args`, so every adapter gets
    /// the path it would get from a raw argument. A knob with a path value is listed here.
    pub(crate) fn paths_mut(&mut self) -> Vec<&mut String> {
        self.speculative
            .iter_mut()
            .filter_map(|speculative| speculative.model.as_mut())
            .collect()
    }

    /// Refuses what no engine of the row's backend can do: no slots at all, and a slot policy
    /// that the backend's way of sharing its context does not offer.
    fn check(&self, key: &str, kind: BackendKind) -> Result<(), ConfigError> {
        if self.slots == Some(0) {
            return Err(ConfigError::ProfileSlotsZero {
                key: key.to_owned(),
            });
        }
        match self.slot_policy {
            Some(policy) if !policy.offered_by(kind.capabilities().slot_context) => {
                Err(ConfigError::SlotPolicyUnsupported {
                    key: key.to_owned(),
                    policy,
                    kind,
                })
            }
            _ => Ok(()),
        }
    }

    /// The pool a shared-pool engine is given: the stated size, else the per-request ceiling,
    /// never the per-slot figure times the slots, which would multiply the memory.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used from Task 32 (the NInfer render)")
    )]
    pub(crate) fn effective_kv_pool(&self) -> Option<KvPool> {
        self.kv_pool
            .clone()
            .or_else(|| self.context_per_slot.map(KvPool::Tokens))
    }

    /// The `context` a v1 row would carry for these fields: the per-slot context times the
    /// slots where the budget is split, the per-slot context everywhere else. `None` when the
    /// profile states no per-slot context or the product does not fit.
    pub(crate) fn v1_context(&self, kind: BackendKind, args: &[String]) -> Option<u32> {
        let per_slot = self.context_per_slot?;
        let policy = self
            .slot_policy
            .or_else(|| SlotPolicy::default_for(kind.capabilities().slot_context));
        match policy {
            Some(SlotPolicy::SplitEvenly) => {
                let slots = kind
                    .capabilities()
                    .slot_context
                    .split_factor(self.slots.unwrap_or(1), args);
                per_slot.checked_mul(slots)
            }
            _ => Some(per_slot),
        }
    }
}

impl SlotPolicy {
    /// The word the catalog writes for the policy.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::SplitEvenly => "split_evenly",
            Self::SharedPool => "shared_pool",
            Self::Replicated => "replicated",
        }
    }

    /// Every policy; a new variant goes here and into [`Self::as_str`].
    pub(super) const ALL: [Self; 3] = [Self::SplitEvenly, Self::SharedPool, Self::Replicated];

    /// The policy written as `word`, if it is one.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|policy| policy.as_str() == word)
    }

    /// Whether an engine that shares its context the way `slot_context` says can do this policy
    /// (`SlotContext::offers`, the declaration of the backend): llama.cpp divides it, or pools it
    /// with a unified KV flag; a pooled engine only pools; Strata and PolyStrata only replicate; an
    /// engine that does not divide it never splits (whether it pools or replicates is not
    /// something that declaration says).
    fn offered_by(self, slot_context: SlotContext) -> bool {
        slot_context.offers(self.as_str())
    }

    /// The policy of a backend whose row names none, from how its context budget relates to its
    /// slots. A backend that does not divide it has no default: its context is the per-slot figure
    /// whichever of the other two policies is meant.
    pub(crate) fn default_for(slot_context: SlotContext) -> Option<Self> {
        slot_context.default_policy().and_then(Self::from_word)
    }
}

/// A knob value as the file spells it: a whole number or a word.
enum Spelled {
    Number(i64),
    Word(String),
}

impl<'de> Deserialize<'de> for Spelled {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(SpelledVisitor)
    }
}

struct SpelledVisitor;

impl Visitor<'_> for SpelledVisitor {
    type Value = Spelled;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a whole number or a word")
    }

    fn visit_i64<E: de::Error>(self, number: i64) -> Result<Spelled, E> {
        Ok(Spelled::Number(number))
    }

    fn visit_str<E: de::Error>(self, word: &str) -> Result<Spelled, E> {
        Ok(Spelled::Word(word.to_owned()))
    }
}

/// A word knob: one of a few words or, where the backend takes more (H17), anything else as
/// written in an `Other` arm. A number is carried as its text.
macro_rules! open_value {
    (
        $(#[$meta:meta])*
        $name:ident { $($variant:ident = $word:literal),* $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
        #[serde(from = "Spelled")]
        pub(crate) enum $name {
            $(
                #[doc = concat!("`", $word, "`")]
                $variant,
            )*
            /// Any other value, as written.
            Other(String),
        }

        impl From<Spelled> for $name {
            fn from(spelled: Spelled) -> Self {
                match spelled {
                    Spelled::Number(number) => Self::Other(number.to_string()),
                    Spelled::Word(word) => match word.as_str() {
                        $($word => Self::$variant,)*
                        _ => Self::Other(word),
                    },
                }
            }
        }
    };
}

/// A value the file gave a count-or-word knob that the knob cannot hold.
#[derive(Debug, thiserror::Error)]
enum KnobValueError {
    #[error(
        "{key}: \"{word}\" is a number written as text; write it without quotes ({key} = {word})"
    )]
    QuotedNumber { key: &'static str, word: String },
    #[error("{key}: {value} is out of range; expected {expected}")]
    OutOfRange {
        key: &'static str,
        value: i64,
        expected: &'static str,
    },
    #[error("{key}: \"{word}\" is not {expected}")]
    UnknownWord {
        key: &'static str,
        word: String,
        expected: &'static str,
    },
}

/// What a count-or-word knob read, before its words are looked up.
enum Counted {
    Count(u32),
    /// A whole number outside `u32` (`-1`, `-2`).
    Number(i64),
    Word(String),
}

impl Counted {
    /// A number in quotes is refused: a count has one spelling, the number itself.
    fn read(spelled: Spelled, key: &'static str) -> Result<Self, KnobValueError> {
        match spelled {
            Spelled::Number(number) => {
                Ok(u32::try_from(number).map_or(Self::Number(number), Self::Count))
            }
            Spelled::Word(word) if word.parse::<i64>().is_ok() => {
                Err(KnobValueError::QuotedNumber { key, word })
            }
            Spelled::Word(word) => Ok(Self::Word(word)),
        }
    }
}

/// A knob that is a count or a few words. `open` also takes what the backend takes beyond them
/// (H17), in an `Other` arm: a number outside `u32` is carried as its text. `closed` takes
/// nothing else and says what it expected.
macro_rules! counted_value {
    (
        $(#[$meta:meta])*
        open $name:ident($count:ident) as $key:literal { $($variant:ident = $word:literal),* $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
        #[serde(try_from = "Spelled")]
        pub(crate) enum $name {
            $count(u32),
            $(
                #[doc = concat!("`", $word, "`")]
                $variant,
            )*
            /// Any other value, as written.
            Other(String),
        }

        impl TryFrom<Spelled> for $name {
            type Error = KnobValueError;

            fn try_from(spelled: Spelled) -> Result<Self, Self::Error> {
                Ok(match Counted::read(spelled, $key)? {
                    Counted::Count(count) => Self::$count(count),
                    Counted::Number(number) => Self::Other(number.to_string()),
                    Counted::Word(word) => match word.as_str() {
                        $($word => Self::$variant,)*
                        _ => Self::Other(word),
                    },
                })
            }
        }
    };
    (
        $(#[$meta:meta])*
        closed $name:ident($count:ident) as $key:literal expects $expected:literal {
            $($variant:ident = $word:literal),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
        #[serde(try_from = "Spelled")]
        pub(crate) enum $name {
            $count(u32),
            $(
                #[doc = concat!("`", $word, "`")]
                $variant,
            )*
        }

        impl TryFrom<Spelled> for $name {
            type Error = KnobValueError;

            fn try_from(spelled: Spelled) -> Result<Self, Self::Error> {
                match Counted::read(spelled, $key)? {
                    Counted::Count(count) => Ok(Self::$count(count)),
                    Counted::Number(value) => Err(KnobValueError::OutOfRange {
                        key: $key,
                        value,
                        expected: $expected,
                    }),
                    Counted::Word(word) => match word.as_str() {
                        $($word => Ok(Self::$variant),)*
                        _ => Err(KnobValueError::UnknownWord {
                            key: $key,
                            word,
                            expected: $expected,
                        }),
                    },
                }
            }
        }
    };
}

counted_value! {
    /// The shared KV pool of an engine whose slots draw on one (`kv_pool`).
    closed KvPool(Tokens) as "kv_pool" expects "a whole number of tokens, or \"auto\"" {
        Auto = "auto"
    }
}

counted_value! {
    /// Layers on the GPU (`-ngl`): a count, or the engine's own words.
    open GpuLayers(Count) as "placement.gpu_layers" { Auto = "auto", All = "all" }
}

counted_value! {
    /// How many layers keep their experts in system memory.
    closed ExpertsInRam(Layers) as "placement.moe_experts_in_ram"
        expects "a whole number of layers, or \"all\"" {
        All = "all"
    }
}

open_value! {
    /// The speculative method. A comma list such as `draft-mtp,ngram-mod` is `Other`.
    SpeculativeMode { Off = "off", Mtp = "mtp", Draft = "draft", Ngram = "ngram" }
}

open_value! {
    /// Whether the model reasons before it answers; an effort level is `Other`.
    ReasoningMode { Auto = "auto", On = "on", Off = "off" }
}

counted_value! {
    /// The most tokens of thinking; `0` ends it at once, `-1` is carried as `Other`.
    open ReasoningBudget(Tokens) as "reasoning.budget" { Unlimited = "unlimited" }
}

counted_value! {
    /// The most tokens of a reply when the request names no limit.
    open TokenLimit(Tokens) as "max_output_tokens" { Unlimited = "unlimited" }
}

/// The context-extension method. `off` is the explicit off; the adapter spells it as its engine
/// does.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RopeScaling {
    Off,
    Linear,
    Yarn,
}

impl<'de> Deserialize<'de> for KvPrecision {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(KvPrecisionVisitor)
    }
}

struct KvPrecisionVisitor;

impl<'de> Visitor<'de> for KvPrecisionVisitor {
    type Value = KvPrecision;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a cache type, or a table with `k` and `v`")
    }

    fn visit_str<E: de::Error>(self, kind: &str) -> Result<KvPrecision, E> {
        Ok(KvPrecision::Both(kind.to_owned()))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<KvPrecision, A::Error> {
        KvPair::deserialize(de::value::MapAccessDeserializer::new(map)).map(KvPrecision::Pair)
    }
}

/// A decimal number as the file wrote it. A string keeps its spelling and must parse as a finite
/// number; a whole number is its digits. A TOML float is refused: the parser would hand over a
/// value that no longer remembers whether it was `0.8` or `0.80`.
fn decimal_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(DecimalText)
}

struct DecimalText;

impl Visitor<'_> for DecimalText {
    type Value = Option<String>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a decimal number written as text, such as \"0.80\"")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Self::Value, E> {
        if text.parse::<f64>().is_ok_and(f64::is_finite) {
            Ok(Some(text.to_owned()))
        } else {
            Err(E::invalid_value(Unexpected::Str(text), &self))
        }
    }

    fn visit_i64<E: de::Error>(self, number: i64) -> Result<Self::Value, E> {
        Ok(Some(number.to_string()))
    }
}
